/**
 * 壁纸（docs/design.md §2.7）：位置、来源解析、当前壁纸回退、大图预加载与 CSS 变量写入。
 * 纯函数 + 浏览器 DOM API，不依赖 React，便于单测。
 */
import {
  BUILTIN_WALLPAPER_DEFS,
  DEFAULT_WALLPAPER_ID,
  demoWallpapers,
  type WallpaperItem,
  type WallpaperList,
} from './data';

export const SUPPORTED_WALLPAPER_EXTENSIONS: readonly string[] = ['jpg', 'jpeg', 'png', 'webp', 'bmp', 'gif'];
export const UNSUPPORTED_WALLPAPER_MESSAGE = '不支持该格式（支持 JPG/PNG/WebP/BMP/GIF）';

/** background-position：内置 4 张按 docs §2.7；纯色 / 用户图为 50% 50%。 */
export function wallpaperPosition(item: WallpaperItem): string {
  if (item.kind === 'builtin') {
    const file = item.id.startsWith('builtin:') ? item.id.slice('builtin:'.length) : '';
    const def = BUILTIN_WALLPAPER_DEFS.find((entry) => entry.file === file);
    return def?.position ?? '50% 50%';
  }
  return '50% 50%';
}

/** 壁纸图片 URL；纯色返回 null（对应 `--wall: none`）。 */
export function wallpaperSource(item: WallpaperItem): string | null {
  if (item.kind === 'solid') return null;
  if (item.url !== undefined && item.url !== null && item.url.length > 0) return item.url;
  if (item.kind === 'builtin') {
    const file = item.id.startsWith('builtin:') ? item.id.slice('builtin:'.length) : '';
    return file.length > 0 ? `/wallpapers/${file}` : null;
  }
  return null;
}

/**
 * 默认回退壁纸 `builtin:star-city.jpg`：优先取列表里的那一项，列表缺失时用内置常量补一个，
 * 保证任何情况下都有可渲染的默认壁纸。
 */
export function fallbackWallpaper(items: readonly WallpaperItem[]): WallpaperItem {
  const found = items.find((item) => item.id === DEFAULT_WALLPAPER_ID);
  if (found !== undefined) return found;
  const def = BUILTIN_WALLPAPER_DEFS[0];
  return {
    id: DEFAULT_WALLPAPER_ID,
    name: def?.name ?? '星空之城 4K',
    kind: 'builtin',
    url: `/wallpapers/${def?.file ?? 'star-city.jpg'}`,
  };
}

/** 内置 4 张 + 纯色的兜底列表（list_wallpapers 调用失败时仍可显示面板与默认壁纸）。 */
export function fallbackWallpaperList(): WallpaperList {
  return { items: demoWallpapers(), current: DEFAULT_WALLPAPER_ID };
}

/**
 * 初始化当前壁纸：始终以 `list_wallpapers().current` 为准；找不到时静默回退默认 `builtin:star-city.jpg`。
 * 不使用 `get_settings().wallpaper` 直接设背景（它可能是已失效的旧标识）。
 */
export function resolveCurrentWallpaper(list: WallpaperList): { item: WallpaperItem; fellBack: boolean } {
  const found = list.items.find((item) => item.id === list.current);
  if (found !== undefined) return { item: found, fellBack: false };
  return { item: fallbackWallpaper(list.items), fellBack: true };
}

/**
 * 预加载大图：先保留当前/默认壁纸，等 `new Image()` 的 onload 后再替换 `--wall`（避免白屏）。
 * onerror 分支由调用方决定保留当前还是回退默认。
 */
export function preloadImage(src: string): Promise<boolean> {
  return new Promise((resolve) => {
    const image = new Image();
    image.onload = () => resolve(true);
    image.onerror = () => resolve(false);
    image.src = src;
  });
}

/** 准备一张壁纸：纯色无需加载直接成功；图片必须先预加载成功。 */
export async function prepareWallpaper(item: WallpaperItem): Promise<boolean> {
  if (item.kind === 'solid') return true;
  const src = wallpaperSource(item);
  if (src === null) return false;
  return preloadImage(src);
}

/** 写入根元素 CSS 变量：图片用 `url("…")`，纯色 `none`（透出 --bg）；位置按 wallpaperPosition。 */
export function applyWallpaperVars(item: WallpaperItem): void {
  const root = document.documentElement;
  const src = wallpaperSource(item);
  root.style.setProperty('--wall', src === null ? 'none' : `url("${src}")`);
  root.style.setProperty('--wall-pos', wallpaperPosition(item));
}

/** 文件扩展名（小写、不含点；无扩展名返回空串）。 */
export function wallpaperExtension(fileName: string): string {
  const dot = fileName.lastIndexOf('.');
  return dot < 0 ? '' : fileName.slice(dot + 1).toLowerCase();
}

/** v1 只支持 jpg/jpeg/png/webp/bmp/gif（大小写不敏感，不接受 avif）。 */
export function isSupportedWallpaperFileName(fileName: string): boolean {
  return SUPPORTED_WALLPAPER_EXTENSIONS.includes(wallpaperExtension(fileName));
}

/** 纯浏览器预览用：文件名去掉最后一段扩展名作为展示名称。 */
export function wallpaperDisplayNameFromFile(fileName: string): string {
  const dot = fileName.lastIndexOf('.');
  return dot > 0 ? fileName.slice(0, dot) : fileName;
}
