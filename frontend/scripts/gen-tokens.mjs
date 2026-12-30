/**
 * 从 src/theme/tokens.ts 生成 src/styles/tokens.css（深色 :root + 浅色 html[data-theme='light']）。
 *
 * 为什么要有这个脚本：手抄 :root 变量容易漏项或抄反且无人发现（曾出现 up/down 抄反、
 * radius.2xl 漏抄）。改为生成后，色值唯一真源就是 tokens.ts，CSS 变量不会
 * 再与它矛盾。本脚本只按 Spacelume 的主题（深/浅）与分类色板编写。
 *
 * 用法：pnpm gen:tokens
 * 校验：pnpm check:tokens（生成物不是最新时退出码 1）
 */
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const feRoot = path.resolve(here, '..');
const tokensPath = path.join(feRoot, 'src/theme/tokens.ts');
const outPath = path.join(feRoot, 'src/styles/tokens.css');

/**
 * 生成 tokens.css 文本。
 * @param {{ colors: { dark: Record<string, string>, light: Record<string, string> }, categories: Record<string, string>, fonts: Record<string, string>, radius: Record<string, string>, wallpaperDefaults: Record<string, string>, wallpaperTuning: Record<string, string> }} tokens tokens.ts 的模块导出
 */
export function renderTokensCss(tokens) {
  /** @param {Record<string, string>} group @param {string} prefix */
  const varLines = (group, prefix = '') =>
    Object.entries(group).map(([key, value]) => `  --${prefix}${key}: ${value};`);

  const root = [
    ':root {',
    '  color-scheme: dark;',
    '',
    '  /* 颜色 —— 深色（默认） */',
    ...varLines(tokens.colors.dark),
    '',
    '  /* 壁纸默认值（运行时由 lib/wallpaper.ts 写 html 行内样式覆盖） */',
    ...varLines(tokens.wallpaperDefaults),
    '',
    '  /* 壁纸调参基准（docs/scope.md §4.14；运行时由 lib/wallpaper.ts 写 html 行内样式覆盖） */',
    ...varLines(tokens.wallpaperTuning),
    '',
    '  /* 分类固定色板（docs/design.md §2.4） */',
    ...varLines(tokens.categories, 'cat-'),
    '',
    '  /* 字体 / 圆角 */',
    ...varLines(tokens.fonts),
    ...varLines(tokens.radius),
    '}',
  ];

  const light = [
    "html[data-theme='light'] {",
    '  color-scheme: light;',
    '',
    '  /* 颜色 —— 浅色 */',
    ...varLines(tokens.colors.light),
    '}',
  ];

  return [
    '/**',
    ' * ⚠️ 自动生成，请勿手改。',
    ' * 源：src/theme/tokens.ts',
    ' * 重新生成：pnpm gen:tokens    校验是否最新：pnpm check:tokens',
    ' */',
    ...root,
    '',
    ...light,
    '',
  ].join('\n');
}

export async function loadTokens() {
  return import(pathToFileURL(tokensPath).href);
}

export function writeTokensCss(tokens) {
  fs.writeFileSync(outPath, renderTokensCss(tokens), 'utf8');
}

// 直接执行时生成文件（被 check 脚本 import 时不会触发）
if (process.argv[1] && pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url) {
  const tokens = await loadTokens();
  writeTokensCss(tokens);
  console.log(`✅ 已生成 ${path.relative(feRoot, outPath)}`);
}
