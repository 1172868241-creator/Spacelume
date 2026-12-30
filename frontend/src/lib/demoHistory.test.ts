import { describe, expect, it } from 'vitest';
import { demoHistory } from './data';
import { GIB } from './format';

describe('demoHistory（变化页示例数据）', () => {
  it('固定 4 个快照点（-30/-14/-7/0 天），最新时间为 2026-12-29 06:00 +08:00', () => {
    const report = demoHistory(30);
    expect(report.days).toBe(30);
    expect(report.points).toHaveLength(4);
    expect(report.points.map((point) => point.id)).toEqual([1, 2, 3, 4]);
    const latestSec = Date.parse('2026-12-29T06:00:00+08:00') / 1000;
    const latest = report.latest;
    if (latest === null) throw new Error('示例应包含最新快照');
    expect(latest.captured_at).toBe(latestSec);
    expect(latest).toEqual(report.points[3]);
    expect(report.points.map((point) => point.day)).toEqual(['2026-11-28', '2026-12-14', '2026-12-21', '2026-12-28']);
    const ages = report.points.map((point) => (latest.captured_at - point.captured_at) / 86_400);
    expect(ages).toEqual([30, 14, 7, 0]);
  });

  it('近 30 天基线 = 30 天前；近 7 天基线 = 7 天前；近 90 天退回最早一份', () => {
    const report30 = demoHistory(30);
    expect(report30.baseline).toEqual(report30.points[0]);
    const report7 = demoHistory(7);
    expect(report7.days).toBe(7);
    expect(report7.baseline).toEqual(report7.points[2]);
    const report90 = demoHistory(90);
    expect(report90.days).toBe(90);
    expect(report90.baseline).toEqual(report90.points[0]);
  });

  it('各点 total_bytes 等于分类合计；最新点合计等于示例分类字节总和', () => {
    const report = demoHistory(30);
    const latestTotal = report.latest?.total_bytes ?? 0;
    expect(report.points[report.points.length - 1]?.total_bytes).toBe(latestTotal);
    expect(latestTotal).toBeGreaterThan(0);
    expect(report.points[0]?.total_bytes).toBeLessThan(latestTotal);
    const categories = report.categories;
    expect(categories).toHaveLength(13);
    const latestSum = categories.reduce((sum, item) => sum + item.latest_bytes, 0);
    expect(latestSum).toBe(latestTotal);
  });

  it('分类/目录/应用均有增有减，按 delta 降序（同值按名称升序），差额与基线一致', () => {
    const report = demoHistory(30);
    for (const list of [report.categories, report.directories, report.apps]) {
      expect(list.length).toBeGreaterThan(0);
      expect(list.some((item) => item.delta_bytes > 0)).toBe(true);
      expect(list.some((item) => item.delta_bytes < 0)).toBe(true);
      for (const item of list) {
        expect(item.delta_bytes).toBe(item.latest_bytes - item.baseline_bytes);
        expect(item.baseline_bytes).toBeGreaterThanOrEqual(0);
        expect(item.latest_bytes).toBeGreaterThanOrEqual(0);
      }
      for (let index = 1; index < list.length; index += 1) {
        const prev = list[index - 1];
        const cur = list[index];
        if (prev === undefined || cur === undefined) throw new Error('缺少变化项');
        expect(prev.delta_bytes).toBeGreaterThanOrEqual(cur.delta_bytes);
        if (prev.delta_bytes === cur.delta_bytes) {
          expect(prev.name <= cur.name).toBe(true);
        }
      }
    }
    const video = report.categories.find((item) => item.key === '视频');
    expect(video?.delta_bytes).toBe(Math.round(18.5 * GIB));
    const other = report.categories.find((item) => item.key === '其他已用');
    expect(other?.delta_bytes).toBe(Math.round(-9.6 * GIB));
    const data = report.directories.find((item) => item.name === 'G:\\data');
    expect(data?.delta_bytes).toBe(Math.round(12 * GIB));
    expect(data?.key).toBe('g:\\data');
    expect(report.apps.some((item) => item.key === 'wukong' && item.name === '黑神话：悟空')).toBe(true);
  });

  it('近 7 天的增减按 7/30 比例缩小（时间窗口影响基线）', () => {
    const report7 = demoHistory(7);
    const report30 = demoHistory(30);
    const video7 = report7.categories.find((item) => item.key === '视频');
    const video30 = report30.categories.find((item) => item.key === '视频');
    expect(video7?.latest_bytes).toBe(video30?.latest_bytes);
    expect(video7?.baseline_bytes).toBeGreaterThan(video30?.baseline_bytes ?? 0);
    const latest7 = report7.latest;
    const baseline7 = report7.baseline;
    if (latest7 === null || baseline7 === null) throw new Error('示例应包含基线与最新');
    expect(latest7.total_bytes - baseline7.total_bytes).toBeGreaterThan(0);
    expect(latest7.total_bytes - baseline7.total_bytes).toBeLessThan(
      (report30.latest?.total_bytes ?? 0) - (report30.baseline?.total_bytes ?? 0),
    );
  });
});
