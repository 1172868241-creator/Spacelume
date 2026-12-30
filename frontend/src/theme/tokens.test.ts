/**
 * 设计 token 唯一真源的守卫测试（防止 tokens.css 与 tokens.ts 漂移）。
 *
 * 历史教训：手抄 :root 变量曾把 up/down 抄反、radius.2xl 漏抄，没人发现。现在：
 *   ① `pnpm check:tokens`（在 `pnpm check` 里）校验 tokens.css 由 tokens.ts 生成且最新；
 *   ② 本测试核对全仓 `var(--*)` 引用都在生成物里定义（无白名单：所有变量都走 tokens.ts）；
 *   ③ 关键变量值与 tokens.ts 一致（深色 + 浅色 + 分类色 + 字体/圆角/默认壁纸）。
 *
 * 用 node:fs/path 读源文件（Vitest 下 `?raw` 导入 CSS 会被清空，不能用于防漂移）。
 */
import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { categories, colors, fonts, radius, wallpaperDefaults, wallpaperTuning } from './tokens';

const srcRoot = path.resolve(import.meta.dirname, '..');
const tokensCssPath = path.join(srcRoot, 'styles/tokens.css');
const tokensCss = fs.readFileSync(tokensCssPath, 'utf8');

/** 递归收集 src 下（跳过 tokens.css、测试文件、生成绑定）所有 var(--xxx) 引用。 */
function collectReferencedVars(): Set<string> {
  const found = new Set<string>();
  const walk = (dir: string) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (entry.name === 'bindings') continue;
        walk(full);
        continue;
      }
      if (!/\.(css|ts|tsx)$/.test(entry.name) || entry.name.includes('.test.')) continue;
      if (full === tokensCssPath) continue;
      const text = fs.readFileSync(full, 'utf8');
      for (const match of text.matchAll(/var\(--([\w-]+)/g)) {
        const name = match[1];
        if (name !== undefined) found.add(name);
      }
    }
  };
  walk(srcRoot);
  return found;
}

const lightStart = tokensCss.indexOf("html[data-theme='light']");
const rootCss = tokensCss.slice(0, lightStart);
const lightCss = tokensCss.slice(lightStart);

/** 解析一段 CSS 里所有 --变量: 值。 */
function parseVars(css: string): Map<string, string> {
  const vars = new Map<string, string>();
  for (const match of css.matchAll(/--([\w-]+):\s*([^;]+);/g)) {
    const name = match[1];
    const value = match[2];
    if (name === undefined || value === undefined) continue;
    vars.set(name, value.trim());
  }
  return vars;
}

const rootVars = parseVars(rootCss);
const lightVars = parseVars(lightCss);

const norm = (value: string): string =>
  value
    .toLowerCase()
    .replace(/\s+/g, ' ')
    .replace(/\s*,\s*/g, ',')
    .trim();

describe('设计 token 唯一真源（tokens.ts → tokens.css）', () => {
  it('tokens.css 是生成物，含深色/浅色主题与分类色板', () => {
    expect(tokensCss.startsWith('/**')).toBe(true);
    expect(tokensCss).toContain('自动生成，请勿手改');
    expect(tokensCss).toContain(':root {');
    expect(tokensCss).toContain("html[data-theme='light'] {");
    expect(lightStart).toBeGreaterThan(0);
    expect(rootVars.has('cat-photos')).toBe(true);
  });

  it('全仓 var(--*) 引用的变量都在 tokens.css 中定义', () => {
    const missing = [...collectReferencedVars()].filter((name) => !rootVars.has(name) && !lightVars.has(name));
    expect(missing).toEqual([]);
  });

  it('深色主题关键变量值与 tokens.ts 一致', () => {
    for (const [key, value] of Object.entries(colors.dark)) {
      expect(norm(rootVars.get(key) ?? ''), `深色 --${key}`).toBe(norm(value));
    }
  });

  it('浅色主题变量值与 tokens.ts 一致（主题覆盖写在 light 选择器中）', () => {
    for (const [key, value] of Object.entries(colors.light)) {
      // 浅色覆盖必须出现在 light 块里（不能留在 :root 段冒充深色）。
      expect(norm(lightVars.get(key) ?? ''), `浅色 --${key}`).toBe(norm(value));
    }
  });

  it('分类色板、字体、圆角、默认壁纸变量与 tokens.ts 一致', () => {
    for (const [key, value] of Object.entries(categories)) {
      expect(norm(rootVars.get(`cat-${key}`) ?? ''), `--cat-${key}`).toBe(norm(value));
    }
    for (const [key, value] of Object.entries(fonts)) {
      expect(norm(rootVars.get(key) ?? ''), `--${key}`).toBe(norm(value));
    }
    for (const [key, value] of Object.entries(radius)) {
      expect(norm(rootVars.get(key) ?? ''), `--${key}`).toBe(norm(value));
    }
    for (const [key, value] of Object.entries(wallpaperDefaults)) {
      expect(norm(rootVars.get(key) ?? ''), `--${key}`).toBe(norm(value));
    }
    for (const [key, value] of Object.entries(wallpaperTuning)) {
      expect(norm(rootVars.get(key) ?? ''), `--${key}`).toBe(norm(value));
    }
  });
});
