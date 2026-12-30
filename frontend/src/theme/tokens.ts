/**
 * 设计 Token 唯一真源（流程：src/theme/tokens.ts → scripts/gen-tokens.mjs）。
 *
 * 下游消费：
 *   - `src/styles/tokens.css`：由 `scripts/gen-tokens.mjs` 生成，**禁止手改**；
 *     改完本文件必须跑 `pnpm gen:tokens`，`pnpm check:tokens`（已并入 `pnpm check`）与
 *     `src/theme/tokens.test.ts` 会拦截漂移；
 *   - `src/theme/tokens.test.ts`：核对全仓 `var(--*)` 引用均已在生成物中定义、关键值与本文件一致；
 *   - 组件样式（`src/styles/app.css`）只消费 `var(--*)`，不再硬编码色值。
 *
 * 视觉规范以 `docs/design.md` §2 为准。深色为默认主题，浅色挂在 `html[data-theme='light']` 上。
 */

/** 主题色板：dark 写进 `:root`，light 写进 `html[data-theme='light']`（同陷到浅色）。 */
export const colors = {
  dark: {
    bg: '#080c13',
    surface: 'rgba(11, 15, 24, 0.58)',
    'surface-2': 'rgba(255, 255, 255, 0.045)',
    'surface-3': 'rgba(255, 255, 255, 0.1)',
    border: 'rgba(255, 255, 255, 0.09)',
    'border-2': 'rgba(255, 255, 255, 0.17)',
    text: '#eef3fa',
    'text-2': '#b3c0d3',
    'text-3': '#8a98ad',
    accent: '#6aa6ff',
    'accent-soft': 'rgba(106, 166, 255, 0.16)',
    hover: 'rgba(255, 255, 255, 0.07)',
    'chip-bg': 'rgba(255, 255, 255, 0.07)',
    'side-bg': 'rgba(8, 11, 18, 0.55)',
    'drawer-bg': 'rgba(11, 15, 24, 0.86)',
    overlay: 'linear-gradient(180deg, rgba(5, 8, 14, 0.4) 0%, rgba(5, 8, 14, 0.48) 35%, rgba(5, 8, 14, 0.64) 100%)',
    shadow: '0 18px 48px rgba(0, 0, 0, 0.32)',
    'on-accent': '#ffffff',
    online: '#3ddc97',
    'logo-from': '#5b9dff',
    'logo-to': '#8b7bff',
    'logo-glow': 'rgba(91, 157, 255, 0.28)',
    'nav-active-border': 'rgba(106, 166, 255, 0.16)',
    scrim: 'rgba(2, 4, 8, 0.52)',
    'title-shadow': '0 1px 14px rgba(0, 0, 0, 0.3)',
    'sub-shadow': '0 1px 10px rgba(0, 0, 0, 0.25)',
    opaque: '#0f1521',
    'opaque-side': '#0a0f18',
    'opaque-panel': '#0b0f18',
    'window-border': 'rgba(255, 255, 255, 0.12)',
    'window-close-bg': 'rgba(232, 17, 35, 0.85)',
    'window-close-fg': '#ffffff',
    warning: '#ffb86b',
    danger: '#ff7a88',
  },
  light: {
    bg: '#e8ecf3',
    surface: 'rgba(255, 255, 255, 0.66)',
    'surface-2': 'rgba(15, 23, 42, 0.035)',
    'surface-3': 'rgba(15, 23, 42, 0.08)',
    border: 'rgba(15, 23, 42, 0.1)',
    'border-2': 'rgba(15, 23, 42, 0.2)',
    text: '#101827',
    'text-2': '#3f4d63',
    'text-3': '#6b7a90',
    accent: '#2463dc',
    'accent-soft': 'rgba(36, 99, 220, 0.13)',
    hover: 'rgba(15, 23, 42, 0.06)',
    'chip-bg': 'rgba(15, 23, 42, 0.06)',
    'side-bg': 'rgba(255, 255, 255, 0.58)',
    'drawer-bg': 'rgba(250, 251, 253, 0.9)',
    overlay: 'linear-gradient(180deg, rgba(236, 240, 247, 0.66) 0%, rgba(236, 240, 247, 0.8) 100%)',
    shadow: '0 18px 48px rgba(15, 23, 42, 0.16)',
    'on-accent': '#ffffff',
    online: '#3ddc97',
    'logo-from': '#5b9dff',
    'logo-to': '#8b7bff',
    'logo-glow': 'rgba(91, 157, 255, 0.28)',
    'nav-active-border': 'rgba(36, 99, 220, 0.16)',
    scrim: 'rgba(2, 4, 8, 0.52)',
    'title-shadow': '0 1px 12px rgba(255, 255, 255, 0.6)',
    'sub-shadow': '0 1px 12px rgba(255, 255, 255, 0.6)',
    opaque: '#ffffff',
    'opaque-side': '#f4f7fb',
    'opaque-panel': '#fafbfd',
    'window-border': 'rgba(15, 23, 42, 0.1)',
    'window-close-bg': 'rgba(232, 17, 35, 0.85)',
    'window-close-fg': '#ffffff',
    warning: '#b45309',
    danger: '#c81e3a',
  },
} as const;

/** 固定 13 类色板 + 长尾合并「其他」色（docs/design.md §2.4），生成 `--cat-<key>`。 */
export const categories = {
  photos: '#7cc4ff',
  videos: '#ff7e79',
  music: '#2dd4bf',
  other: '#8d99ad',
  games: '#ffb86b',
  projects: '#8ee08a',
  docs: '#b9a6ff',
  apps: '#ff7ab8',
  system: '#6fd8e8',
  ai: '#e879f9',
  data: '#e2e8f0',
  backup: '#f7c95c',
  downloads: '#9be27a',
  tail: '#64748b',
  default: '#6aa6ff',
} as const;

/** 字体栈（生成 `--font` / `--mono`）。 */
export const fonts = {
  font: "'Segoe UI Variable Text', 'Segoe UI', 'Microsoft YaHei UI', 'Microsoft YaHei', 'PingFang SC', system-ui, -apple-system, sans-serif",
  mono: "'Cascadia Mono', 'Cascadia Code', Consolas, 'SFMono-Regular', monospace",
} as const;

/** 圆角/尺寸 token（生成同名 CSS 变量）。 */
export const radius = {
  radius: '14px',
} as const;

/** 默认壁纸变量（运行时由 `lib/wallpaper.ts` 改写到 html 行内样式；默认「星空之城 4K」）。 */
export const wallpaperDefaults = {
  wall: "url('/wallpapers/star-city.jpg')",
  'wall-pos': '50% 42%',
} as const;
