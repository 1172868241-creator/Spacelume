import { useCallback, useRef, useState } from 'react';
import {
  DEFAULT_WALLPAPER_ID,
  errorMessage,
  type Settings,
  type SpacelumeApi,
  type Theme,
  type WallpaperTuning,
} from '../lib/data';
import { applyWallpaperTuning, DEFAULT_WALLPAPER_TUNING, normalizeWallpaperTuning } from '../lib/wallpaper';

/** 启动时 getSettings 的容错结果：失败不阻塞主流程，主题回退深色。 */
export type SettingsResult = { ok: true; settings: Settings } | { ok: false };

function applyTheme(theme: Theme): void {
  document.documentElement.dataset.theme = theme;
}

export interface SettingsControllerArgs {
  api: SpacelumeApi;
  showToast(text: string): void;
}

export interface SettingsController {
  theme: Theme;
  /** 当前已保存（生效）的五项壁纸参数；面板打开时以此作为基准快照。 */
  tuning: WallpaperTuning;
  /**
   * 写回 settings.json（Tauri）/ localStorage（示例）：整体覆盖，保留其它字段；
   * 返回是否保存成功（失败已 toast 中文原因，由调用方决定是否关闭面板/回滚预览）。
   */
  persistSettings(patch: Partial<Settings>): Promise<boolean>;
  handleToggleTheme(): void;
  /** 启动时按 getSettings 结果初始化 settingsRef、data-theme、theme 与壁纸参数并应用。 */
  applyBootSettings(result: SettingsResult): void;
}

export function useSettingsController({ api, showToast }: SettingsControllerArgs): SettingsController {
  const [theme, setTheme] = useState<Theme>('dark');
  const [tuning, setTuning] = useState<WallpaperTuning>(() => ({ ...DEFAULT_WALLPAPER_TUNING }));
  /** 当前界面主题：主题保存失败时 UI 仍停在切换后的主题，后续保存以它为准。 */
  const themeRef = useRef<Theme>('dark');
  const settingsRef = useRef<Settings>({
    theme: 'dark',
    wallpaper: DEFAULT_WALLPAPER_ID,
    wallpaper_tuning: { ...DEFAULT_WALLPAPER_TUNING },
    window: { width: 1500, height: 940 },
  });

  /**
   * 写回 settings.json（Tauri）/ localStorage（示例）：整体覆盖，保留其它字段。
   * 只在保存成功后更新内存里的已保存设置与 tuning 状态（失败保留旧值，避免把未保存的
   * 暂存参数混进之后的其它保存）；失败 toast 中文原因并返回 false。
   */
  const persistSettings = useCallback(
    async (patch: Partial<Settings>): Promise<boolean> => {
      const next: Settings = {
        ...settingsRef.current,
        ...patch,
        theme: patch.theme ?? themeRef.current,
        wallpaper_tuning: normalizeWallpaperTuning(patch.wallpaper_tuning ?? settingsRef.current.wallpaper_tuning),
      };
      try {
        await api.setSettings(next);
      } catch (error) {
        showToast(`设置保存失败：${errorMessage(error)}`);
        return false;
      }
      settingsRef.current = next;
      setTuning(next.wallpaper_tuning);
      return true;
    },
    [api, showToast],
  );

  /**
   * 启动时应用 getSettings 结果：成功则整体替换 settingsRef（含归一化后的参数），失败保留
   * 内存字段并回退主题/默认参数；按主题基准应用参数 CSS 变量（含浅色主题立即生效）。
   */
  const applyBootSettings = useCallback((result: SettingsResult): void => {
    const nextTheme: Theme = result.ok && result.settings.theme === 'light' ? 'light' : 'dark';
    const nextTuning: WallpaperTuning = result.ok
      ? normalizeWallpaperTuning(result.settings.wallpaper_tuning)
      : { ...DEFAULT_WALLPAPER_TUNING };
    themeRef.current = nextTheme;
    settingsRef.current = result.ok
      ? { ...result.settings, theme: nextTheme, wallpaper_tuning: nextTuning }
      : { ...settingsRef.current, theme: nextTheme, wallpaper_tuning: nextTuning };
    applyTheme(nextTheme);
    setTheme(nextTheme);
    setTuning(nextTuning);
    applyWallpaperTuning(nextTuning);
  }, []);

  const handleToggleTheme = useCallback((): void => {
    const next: Theme = theme === 'dark' ? 'light' : 'dark';
    themeRef.current = next;
    applyTheme(next);
    setTheme(next);
    // 切主题后用当前生效的参数按新主题基准重新计算颜色/边框覆盖，不叠加旧主题结果。
    applyWallpaperTuning(settingsRef.current.wallpaper_tuning);
    showToast(next === 'dark' ? '已切换为深色' : '已切换为浅色');
    void persistSettings({ theme: next });
  }, [persistSettings, showToast, theme]);

  return { theme, tuning, persistSettings, handleToggleTheme, applyBootSettings };
}
