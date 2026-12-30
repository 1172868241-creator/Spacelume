/**
 * 浏览器示例模式的设置记忆（localStorage，模拟 settings.json）。
 * 从 data.ts 拆出；仅供 demoApi 使用，不属于 `data.ts` 公开面。
 */
export const THEME_STORAGE_KEY = 'spacelume.theme';
export const WALLPAPER_STORAGE_KEY = 'spacelume.wallpaper';
export const WALLPAPER_TUNING_STORAGE_KEY = 'spacelume.wallpaper_tuning';

export function readStored(key: string): string | null {
  if (typeof window === 'undefined') return null;
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function writeStored(key: string, value: string): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // 隐私模式等存储不可写：示例模式忽略
  }
}
