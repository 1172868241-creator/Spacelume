/**
 * 「变化」页的示例数据（demoHistory）：合成时间序列与分类/一级目录/应用的增减。
 * 只用于纯浏览器示例模式与单测；真实数据来自后端 `get_history`（`history.rs`）。
 */
import type { HistoryDays } from './apiTypes';
import type { HistoryChange, HistoryPoint, HistoryReport } from './bindings';
import { demoApps, demoCategories, gib } from './demoData';

/** 固定最新快照时间（与示例总览的 scanned_at 一致）：2026-12-29 06:00 +08:00。 */
const LATEST_SEC = Date.parse('2026-12-29T06:00:00+08:00') / 1000;
const DAY_SEC = 86_400;
const POINT_AGES: readonly { id: number; ageDays: number }[] = [
  { id: 1, ageDays: 30 },
  { id: 2, ageDays: 14 },
  { id: 3, ageDays: 7 },
  { id: 4, ageDays: 0 },
];

interface GrowthSeries {
  key: string;
  name: string;
  latestBytes: number;
  /** 30 天变化量（最新 − 30 天前，正为增长、负为减少）。 */
  delta30Bytes: number;
}

function utcDay(unixSec: number): string {
  return new Date(unixSec * 1000).toISOString().slice(0, 10);
}

/** 按 30 天变化量线性回推 age 天前的字节数（不小于 0）。 */
function bytesAtAge(series: GrowthSeries, ageDays: number): number {
  const back = Math.round((series.delta30Bytes * ageDays) / 30);
  return Math.max(0, series.latestBytes - back);
}

function categorySeries(): GrowthSeries[] {
  const latestByCategory = new Map(demoCategories().map((item) => [item.name, item.bytes]));
  const deltas: readonly [string, number][] = [
    ['视频', 18.5],
    ['游戏', -4.2],
    ['项目', 6.8],
    ['数据文件', 11.3],
    ['文档', 1.2],
    ['AI 模型', 7.4],
    ['应用', 0.9],
    ['其他已用', -9.6],
    ['照片', 1.8],
    ['音乐', 0.6],
    ['Windows 系统', -0.8],
    ['备份与归档', 0.4],
    ['下载', -0.5],
  ];
  const out: GrowthSeries[] = [];
  for (const [name, deltaGiB] of deltas) {
    const latestBytes = latestByCategory.get(name);
    if (latestBytes === undefined) continue;
    out.push({ key: name, name, latestBytes, delta30Bytes: gib(deltaGiB) });
  }
  return out;
}

function directorySeries(): GrowthSeries[] {
  const defs: readonly { path: string; latestGiB: number; deltaGiB: number }[] = [
    { path: 'G:\\data', latestGiB: 150.0, deltaGiB: 12.0 },
    { path: 'E:\\Comfy-Desktop', latestGiB: 72.3, deltaGiB: 5.6 },
    { path: 'F:\\Games', latestGiB: 120.0, deltaGiB: -3.4 },
    { path: 'C:\\Users\\WMZ\\AppData', latestGiB: 26.0, deltaGiB: 2.1 },
    { path: 'D:\\股票分析系统', latestGiB: 18.0, deltaGiB: 1.4 },
    { path: 'F:\\小说', latestGiB: 14.0, deltaGiB: -0.8 },
    { path: 'G:\\电视剧', latestGiB: 210.0, deltaGiB: -5.2 },
    { path: 'F:\\音乐', latestGiB: 31.6, deltaGiB: 0.6 },
    { path: 'E:\\AI-Models', latestGiB: 71.4, deltaGiB: 7.4 },
    { path: 'C:\\Windows', latestGiB: 21.8, deltaGiB: -0.8 },
  ];
  return defs.map((item) => ({
    key: item.path.toLowerCase(),
    name: item.path,
    latestBytes: gib(item.latestGiB),
    delta30Bytes: gib(item.deltaGiB),
  }));
}

function appSeries(): GrowthSeries[] {
  const patterns = [3.2, -1.5, 2.4, -0.9, 1.1, -0.4, 0.7, -0.3];
  return demoApps().map((app, index) => ({
    key: app.id,
    name: app.name,
    latestBytes: app.bytes,
    delta30Bytes: gib(patterns[index % patterns.length] ?? 0),
  }));
}

function compareChanges(a: HistoryChange, b: HistoryChange): number {
  if (a.delta_bytes !== b.delta_bytes) return b.delta_bytes - a.delta_bytes;
  if (a.name !== b.name) return a.name < b.name ? -1 : 1;
  if (a.key !== b.key) return a.key < b.key ? -1 : 1;
  return 0;
}

function changesAt(series: readonly GrowthSeries[], ageDays: number): HistoryChange[] {
  const out: HistoryChange[] = series.map((item) => {
    const baselineBytes = bytesAtAge(item, ageDays);
    return {
      key: item.key,
      name: item.name,
      latest_bytes: item.latestBytes,
      baseline_bytes: baselineBytes,
      delta_bytes: item.latestBytes - baselineBytes,
    };
  });
  out.sort(compareChanges);
  return out;
}

/**
 * 生成示例空间变化报告：固定 4 个快照点（-30 / -14 / -7 / 0 天），
 * 分类取示例当前分类字节，目录与应用为合成序列，按与后端相同的基线规则计算增减。
 */
export function demoHistory(days: HistoryDays): HistoryReport {
  const categories = categorySeries();
  const directories = directorySeries();
  const apps = appSeries();
  const points: HistoryPoint[] = POINT_AGES.map(({ id, ageDays }) => {
    const capturedAt = LATEST_SEC - ageDays * DAY_SEC;
    const total = categories.reduce((sum, item) => sum + bytesAtAge(item, ageDays), 0);
    return { id, day: utcDay(capturedAt), captured_at: capturedAt, total_bytes: total };
  });
  const latest = points[points.length - 1];
  if (latest === undefined) throw new Error('示例历史数据缺少最新快照');
  const cutoff = latest.captured_at - days * DAY_SEC;
  let baseline: HistoryPoint | undefined;
  for (let index = points.length - 1; index >= 0; index -= 1) {
    const point = points[index];
    if (point !== undefined && point.captured_at <= cutoff) {
      baseline = point;
      break;
    }
  }
  baseline ??= points[0];
  if (baseline === undefined) throw new Error('示例历史数据缺少基线快照');
  const baselineAgeDays = Math.round((latest.captured_at - baseline.captured_at) / DAY_SEC);
  return {
    days,
    latest,
    baseline,
    points,
    categories: changesAt(categories, baselineAgeDays),
    directories: changesAt(directories, baselineAgeDays),
    apps: changesAt(apps, baselineAgeDays),
  };
}
