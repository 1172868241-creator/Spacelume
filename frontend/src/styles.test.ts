/**
 * 样式护栏（docs/design.md §2.1 / §3）：读取 `src/styles/app.css` 源文件做静态断言。
 *
 * ① 所有 font-size 声明 ≥ 12px（正文/辅助说明不得小于 12px，也不许用 em/rem 绕过）；
 * ② 关键辅助说明选择器 line-height ≥ 1.35；
 * ③ body 上有抗锯齿 + 优化渲染 + tabular-nums；
 * ④ 关键单行文本类统一 overflow hidden / text-overflow ellipsis / white-space nowrap；
 * ⑤ 颜色一律走 var(--*)（app.css 不出现 hex / rgb() 字面量）；
 * ⑥ 全局顶栏 / 图例三列 / 分段条最小 6px 等结构口径不回退。
 */
import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';

const cssPath = path.join(import.meta.dirname, 'styles/app.css');
const rawCss = fs.readFileSync(cssPath, 'utf8');
const css = rawCss.replace(/\/\*[\s\S]*?\*\//g, '');

interface CssRule {
  selector: string;
  body: string;
}

/** 扁平解析规则块（@media 内层规则也能匹配到；注释已剥离）。 */
function parseRules(source: string): CssRule[] {
  const rules: CssRule[] = [];
  for (const match of source.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selector = (match[1] ?? '').replace(/\s+/g, ' ').trim();
    const body = match[2] ?? '';
    if (selector.length > 0 && !selector.startsWith('@')) rules.push({ selector, body });
  }
  return rules;
}

const rules = parseRules(css);

/** 取选择器出现在任意规则（含逗号分组）里的所有声明块。 */
function bodiesOf(selector: string): string[] {
  return rules
    .filter((rule) =>
      rule.selector
        .split(',')
        .map((part) => part.trim())
        .includes(selector),
    )
    .map((rule) => rule.body);
}

function declaredValue(body: string, property: string): string | null {
  const normalized = body.replace(/\s+/g, ' ');
  const match = normalized.match(new RegExp(`(?:^|;)\\s*${property}\\s*:\\s*([^;]+)`));
  const value = match?.[1];
  return value === undefined ? null : value.trim();
}

describe('样式护栏：字号 / 行高 / 渲染', () => {
  it('app.css 所有 font-size 声明都 ≥ 12px（且用 px 书写）', () => {
    const declarations = [...css.matchAll(/font-size\s*:\s*([^;]+);/g)].map((match) => (match[1] ?? '').trim());
    expect(declarations.length).toBeGreaterThan(40);
    for (const value of declarations) {
      const px = /^([0-9]+(?:\.[0-9]+)?)px$/.exec(value);
      expect(px, `font-size 必须是 px 数值，实际：${value}`).not.toBeNull();
      const size = Number(px?.[1]);
      expect(size, `font-size 不得小于 12px：${value}`).toBeGreaterThanOrEqual(12);
    }
  });

  it('关键辅助说明选择器 line-height ≥ 1.35', () => {
    const helperSelectors = [
      '.brand-sub',
      '.sc-sub',
      '.page-head .sub',
      '.card-sub',
      '.k-sub',
      '.toolbar .hint',
      '.app-en',
      '.app-locs',
      '.disk-info',
      '.list-tip',
      '.disk-error-msg',
      '.cat .name',
      '.catrow .cname',
      '.clean-path',
      '.clean-note',
      '.d-en',
      '.d-loc-path',
      '.d-note',
      '.wall-name',
      '.state-detail',
      '.scan-badge',
    ];
    for (const selector of helperSelectors) {
      const bodies = bodiesOf(selector);
      expect(bodies.length, `${selector} 应有样式规则`).toBeGreaterThan(0);
      const values = bodies.map((body) => declaredValue(body, 'line-height')).filter((value) => value !== null);
      expect(values.length, `${selector} 应显式声明 line-height`).toBeGreaterThan(0);
      const ok = values.every((value) => {
        const numeric = Number(value);
        return Number.isFinite(numeric) && numeric >= 1.35;
      });
      expect(ok, `${selector} 的 line-height 必须 ≥ 1.35：${values.join(' / ')}`).toBe(true);
    }
  });

  it('body 有抗锯齿、渲染优化与 tabular-nums', () => {
    const body = bodiesOf('body').join(';').replace(/\s+/g, ' ');
    expect(body).toContain('-webkit-font-smoothing: antialiased');
    expect(body).toContain('-moz-osx-font-smoothing: grayscale');
    expect(body).toContain('text-rendering: optimizeLegibility');
    expect(body).toContain('font-variant-numeric: tabular-nums');
  });

  it('数值类显式声明 tabular-nums（KPI、磁盘、图例、分类行、应用大小/位置、清理、抽屉、侧栏、徽章）', () => {
    const numericSelectors = [
      '.kpi',
      '.k-value',
      '.sc-value',
      '.sc-sub',
      '.scan-badge',
      '.app-card',
      '.app-size',
      '.app-locs',
      '.cat',
      '.cat .val',
      '.catrow',
      '.catrow .cval',
      '.catrow .cpc',
      '.disk',
      '.disk-pct',
      '.disk-info',
      '.disk-big .disk-total',
      '.clean-item',
      '.clean-size',
      '.clean-foot .sel',
      '.d-total',
      '.d-loc-size',
    ];
    for (const selector of numericSelectors) {
      const bodies = bodiesOf(selector);
      expect(bodies.length, `${selector} 应有样式规则`).toBeGreaterThan(0);
      const ok = bodies.some((body) => (declaredValue(body, 'font-variant-numeric') ?? '').includes('tabular-nums'));
      expect(ok, `${selector} 应显式声明 font-variant-numeric: tabular-nums`).toBe(true);
    }
  });
});

describe('样式护栏：省略号 / title 支撑 / 结构口径', () => {
  it('关键文本类统一 overflow hidden + text-overflow ellipsis + white-space nowrap', () => {
    const ellipsisSelectors = [
      '.card-title',
      '.app-name',
      '.app-en',
      '.app-locs',
      '.disk-name',
      '.disk-info',
      '.disk-big .disk-total',
      '.cat .name',
      '.catrow .cname',
      '.clean-path',
      '.clean-note',
      '.wall-name',
      '.d-name',
      '.d-en',
      '.d-loc-path',
      '.scan-text',
    ];
    for (const selector of ellipsisSelectors) {
      const bodies = bodiesOf(selector);
      expect(bodies.length, `${selector} 应有样式规则`).toBeGreaterThan(0);
      const combined = bodies.join(';').replace(/\s+/g, ' ');
      expect(combined, `${selector} 需 overflow: hidden`).toContain('overflow: hidden');
      expect(combined, `${selector} 需 text-overflow: ellipsis`).toContain('text-overflow: ellipsis');
      expect(combined, `${selector} 需 white-space: nowrap`).toContain('white-space: nowrap');
    }
  });

  it('全局顶栏取代旧 .topbar，页面标题用 .page-head；顶栏不放 h1', () => {
    expect(bodiesOf('.topbar')).toHaveLength(0);
    expect(bodiesOf('.global-topbar').length).toBeGreaterThan(0);
    expect(bodiesOf('.top-actions')).toHaveLength(0);
    const topbar = bodiesOf('.global-topbar').join(';').replace(/\s+/g, ' ');
    expect(topbar).toContain('max-width: 1360px');
    expect(topbar).toContain('margin: 0 auto 14px');
    expect(topbar).toContain('justify-content: flex-end');
    expect(topbar).toContain('flex-wrap: wrap');
    expect(bodiesOf('.page-head').length).toBeGreaterThan(0);
    expect(bodiesOf('.page-head h1').length).toBeGreaterThan(0);
    expect(bodiesOf('.page-head .sub').length).toBeGreaterThan(0);
    // 全局顶栏不应包含标题选择器
    expect(rules.some((rule) => rule.selector.startsWith('.global-topbar h1'))).toBe(false);
  });

  it('响应式断点保留 ≤1180 与 ≤900，并同步全局顶栏', () => {
    expect(css).toContain('@media (max-width: 1180px)');
    expect(css).toContain('@media (max-width: 900px)');
    const mediaBlocks = [...css.matchAll(/@media \(max-width: (\d+)px\)\s*\{([\s\S]*?)\n\}/g)];
    const blocks = new Map(mediaBlocks.map((match) => [match[1], match[2] ?? '']));
    expect(blocks.has('1180')).toBe(true);
    expect(blocks.has('900')).toBe(true);
    expect(blocks.get('1180')).toContain('.global-topbar');
    expect(blocks.get('900')).toContain('.global-topbar .search');
    expect(blocks.get('900')).toContain('.catlist');
  });

  it('分段条：.stack 2px 间隙/26px 高；.stack-seg 最小 6px、flex-basis 0、按钮 reset', () => {
    const stack = bodiesOf('.stack').join(';').replace(/\s+/g, ' ');
    expect(stack).toContain('display: flex');
    expect(stack).toContain('gap: 2px');
    expect(stack).toContain('height: 26px');
    expect(stack).toContain('border-radius: 8px');
    expect(stack).toContain('overflow: hidden');

    const seg = bodiesOf('.stack-seg').join(';').replace(/\s+/g, ' ');
    expect(seg).toContain('flex-basis: 0');
    expect(seg).toContain('min-width: 6px');
    expect(seg).toContain('padding: 0');
    expect(seg).toContain('border: 0');
    expect(seg).toContain('border-radius: 0');
    // 旧的 span 细条规则已移除
    expect(bodiesOf('.stack span')).toHaveLength(0);
  });

  it('图例：.catlist 两列等宽网格；.cat 三列 8px | minmax(0,1fr) | 92px；无 .cbar 规则', () => {
    const catlist = bodiesOf('.catlist').join(';').replace(/\s+/g, ' ');
    expect(catlist).toContain('grid-template-columns: repeat(2, minmax(0, 1fr))');
    expect(catlist).toContain('gap: 9px 26px');

    const cat = bodiesOf('.cat').join(';').replace(/\s+/g, ' ');
    expect(cat).toContain('display: grid');
    expect(cat).toContain('grid-template-columns: 8px minmax(0, 1fr) 92px');

    const val = bodiesOf('.cat .val').join(';').replace(/\s+/g, ' ');
    expect(val).toContain('width: 92px');
    expect(val).toContain('text-align: right');
    expect(bodiesOf('.cat .cbar')).toHaveLength(0);
    expect(bodiesOf('.cat .cbar i')).toHaveLength(0);
  });

  it('颜色一律走 var(--*)：app.css 不出现 hex 或 rgb()/rgba() 字面量，glyph 不按应用换色', () => {
    expect(css).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    expect(css).not.toMatch(/\brgba?\(/);
    expect(css).not.toContain('color-mix');
    const glyph = bodiesOf('.glyph').join(';').replace(/\s+/g, ' ');
    expect(glyph).toContain('color: var(--accent)');
    expect(glyph).toContain('background: var(--accent-soft)');
    expect(glyph).toContain('border: 1px solid var(--border)');
    expect(glyph).toContain('border-radius: 9px');
    expect(glyph).toContain('font-weight: 700');
    const dGlyph = bodiesOf('.d-glyph').join(';').replace(/\s+/g, ' ');
    expect(dGlyph).toContain('width: 44px');
    expect(dGlyph).toContain('height: 44px');
    expect(dGlyph).not.toContain('border-radius');
    expect(dGlyph).not.toContain('background');
    expect(dGlyph).not.toContain('color');
    // 旧位置 chip 样式随组件改版一起移除
    expect(bodiesOf('.chip')).toHaveLength(0);
    expect(bodiesOf('.chip.more')).toHaveLength(0);
  });

  it('焦点环与减少动效偏好保留', () => {
    expect(css).toContain('button:focus-visible');
    expect(css).toContain('.search input:focus-visible');
    expect(css).toContain('.stack-seg:focus-visible');
    expect(css).toContain('prefers-reduced-motion: reduce');
  });

  it('玻璃 backdrop-filter 成对声明：-webkit- 在前、标准在后且值一致（构建压缩只保留后一个）', () => {
    const declarations = [...css.matchAll(/(^|[;{])\s*(backdrop-filter|-webkit-backdrop-filter)\s*:\s*([^;]+);/gm)].map(
      (match) => ({
        name: (match[2] ?? '').trim(),
        value: (match[3] ?? '').replace(/\s+/g, ' ').trim(),
      }),
    );
    let webkitValue: string | null = null;
    let pairs = 0;
    for (const declaration of declarations) {
      if (declaration.name === '-webkit-backdrop-filter') {
        webkitValue = declaration.value;
        continue;
      }
      expect(webkitValue, '标准 backdrop-filter 前必须紧邻同值 -webkit-backdrop-filter').not.toBeNull();
      expect(declaration.value).toBe(webkitValue);
      pairs += 1;
      webkitValue = null;
    }
    expect(pairs).toBeGreaterThanOrEqual(9);
  });
});

describe('无边框窗口样式护栏（design.md §3.0 / §5 / §6）', () => {
  const flat = (selector: string): string => bodiesOf(selector).join(';').replace(/\s+/g, ' ');
  const zIndexOf = (selector: string): number => Number(declaredValue(bodiesOf(selector).join(';'), 'z-index'));

  it('WindowControls：固定右上角 6px、圆角 6px、overflow hidden；最大化贴边；层级低于壁纸面板/抽屉/toast、高于内容', () => {
    const controls = flat('.window-controls');
    expect(controls).toContain('position: fixed');
    expect(controls).toContain('top: 6px');
    expect(controls).toContain('right: 6px');
    expect(controls).toContain('z-index: 20');
    expect(controls).toContain('border-radius: 6px');
    expect(controls).toContain('overflow: hidden');

    const maxControls = flat(".window-controls[data-maximized='true']");
    expect(maxControls).toContain('top: 0');
    expect(maxControls).toContain('right: 0');
    expect(maxControls).toContain('border-radius: 0');
    expect(flat(".window-controls[data-maximized='true'] .win-btn")).toContain('border-radius: 0');

    // 层级顺序：正文内容(1) < 窗口控制(20) < 壁纸面板(25) < 抽屉遮罩(30)/抽屉(31) < toast(40) < 玻璃收边(50)。
    expect(zIndexOf('.app')).toBe(1);
    expect(zIndexOf('.window-controls')).toBe(20);
    expect(zIndexOf('.wall-panel')).toBe(25);
    expect(zIndexOf('.scrim')).toBe(30);
    expect(zIndexOf('.drawer')).toBe(31);
    expect(zIndexOf('.toast')).toBe(40);
    expect(zIndexOf('.window-frame')).toBe(50);
  });

  it('按钮 36×28、默认 --text-3、hover --hover、关闭 hover 红底白图标、内嵌 accent 焦点环', () => {
    const btn = flat('.win-btn');
    expect(btn).toContain('width: 36px');
    expect(btn).toContain('height: 28px');
    expect(btn).toContain('border-radius: 6px');
    expect(btn).toContain('color: var(--text-3)');
    expect(flat('.win-btn:hover')).toContain('background: var(--hover)');
    const closeHover = flat('.win-btn.win-close:hover');
    expect(closeHover).toContain('background: var(--window-close-bg)');
    expect(closeHover).toContain('color: var(--window-close-fg)');
    const focus = flat('.win-btn:focus-visible');
    expect(focus).toContain('outline: 2px solid var(--accent)');
    expect(focus).toContain('outline-offset: -2px');
  });

  it('玻璃收边 .window-frame：fixed 铺满、pointer-events none、inset 1px --window-border 圆角 8px；最大化去掉', () => {
    const frame = flat('.window-frame');
    expect(frame).toContain('position: fixed');
    expect(frame).toContain('inset: 0');
    expect(frame).toContain('pointer-events: none');
    expect(frame).toContain('border-radius: 8px');
    expect(frame).toContain('box-shadow: inset 0 0 0 1px var(--window-border)');
    const maxFrame = flat("html[data-window-maximized='true'] .window-frame");
    expect(maxFrame).toContain('box-shadow: none');
    expect(maxFrame).toContain('border-radius: 0');
  });

  it('失焦只降侧栏文字/导航与控制按钮透明度（不整体降侧栏/卡片），hover 恢复；纯浏览器顶栏不预留空白', () => {
    const dimRules = rules.filter((rule) => rule.selector.includes("html[data-window-focused='false']"));
    expect(dimRules.length).toBeGreaterThan(0);
    for (const rule of dimRules) {
      // 禁止把 .side / .side-card / .card 身为整块降透明（只允许文字/导航/按钮类）。
      for (const part of rule.selector.split(',').map((item) => item.trim())) {
        expect(part).not.toMatch(/^html\[data-window-focused='false'\] \.(side|side-card|card)$/);
      }
    }
    const dimmed = dimRules.map((rule) => rule.body).join(';');
    expect(dimmed).toContain('opacity: 0.68');
    const dimSelectors = dimRules.flatMap((rule) => rule.selector.split(',').map((item) => item.trim()));
    expect(dimSelectors).toContain("html[data-window-focused='false'] .side .nav-item");
    expect(dimSelectors).toContain("html[data-window-focused='false'] .side .brand-name");
    expect(dimSelectors).toContain("html[data-window-focused='false'] .window-controls .win-btn");
    expect(flat("html[data-window-focused='false'] .window-controls .win-btn:hover")).toContain('opacity: 1');
    // 失焦时关闭按钮 hover 的红底白图标仍保留（.win-btn.win-close:hover 不被失焦规则覆盖掉颜色/背景）。
    expect(flat('.win-btn.win-close:hover')).toContain('background: var(--window-close-bg)');
    expect(flat('.win-btn.win-close:hover')).toContain('color: var(--window-close-fg)');

    // Tauri 运行时顶栏右侧避让 116px；基础 .global-topbar 不无条件留白，纯浏览器无空白。
    expect(flat("html[data-tauri-runtime='true'] .global-topbar")).toContain('padding-right: 116px');
    expect(flat('.global-topbar')).not.toContain('padding-right');
  });

  it('拖拽空白：.drag-spacer flex:1/min-width:20px/align-self:stretch；侧栏 .side-drag 18px 替换 padding-top', () => {
    const spacer = flat('.drag-spacer');
    expect(spacer).toContain('flex: 1 1 20px');
    expect(spacer).toContain('min-width: 20px');
    expect(spacer).toContain('align-self: stretch');
    const side = flat('.side');
    expect(side).toContain('padding: 0 12px 14px');
    const sideDrag = flat('.side-drag');
    expect(sideDrag).toContain('height: 18px');
    expect(sideDrag).toContain('flex: none');
  });

  it('主区滚动与拖拽分离：.main 不滚动；.main-top-drag 24px 固定拖拽条；.main-scroll 独立滚动并承载滚动条', () => {
    const main = flat('.main');
    expect(main).toContain('display: flex');
    expect(main).toContain('flex-direction: column');
    expect(main).toContain('overflow: hidden');
    expect(main).not.toContain('overflow-y: auto');

    const topDrag = flat('.main-top-drag');
    expect(topDrag).toContain('height: 24px');
    expect(topDrag).toContain('flex: none');

    const scroll = flat('.main-scroll');
    expect(scroll).toContain('flex: 1 1 auto');
    expect(scroll).toContain('min-height: 0');
    expect(scroll).toContain('overflow-y: auto');
    expect(scroll).toContain('padding: 0 30px 30px');
    expect(scroll).toContain('scrollbar-width: thin');
    expect(scroll).toContain('padding: 0 20px 30px');
    expect(flat('.main-scroll::-webkit-scrollbar')).toContain('width: 10px');
    expect(flat('.main-scroll::-webkit-scrollbar-thumb')).toContain('background: var(--surface-3)');

    const actions = flat('.clean-actions');
    expect(actions).toContain('display: flex');
    expect(actions).toContain('justify-content: flex-end');
  });
});
