import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from './App';
import {
  createDemoApi,
  demoWallpapers,
  type Overview,
  type SpacelumeApi,
  type WallpaperItem,
  type WallpaperList,
} from './lib/data';
import { GIB } from './lib/format';

const windowApiMocks = vi.hoisted(() => {
  const windowApi = {
    minimize: vi.fn(),
    toggleMaximize: vi.fn(),
    close: vi.fn(),
    isMaximized: vi.fn(),
    onResized: vi.fn(),
  };
  return { windowApi };
});

vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => windowApiMocks.windowApi }));

/** 可控的 Image 替身：记录每次预加载的 src，由测试手动触发 onload / onerror。 */
class MockImage {
  static instances: MockImage[] = [];
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  private source = '';

  get src(): string {
    return this.source;
  }

  set src(value: string) {
    this.source = value;
    MockImage.instances.push(this);
  }

  static reset(): void {
    MockImage.instances = [];
  }

  static latest(): MockImage | undefined {
    return MockImage.instances[MockImage.instances.length - 1];
  }
}

function completeLatestImage(outcome: 'load' | 'error'): void {
  const image = MockImage.latest();
  if (image === undefined) throw new Error('没有待完成的图片预加载');
  act(() => {
    if (outcome === 'load') image.onload?.();
    else image.onerror?.();
  });
}

async function renderApp(api?: SpacelumeApi) {
  const view = render(<App api={api} />);
  await screen.findByRole('heading', { level: 1, name: '总览' });
  return view;
}

beforeEach(() => {
  window.localStorage.clear();
  MockImage.reset();
  document.documentElement.dataset.theme = 'dark';
  document.documentElement.style.removeProperty('--wall');
  document.documentElement.style.removeProperty('--wall-pos');
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('Spacelume 主界面', () => {
  it('渲染品牌与总览：3 个 KPI、空间分布、top6 应用、2 块磁盘、清理名单入口（无 demo 脚注）', async () => {
    await renderApp();
    expect(screen.getByText('Spacelume')).toBeTruthy();
    expect(screen.getByText('磁盘空间分析')).toBeTruthy();
    expect(screen.getByRole('heading', { level: 1, name: '总览' })).toBeTruthy();
    // 标题去重：全页只有主区一个 h1；全局顶栏不含页面标题/副标题；整页只有一处全局顶栏
    expect(document.querySelectorAll('h1')).toHaveLength(1);
    const topbar = document.querySelector('.global-topbar');
    expect(topbar).not.toBeNull();
    if (!(topbar instanceof HTMLElement)) throw new Error('缺少全局顶栏');
    expect(document.querySelectorAll('.global-topbar')).toHaveLength(1);
    expect(topbar.querySelector('h1')).toBeNull();
    expect(topbar.querySelector('.page-head')).toBeNull();
    expect(document.querySelector('.topbar')).toBeNull();
    expect(screen.getByPlaceholderText('搜索应用或游戏…')).toBeTruthy();
    expect(screen.getByRole('textbox', { name: '搜索应用或游戏' })).toBeTruthy();
    expect(topbar.querySelector('.search')).not.toBeNull();
    // 顶栏全局操作：状态徽章（aria-live）+ 紧凑重新扫描图标按钮 + 主题切换 + 壁纸开关
    expect(within(topbar).getByRole('button', { name: '重新扫描' })).toBeTruthy();
    expect(within(topbar).getByRole('button', { name: '切换到浅色主题' })).toBeTruthy();
    expect(within(topbar).getByRole('button', { name: '壁纸' })).toBeTruthy();
    expect(within(topbar).getByRole('button', { name: '重新扫描' }).querySelector('svg')).not.toBeNull();
    expect(screen.getByText('5 块磁盘在线 · 已用 1.96 TiB / 3.19 TiB · 剩余 1.23 TiB')).toBeTruthy();

    // 状态徽章：demo 的 scanned_at 是固定值，但当前日期随运行日变化 → 用正则兼容「当天 HH:mm」与「跨天 MM-DD HH:mm」
    const badge = document.querySelector('.scan-badge');
    expect(badge?.getAttribute('aria-live')).toBe('polite');
    expect(badge?.getAttribute('role')).toBe('status');
    expect(badge?.querySelector('.scan-dot')).not.toBeNull();
    expect(badge?.textContent).toMatch(/^更新于 (?:\d{2}-\d{2} )?\d{2}:\d{2}$/);
    expect(badge?.getAttribute('title')).toMatch(/^更新于 \d{4}-\d{2}-\d{2} \d{2}:\d{2}$/);
    expect(badge?.getAttribute('data-state')).toBe('updated');

    const kpis = document.querySelectorAll('.kpi');
    expect(kpis).toHaveLength(3);
    expect(kpis[0]?.textContent).toContain('已用空间');
    expect(kpis[0]?.textContent).toContain('1.96TiB');
    expect(kpis[0]?.textContent).toContain('占全部磁盘的 61.4%');
    expect(kpis[1]?.textContent).toContain('剩余空间');
    expect(kpis[1]?.textContent).toContain('1.23TiB');
    expect(kpis[1]?.textContent).toContain('最少的一块只剩 265.4 GiB');
    expect(kpis[2]?.textContent).toContain('已合并的应用 / 游戏');
    expect(kpis[2]?.textContent).toContain('12个');
    expect(kpis[2]?.textContent).toContain('跨 5 块磁盘 · 24 处位置归到同一个名字');

    const sideCard = document.querySelector('.side-card');
    expect(sideCard?.textContent).toContain('全部磁盘');
    expect(sideCard?.textContent).toContain('5 块在线');
    expect(sideCard?.textContent).toContain('1.96TiB');
    expect(sideCard?.textContent).toContain('61.4%');
    expect(sideCard?.textContent).toContain('共 3.19 TiB · 剩余 1.23 TiB');

    const overview = document.querySelector('[data-view="overview"]');
    expect(overview?.textContent).toContain('按已用空间 · 合计 1.96 TiB');
    // 空间分布：13 类按 1.5% 阈值合并长尾 → 11 个 button.stack-seg，无 span 子段
    const stackSegs = Array.from(overview?.querySelectorAll('.stack .stack-seg') ?? []);
    expect(stackSegs).toHaveLength(11);
    expect(overview?.querySelector('.stack span')).toBeNull();
    expect(stackSegs.every((seg) => seg.tagName === 'BUTTON' && seg.getAttribute('type') === 'button')).toBe(true);
    expect(stackSegs[stackSegs.length - 1]?.getAttribute('title')).toBe(
      '其他：Windows 系统 26.7 GiB (1.3%) · 备份与归档 17.6 GiB (0.9%) · 下载 2.1 GiB (0.1%)',
    );
    // 图例仍是 13 个固定分类（三列：色点 | 名称 | 数值），去掉迷你条 .cbar
    const catItems = Array.from(overview?.querySelectorAll('.catlist .cat') ?? []);
    expect(catItems).toHaveLength(13);
    expect(overview?.querySelector('.catlist .cbar')).toBeNull();
    expect(catItems[0]?.getAttribute('title')).toBe('视频 780 GiB (38.8%)');
    expect(catItems[0]?.querySelector('.name')?.getAttribute('title')).toBe('视频');
    expect(catItems.map((item) => item.querySelector('.name')?.textContent)).toEqual([
      '视频',
      '游戏',
      '项目',
      '其他已用',
      '数据文件',
      '照片',
      '文档',
      '应用',
      '音乐',
      'AI 模型',
      'Windows 系统',
      '备份与归档',
      '下载',
    ]);
    expect(screen.getByText('780 GiB')).toBeTruthy();
    expect(screen.getByText('182.42 GiB')).toBeTruthy();

    // 应用卡：top6；位置摘要用规范模板（单盘/跨盘），不再有 chip / +N；name/folder/位置均带 title
    const cards = Array.from(overview?.querySelectorAll('.app-card') ?? []);
    expect(cards).toHaveLength(6);
    expect(overview?.querySelector('.app-card .chip')).toBeNull();
    expect(cards.every((card) => card.querySelector('.chip') === null)).toBe(true);
    const wukong = screen.getByRole('button', { name: '查看 黑神话：悟空 详情' });
    const wukongLoc = within(wukong).getByText('单盘：F 118.4 GiB');
    expect(wukongLoc.getAttribute('title')).toBe('全部位置：F: 118.4 GiB');
    expect(within(wukong).getByText('黑神话：悟空').getAttribute('title')).toBe('黑神话：悟空');
    expect(within(wukong).getByText('BlackMythWukong').getAttribute('title')).toBe('BlackMythWukong');
    const wechat = screen.getByRole('button', { name: '查看 微信 详情' });
    const wechatLoc = within(wechat).getByText('跨盘：C 21.3 GiB · D 9.80 GiB · E 7.50 GiB');
    expect(wechatLoc.getAttribute('title')).toBe('全部位置：C: 21.3 GiB · D: 9.80 GiB · E: 7.50 GiB');
    expect(within(wechat).getByText('WeChat Files · xwechat_files').getAttribute('title')).toBe(
      'WeChat Files · xwechat_files',
    );
    const steam = screen.getByRole('button', { name: '查看 Steam 游戏库 详情' });
    expect(within(steam).getByText('跨盘：F 41.2 GiB · G 28.6 GiB')).toBeTruthy();
    // 其余 top6 单盘/跨盘模板
    for (const [name, expected] of [
      ['原神', '单盘：G 74.6 GiB'],
      ['剪映专业版', '跨盘：E 16.2 GiB · F 11.2 GiB'],
      ['QQ', '跨盘：C 12.4 GiB · F 11.7 GiB'],
    ] as const) {
      const card = screen.getByRole('button', { name: `查看 ${name} 详情` });
      expect(within(card).getByText(expected)).toBeTruthy();
    }

    // 磁盘行：盘符+卷标融合（整行 title），单独一行容量摘要（已用 / 剩余）
    const diskRows = Array.from(overview?.querySelectorAll('.disk') ?? []);
    expect(diskRows).toHaveLength(2);
    expect(diskRows[0]?.querySelector('.disk-title')?.textContent).toBe('F:新加卷');
    expect(diskRows[0]?.querySelector('.disk-title')?.getAttribute('title')).toBe('F: 新加卷');
    expect(diskRows[0]?.querySelector('.disk-info')?.textContent).toBe('已用 497.6 GiB / 剩余 433.9 GiB');
    expect(diskRows[0]?.querySelector('.disk-info')?.getAttribute('title')).toBe('已用 497.6 GiB / 剩余 433.9 GiB');
    expect(diskRows[1]?.querySelector('.disk-title')?.textContent).toBe('G:Elements');
    expect(diskRows[1]?.querySelector('.disk-title')?.getAttribute('title')).toBe('G: Elements');
    expect(diskRows[1]?.querySelector('.disk-pct')?.textContent).toBe('71.5%');
    expect(diskRows[1]?.querySelector('.disk-info')?.textContent).toBe('已用 666.1 GiB / 剩余 265.4 GiB');
    expect(overview?.textContent).toContain('53.4%');
    expect(overview?.textContent).toContain('71.5%');

    // 清理名单卡：标题 + 一行说明 + 一个主按钮「打开清理名单」；总览不出现导出按钮
    expect(screen.getByText('只生成清单，不修改或删除原文件')).toBeTruthy();
    expect(screen.queryByText(/只生成清单，不动你的文件/)).toBeNull();
    const cleanEntry = document.querySelector('.clean-entry');
    if (!(cleanEntry instanceof HTMLElement)) throw new Error('缺少总览清理名单卡片');
    const openClean = within(cleanEntry).getByRole('button', { name: '打开清理名单' });
    expect(openClean.classList.contains('btn')).toBe(true);
    expect(openClean.classList.contains('primary')).toBe(true);
    expect(within(cleanEntry).queryByRole('button', { name: /导出/ })).toBeNull();
    expect(overview?.querySelectorAll('.clean-entry button')).toHaveLength(1);
    expect(screen.queryByText(/界面概念稿|示例数据/)).toBeNull();

    // 分段条可点击：任一段 → 分类页
    const firstSeg = stackSegs[0];
    if (!(firstSeg instanceof HTMLButtonElement)) throw new Error('缺少分段按钮');
    fireEvent.click(firstSeg);
    expect(await screen.findByRole('heading', { level: 1, name: '分类' })).toBeTruthy();
    expect(document.querySelectorAll('[data-view="categories"]')).toHaveLength(1);
  });

  it('侧栏切换到应用与游戏 / 分类 / 磁盘 / 清理名单并回到总览', async () => {
    await renderApp();

    fireEvent.click(screen.getByRole('button', { name: '应用与游戏' }));
    expect(await screen.findByRole('heading', { level: 1, name: '应用与游戏' })).toBeTruthy();
    expect(document.querySelectorAll('h1')).toHaveLength(1);
    expect(document.querySelectorAll('.global-topbar')).toHaveLength(1);
    expect(document.querySelectorAll('[data-view="apps"] .app-card')).toHaveLength(12);
    expect(screen.getByRole('button', { name: '应用与游戏' }).getAttribute('aria-current')).toBe('page');

    fireEvent.click(screen.getByRole('button', { name: '分类' }));
    expect(await screen.findByRole('heading', { level: 1, name: '分类' })).toBeTruthy();
    expect(document.querySelectorAll('h1')).toHaveLength(1);
    expect(document.querySelectorAll('.global-topbar')).toHaveLength(1);
    expect(screen.getByText('全部磁盘按分类汇总 · 合计 1.96 TiB')).toBeTruthy();
    const categoryRows = document.querySelectorAll('[data-view="categories"] .catrow');
    expect(categoryRows).toHaveLength(13);
    expect(categoryRows[0]?.textContent).toContain('视频');
    expect(categoryRows[0]?.textContent).toContain('780 GiB');
    expect(categoryRows[0]?.textContent).toContain('38.8%');
    expect(screen.getByText('185 GiB')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '磁盘' }));
    expect(await screen.findByRole('heading', { level: 1, name: '磁盘' })).toBeTruthy();
    expect(document.querySelectorAll('h1')).toHaveLength(1);
    expect(document.querySelectorAll('.global-topbar')).toHaveLength(1);
    expect(screen.getByText('5 块磁盘在线 · 合计 3.19 TiB · 这里展示占用最多的两块')).toBeTruthy();
    const diskView = document.querySelector('[data-view="disks"]');
    expect(diskView?.querySelectorAll('.disk-big')).toHaveLength(2);
    expect(diskView?.textContent).toContain('新加卷');
    expect(diskView?.textContent).toContain('Elements');
    expect(diskView?.textContent).toContain('53.4%');
    expect(diskView?.textContent).toContain('已用 · 剩余 433.9 GiB');
    expect(diskView?.textContent).toContain('71.5%');
    expect(diskView?.textContent).toContain('已用 · 剩余 265.4 GiB');
    expect(diskView?.textContent).toContain('300 GiB');
    expect(diskView?.textContent).toContain('25.68 GiB');
    expect(diskView?.textContent).toContain('804.8 MiB');
    expect(diskView?.textContent).toContain('130 GiB');
    expect(diskView?.textContent).toContain('590.9 MiB');

    fireEvent.click(screen.getByRole('button', { name: '清理名单' }));
    expect(await screen.findByRole('heading', { level: 1, name: '清理名单' })).toBeTruthy();
    expect(document.querySelectorAll('h1')).toHaveLength(1);
    expect(document.querySelectorAll('.global-topbar')).toHaveLength(1);
    expect(screen.getByText('勾选想清理的项目，导出 CSV 名单——文件还在原地，怎么处理由你决定')).toBeTruthy();
    expect(screen.getByText('C:\\Windows\\Temp')).toBeTruthy();
    expect(screen.getByText('G:\\Downloads\\旧安装包')).toBeTruthy();
    expect(screen.getAllByRole('checkbox')).toHaveLength(6);
    expect(document.querySelector('.clean-foot .sel')?.textContent).toBe('已选 0 项 · 0.00 GiB');

    fireEvent.click(screen.getByRole('button', { name: '总览' }));
    expect(await screen.findByRole('heading', { level: 1, name: '总览' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '总览' }).getAttribute('aria-current')).toBe('page');
  });

  it('应用与游戏：分段筛选（全部/应用/游戏）与按中文名、文件夹名、位置路径搜索、空态', async () => {
    await renderApp();
    fireEvent.click(screen.getByRole('button', { name: '应用与游戏' }));
    await screen.findByRole('heading', { level: 1, name: '应用与游戏' });
    const cardCount = () => document.querySelectorAll('[data-view="apps"] .app-card').length;
    expect(cardCount()).toBe(12);

    fireEvent.click(screen.getByRole('button', { name: '游戏' }));
    expect(cardCount()).toBe(3);
    expect(screen.getByText('黑神话：悟空')).toBeTruthy();
    expect(screen.getByText('原神')).toBeTruthy();
    expect(screen.getByText('Steam 游戏库')).toBeTruthy();
    expect(screen.queryByText('微信')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: '应用' }));
    expect(cardCount()).toBe(9);
    expect(screen.getByText('微信')).toBeTruthy();
    expect(screen.queryByText('黑神话：悟空')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: '全部' }));
    expect(cardCount()).toBe(12);

    // 全局搜索框：统一占位「搜索应用或游戏…」，在应用与游戏页过滤全部应用
    const search = screen.getByPlaceholderText('搜索应用或游戏…');
    expect(screen.getByRole('textbox', { name: '搜索应用或游戏' })).toBe(search);
    fireEvent.change(search, { target: { value: '微信' } });
    expect(cardCount()).toBe(1);
    expect(screen.getByText('微信')).toBeTruthy();

    fireEvent.change(search, { target: { value: 'BaiduNetdiskDownload' } });
    expect(cardCount()).toBe(1);
    expect(screen.getByText('百度网盘')).toBeTruthy();

    fireEvent.change(search, { target: { value: 'Users\\Alice\\Videos\\bilibili' } });
    expect(cardCount()).toBe(1);
    expect(screen.getByText('哔哩哔哩')).toBeTruthy();

    fireEvent.change(search, { target: { value: '搜不到的东西' } });
    expect(cardCount()).toBe(0);
    expect(screen.getByText('没有匹配的应用，换个关键词试试')).toBeTruthy();

    fireEvent.change(search, { target: { value: '' } });
    expect(cardCount()).toBe(12);
  });

  it('总览搜索只过滤应用/游戏（最多 6 个）并保留搜索词进入应用页', async () => {
    await renderApp();
    const overviewCardCount = () => document.querySelectorAll('[data-view="overview"] .app-card').length;
    const search = screen.getByPlaceholderText('搜索应用或游戏…');

    fireEvent.change(search, { target: { value: 'CloudMusic' } });
    expect(overviewCardCount()).toBe(1);
    expect(screen.getByText('网易云音乐')).toBeTruthy();
    expect(screen.queryByText('黑神话：悟空')).toBeNull();
    expect(screen.getByRole('heading', { level: 1, name: '总览' })).toBeTruthy();

    fireEvent.change(search, { target: { value: '不存在的应用' } });
    expect(overviewCardCount()).toBe(0);
    expect(screen.getByText('没有匹配的应用')).toBeTruthy();

    fireEvent.change(search, { target: { value: 'CloudMusic' } });
    fireEvent.click(screen.getByRole('button', { name: '查看全部 12 个' }));
    expect(await screen.findByRole('heading', { level: 1, name: '应用与游戏' })).toBeTruthy();
    const appsSearch = screen.getByPlaceholderText('搜索应用或游戏…');
    if (!(appsSearch instanceof HTMLInputElement)) throw new Error('缺少全局搜索输入框');
    expect(appsSearch.value).toBe('CloudMusic');
    expect(appsSearch.getAttribute('aria-label')).toBe('搜索应用或游戏');
    expect(document.querySelectorAll('[data-view="apps"] .app-card')).toHaveLength(1);
    expect(screen.getByText('网易云音乐')).toBeTruthy();
  });

  it('全局搜索跨页：其它页面输入非空搜索词自动切到应用与游戏并展示结果；清空/只有空白不跳转', async () => {
    await renderApp();
    const search = screen.getByRole('textbox', { name: '搜索应用或游戏' });

    // 从分类页输入非空搜索词 → 自动切到应用与游戏页，展示全部应用里匹配的结果
    fireEvent.click(screen.getByRole('button', { name: '分类' }));
    expect(await screen.findByRole('heading', { level: 1, name: '分类' })).toBeTruthy();
    fireEvent.change(search, { target: { value: '网易云' } });
    expect(await screen.findByRole('heading', { level: 1, name: '应用与游戏' })).toBeTruthy();
    expect(document.querySelectorAll('[data-view="apps"] .app-card')).toHaveLength(1);
    expect(screen.getByText('网易云音乐')).toBeTruthy();
    expect(screen.getByRole('button', { name: '应用与游戏' }).getAttribute('aria-current')).toBe('page');
    expect(document.querySelectorAll('.global-topbar')).toHaveLength(1);
    // 同一个全局搜索框 DOM 节点跨页保留
    expect(screen.getByRole('textbox', { name: '搜索应用或游戏' })).toBe(search);

    // 应用页清空 → 留在应用页，显示全部 12 个
    fireEvent.change(search, { target: { value: '' } });
    expect(screen.getByRole('heading', { level: 1, name: '应用与游戏' })).toBeTruthy();
    expect(document.querySelectorAll('[data-view="apps"] .app-card')).toHaveLength(12);

    // 先在应用页选「游戏」分段，再去分类页搜索：自动跳转时类型分段重置为「全部」，结果不被旧分段吞掉
    fireEvent.click(screen.getByRole('button', { name: '游戏' }));
    expect(document.querySelectorAll('[data-view="apps"] .app-card')).toHaveLength(3);
    fireEvent.click(screen.getByRole('button', { name: '分类' }));
    expect(await screen.findByRole('heading', { level: 1, name: '分类' })).toBeTruthy();
    fireEvent.change(search, { target: { value: '微信' } });
    expect(await screen.findByRole('heading', { level: 1, name: '应用与游戏' })).toBeTruthy();
    expect(screen.getByText('微信')).toBeTruthy();
    expect(document.querySelectorAll('[data-view="apps"] .app-card')).toHaveLength(1);
    expect(screen.getByRole('button', { name: '全部' }).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByRole('button', { name: '游戏' }).getAttribute('aria-pressed')).toBe('false');

    // 在清理名单页清空搜索词 → 不跳转（仍停在清理名单）
    fireEvent.click(screen.getByRole('button', { name: '清理名单' }));
    expect(await screen.findByRole('heading', { level: 1, name: '清理名单' })).toBeTruthy();
    fireEvent.change(search, { target: { value: '' } });
    expect(screen.getByRole('heading', { level: 1, name: '清理名单' })).toBeTruthy();
    expect(document.querySelector('[data-view="list"]')).not.toBeNull();
    expect(document.querySelector('[data-view="apps"]')).toBeNull();

    // 在磁盘页只输入空白 → 不算非空搜索词，不跳转
    fireEvent.click(screen.getByRole('button', { name: '磁盘' }));
    expect(await screen.findByRole('heading', { level: 1, name: '磁盘' })).toBeTruthy();
    fireEvent.change(search, { target: { value: '   ' } });
    expect(screen.getByRole('heading', { level: 1, name: '磁盘' })).toBeTruthy();
    expect(document.querySelector('[data-view="disks"]')).not.toBeNull();
    expect(document.querySelector('[data-view="apps"]')).toBeNull();
  });

  it('应用卡打开右侧抽屉（详情与位置），关闭按钮 / Esc / 点遮罩均可关闭', async () => {
    await renderApp();
    fireEvent.click(screen.getByRole('button', { name: '应用与游戏' }));
    await screen.findByRole('heading', { level: 1, name: '应用与游戏' });

    fireEvent.click(screen.getByRole('button', { name: '查看 微信 详情' }));
    const dialog = await screen.findByRole('dialog', { name: '微信' });
    expect(within(dialog).getByText('WeChat Files · xwechat_files')).toBeTruthy();
    // 抽屉名称/英文名带完整 title；统一中性字形徽章（不再按应用注入 --c 行内色）
    expect(within(dialog).getByText('微信').getAttribute('title')).toBe('微信');
    expect(within(dialog).getByText('WeChat Files · xwechat_files').getAttribute('title')).toBe(
      'WeChat Files · xwechat_files',
    );
    const drawerGlyph = dialog.querySelector('.glyph.d-glyph');
    expect(drawerGlyph?.textContent).toBe('微');
    expect(drawerGlyph?.getAttribute('style')).toBeNull();
    expect(dialog.querySelectorAll('.d-loc')).toHaveLength(3);
    expect(within(dialog).getByText('合并了 3 个位置')).toBeTruthy();
    expect(within(dialog).getByText('38.6')).toBeTruthy();
    expect(within(dialog).getByText('GiB · 应用')).toBeTruthy();
    expect(within(dialog).getByText('C:\\Users\\Alice\\Documents\\WeChat Files')).toBeTruthy();
    expect(within(dialog).getByText('D:\\WeChat Files')).toBeTruthy();
    expect(within(dialog).getByText('E:\\xwechat_files')).toBeTruthy();
    expect(within(dialog).getByText('21.3 GiB')).toBeTruthy();
    expect(within(dialog).getByText('9.80 GiB')).toBeTruthy();
    expect(within(dialog).getByText('7.50 GiB')).toBeTruthy();
    expect(within(dialog).getByText(/只读展示，不会改动任何文件/)).toBeTruthy();
    expect(document.querySelector('.drawer')?.classList.contains('on')).toBe(true);
    expect(document.querySelector('.scrim')?.classList.contains('on')).toBe(true);

    fireEvent.click(within(dialog).getByRole('button', { name: '关闭详情' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(document.querySelector('.drawer')?.getAttribute('aria-hidden')).toBe('true');
    expect(document.querySelector('.scrim')?.classList.contains('on')).toBe(false);

    fireEvent.click(screen.getByRole('button', { name: '查看 原神 详情' }));
    const genshinDialog = await screen.findByRole('dialog', { name: '原神' });
    expect(within(genshinDialog).getByText('GiB · 游戏')).toBeTruthy();
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });

    fireEvent.click(screen.getByRole('button', { name: '查看 QQ 详情' }));
    await screen.findByRole('dialog', { name: 'QQ' });
    const scrim = document.querySelector('.scrim');
    if (scrim === null) throw new Error('缺少抽屉遮罩');
    fireEvent.click(scrim);
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(document.querySelector('.drawer')?.getAttribute('aria-hidden')).toBe('true');
  });

  it('应用卡主行折叠 < 0.01 GiB 残余位置；抽屉仍列出全部位置（含 0.00 GiB 小残余）', async () => {
    const demo = createDemoApi();
    const residualApp = {
      id: 'residual-demo',
      name: '残余测试应用',
      kind: '应用' as const,
      folder_name: 'ResidualApp',
      bytes: Math.round(10 * GIB) + Math.round(GIB * 0.004),
      locations: [
        { drive: 'E:', path: 'E:\\Apps\\Residual', bytes: Math.round(10 * GIB) },
        { drive: 'D', path: 'D:\\Tiny\\Residual', bytes: Math.round(GIB * 0.004) },
      ],
    };
    const api: SpacelumeApi = {
      ...demo,
      async getOverview(): Promise<Overview> {
        return { ...(await demo.getOverview()), apps_count: 1, locations_count: 2 };
      },
      async listApps() {
        return [residualApp];
      },
      async getApp() {
        return residualApp;
      },
    };
    await renderApp(api);
    const card = screen.getByRole('button', { name: '查看 残余测试应用 详情' });
    const summary = within(card).getByText('单盘：E 10.0 GiB');
    // 完整位置 title 仍包含被主行折叠的残余盘（0.00 GiB）
    expect(summary.getAttribute('title')).toBe('全部位置：E: 10.0 GiB · D: 0.00 GiB');
    expect(within(card).queryByText(/0\.00 GiB/)).toBeNull();

    fireEvent.click(card);
    const dialog = await screen.findByRole('dialog', { name: '残余测试应用' });
    expect(within(dialog).getByText('合并了 2 个位置')).toBeTruthy();
    expect(within(dialog).getByText('E:\\Apps\\Residual')).toBeTruthy();
    expect(within(dialog).getByText('D:\\Tiny\\Residual')).toBeTruthy();
    expect(dialog.querySelectorAll('.d-loc')).toHaveLength(2);
    expect(within(dialog).getByText('10.0 GiB')).toBeTruthy();
    expect(within(dialog).getByText('0.00 GiB')).toBeTruthy();
    expect(within(dialog).getByText('E:\\Apps\\Residual').getAttribute('title')).toBe('E:\\Apps\\Residual');
  });

  it('清理名单卡：总览只有一个主按钮「打开清理名单」，点击进入清理名单页；导出按钮在清理页顶部操作行与底栏各一个', async () => {
    await renderApp();
    // 总览不出现导出按钮；清理卡的主按钮是 btn primary
    expect(screen.queryByRole('button', { name: '导出 CSV 名单' })).toBeNull();
    const cleanEntry = document.querySelector('.clean-entry');
    if (!(cleanEntry instanceof HTMLElement)) throw new Error('缺少总览清理名单卡片');
    const openClean = within(cleanEntry).getByRole('button', { name: '打开清理名单' });
    expect(openClean.classList.contains('btn')).toBe(true);
    expect(openClean.classList.contains('primary')).toBe(true);
    expect(cleanEntry.querySelector('.list-tip')?.textContent).toBe('只生成清单，不修改或删除原文件');
    expect(cleanEntry.querySelectorAll('button')).toHaveLength(1);

    fireEvent.click(openClean);
    expect(await screen.findByRole('heading', { level: 1, name: '清理名单' })).toBeTruthy();
    expect(document.querySelectorAll('[data-view="list"] .btn.primary')).toHaveLength(2);
    const exportButtons = screen.getAllByRole('button', { name: '导出 CSV 名单' });
    expect(exportButtons).toHaveLength(2);
    for (const exportButton of exportButtons) {
      expect(exportButton.classList.contains('primary')).toBe(true);
    }
    const cleanView = document.querySelector('[data-view="list"]');
    const topActions = cleanView?.querySelector(':scope > .clean-actions');
    expect(topActions?.querySelector('button.primary')).not.toBeNull();
    expect(topActions?.nextElementSibling?.classList.contains('card')).toBe(true);
    expect(document.querySelectorAll('[data-view="list"] .clean-actions button.primary')).toHaveLength(1);
    expect(document.querySelectorAll('[data-view="list"] .clean-foot button.primary')).toHaveLength(1);
  });

  it('主题切换：默认深色 → 浅色 → 深色，data-theme 生效、toast 提示、localStorage 记忆', async () => {
    const first = await renderApp();
    const root = document.documentElement;
    expect(root.dataset.theme).toBe('dark');
    fireEvent.click(screen.getByRole('button', { name: '切换到浅色主题' }));
    expect(root.dataset.theme).toBe('light');
    expect(screen.getByText('已切换为浅色')).toBeTruthy();
    expect(screen.getByRole('button', { name: '切换到深色主题' })).toBeTruthy();
    await waitFor(() => {
      expect(window.localStorage.getItem('spacelume.theme')).toBe('light');
    });

    first.unmount();
    await renderApp();
    expect(root.dataset.theme).toBe('light');
    expect(screen.getByRole('button', { name: '切换到深色主题' })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '切换到深色主题' }));
    expect(root.dataset.theme).toBe('dark');
    expect(screen.getByText('已切换为深色')).toBeTruthy();
    await waitFor(() => {
      expect(window.localStorage.getItem('spacelume.theme')).toBe('dark');
    });
  });

  it('启动：设置先到即应用主题（不等慢查询），两帧后请求显示主窗口', async () => {
    const demo = createDemoApi();
    const showMainWindow = vi.fn(async (): Promise<void> => undefined);
    const gate: { release: (() => void) | null } = { release: null };
    const slow = new Promise<never[]>((resolve) => {
      gate.release = () => resolve([]);
    });
    const api: SpacelumeApi = {
      ...demo,
      getSettings: vi.fn(async () => ({ ...(await demo.getSettings()), theme: 'light' as const })),
      listCleanCandidates: vi.fn(() => slow),
      showMainWindow,
    };
    render(<App api={api} />);

    // 数据查询仍挂起（加载屏可见），但主题已按设置先行应用为浅色。
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe('light'));
    expect(screen.getByText('正在读取分析结果…')).toBeTruthy();
    // 两帧绘制后请求后端显示主窗口（此时数据仍未返回）。
    await waitFor(() => expect(showMainWindow).toHaveBeenCalledTimes(1));
    expect(document.documentElement.dataset.theme).toBe('light');
    expect(screen.getByText('正在读取分析结果…')).toBeTruthy();

    await act(async () => {
      gate.release?.();
    });
    expect(await screen.findByRole('heading', { level: 1, name: '总览' })).toBeTruthy();
    expect(showMainWindow).toHaveBeenCalledTimes(1);
  });

  it('清理名单：整行勾选、合计、全选/半选与导出调用边界（未选提示、已选传 paths）', async () => {
    const demo = createDemoApi();
    const exportSpy = vi.fn(async (_paths: string[]): Promise<boolean> => true);
    const api: SpacelumeApi = { ...demo, exportCleanList: exportSpy };
    await renderApp(api);
    fireEvent.click(screen.getByRole('button', { name: '清理名单' }));
    await screen.findByRole('heading', { level: 1, name: '清理名单' });

    const summary = () => document.querySelector('.clean-foot .sel')?.textContent;
    const selectAll = screen.getByRole('checkbox', { name: '全选清理项目' });
    expect(summary()).toBe('已选 0 项 · 0.00 GiB');
    expect(selectAll.getAttribute('aria-checked')).toBe('false');

    const exportButtons = () => screen.getAllByRole('button', { name: '导出 CSV 名单' });
    expect(exportButtons()).toHaveLength(2);
    const clickExport = (index: number): void => {
      const button = exportButtons()[index];
      if (!(button instanceof HTMLButtonElement)) throw new Error('缺少导出按钮');
      fireEvent.click(button);
    };
    clickExport(0);
    expect(exportSpy).not.toHaveBeenCalled();
    expect(screen.getByText('先勾选要清理的项目')).toBeTruthy();

    const firstRow = screen.getByRole('checkbox', { name: /C:\\Windows\\Temp/ });
    fireEvent.click(firstRow);
    expect(firstRow.getAttribute('aria-checked')).toBe('true');
    expect(summary()).toBe('已选 1 项 · 2.10 GiB');
    expect(selectAll.getAttribute('aria-checked')).toBe('mixed');
    expect(document.querySelector('.check-indeterminate')).toBeTruthy();

    clickExport(1);
    await waitFor(() => {
      expect(exportSpy).toHaveBeenCalledTimes(1);
    });
    expect(exportSpy).toHaveBeenCalledWith(['C:\\Windows\\Temp']);
    expect(await screen.findByText('已导出 1 项')).toBeTruthy();
    await waitFor(() => {
      expect(exportButtons().every((button) => !button.hasAttribute('disabled'))).toBe(true);
    });
    // 顶部按钮走同一导出回调，长列表无需滚到底部。
    clickExport(0);
    await waitFor(() => {
      expect(exportSpy).toHaveBeenCalledTimes(2);
    });
    expect(exportSpy).toHaveBeenLastCalledWith(['C:\\Windows\\Temp']);

    fireEvent.click(selectAll);
    expect(selectAll.getAttribute('aria-checked')).toBe('true');
    expect(summary()).toBe('已选 5 项 · 20.3 GiB');
    expect(document.querySelectorAll('.clean-item[aria-checked="true"]')).toHaveLength(5);
    expect(document.querySelector('.check-indeterminate')).toBeNull();

    fireEvent.click(selectAll);
    expect(selectAll.getAttribute('aria-checked')).toBe('false');
    expect(summary()).toBe('已选 0 项 · 0.00 GiB');
    expect(document.querySelectorAll('.clean-item[aria-checked="true"]')).toHaveLength(0);
  });

  it('重新扫描（示例模式）只提示不执行；首次读取失败展示错误态与重新扫描入口', async () => {
    const first = await renderApp();
    fireEvent.click(screen.getByRole('button', { name: '重新扫描' }));
    expect(await screen.findByText('示例模式：不执行真实磁盘扫描')).toBeTruthy();
    first.unmount();

    const demo = createDemoApi();
    const api: SpacelumeApi = {
      ...demo,
      async getOverview(): Promise<Overview> {
        throw new Error('尚未扫描');
      },
    };
    render(<App api={api} />);
    expect(await screen.findByText('暂时无法读取分析结果')).toBeTruthy();
    expect(screen.getByText('尚未扫描')).toBeTruthy();
    expect(screen.getByRole('button', { name: '重新扫描' })).toBeTruthy();
  });

  it('Tauri 模式：自动首轮 rescan(false)；状态徽章显示扫描进度/失败原因，done 后刷新数据并回落时间戳', async () => {
    const demo = createDemoApi();
    let handlers: Parameters<SpacelumeApi['subscribeScan']>[0] | null = null;
    const rescan = vi.fn(async (_full?: boolean): Promise<void> => {});
    // 首次读库与扫描完成后的刷新返回不同的 scanned_at，验证徽章随新时间戳更新（用本地时间构造 ISO，不依赖真实日期）
    const scannedFirst = new Date(2026, 11, 29, 9, 5).toISOString();
    const scannedSecond = new Date(2026, 11, 29, 10, 15).toISOString();
    let overviewCalls = 0;
    const getOverview = vi.fn(async (): Promise<Overview> => {
      overviewCalls += 1;
      const base = await demo.getOverview();
      return { ...base, scanned_at: overviewCalls === 1 ? scannedFirst : scannedSecond };
    });
    const api: SpacelumeApi = {
      ...demo,
      mode: 'tauri',
      getOverview,
      rescan,
      async subscribeScan(h): Promise<() => void> {
        handlers = h;
        return () => {
          handlers = null;
        };
      },
    };
    await renderApp(api);
    await waitFor(() => {
      expect(rescan).toHaveBeenCalledTimes(1);
    });
    expect(rescan).toHaveBeenCalledWith(false);
    expect(getOverview).toHaveBeenCalledTimes(1);

    // 订阅成功即进入扫描中：徽章「扫描中 · 准备中…」，重新扫描按钮变为「正在刷新…」且禁用
    const badge = () => document.querySelector('.scan-badge');
    expect(badge()?.getAttribute('aria-live')).toBe('polite');
    expect(await screen.findByText('扫描中 · 准备中…')).toBeTruthy();
    expect(badge()?.getAttribute('title')).toBe('正在准备扫描');
    expect(badge()?.getAttribute('data-state')).toBe('scanning');
    const refreshing = screen.getByRole('button', { name: '正在刷新…' });
    expect(refreshing.hasAttribute('disabled')).toBe(true);
    expect(refreshing.getAttribute('title')).toBe('正在刷新…');
    expect(screen.queryByRole('button', { name: '重新扫描' })).toBeNull();
    expect(document.querySelectorAll('.global-topbar')).toHaveLength(1);
    expect(document.querySelectorAll('h1')).toHaveLength(1);

    // 扫描中进度事件：活动盘 C: 已发现 177,662 个文件（千分位 + 盘符规范化）
    act(() => {
      handlers?.onProgress({ drive: 'C:', state: 'scanning', files_seen: 177662, bytes_seen: 1024 });
    });
    expect(await screen.findByText('扫描中 · C: 177,662 个文件')).toBeTruthy();
    expect(badge()?.getAttribute('title')).toContain('C: 扫描中 · 已发现 177,662 个文件');

    // 失败盘的失败原因汇总进 title；主行仍聚焦活动盘
    act(() => {
      handlers?.onProgress({ drive: 'D:', state: 'failed', files_seen: 0, bytes_seen: 0, error: '拒绝访问' });
    });
    expect(badge()?.getAttribute('title')).toContain('D: 失败：拒绝访问（已发现 0 个文件）');
    expect(screen.getByText('扫描中 · C: 177,662 个文件')).toBeTruthy();

    // done：停止扫描 → 刷新数据 → 自动回落为「更新于 …」时间戳，按钮恢复「重新扫描」可点
    act(() => {
      handlers?.onDone({ elapsed_ms: 12, scanned: 5, failed: [] });
    });
    await waitFor(() => {
      expect(getOverview).toHaveBeenCalledTimes(2);
    });
    expect(await screen.findByText('扫描完成')).toBeTruthy();
    await waitFor(() => {
      expect(badge()?.getAttribute('data-state')).toBe('updated');
      expect(badge()?.textContent).toMatch(/^更新于 (?:\d{2}-\d{2} )?\d{2}:\d{2}$/);
    });
    // 回落的是刷新后的新 scanned_at（本地时区完整日期时间）
    const refreshedAt = new Date(scannedSecond);
    const pad = (value: number): string => String(value).padStart(2, '0');
    const refreshedTitle = `更新于 ${refreshedAt.getFullYear()}-${pad(refreshedAt.getMonth() + 1)}-${pad(refreshedAt.getDate())} ${pad(refreshedAt.getHours())}:${pad(refreshedAt.getMinutes())}`;
    expect(badge()?.getAttribute('title')).toBe(refreshedTitle);
    expect(screen.queryByText('扫描中 · C: 177,662 个文件')).toBeNull();
    expect(screen.queryByText('扫描中 · 准备中…')).toBeNull();
    const rescanButton = screen.getByRole('button', { name: '重新扫描' });
    expect(rescanButton.hasAttribute('disabled')).toBe(false);
    expect(rescanButton.getAttribute('title')).toBe('重新扫描');
  });

  it('纯浏览器：不渲染 WindowControls、不设 Tauri 运行时根属性；拖拽区覆盖顶部留白与品牌行且按钮/搜索框/遮罩都没有', async () => {
    await renderApp();
    const root = document.documentElement;
    expect(screen.queryByRole('group', { name: '窗口控制' })).toBeNull();
    expect(document.querySelector('.window-controls')).toBeNull();
    expect(document.querySelectorAll('.win-btn')).toHaveLength(0);
    expect(root.dataset.tauriRuntime).toBeUndefined();
    expect(root.dataset.windowFocused).toBeUndefined();
    expect(root.dataset.windowMaximized).toBeUndefined();

    // 拖拽区：顶栏 header（self-only）/ .drag-spacer、侧栏 aside（self-only）/ .side-drag / 品牌行 .brand（deep）、
    // 主区顶部独立拖拽条 .main-top-drag（24px 留白；main/.main-scroll 均不能带属性，避免抢占右侧滚动条拖动）。
    const dragRegions = Array.from(document.querySelectorAll('[data-tauri-drag-region]'));
    expect(dragRegions.length).toBeGreaterThanOrEqual(6);
    for (const region of dragRegions) {
      expect(region.matches('header.global-topbar, .drag-spacer, aside.side, .side-drag, .brand, .main-top-drag')).toBe(
        true,
      );
    }
    const topbar = document.querySelector('header.global-topbar');
    if (!(topbar instanceof HTMLElement)) throw new Error('缺少全局顶栏');
    // React 把 JSX 布尔 data 属性渲染为 "true"；Tauri drag.js 对 "" 与 "true" 一视同仁（仅直接命中自身）。
    expect(topbar.getAttribute('data-tauri-drag-region')).toBe('true');
    const spacer = topbar.querySelector(':scope > .drag-spacer');
    expect(spacer?.getAttribute('data-tauri-drag-region')).toBe('true');
    expect(spacer?.getAttribute('aria-hidden')).toBe('true');
    const side = document.querySelector('aside.side');
    expect(side?.getAttribute('data-tauri-drag-region')).toBe('true');
    expect(side?.querySelector(':scope > .side-drag')?.getAttribute('data-tauri-drag-region')).toBe('true');
    // 侧栏顶部品牌区（Logo/名称及周围留白）用 deep 让非可点击后代也能拖拽；导航按钮仍是 clickable，drag.js 会阻断。
    const brand = side?.querySelector(':scope > .brand');
    expect(brand?.getAttribute('data-tauri-drag-region')).toBe('deep');
    expect(brand?.querySelector('button, a, input, select, textarea, label, [role="button"]')).toBeNull();
    // 主区拖拽只由不滚动的 .main-top-drag 承接；main 自身与滚动容器 .main-scroll 都不能带属性。
    const main = document.querySelector('main.main');
    const topDrag = main?.querySelector(':scope > .main-top-drag');
    const scroll = main?.querySelector(':scope > .main-scroll');
    expect(main?.hasAttribute('data-tauri-drag-region')).toBe(false);
    expect(scroll?.hasAttribute('data-tauri-drag-region')).toBe(false);
    expect(scroll?.contains(topbar)).toBe(true);
    expect(topDrag?.getAttribute('data-tauri-drag-region')).toBe('true');
    expect(topDrag?.getAttribute('aria-hidden')).toBe('true');
    expect(topDrag?.nextElementSibling).toBe(scroll);
    // 顶栏保持 self-only（不能 deep：壁纸面板/状态徽章等后代不能被误判为拖拽区）。
    expect(topbar.getAttribute('data-tauri-drag-region')).toBe('true');

    // 可交互元素与玻璃收边遮罩一律不带拖拽属性（按钮/输入框/搜索框包裹/壁纸面板）。
    const interactive = document.querySelectorAll(
      '.search, .search *, .global-topbar button, .global-topbar .wall-panel, .side button, .window-frame',
    );
    expect(interactive.length).toBeGreaterThan(0);
    for (const node of interactive) {
      expect(node.hasAttribute('data-tauri-drag-region')).toBe(false);
    }

    // 玻璃收边遮罩在 App 最外层（不属于 .app / 布局流），aria-hidden，不占位也不拦截点击（样式由 styles.test.ts 守卫）。
    const frames = document.querySelectorAll('.window-frame');
    expect(frames).toHaveLength(1);
    expect(frames[0]?.getAttribute('aria-hidden')).toBe('true');
    expect(frames[0]?.closest('.app')).toBeNull();
    expect(frames[0]?.hasAttribute('data-tauri-drag-region')).toBe(false);
  });

  it('Tauri 环境：渲染 WindowControls（3 按钮）、顶部操作仍独立；焦点/最大化根 dataset 生效并可点击', async () => {
    windowApiMocks.windowApi.minimize.mockReset();
    windowApiMocks.windowApi.toggleMaximize.mockReset();
    windowApiMocks.windowApi.close.mockReset();
    windowApiMocks.windowApi.isMaximized.mockReset();
    windowApiMocks.windowApi.onResized.mockReset();
    windowApiMocks.windowApi.minimize.mockResolvedValue(undefined);
    windowApiMocks.windowApi.toggleMaximize.mockResolvedValue(undefined);
    windowApiMocks.windowApi.close.mockResolvedValue(undefined);
    windowApiMocks.windowApi.isMaximized.mockResolvedValue(false);
    windowApiMocks.windowApi.onResized.mockResolvedValue(() => {});
    vi.stubGlobal('__TAURI_INTERNALS__', {});
    const demo = createDemoApi();
    await renderApp(demo);
    const root = document.documentElement;
    await waitFor(() => {
      expect(root.dataset.tauriRuntime).toBe('true');
      expect(root.dataset.windowMaximized).toBe('false');
    });
    expect(root.dataset.windowFocused).toBe('true');

    const controls = document.querySelector('.window-controls');
    if (!(controls instanceof HTMLElement)) throw new Error('缺少窗口控制按钮组');
    expect(
      within(controls)
        .getAllByRole('button')
        .map((button) => button.getAttribute('aria-label')),
    ).toEqual(['最小化', '最大化', '关闭']);
    // 控制组不属于顶栏 DOM 流（固定右上角），不在拖拽区里，自身也不带拖拽属性。
    const topbar = document.querySelector('header.global-topbar');
    if (!(topbar instanceof HTMLElement)) throw new Error('缺少全局顶栏');
    expect(topbar.contains(controls)).toBe(false);
    expect(controls.closest('[data-tauri-drag-region]')).toBeNull();
    expect(controls.querySelectorAll('[data-tauri-drag-region]')).toHaveLength(0);
    // 顶栏原有操作不被吞：搜索框/重新扫描/主题/壁纸按钮均保持独立且无拖拽属性。
    const search = within(topbar).getByRole('textbox', { name: '搜索应用或游戏' });
    expect(search.hasAttribute('data-tauri-drag-region')).toBe(false);
    for (const name of ['重新扫描', '切换到浅色主题', '壁纸']) {
      const button = within(topbar).getByRole('button', { name });
      expect(button.hasAttribute('data-tauri-drag-region')).toBe(false);
    }
    // 点击控制按钮只调用窗口 API，不影响顶栏/数据层。
    fireEvent.click(within(controls).getByRole('button', { name: '最小化' }));
    expect(windowApiMocks.windowApi.minimize).toHaveBeenCalledTimes(1);
    // DOM window 焦点事件切换根 dataset（写样式在 styles.test.ts 守卫）。
    fireEvent(window, new Event('blur'));
    expect(root.dataset.windowFocused).toBe('false');
    fireEvent(window, new Event('focus'));
    expect(root.dataset.windowFocused).toBe('true');
    // 卸载由 afterEach 的 cleanup 触发：根属性被 WindowControls 清理。
  });
});

describe('壁纸面板与回退逻辑', () => {
  it('打开面板 → 点选 → 预加载完成才替换 --wall（不白屏）；纯色；加载失败保留当前', async () => {
    vi.stubGlobal('Image', MockImage);
    await renderApp();
    const root = document.documentElement;
    expect(root.style.getPropertyValue('--wall')).toContain('/wallpapers/star-city.jpg');
    expect(root.style.getPropertyValue('--wall-pos')).toBe('50% 42%');

    fireEvent.click(screen.getByRole('button', { name: '壁纸' }));
    const panel = screen.getByRole('dialog', { name: '壁纸' });
    expect(within(panel).getByRole('button', { name: '星空之城 4K' }).getAttribute('aria-pressed')).toBe('true');
    for (const name of ['Sunset Cityscape', '你的名字', 'Walk in the rain', '纯色背景']) {
      expect(within(panel).getByRole('button', { name }).getAttribute('aria-pressed')).toBe('false');
    }
    expect(within(panel).getByRole('button', { name: '选择本地图片…' })).toBeTruthy();

    fireEvent.click(within(panel).getByRole('button', { name: '你的名字' }));
    const pending = MockImage.latest();
    if (pending === undefined) throw new Error('点选壁纸后应发起 new Image() 预加载');
    expect(pending.src).toBe('/wallpapers/your-name.jpg');
    // onload 之前仍保留当前壁纸
    expect(root.style.getPropertyValue('--wall')).toContain('/wallpapers/star-city.jpg');

    completeLatestImage('load');
    await waitFor(() => {
      expect(root.style.getPropertyValue('--wall')).toContain('/wallpapers/your-name.jpg');
    });
    expect(root.style.getPropertyValue('--wall-pos')).toBe('50% 35%');
    expect(screen.getByText('壁纸：你的名字')).toBeTruthy();
    expect(within(panel).getByRole('button', { name: '你的名字' }).getAttribute('aria-pressed')).toBe('true');
    await waitFor(() => {
      expect(window.localStorage.getItem('spacelume.wallpaper')).toBe('builtin:your-name.jpg');
    });

    // 纯色：直接写入 none + 50% 50%，不需要预加载
    fireEvent.click(within(panel).getByRole('button', { name: '纯色背景' }));
    await waitFor(() => {
      expect(root.style.getPropertyValue('--wall')).toBe('none');
    });
    expect(root.style.getPropertyValue('--wall-pos')).toBe('50% 50%');
    expect(screen.getByText('壁纸：纯色背景')).toBeTruthy();

    // 加载失败：保留当前背景（纯色），不把 --wall 换坏
    fireEvent.click(within(panel).getByRole('button', { name: 'Walk in the rain' }));
    const failing = MockImage.latest();
    if (failing === undefined) throw new Error('点选壁纸后应发起预加载');
    expect(failing.src).toBe('/wallpapers/walk-in-rain.jpg');
    completeLatestImage('error');
    await waitFor(() => {
      expect(screen.getByText('壁纸加载失败')).toBeTruthy();
    });
    expect(root.style.getPropertyValue('--wall')).toBe('none');
    expect(within(panel).getByRole('button', { name: '纯色背景' }).getAttribute('aria-pressed')).toBe('true');

    // Esc 关闭面板
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: '壁纸' })).toBeNull();
    });
  });

  it('初始化以 list_wallpapers().current 为准（不用 settings.wallpaper 设背景）；失效 current 回退默认', async () => {
    const demo = createDemoApi();
    const items = demoWallpapers();

    const invalidCurrentApi: SpacelumeApi = {
      ...demo,
      async getSettings() {
        return {
          theme: 'dark',
          wallpaper: 'user:deleted.png',
          window: { width: 1500, height: 940 },
        };
      },
      async listWallpapers(): Promise<WallpaperList> {
        return { items, current: 'user:deleted.png' };
      },
    };
    const first = await renderApp(invalidCurrentApi);
    const root = document.documentElement;
    expect(root.style.getPropertyValue('--wall')).toContain('/wallpapers/star-city.jpg');
    fireEvent.click(screen.getByRole('button', { name: '壁纸' }));
    expect(screen.getByRole('button', { name: '星空之城 4K' }).getAttribute('aria-pressed')).toBe('true');
    first.unmount();

    // settings.wallpaper 是默认，但 list.current 是「你的名字」：必须以后者为准
    vi.stubGlobal('Image', MockImage);
    const currentApi: SpacelumeApi = {
      ...demo,
      async getSettings() {
        return {
          theme: 'dark',
          wallpaper: 'builtin:star-city.jpg',
          window: { width: 1500, height: 940 },
        };
      },
      async listWallpapers(): Promise<WallpaperList> {
        return { items, current: 'builtin:your-name.jpg' };
      },
    };
    await renderApp(currentApi);
    const pending = MockImage.latest();
    if (pending === undefined) throw new Error('非默认当前壁纸应走预加载');
    expect(pending.src).toBe('/wallpapers/your-name.jpg');
    completeLatestImage('load');
    await waitFor(() => {
      expect(root.style.getPropertyValue('--wall')).toContain('/wallpapers/your-name.jpg');
    });
    fireEvent.click(screen.getByRole('button', { name: '壁纸' }));
    expect(screen.getByRole('button', { name: '你的名字' }).getAttribute('aria-pressed')).toBe('true');
  });

  it('当前用户壁纸加载失败 → 回退默认 builtin:star-city.jpg 并提示', async () => {
    vi.stubGlobal('Image', MockImage);
    const demo = createDemoApi();
    const base = demoWallpapers();
    const userWallpaper: WallpaperItem = {
      id: 'user:mine.png',
      name: 'mine',
      kind: 'user',
      path: 'C:\\Users\\Alice\\AppData\\Local\\Spacelume\\wallpapers\\mine.png',
      url: 'asset://localhost/mine.png',
    };
    const items: WallpaperItem[] = [
      ...base.filter((item) => item.kind !== 'solid'),
      userWallpaper,
      ...base.filter((item) => item.kind === 'solid'),
    ];
    const api: SpacelumeApi = {
      ...demo,
      async listWallpapers(): Promise<WallpaperList> {
        return { items, current: 'user:mine.png' };
      },
    };
    await renderApp(api);
    const pending = MockImage.latest();
    if (pending === undefined) throw new Error('用户壁纸应走预加载');
    expect(pending.src).toBe('asset://localhost/mine.png');
    completeLatestImage('error');
    await waitFor(() => {
      expect(document.documentElement.style.getPropertyValue('--wall')).toContain('/wallpapers/star-city.jpg');
    });
    expect(screen.getByText('当前壁纸不可用，已恢复默认壁纸')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: '壁纸' }));
    expect(screen.getByRole('button', { name: '星空之城 4K' }).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByRole('button', { name: 'mine' }).getAttribute('aria-pressed')).toBe('false');
  });

  it('纯浏览器选本地图片：演示模式下触发文件输入并做会话内预览（不支持的格式提示）', async () => {
    vi.stubGlobal('Image', MockImage);
    const createObjectURL = vi.fn((_file: Blob): string => 'blob:local-wallpaper');
    const revokeObjectURL = vi.fn((_url: string): void => {});
    vi.stubGlobal('URL', { createObjectURL, revokeObjectURL });
    await renderApp();
    fireEvent.click(screen.getByRole('button', { name: '壁纸' }));
    const panel = screen.getByRole('dialog', { name: '壁纸' });
    const input = within(panel).getByLabelText('选择本地壁纸图片') as HTMLInputElement;

    const avif = new File(['x'], 'photo.avif', { type: 'image/avif' });
    fireEvent.change(input, { target: { files: [avif] } });
    expect(await screen.findByText('不支持该格式（支持 JPG/PNG/WebP/BMP/GIF）')).toBeTruthy();
    expect(createObjectURL).not.toHaveBeenCalled();

    const png = new File(['x'], '我的壁纸.PNG', { type: 'image/png' });
    fireEvent.change(input, { target: { files: [png] } });
    expect(createObjectURL).toHaveBeenCalledTimes(1);
    const pending = MockImage.latest();
    if (pending === undefined) throw new Error('本地图片应走预加载');
    expect(pending.src).toBe('blob:local-wallpaper');
    completeLatestImage('load');
    await waitFor(() => {
      expect(document.documentElement.style.getPropertyValue('--wall')).toContain('blob:local-wallpaper');
    });
    expect(screen.getByText('壁纸：我的壁纸')).toBeTruthy();
    expect(within(panel).getByRole('button', { name: '我的壁纸' }).getAttribute('aria-pressed')).toBe('true');
  });
});
