import { useCallback, useRef, useState } from 'react';
import { DEFAULT_WALLPAPER_ID, errorMessage, type Settings, type Theme, type SpacelumeApi } from '../lib/data';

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
  /** 写回 settings.json（Tauri）/ localStorage（示例）：整体覆盖，保留其它字段。 */
  persistSettings(patch: Partial<Settings>): Promise<void>;
  handleToggleTheme(): void;
  /** 启动时按 getSettings 结果初始化 settingsRef、data-theme 与 theme 状态。 */
  applyBootSettings(result: SettingsResult): void;
}

export function useSettingsController({ api, showToast }: SettingsControllerArgs): SettingsController {
  const [theme, setTheme] = useState<Theme>('dark');
  const settingsRef = useRef<Settings>({
    theme: 'dark',
    wallpaper: DEFAULT_WALLPAPER_ID,
    window: { width: 1500, height: 940 },
  });

  /** 写回 settings.json（Tauri）/ localStorage（示例）：整体覆盖，保留其它字段。 */
  const persistSettings = useCallback(
    async (patch: Partial<Settings>): Promise<void> => {
      const next: Settings = { ...settingsRef.current, ...patch };
      settingsRef.current = next;
      try {
        await api.setSettings(next);
      } catch (error) {
        showToast(`设置保存失败：${errorMessage(error)}`);
      }
    },
    [api, showToast],
  );

  /** 启动时应用 getSettings 结果：成功则整体替换 settingsRef，失败保留内存字段并回退主题。 */
  const applyBootSettings = useCallback((result: SettingsResult): void => {
    const nextTheme: Theme = result.ok && result.settings.theme === 'light' ? 'light' : 'dark';
    settingsRef.current = result.ok ? result.settings : { ...settingsRef.current, theme: nextTheme };
    applyTheme(nextTheme);
    setTheme(nextTheme);
  }, []);

  const handleToggleTheme = useCallback((): void => {
    const next: Theme = theme === 'dark' ? 'light' : 'dark';
    applyTheme(next);
    setTheme(next);
    showToast(next === 'dark' ? '已切换为深色' : '已切换为浅色');
    void persistSettings({ theme: next });
  }, [persistSettings, showToast, theme]);

  return { theme, persistSettings, handleToggleTheme, applyBootSettings };
}
