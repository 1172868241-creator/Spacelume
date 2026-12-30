import { useCallback, useEffect, useRef, useState, type RefObject } from 'react';
import {
  DEFAULT_WALLPAPER_ID,
  errorMessage,
  type Settings,
  type SpacelumeApi,
  type WallpaperItem,
  type WallpaperList,
} from '../lib/data';
import {
  applyWallpaperVars,
  fallbackWallpaper,
  fallbackWallpaperList,
  isSupportedWallpaperFileName,
  prepareWallpaper,
  resolveCurrentWallpaper,
  UNSUPPORTED_WALLPAPER_MESSAGE,
  wallpaperDisplayNameFromFile,
} from '../lib/wallpaper';

/** 启动时 list_wallpapers 的容错结果：失败或空列表时退回内置兜底列表。 */
export type WallpaperResult = { ok: true; list: WallpaperList } | { ok: false };

export interface WallpaperControllerArgs {
  api: SpacelumeApi;
  persistSettings(patch: Partial<Settings>): Promise<void>;
  showToast(text: string): void;
}

export interface WallpaperController {
  wallpapers: WallpaperItem[];
  currentWallpaperId: string;
  wallOpen: boolean;
  importingWallpaper: boolean;
  /** 壁纸按钮与面板的包裹节点：面板外部点击据此判断是否关闭。 */
  wallWrapRef: RefObject<HTMLDivElement | null>;
  toggleWallpaperPanel(): void;
  handleSelectWallpaper(clicked: WallpaperItem): Promise<void>;
  handleImportWallpaper(): Promise<void>;
  handleLocalWallpaperFile(file: File): Promise<void>;
  /** Esc 或切页时只关闭壁纸面板（不触发重扫）。 */
  closeWallpaperPanel(): void;
  /**
   * 启动时初始化当前壁纸（由 App 的 boot effect 在原位置 await 调用）：
   * setWallpapers → currentWallpaperRef → setCurrentWallpaperId → onReady（setPhase('ready')）→ 按当前壁纸应用/预加载。
   */
  initializeWallpaper(wallpaperResult: WallpaperResult, isCancelled: () => boolean, onReady: () => void): Promise<void>;
}

/** 壁纸面板状态、选图/导入/本地预览、启动初始化与面板外部点击关闭。 */
export function useWallpaperController({
  api,
  persistSettings,
  showToast,
}: WallpaperControllerArgs): WallpaperController {
  const [wallpapers, setWallpapers] = useState<WallpaperItem[]>([]);
  const [currentWallpaperId, setCurrentWallpaperId] = useState<string>(DEFAULT_WALLPAPER_ID);
  const [wallOpen, setWallOpen] = useState(false);
  const [importingWallpaper, setImportingWallpaper] = useState(false);

  const wallWrapRef = useRef<HTMLDivElement>(null);
  const currentWallpaperRef = useRef<string>(DEFAULT_WALLPAPER_ID);
  /** 壁纸异步操作序号：新操作/打开刷新后，过期的预加载结果被丢弃。 */
  const wallSeqRef = useRef(0);

  /** 应用并记忆一张已通过预加载的壁纸。 */
  const finishWallpaper = useCallback(
    (target: WallpaperItem): void => {
      applyWallpaperVars(target);
      currentWallpaperRef.current = target.id;
      setCurrentWallpaperId(target.id);
      showToast(`壁纸：${target.name}`);
      void persistSettings({ wallpaper: target.id });
    },
    [persistSettings, showToast],
  );

  /** 当前壁纸失效（被删/加载失败）→ 回退默认 builtin:star-city.jpg，保留界面可用。 */
  const revertToFallbackWallpaper = useCallback(
    (items: readonly WallpaperItem[], message: string): void => {
      const fallback = fallbackWallpaper(items);
      applyWallpaperVars(fallback);
      currentWallpaperRef.current = fallback.id;
      setCurrentWallpaperId(fallback.id);
      showToast(message);
      void persistSettings({ wallpaper: fallback.id });
    },
    [persistSettings, showToast],
  );

  /**
   * 启动：只以 list_wallpapers().current 为准；调用失败/列表为空时退回内置兜底列表。
   * 默认壁纸已经写在 tokens 的 --wall 上，同步落一份行内变量（幂等、无白屏）；
   * 其它当前壁纸先保留默认/当前背景，等大图 onload 后再替换，失败回退默认。
   */
  const initializeWallpaper = useCallback(
    async (wallpaperResult: WallpaperResult, isCancelled: () => boolean, onReady: () => void): Promise<void> => {
      const list: WallpaperList =
        wallpaperResult.ok && wallpaperResult.list.items.length > 0 ? wallpaperResult.list : fallbackWallpaperList();
      const resolved = resolveCurrentWallpaper(list);
      setWallpapers(list.items);
      currentWallpaperRef.current = resolved.item.id;
      setCurrentWallpaperId(resolved.item.id);
      onReady();

      if (resolved.item.id === DEFAULT_WALLPAPER_ID) {
        applyWallpaperVars(resolved.item);
        return;
      }
      const ok = await prepareWallpaper(resolved.item);
      if (isCancelled()) return;
      if (ok) {
        applyWallpaperVars(resolved.item);
      } else {
        const fallback = fallbackWallpaper(list.items);
        currentWallpaperRef.current = fallback.id;
        setCurrentWallpaperId(fallback.id);
        applyWallpaperVars(fallback);
        showToast('当前壁纸不可用，已恢复默认壁纸');
      }
    },
    [showToast],
  );

  /**
   * 点选壁纸：
   * - Tauri 模式先重扫用户目录（list_wallpapers），选中的用户图已被删则回退默认；
   * - 先保留当前背景 → prepareWallpaper 预加载（new Image onload）→ 成功后才改 --wall；
   * - 加载失败保留当前背景，不白屏；成功 toast「壁纸：<名称>」并写回 settings.wallpaper。
   */
  const handleSelectWallpaper = useCallback(
    async (clicked: WallpaperItem): Promise<void> => {
      const seq = ++wallSeqRef.current;
      let target = clicked;
      if (api.mode === 'tauri') {
        try {
          const fresh = await api.listWallpapers();
          if (seq !== wallSeqRef.current) return;
          setWallpapers(fresh.items);
          const match = fresh.items.find((item) => item.id === clicked.id);
          if (match === undefined) {
            revertToFallbackWallpaper(fresh.items, '当前壁纸已失效，已恢复默认壁纸');
            return;
          }
          target = match;
        } catch {
          // 重扫用户目录失败：继续用当前内存中已加载的列表项
        }
      }
      const ok = await prepareWallpaper(target);
      if (seq !== wallSeqRef.current) return;
      if (!ok) {
        showToast('壁纸加载失败');
        return;
      }
      finishWallpaper(target);
    },
    [api, finishWallpaper, revertToFallbackWallpaper, showToast],
  );

  const closeWallpaperPanel = useCallback((): void => {
    setWallOpen(false);
  }, []);

  /**
   * 壁纸按钮开关面板。打开时（仅 Tauri）重扫用户目录；若当前生效的壁纸已不在列表里，
   * 回退默认并提示。重扫失败保留已有列表。
   */
  const toggleWallpaperPanel = useCallback((): void => {
    if (wallOpen) {
      setWallOpen(false);
      return;
    }
    setWallOpen(true);
    if (api.mode !== 'tauri') return;
    const seq = ++wallSeqRef.current;
    void (async () => {
      try {
        const fresh = await api.listWallpapers();
        if (seq !== wallSeqRef.current || fresh.items.length === 0) return;
        setWallpapers(fresh.items);
        if (!fresh.items.some((item) => item.id === currentWallpaperRef.current)) {
          revertToFallbackWallpaper(fresh.items, '当前壁纸已失效，已恢复默认壁纸');
        }
      } catch {
        // 重扫失败：保留已有列表
      }
    })();
  }, [api, revertToFallbackWallpaper, wallOpen]);

  /**
   * Tauri 模式「选择本地图片…」：api.importWallpaper() 内部 open() 弹选图框 →
   * invoke('import_wallpaper', { sourcePath })；成功后重扫列表、选中新图（仍走预加载）。
   */
  const handleImportWallpaper = useCallback(async (): Promise<void> => {
    if (importingWallpaper) return;
    setImportingWallpaper(true);
    try {
      const imported = await api.importWallpaper();
      if (imported === null) return;
      const seq = ++wallSeqRef.current;
      const fresh = await api.listWallpapers();
      if (seq !== wallSeqRef.current) return;
      setWallpapers(fresh.items);
      const target = fresh.items.find((item) => item.id === imported.id);
      if (target === undefined) {
        showToast('导入的壁纸未出现在列表中');
        return;
      }
      const ok = await prepareWallpaper(target);
      if (seq !== wallSeqRef.current) return;
      if (!ok) {
        showToast('壁纸加载失败');
        return;
      }
      finishWallpaper(target);
    } catch (error) {
      // Rust 侧拒绝（如 avif / 损坏图头）返回的中文错误直接提示
      showToast(errorMessage(error));
    } finally {
      setImportingWallpaper(false);
    }
  }, [api, finishWallpaper, importingWallpaper, showToast]);

  /**
   * 纯浏览器示例模式的本地选图：只做会话内预览（ObjectURL，不落盘、不写设置）。
   * 扩展名先按 v1 支持的 6 种校验；预加载成功才切换背景。
   */
  const handleLocalWallpaperFile = useCallback(
    async (file: File): Promise<void> => {
      if (!isSupportedWallpaperFileName(file.name)) {
        showToast(UNSUPPORTED_WALLPAPER_MESSAGE);
        return;
      }
      const url = URL.createObjectURL(file);
      const item: WallpaperItem = {
        id: `user:${file.name}`,
        name: wallpaperDisplayNameFromFile(file.name),
        kind: 'user',
        url,
        path: file.name,
      };
      const seq = ++wallSeqRef.current;
      const ok = await prepareWallpaper(item);
      if (seq !== wallSeqRef.current) {
        URL.revokeObjectURL(url);
        return;
      }
      if (!ok) {
        URL.revokeObjectURL(url);
        showToast('壁纸加载失败');
        return;
      }
      setWallpapers((prev) => {
        const rest = prev.filter((entry) => entry.id !== item.id);
        const solidIndex = rest.findIndex((entry) => entry.kind === 'solid');
        if (solidIndex === -1) return [...rest, item];
        return [...rest.slice(0, solidIndex), item, ...rest.slice(solidIndex)];
      });
      applyWallpaperVars(item);
      currentWallpaperRef.current = item.id;
      setCurrentWallpaperId(item.id);
      showToast(`壁纸：${item.name}`);
    },
    [showToast],
  );

  /** 点击面板外部关闭壁纸面板（壁纸按钮与面板都在 wallWrapRef 内）。 */
  useEffect(() => {
    if (!wallOpen) return;
    const handleMouseDown = (event: MouseEvent): void => {
      const root = wallWrapRef.current;
      if (root !== null && event.target instanceof Node && !root.contains(event.target)) {
        setWallOpen(false);
      }
    };
    document.addEventListener('mousedown', handleMouseDown);
    return () => document.removeEventListener('mousedown', handleMouseDown);
  }, [wallOpen]);

  return {
    wallpapers,
    currentWallpaperId,
    wallOpen,
    importingWallpaper,
    wallWrapRef,
    toggleWallpaperPanel,
    handleSelectWallpaper,
    handleImportWallpaper,
    handleLocalWallpaperFile,
    closeWallpaperPanel,
    initializeWallpaper,
  };
}
