import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import {
  createDemoApi,
  type HistoryChange,
  type HistoryDays,
  type HistoryPoint,
  type HistoryReport,
  type SpacelumeApi,
} from '../lib/data';
import { HistoryView } from './History';

const GIB = 1024 ** 3;
const NOW = 1_798_632_000;
const DAY = 86_400;

function g(gib: number): number {
  return Math.round(gib * GIB);
}

function point(id: number, capturedAt: number, totalGiB: number): HistoryPoint {
  return {
    id,
    day: new Date(capturedAt * 1000).toISOString().slice(0, 10),
    captured_at: capturedAt,
    total_bytes: g(totalGiB),
  };
}

function change(key: string, name: string, latestGiB: number, baselineGiB: number): HistoryChange {
  const latest = g(latestGiB);
  const baseline = g(baselineGiB);
  return { key, name, latest_bytes: latest, baseline_bytes: baseline, delta_bytes: latest - baseline };
}

function sortChanges(list: HistoryChange[]): HistoryChange[] {
  return [...list].sort((a, b) => {
    if (a.delta_bytes !== b.delta_bytes) return b.delta_bytes - a.delta_bytes;
    if (a.name !== b.name) return a.name < b.name ? -1 : 1;
    if (a.key !== b.key) return a.key < b.key ? -1 : 1;
    return 0;
  });
}

/** 固定示例报告：30 天合计 +40 GiB，7 天基线为 7 天前的点（合计 +15 GiB）。 */
function sampleReport(days: HistoryDays = 30): HistoryReport {
  const points = [
    point(1, NOW - 30 * DAY, 390),
    point(2, NOW - 14 * DAY, 400),
    point(3, NOW - 7 * DAY, 415),
    point(4, NOW, 430),
  ];
  const latest = points[3];
  const baseline = days === 7 ? points[2] : points[0];
  if (latest === undefined || baseline === undefined) throw new Error('缺少示例快照点');
  const factor = days === 7 ? 0.7 : 1;
  const scaled = (key: string, name: string, latestGiB: number, deltaGiB: number): HistoryChange =>
    change(key, name, latestGiB, latestGiB - deltaGiB * factor);
  const categories = sortChanges([
    scaled('视频', '视频', 200, 50),
    scaled('文档', '文档', 100, 20),
    scaled('游戏', '游戏', 80, -20),
    scaled('其他已用', '其他已用', 50, -10),
  ]);
  const directories = sortChanges([change('g:\\data', 'G:\\data', 110, 100), change('e:\\old', 'E:\\old', 40, 60)]);
  const apps = sortChanges([change('steam:730', 'Counter-Strike 2', 50, 45), change('app:edit', '演示剪辑', 10, 12)]);
  return { days, latest, baseline, points, categories, directories, apps };
}

function emptyReport(days: HistoryDays = 30): HistoryReport {
  return { days, latest: null, baseline: null, points: [], categories: [], directories: [], apps: [] };
}

function apiWith(getHistory: (days: HistoryDays) => Promise<HistoryReport>): SpacelumeApi {
  return { ...createDemoApi(), getHistory };
}

function renderView(api: SpacelumeApi, refreshKey?: string) {
  return render(<HistoryView api={api} refreshKey={refreshKey} />);
}

function region(label: string): HTMLElement {
  const found = document.querySelector(`section.hist-col[aria-label="${label}"]`);
  if (!(found instanceof HTMLElement)) throw new Error(`找不到分栏：${label}`);
  return found;
}

function rowTexts(container: HTMLElement): string[] {
  return within(container)
    .getAllByRole('listitem')
    .map((item) => item.textContent ?? '');
}

describe('变化页（使用历史）', () => {
  it('初始显示加载占位与 0 份快照，加载完成后显示 4 份快照、对比条、说明与默认 30 天分类增减', async () => {
    let release: (report: HistoryReport) => void = () => undefined;
    const getHistory = vi.fn(
      (_days: HistoryDays) =>
        new Promise<HistoryReport>((resolve) => {
          release = resolve;
        }),
    );
    renderView(apiWith(getHistory));
    expect(screen.getByRole('heading', { level: 1, name: '变化' })).toBeTruthy();
    expect(screen.getByText('空间随时间的变化 · 对比分类、一级目录与应用的占用增减')).toBeTruthy();
    expect(screen.getByText('正在读取历史变化…')).toBeTruthy();
    expect(screen.getByText('已记录 0 份快照')).toBeTruthy();
    expect(getHistory).toHaveBeenCalledTimes(1);
    expect(getHistory).toHaveBeenCalledWith(30);

    await act(async () => {
      release(sampleReport(30));
      await Promise.resolve();
    });
    expect(screen.queryByText('正在读取历史变化…')).toBeNull();
    expect(screen.getByText('已记录 4 份快照')).toBeTruthy();

    const rangeGroup = screen.getByRole('group', { name: '时间范围' });
    const rangeButtons = within(rangeGroup).getAllByRole('button');
    expect(rangeButtons.map((item) => item.textContent)).toEqual(['近 7 天', '近 30 天', '近 90 天']);
    expect(within(rangeGroup).getByRole('button', { name: '近 30 天' }).getAttribute('aria-pressed')).toBe('true');
    expect(within(rangeGroup).getByRole('button', { name: '近 7 天' }).getAttribute('aria-pressed')).toBe('false');
    expect(within(rangeGroup).getByRole('button', { name: '近 90 天' }).getAttribute('aria-pressed')).toBe('false');

    expect(screen.getByText('对比基线')).toBeTruthy();
    expect(screen.getByText('最新')).toBeTruthy();
    expect(screen.getByText('→').getAttribute('aria-hidden')).toBe('true');
    const total = screen.getByTitle('基线 390 GiB → 最新 430 GiB，变化 +40 GiB');
    expect(total.textContent).toContain('合计 +40 GiB');
    expect(total.textContent).toContain('合计');
    expect(screen.getByText('历史按记录当时的分类口径保存；之后手动改分类不会回改旧快照。')).toBeTruthy();

    // 本地时区的基线/最新时间：按与组件相同口径计算期望文本。
    const moment = (sec: number): string => {
      const date = new Date(sec * 1000);
      const pad = (value: number): string => String(value).padStart(2, '0');
      return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
    };
    expect(screen.getByText(moment(NOW - 30 * DAY))).toBeTruthy();
    expect(screen.getByText(moment(NOW))).toBeTruthy();

    const tabs = screen.getByRole('group', { name: '查看维度' });
    expect(
      within(tabs)
        .getAllByRole('button')
        .map((item) => item.textContent),
    ).toEqual(['分类', '一级目录', '应用']);
    expect(within(tabs).getByRole('button', { name: '分类' }).getAttribute('aria-pressed')).toBe('true');
    expect(within(tabs).getByRole('button', { name: '一级目录' }).getAttribute('aria-pressed')).toBe('false');

    const growth = region('增长');
    expect(within(growth).getByRole('heading', { level: 3, name: '增长' })).toBeTruthy();
    expect(within(growth).getByText('2 项')).toBeTruthy();
    const growthRows = within(growth).getAllByRole('listitem');
    expect(growthRows).toHaveLength(2);
    expect(growthRows[0]?.textContent).toContain('视频');
    expect(growthRows[0]?.textContent).toContain('+50 GiB');
    expect(growthRows[0]?.textContent).toContain('最新 200 GiB · 基线 150 GiB');
    expect(growthRows[0]?.getAttribute('title')).toContain('基线 150 GiB → 最新 200 GiB');
    expect(growthRows[0]?.querySelector('.hist-delta')?.className).toBe('hist-delta up');
    expect(growthRows[0]?.querySelector('.hist-name')?.getAttribute('title')).toBe('视频');
    expect(growthRows[1]?.textContent).toContain('文档');
    expect(growthRows[1]?.textContent).toContain('+20 GiB');

    const shrink = region('减少');
    expect(within(shrink).getByRole('heading', { level: 3, name: '减少' })).toBeTruthy();
    expect(within(shrink).getByText('2 项')).toBeTruthy();
    const shrinkRows = within(shrink).getAllByRole('listitem');
    expect(shrinkRows).toHaveLength(2);
    expect(shrinkRows[0]?.textContent).toContain('游戏');
    expect(shrinkRows[0]?.textContent).toContain('-20 GiB');
    expect(shrinkRows[0]?.querySelector('.hist-delta')?.className).toBe('hist-delta down');
    expect(shrinkRows[1]?.textContent).toContain('其他已用');
    expect(shrinkRows[1]?.textContent).toContain('-10 GiB');
  });

  it('切换一级目录与应用维度；切换时间窗口重新请求并保留当前维度', async () => {
    const getHistory = vi.fn(async (days: HistoryDays): Promise<HistoryReport> => sampleReport(days));
    renderView(apiWith(getHistory));
    await screen.findByText('视频');

    fireEvent.click(screen.getByRole('button', { name: '一级目录' }));
    expect(screen.getByRole('button', { name: '一级目录' }).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByRole('button', { name: '分类' }).getAttribute('aria-pressed')).toBe('false');
    const dirGrowth = region('增长');
    expect(rowTexts(dirGrowth)).toHaveLength(1);
    expect(rowTexts(dirGrowth)[0]).toContain('G:\\data');
    expect(rowTexts(dirGrowth)[0]).toContain('+10 GiB');
    expect(rowTexts(dirGrowth)[0]).toContain('最新 110 GiB · 基线 100 GiB');
    const dirShrink = region('减少');
    expect(rowTexts(dirShrink)).toHaveLength(1);
    expect(rowTexts(dirShrink)[0]).toContain('E:\\old');
    expect(rowTexts(dirShrink)[0]).toContain('-20 GiB');
    expect(screen.queryByText('视频')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: '应用' }));
    expect(screen.getByRole('button', { name: '应用' }).getAttribute('aria-pressed')).toBe('true');
    const appGrowth = region('增长');
    expect(rowTexts(appGrowth)[0]).toContain('Counter-Strike 2');
    expect(rowTexts(appGrowth)[0]).toContain('+5 GiB');
    expect(rowTexts(region('减少'))[0]).toContain('演示剪辑');
    expect(rowTexts(region('减少'))[0]).toContain('-2 GiB');

    fireEvent.click(screen.getByRole('button', { name: '近 7 天' }));
    await waitFor(() => expect(getHistory).toHaveBeenLastCalledWith(7));
    expect(screen.getByRole('button', { name: '近 7 天' }).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByRole('button', { name: '近 30 天' }).getAttribute('aria-pressed')).toBe('false');
    expect(screen.getByRole('button', { name: '应用' }).getAttribute('aria-pressed')).toBe('true');
    expect(await screen.findByTitle('基线 415 GiB → 最新 430 GiB，变化 +15 GiB')).toBeTruthy();
    expect(screen.getByText('已记录 4 份快照')).toBeTruthy();
    expect(rowTexts(region('增长'))[0]).toContain('Counter-Strike 2');

    fireEvent.click(screen.getByRole('button', { name: '近 90 天' }));
    await waitFor(() => expect(getHistory).toHaveBeenLastCalledWith(90));
    expect(getHistory).toHaveBeenCalledTimes(3);
    expect(getHistory.mock.calls.map((call) => call[0])).toEqual([30, 7, 90]);
    expect(screen.getByRole('button', { name: '近 90 天' }).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByRole('button', { name: '应用' }).getAttribute('aria-pressed')).toBe('true');
    expect(await screen.findByTitle('基线 390 GiB → 最新 430 GiB，变化 +40 GiB')).toBeTruthy();
  });

  it('空态：没有任何历史快照时提示完成一次扫描后记下第一份基线', async () => {
    const getHistory = vi.fn(async (days: HistoryDays): Promise<HistoryReport> => emptyReport(days));
    renderView(apiWith(getHistory));
    expect(await screen.findByText('还没有历史快照：完成一次扫描后会自动记下第一份基线。')).toBeTruthy();
    expect(screen.getByText('已记录 0 份快照')).toBeTruthy();
    expect(screen.queryByRole('group', { name: '查看维度' })).toBeNull();
    expect(document.querySelector('section.hist-col')).toBeNull();
    expect(screen.getByRole('button', { name: '近 30 天' }).getAttribute('aria-pressed')).toBe('true');
  });

  it('单份快照：显示最新快照即基线与先记下基线提示，不渲染增减分栏', async () => {
    const only = point(1, NOW, 390);
    const report: HistoryReport = {
      days: 30,
      latest: only,
      baseline: only,
      points: [only],
      categories: [change('视频', '视频', 200, 200), change('文档', '文档', 100, 100)],
      directories: [],
      apps: [],
    };
    const getHistory = vi.fn(async (): Promise<HistoryReport> => report);
    renderView(apiWith(getHistory));
    expect(await screen.findByText('最新快照即基线')).toBeTruthy();
    expect(screen.getByText('已记录 1 份快照')).toBeTruthy();
    expect(screen.getByText('目前只有 1 份快照，先记下基线：之后扫描数据有变化时再来看。')).toBeTruthy();
    expect(screen.getByRole('group', { name: '查看维度' })).toBeTruthy();
    expect(document.querySelector('section.hist-col')).toBeNull();
    expect(screen.queryByRole('heading', { level: 3, name: '增长' })).toBeNull();
    expect(screen.getByText('历史按记录当时的分类口径保存；之后手动改分类不会回改旧快照。')).toBeTruthy();
  });

  it('多份快照但当前维度无增减：提示还没有可比较的增减', async () => {
    const baseline = point(1, NOW - 30 * DAY, 390);
    const latest = point(2, NOW, 390);
    const report: HistoryReport = {
      days: 30,
      latest,
      baseline,
      points: [baseline, latest],
      categories: [change('视频', '视频', 200, 200), change('文档', '文档', 100, 100)],
      directories: [],
      apps: [],
    };
    const getHistory = vi.fn(async (): Promise<HistoryReport> => report);
    renderView(apiWith(getHistory));
    expect(await screen.findByText('目前只有 2 份快照，还没有可比较的增减：之后扫描数据有变化时再来看。')).toBeTruthy();
    expect(screen.getByTitle('基线 390 GiB → 最新 390 GiB，变化 0 B').textContent).toContain('合计 0 B');
    expect(document.querySelector('section.hist-col')).toBeNull();
    // 切到没有数据的维度也给出同一提示（而非空白）。
    fireEvent.click(screen.getByRole('button', { name: '应用' }));
    expect(screen.getByText('目前只有 2 份快照，还没有可比较的增减：之后扫描数据有变化时再来看。')).toBeTruthy();
  });

  it('每列最多展示 8 项：计数为全部正/负变化项数，增长降序、减少按减少幅度从大到小', async () => {
    const baseline = point(1, NOW - 30 * DAY, 2000);
    const latest = point(2, NOW, 2000);
    const changes: HistoryChange[] = [];
    for (let index = 1; index <= 10; index += 1) {
      changes.push(change(`up-${index}`, `增${index}`, 100 + index, 100));
      changes.push(change(`down-${index}`, `减${index}`, 100, 100 + index));
    }
    const report: HistoryReport = {
      days: 30,
      latest,
      baseline,
      points: [baseline, latest],
      categories: sortChanges(changes),
      directories: [],
      apps: [],
    };
    const getHistory = vi.fn(async (): Promise<HistoryReport> => report);
    renderView(apiWith(getHistory));
    await screen.findByText('增10');

    const growth = region('增长');
    expect(within(growth).getByText('10 项')).toBeTruthy();
    const growthRows = within(growth).getAllByRole('listitem');
    expect(growthRows).toHaveLength(8);
    expect(growthRows.map((row) => row.querySelector('.hist-name')?.textContent)).toEqual([
      '增10',
      '增9',
      '增8',
      '增7',
      '增6',
      '增5',
      '增4',
      '增3',
    ]);
    expect(growthRows[0]?.textContent).toContain('+10 GiB');
    expect(growthRows[7]?.textContent).toContain('+3 GiB');
    expect(within(growth).queryByText('增2')).toBeNull();
    expect(within(growth).queryByText('增1')).toBeNull();

    const shrink = region('减少');
    expect(within(shrink).getByText('10 项')).toBeTruthy();
    const shrinkRows = within(shrink).getAllByRole('listitem');
    expect(shrinkRows).toHaveLength(8);
    expect(shrinkRows.map((row) => row.querySelector('.hist-name')?.textContent)).toEqual([
      '减10',
      '减9',
      '减8',
      '减7',
      '减6',
      '减5',
      '减4',
      '减3',
    ]);
    expect(shrinkRows[0]?.textContent).toContain('-10 GiB');
    expect(shrinkRows[7]?.textContent).toContain('-3 GiB');
    expect(within(shrink).queryByText('减2')).toBeNull();
    expect(within(shrink).queryByText('减1')).toBeNull();
  });

  it('某维度只有增长或只有减少时，另一列显示空提示', async () => {
    const baseline = point(1, NOW - 30 * DAY, 390);
    const latest = point(2, NOW, 400);
    const report: HistoryReport = {
      days: 30,
      latest,
      baseline,
      points: [baseline, latest],
      categories: sortChanges([change('视频', '视频', 200, 190)]),
      directories: [],
      apps: [],
    };
    const getHistory = vi.fn(async (): Promise<HistoryReport> => report);
    renderView(apiWith(getHistory));
    await screen.findByText('视频');
    const growth = region('增长');
    expect(within(growth).getByText('1 项')).toBeTruthy();
    expect(rowTexts(growth)).toHaveLength(1);
    const shrink = region('减少');
    expect(within(shrink).getByText('0 项')).toBeTruthy();
    expect(within(shrink).getByText('这段时间没有减少的项')).toBeTruthy();
    expect(within(shrink).queryAllByRole('listitem')).toHaveLength(0);

    fireEvent.click(screen.getByRole('button', { name: '一级目录' }));
    expect(screen.getByText('目前只有 2 份快照，还没有可比较的增减：之后扫描数据有变化时再来看。')).toBeTruthy();
    expect(document.querySelector('section.hist-col')).toBeNull();
  });

  it('读取失败显示错误与重试；重试成功后恢复内容', async () => {
    let attempt = 0;
    const getHistory = vi.fn((days: HistoryDays): Promise<HistoryReport> => {
      attempt += 1;
      if (attempt === 1) return Promise.reject(new Error('数据库错误：无法读取历史'));
      return Promise.resolve(sampleReport(days));
    });
    renderView(apiWith(getHistory));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toBe('读取历史变化失败：数据库错误：无法读取历史');
    expect(screen.getByText('已记录 0 份快照')).toBeTruthy();
    expect(screen.queryByText('视频')).toBeNull();
    expect(screen.queryByRole('group', { name: '查看维度' })).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: '重试' }));
    expect(await screen.findByText('视频')).toBeTruthy();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(getHistory).toHaveBeenCalledTimes(2);
    expect(getHistory).toHaveBeenLastCalledWith(30);
    expect(screen.getByText('已记录 4 份快照')).toBeTruthy();
  });

  it('在途请求作废：旧窗口的迟到响应不会覆盖新窗口结果', async () => {
    const pending: {
      days: HistoryDays;
      resolve: (report: HistoryReport) => void;
      reject: (reason: unknown) => void;
    }[] = [];
    const getHistory = vi.fn(
      (days: HistoryDays) =>
        new Promise<HistoryReport>((resolve, reject) => {
          pending.push({ days, resolve, reject });
        }),
    );
    renderView(apiWith(getHistory));
    expect(pending.map((item) => item.days)).toEqual([30]);
    expect(screen.getByText('正在读取历史变化…')).toBeTruthy();

    fireEvent.click(screen.getByRole('button', { name: '近 7 天' }));
    expect(pending.map((item) => item.days)).toEqual([30, 7]);
    const second = pending[1];
    const first = pending[0];
    if (second === undefined || first === undefined) throw new Error('缺少在途请求');
    await act(async () => {
      second.resolve(sampleReport(7));
      await Promise.resolve();
    });
    expect(await screen.findByTitle('基线 415 GiB → 最新 430 GiB，变化 +15 GiB')).toBeTruthy();
    expect(screen.getByText('已记录 4 份快照')).toBeTruthy();

    // 旧请求后到（成功或失败）都不应覆盖当前结果。
    await act(async () => {
      first.resolve(sampleReport(30));
      await Promise.resolve();
    });
    expect(screen.getByTitle('基线 415 GiB → 最新 430 GiB，变化 +15 GiB')).toBeTruthy();
    expect(screen.queryByTitle('基线 390 GiB → 最新 430 GiB，变化 +40 GiB')).toBeNull();

    // 快速切换 30 → 7 → 90：只有最后一次结果生效。
    fireEvent.click(screen.getByRole('button', { name: '近 30 天' }));
    fireEvent.click(screen.getByRole('button', { name: '近 7 天' }));
    fireEvent.click(screen.getByRole('button', { name: '近 90 天' }));
    const last = pending[pending.length - 1];
    if (last === undefined) throw new Error('缺少最后一次请求');
    expect(last.days).toBe(90);
    await act(async () => {
      last.resolve({ ...sampleReport(90), latest: point(4, NOW, 500), baseline: point(1, NOW - 30 * DAY, 390) });
      await Promise.resolve();
    });
    expect(await screen.findByTitle('基线 390 GiB → 最新 500 GiB，变化 +110 GiB')).toBeTruthy();
  });

  it('refreshKey 变化会重新读取同一时间窗口', async () => {
    const getHistory = vi.fn(async (days: HistoryDays): Promise<HistoryReport> => sampleReport(days));
    const api = apiWith(getHistory);
    const { rerender } = renderView(api, '2026-12-29T06:00:00+08:00');
    await screen.findByText('视频');
    expect(getHistory).toHaveBeenCalledTimes(1);
    rerender(<HistoryView api={api} refreshKey="2026-12-30T12:00:00+08:00" />);
    await waitFor(() => expect(getHistory).toHaveBeenCalledTimes(2));
    expect(getHistory).toHaveBeenLastCalledWith(30);
    expect(await screen.findByText('视频')).toBeTruthy();
  });
});
