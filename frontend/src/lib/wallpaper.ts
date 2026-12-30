/**
 * 壁纸（docs/design.md §2.7、docs/scope.md §4.14）：位置、来源解析、当前壁纸回退、大图预加载、
 * 五项参数解析/夹取与主题感知的 CSS 变量写入。纯函数 + 浏览器 DOM API，不依赖 React，便于单测。
 */
import type { WallpaperItem, WallpaperList, WallpaperTuning } from './bindings';
import { BUILTIN_WALLPAPER_DEFS, DEFAULT_WALLPAPER_ID, demoWallpapers } from './demoWallpapers';
import { colors } from '../theme/tokens';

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

/** 五项壁纸参数的默认值（docs/scope.md §4.14；保持未调参时的现有观感）。 */
export const DEFAULT_WALLPAPER_TUNING: Readonly<WallpaperTuning> = {
  background_blur: 0,
  frost: 100,
  glass_transparency: 0,
  saturation: 100,
  edge_highlight: 100,
};

/** 单行滑块描述：key 与 `WallpaperTuning` 字段同名；顺序即面板从上到下的展示顺序。 */
export interface WallpaperTuningField {
  readonly key: keyof WallpaperTuning;
  readonly label: string;
  readonly min: number;
  readonly max: number;
  readonly unit: 'px' | '%';
}

/** 五行滑块的标签、范围与单位（范围/默认严格按 docs/scope.md §4.14）。 */
export const WALLPAPER_TUNING_FIELDS: readonly WallpaperTuningField[] = [
  { key: 'background_blur', label: '背景模糊', min: 0, max: 24, unit: 'px' },
  { key: 'frost', label: '磨砂强度', min: 0, max: 100, unit: '%' },
  { key: 'glass_transparency', label: '玻璃透明度', min: 0, max: 100, unit: '%' },
  { key: 'saturation', label: '色彩浓度', min: 50, max: 150, unit: '%' },
  { key: 'edge_highlight', label: '边缘高光', min: 0, max: 100, unit: '%' },
];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** 单字段归一化：缺失/非整数/负数取默认值；非负整数越界 clamp 到 `[min, max]`。 */
function normalizeTuningValue(raw: unknown, fallback: number, min: number, max: number): number {
  if (typeof raw !== 'number' || !Number.isInteger(raw) || raw < 0) return fallback;
  return Math.min(max, Math.max(min, raw));
}

/**
 * 逐字段容错并归一化五项壁纸参数（与 Rust `settings::sanitize` 同一规则）：
 * 输入非对象/缺失 → 全部默认；单字段缺失/非整数/负数 → 该项默认；非负整数越界 → clamp。
 */
export function normalizeWallpaperTuning(value: unknown): WallpaperTuning {
  const normalized: WallpaperTuning = { ...DEFAULT_WALLPAPER_TUNING };
  if (!isRecord(value)) return normalized;
  for (const field of WALLPAPER_TUNING_FIELDS) {
    normalized[field.key] = normalizeTuningValue(
      value[field.key],
      DEFAULT_WALLPAPER_TUNING[field.key],
      field.min,
      field.max,
    );
  }
  return normalized;
}

interface RgbaColor {
  r: number;
  g: number;
  b: number;
  a: number;
}

/** 解析 tokens 里的 `rgb()`/`rgba()` 色值；其它写法返回 null（由调用方显式告警后保留基准）。 */
function parseRgba(color: string): RgbaColor | null {
  const match =
    /^rgba?\(\s*([0-9]+(?:\.[0-9]+)?)\s*,\s*([0-9]+(?:\.[0-9]+)?)\s*,\s*([0-9]+(?:\.[0-9]+)?)\s*(?:,\s*([0-9]*\.?[0-9]+)\s*)?\)$/.exec(
      color.trim(),
    );
  if (match === null) return null;
  const r = Number(match[1]);
  const g = Number(match[2]);
  const b = Number(match[3]);
  const a = match[4] === undefined ? 1 : Number(match[4]);
  if (!Number.isFinite(r) || !Number.isFinite(g) || !Number.isFinite(b) || !Number.isFinite(a)) {
    return null;
  }
  return { r, g, b, a };
}

function rgbaWithAlpha(color: RgbaColor, alpha: number): string {
  const bounded = Math.min(1, Math.max(0, alpha));
  const formatted = Number(bounded.toFixed(4));
  return `rgba(${String(color.r)}, ${String(color.g)}, ${String(color.b)}, ${String(formatted)})`;
}

/** 玻璃透明度作用的底色变量（`--surface` / `--side-bg` / `--drawer-bg`）。 */
const GLASS_SURFACE_KEYS = ['surface', 'side-bg', 'drawer-bg'] as const;
/** 边缘高光作用的边框变量（`--border` / `--border-2` / `--window-border`）。 */
const EDGE_HIGHLIGHT_KEYS = ['border', 'border-2', 'window-border'] as const;

function activeTheme(): 'dark' | 'light' {
  return document.documentElement.dataset.theme === 'light' ? 'light' : 'dark';
}

/**
 * 按当前主题（`html[data-theme]`）的基准重新计算五项壁纸参数并写入根元素行内 CSS 变量：
 * - 背景模糊 → `--bg-blur`（px，只作用于 `.bg`）；
 * - 磨砂强度 → `--frost-scale`（0–1，与 tokens 的 `--blur-*` 基准相乘）；
 * - 色彩浓度 → `--saturation-scale`（0.5–1.5，与 tokens 的 `--sat-*` 基准相乘）；
 * - 玻璃透明度 → `--surface`/`--side-bg`/`--drawer-bg` 的 alpha 线性减薄到最多一半；
 * - 边缘高光 → `--border`/`--border-2`/`--window-border` 的 alpha 等比缩放（0 = 全透明）。
 * 每次都从当前主题基准完整重算并覆盖同名变量，切主题后重新调用不会叠加旧主题结果。
 */
export function applyWallpaperTuning(tuning: WallpaperTuning): void {
  const normalized = normalizeWallpaperTuning(tuning);
  const root = document.documentElement;
  const palette = colors[activeTheme()];

  root.style.setProperty('--bg-blur', `${String(normalized.background_blur)}px`);
  root.style.setProperty('--frost-scale', String(normalized.frost / 100));
  root.style.setProperty('--saturation-scale', String(normalized.saturation / 100));

  const glassFactor = 1 - normalized.glass_transparency / 200;
  for (const key of GLASS_SURFACE_KEYS) {
    const base = parseRgba(palette[key]);
    if (base === null) {
      console.warn(`无法解析主题色 --${key}，保留基准值`);
      continue;
    }
    root.style.setProperty(`--${key}`, rgbaWithAlpha(base, base.a * glassFactor));
  }

  const edgeFactor = normalized.edge_highlight / 100;
  for (const key of EDGE_HIGHLIGHT_KEYS) {
    const base = parseRgba(palette[key]);
    if (base === null) {
      console.warn(`无法解析主题色 --${key}，保留基准值`);
      continue;
    }
    root.style.setProperty(`--${key}`, rgbaWithAlpha(base, base.a * edgeFactor));
  }
}
