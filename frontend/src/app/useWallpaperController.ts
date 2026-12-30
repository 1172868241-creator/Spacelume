import { useCallback, useEffect, useRef, useState, type RefObject } from 'react';
import {
  DEFAULT_WALLPAPER_ID,
  errorMessage,
  type Settings,
  type SpacelumeApi,
  type WallpaperItem,
  type WallpaperList,
  type WallpaperTuning,
} from '../lib/data';
import {
  applyWallpaperTuning,
  applyWallpaperVars,
  DEFAULT_WALLPAPER_TUNING,
  fallbackWallpaper,
  fallbackWallpaperList,
  isSupportedWallpaperFileName,
  normalizeWallpaperTuning,
  prepareWallpaper,
  resolveCurrentWallpaper,
  UNSUPPORTED_WALLPAPER_MESSAGE,
  wallpaperDisplayNameFromFile,
} from '../lib/wallpaper';

/** 启动时 list_wallpapers 的容错结果：失败或空列表时退回内置兜底列表。 */
export type WallpaperResult = { ok: true; list: WallpaperList } | { ok: false };

/** 打开面板时的基准快照（已保存的壁纸 + 五项参数）：取消/回滚与恢复默认的对照。 */
interface WallpaperBaseline {
  item: WallpaperItem;
  tuning: WallpaperTuning;
}

export interface WallpaperControllerArgs {
  api: SpacelumeApi;
  /** 写回设置；返回是否成功（失败时已 toast 中文原因）。 */
  persistSettings(patch: Partial<Settings>): Promise<boolean>;
  /** 当前已保存的五项壁纸参数（来自设置控制器），打开面板时作为基准快照。 */
  savedTuning: WallpaperTuning;
  showToast(text: string): void;
}

export interface WallpaperController {
  wallpapers: WallpaperItem[];
  /** 当前预览/显示的壁纸标识（面板打开时是暂存预览，关闭后等于已保存的基准）。 */
  currentWallpaperId: string;
  /** 当前预览/显示的五项参数（面板打开时是暂存预览）。 */
  tuning: WallpaperTuning;
  wallOpen: boolean;
  importingWallpaper: boolean;
  applyingSettings: boolean;
  /** 壁纸按钮与面板的包裹节点：面板外部点击据此判断是否关闭（关闭=取消并回滚预览）。 */
  wallWrapRef: RefObject<HTMLDivElement | null>;
  toggleWallpaperPanel(): void;
  handleSelectWallpaper(clicked: WallpaperItem): Promise<void>;
  handleImportWallpaper(): Promise<void>;
  handleLocalWallpaperFile(file: File): Promise<void>;
  /** 滑块拖动：只更新暂存参数并立即预览，不写设置。 */
  handleTuningChange(next: WallpaperTuning): void;
  /** 恢复默认（暂存默认壁纸 + 默认参数并预览）：仍需点应用才持久化。 */
  handleResetWallpaperSettings(): void;
  /** 应用：把暂存的壁纸与五项参数一次整体写回；成功关闭并 toast，失败保留面板/预览可重试。 */
  handleApplyWallpaperSettings(): Promise<void>;
  /** 取消/X/外部点击/Esc/切页/再次点壁纸按钮：丢弃暂存并回滚预览到打开时的基准，不写设置。 */
  closeWallpaperPanel(): void;
  /**
   * 启动时初始化当前壁纸（由 App 的 boot effect 在原位置 await 调用）：
   * setWallpapers → currentWallpaperRef → setCurrentWallpaperId → onReady（setPhase('ready')）→ 按当前壁纸应用/预加载。
   */
  initializeWallpaper(wallpaperResult: WallpaperResult, isCancelled: () => boolean, onReady: () => void): Promise<void>;
}

/**
 * 壁纸设置面板的状态与事务（docs/scope.md §4.14）：
 * 打开快照基准；滑块/选壁纸/导入只改暂存与预览；应用一次整体写回壁纸+参数；
 * 取消/X/外部点击/Esc/切页/再次点壁纸按钮回滚预览到基准且不写设置；恢复默认只改暂存。
 */
export function useWallpaperController({
  api,
  persistSettings,
  savedTuning,
  showToast,
}: WallpaperControllerArgs): WallpaperController {
  const [wallpapers, setWallpapers] = useState<WallpaperItem[]>([]);
  const [currentWallpaperId, setCurrentWallpaperId] = useState<string>(DEFAULT_WALLPAPER_ID);
  const [tuning, setTuning] = useState<WallpaperTuning>(() => ({ ...DEFAULT_WALLPAPER_TUNING }));
  const [wallOpen, setWallOpen] = useState(false);
  const [importingWallpaper, setImportingWallpaper] = useState(false);
  const [applyingSettings, setApplyingSettings] = useState(false);

  const wallWrapRef = useRef<HTMLDivElement>(null);
  const currentWallpaperRef = useRef<string>(DEFAULT_WALLPAPER_ID);
  /** 当前预览/生效的五项参数（与 state 同步；供异步回调读取最新暂存值）。 */
  const tuningRef = useRef<WallpaperTuning>({ ...DEFAULT_WALLPAPER_TUNING });
  /** 壁纸异步操作序号：新操作/打开刷新/取消回滚后，过期的预加载结果被丢弃。 */
  const wallSeqRef = useRef(0);
  /** 打开面板时的基准快照；面板关闭时为 null。 */
  const baselineRef = useRef<WallpaperBaseline | null>(null);
  /** 示例模式本地选图产生的 ObjectURL：卸载时统一释放（加载失败/过期则立即释放）。 */
  const objectUrlsRef = useRef<Set<string>>(new Set());
  /** 应用保存进行中：阻止重复提交与中途取消/改参数导致“预览与已保存不一致”。 */
  const applyingRef = useRef(false);

  /** 只切换预览（不写设置、不弹成功 toast）。 */
  const applyPreviewWallpaper = useCallback((target: WallpaperItem): void => {
    applyWallpaperVars(target);
    currentWallpaperRef.current = target.id;
    setCurrentWallpaperId(target.id);
  }, []);

  /** 更新暂存参数并立即预览（不写设置）。 */
  const previewTuning = useCallback((next: WallpaperTuning): void => {
    const normalized = normalizeWallpaperTuning(next);
    tuningRef.current = normalized;
    setTuning(normalized);
    applyWallpaperTuning(normalized);
  }, []);

  /** 释放一个示例模式的本地预览 ObjectURL。 */
  const revokeObjectUrl = useCallback((url: string): void => {
    if (!objectUrlsRef.current.delete(url)) return;
    URL.revokeObjectURL(url);
  }, []);

  useEffect(() => {
    const urls = objectUrlsRef.current;
    return () => {
      for (const url of urls) {
        URL.revokeObjectURL(url);
      }
      urls.clear();
    };
  }, []);

  /**
   * 关闭/取消：回滚预览到打开面板时的基准（壁纸 + 参数）并丢弃暂存，不写设置。
   * 应用保存进行中忽略关闭请求，避免保存成功后面板已被回滚关闭而预览与已保存值不一致。
   */
  const closeWallpaperPanel = useCallback((): void => {
    if (applyingRef.current) return;
    const baseline = baselineRef.current;
    if (baseline === null) {
      setWallOpen(false);
      return;
    }
    wallSeqRef.current += 1;
    baselineRef.current = null;
    applyWallpaperVars(baseline.item);
    currentWallpaperRef.current = baseline.item.id;
    setCurrentWallpaperId(baseline.item.id);
    tuningRef.current = baseline.tuning;
    setTuning(baseline.tuning);
    applyWallpaperTuning(baseline.tuning);
    setWallOpen(false);
  }, []);

  /**
   * 壁纸按钮开关面板：
   * - 已打开 → 走取消语义（回滚预览，不写设置）；
   * - 打开 → 快照当前已保存的壁纸+参数作为基准；Tauri 模式重扫用户目录，
   *   若当前壁纸已失效则回退默认、toast 并持久化回退结果，基准/预览按回退后的默认壁纸处理。
   */
  const toggleWallpaperPanel = useCallback((): void => {
    if (applyingRef.current) return;
    if (wallOpen) {
      closeWallpaperPanel();
      return;
    }
    const currentItem =
      wallpapers.find((item) => item.id === currentWallpaperRef.current) ?? fallbackWallpaper(wallpapers);
    const baselineTuning = normalizeWallpaperTuning(savedTuning);
    baselineRef.current = { item: currentItem, tuning: baselineTuning };
    previewTuning(baselineTuning);
    setWallOpen(true);
    if (api.mode !== 'tauri') return;
    const seq = ++wallSeqRef.current;
    void (async () => {
      try {
        const fresh = await api.listWallpapers();
        if (seq !== wallSeqRef.current || fresh.items.length === 0) return;
        setWallpapers(fresh.items);
        if (!fresh.items.some((item) => item.id === currentWallpaperRef.current)) {
          const fallback = fallbackWallpaper(fresh.items);
          applyPreviewWallpaper(fallback);
          if (baselineRef.current !== null) {
            baselineRef.current = { item: fallback, tuning: baselineRef.current.tuning };
          }
          showToast('当前壁纸已失效，已恢复默认壁纸');
          void persistSettings({ wallpaper: fallback.id });
          return;
        }
        const refreshed = fresh.items.find((item) => item.id === baselineRef.current?.item.id);
        if (refreshed !== undefined && baselineRef.current !== null) {
          baselineRef.current = { item: refreshed, tuning: baselineRef.current.tuning };
        }
      } catch {
        // 重扫用户目录失败：保留已有列表
      }
    })();
  }, [
    api,
    applyPreviewWallpaper,
    closeWallpaperPanel,
    persistSettings,
    previewTuning,
    savedTuning,
    showToast,
    wallOpen,
    wallpapers,
  ]);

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
   * 点选壁纸（只暂存并预览，不写设置）：
   * - Tauri 模式先重扫用户目录（list_wallpapers），选中的用户图已被删则预览回退默认并提示；
   * - 先保留当前背景 → prepareWallpaper 预加载（new Image onload）→ 成功后才改 --wall；
   * - 加载失败保留当前预览与暂存壁纸，toast「壁纸加载失败」。
   */
  const handleSelectWallpaper = useCallback(
    async (clicked: WallpaperItem): Promise<void> => {
      if (applyingRef.current) return;
      const seq = ++wallSeqRef.current;
      let target = clicked;
      if (api.mode === 'tauri') {
        try {
          const fresh = await api.listWallpapers();
          if (seq !== wallSeqRef.current) return;
          setWallpapers(fresh.items);
          const match = fresh.items.find((item) => item.id === clicked.id);
          if (match === undefined) {
            applyPreviewWallpaper(fallbackWallpaper(fresh.items));
            showToast('当前壁纸已失效，已恢复默认壁纸');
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
      applyPreviewWallpaper(target);
    },
    [api, applyPreviewWallpaper, showToast],
  );

  /**
   * Tauri 模式「选择本地图片…」：api.importWallpaper() 内部 open() 弹选图框 →
   * invoke('import_wallpaper', { sourcePath })；副本立即落盘并进入列表（取消也不删除副本）。
   * 成功后只暂存并预览（不写设置，仍需点应用）。
   */
  const handleImportWallpaper = useCallback(async (): Promise<void> => {
    if (applyingRef.current || importingWallpaper) return;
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
      applyPreviewWallpaper(target);
    } catch (error) {
      // Rust 侧拒绝（如 avif / 损坏图头）返回的中文错误直接提示
      showToast(errorMessage(error));
    } finally {
      setImportingWallpaper(false);
    }
  }, [api, applyPreviewWallpaper, importingWallpaper, showToast]);

  /**
   * 纯浏览器示例模式的本地选图：只做会话内预览（ObjectURL，不落盘、不写设置）。
   * 扩展名先按 v1 支持的 6 种校验；预加载成功才切换预览并进入列表。
   */
  const handleLocalWallpaperFile = useCallback(
    async (file: File): Promise<void> => {
      if (applyingRef.current) return;
      if (!isSupportedWallpaperFileName(file.name)) {
        showToast(UNSUPPORTED_WALLPAPER_MESSAGE);
        return;
      }
      const url = URL.createObjectURL(file);
      objectUrlsRef.current.add(url);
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
        revokeObjectUrl(url);
        return;
      }
      if (!ok) {
        revokeObjectUrl(url);
        showToast('壁纸加载失败');
        return;
      }
      setWallpapers((prev) => {
        const rest = prev.filter((entry) => entry.id !== item.id);
        const solidIndex = rest.findIndex((entry) => entry.kind === 'solid');
        if (solidIndex === -1) return [...rest, item];
        return [...rest.slice(0, solidIndex), item, ...rest.slice(solidIndex)];
      });
      applyPreviewWallpaper(item);
    },
    [applyPreviewWallpaper, revokeObjectUrl, showToast],
  );

  /** 滑块拖动：只改暂存并立即预览，不写设置。 */
  const handleTuningChange = useCallback(
    (next: WallpaperTuning): void => {
      if (applyingRef.current) return;
      previewTuning(next);
    },
    [previewTuning],
  );

  /** 恢复默认：暂存壁纸重置为 builtin:star-city.jpg、五项参数重置为默认值并立即预览；不落盘。 */
  const handleResetWallpaperSettings = useCallback((): void => {
    if (applyingRef.current) return;
    wallSeqRef.current += 1;
    const target = wallpapers.find((item) => item.id === DEFAULT_WALLPAPER_ID) ?? fallbackWallpaper(wallpapers);
    applyPreviewWallpaper(target);
    previewTuning(DEFAULT_WALLPAPER_TUNING);
  }, [applyPreviewWallpaper, previewTuning, wallpapers]);

  /**
   * 应用：把暂存的壁纸与五项参数经设置保存链路一次整体写回。
   * 成功后关闭面板并 toast「壁纸设置已应用」；失败时保留面板、已调预览与中文错误 toast，可重试。
   */
  const handleApplyWallpaperSettings = useCallback(async (): Promise<void> => {
    if (applyingRef.current || baselineRef.current === null) return;
    applyingRef.current = true;
    setApplyingSettings(true);
    try {
      const ok = await persistSettings({
        wallpaper: currentWallpaperRef.current,
        wallpaper_tuning: { ...tuningRef.current },
      });
      if (!ok) return;
      // 作废仍在途的预加载/导入/延迟回调：保存成功后面板关闭，不允许旧异步结果再改预览。
      wallSeqRef.current += 1;
      baselineRef.current = null;
      setWallOpen(false);
      showToast('壁纸设置已应用');
    } finally {
      applyingRef.current = false;
      setApplyingSettings(false);
    }
  }, [persistSettings, showToast]);

  /** 点击面板外部关闭壁纸面板（壁纸按钮与面板都在 wallWrapRef 内）。 */
  useEffect(() => {
    if (!wallOpen) return;
    const handleMouseDown = (event: MouseEvent): void => {
      const root = wallWrapRef.current;
      if (root !== null && event.target instanceof Node && !root.contains(event.target)) {
        closeWallpaperPanel();
      }
    };
    document.addEventListener('mousedown', handleMouseDown);
    return () => document.removeEventListener('mousedown', handleMouseDown);
  }, [closeWallpaperPanel, wallOpen]);

  return {
    wallpapers,
    currentWallpaperId,
    tuning,
    wallOpen,
    importingWallpaper,
    applyingSettings,
    wallWrapRef,
    toggleWallpaperPanel,
    handleSelectWallpaper,
    handleImportWallpaper,
    handleLocalWallpaperFile,
    handleTuningChange,
    handleResetWallpaperSettings,
    handleApplyWallpaperSettings,
    closeWallpaperPanel,
    initializeWallpaper,
  };
}
