import { describe, expect, it } from 'vitest';
import {
  clampPercent,
  driveLabel,
  formatBytes,
  formatAppLocations,
  formatGib,
  formatGibValue,
  formatPercent,
  GIB,
  MIB,
  percentOf,
  RESIDUAL_BYTES,
  splitBytes,
} from './format';

const gib = (value: number): number => Math.round(value * GIB);

describe('format：字节与百分比', () => {
  it('应用 / 清理名单 / 磁盘的 GiB 按旧稿 num() 规则（≥10 一位，<10 两位）', () => {
    expect(formatGibValue(gib(118.4))).toBe('118.4');
    expect(formatGibValue(gib(74.6))).toBe('74.6');
    expect(formatGibValue(gib(9.3))).toBe('9.30');
    expect(formatGibValue(gib(4.1))).toBe('4.10');
    expect(formatGibValue(gib(0.8))).toBe('0.80');
    expect(formatGibValue(gib(2.1))).toBe('2.10');
    expect(formatGibValue(0)).toBe('0.00');
    expect(formatGib(gib(2.1))).toBe('2.10 GiB');
    expect(formatGib(gib(118.4))).toBe('118.4 GiB');
  });

  it('概览 TiB（两位小数）与分类 / 磁盘大小（去尾零，MiB 兜底）', () => {
    expect(formatBytes(gib(2008.1))).toBe('1.96 TiB');
    expect(formatBytes(gib(1262.4))).toBe('1.23 TiB');
    expect(formatBytes(gib(2008.1) + gib(1262.4))).toBe('3.19 TiB');
    expect(splitBytes(gib(2008.1))).toEqual({ value: '1.96', unit: 'TiB' });
    expect(formatBytes(gib(961.1))).toBe('961.1 GiB');
    expect(formatBytes(gib(377.42))).toBe('377.42 GiB');
    expect(formatBytes(gib(185))).toBe('185 GiB');
    expect(formatBytes(gib(265.4))).toBe('265.4 GiB');
    expect(formatBytes(Math.round(804.8 * MIB))).toBe('804.8 MiB');
    expect(formatBytes(Math.round(590.9 * MIB))).toBe('590.9 MiB');
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(1536)).toBe('1.5 KiB');
    expect(formatBytes(gib(1.5))).toBe('1.5 GiB');
  });

  it('百分比：合计 61.4%、磁盘 53.4% / 71.5% 与异常输入', () => {
    expect(formatPercent(percentOf(gib(2008.1), gib(2008.1) + gib(1262.4)))).toBe('61.4%');
    expect(formatPercent(percentOf(gib(497.6), gib(931.5)))).toBe('53.4%');
    expect(formatPercent(percentOf(gib(666.1), gib(931.5)))).toBe('71.5%');
    expect(formatPercent(percentOf(gib(21.3), gib(21.3)))).toBe('100.0%');
    expect(percentOf(1, 0)).toBe(0);
    expect(formatPercent(Number.NaN)).toBe('0.0%');
    expect(clampPercent(-5)).toBe(0);
    expect(clampPercent(120)).toBe(100);
    expect(clampPercent(Number.NaN)).toBe(0);
  });

  it('盘符展示统一带一个冒号', () => {
    expect(driveLabel('F')).toBe('F:');
    expect(driveLabel('F:')).toBe('F:');
    expect(driveLabel('G::')).toBe('G:');
  });
});

describe('formatAppLocations：应用卡片位置摘要', () => {
  const gb = (value: number): number => Math.round(value * GIB);

  it('残余阈值按原始字节：< 0.01 GiB 折叠出卡片主行，恰等于 0.01 GiB 保留', () => {
    expect(RESIDUAL_BYTES).toBe(GIB * 0.01);

    // 0.004 GiB：严格小于 0.01 GiB → 不进主行，但仍出现在完整 title（保留两位小数显示 0.00）
    const residualBytes = GIB * 0.004;
    const hidden = formatAppLocations([
      { drive: 'E', bytes: gb(89) },
      { drive: 'D', bytes: residualBytes },
    ]);
    expect(hidden.text).toBe('单盘：E 89.0 GiB');
    expect(hidden.groups).toEqual([{ drive: 'E', bytes: gb(89) }]);
    expect(hidden.hidden).toEqual([{ drive: 'D', bytes: residualBytes }]);
    expect(hidden.title).toBe('全部位置：E: 89.0 GiB · D: 0.00 GiB');

    // 0.0099 GiB 按原始字节仍 < 0.01 GiB → 折叠出主行（即使 formatGibValue 两位小数会四舍五入成 0.01）
    const nearly = formatAppLocations([
      { drive: 'E', bytes: gb(89) },
      { drive: 'D', bytes: GIB * 0.0099 },
    ]);
    expect(nearly.text).toBe('单盘：E 89.0 GiB');
    expect(nearly.groups).toEqual([{ drive: 'E', bytes: gb(89) }]);
    expect(nearly.hidden).toEqual([{ drive: 'D', bytes: GIB * 0.0099 }]);

    // 恰等于 0.01 GiB（RESIDUAL_BYTES）→ 保留，进入卡片主行
    const kept = formatAppLocations([
      { drive: 'E', bytes: gb(89) },
      { drive: 'D', bytes: RESIDUAL_BYTES },
    ]);
    expect(kept.text).toBe('跨盘：E 89.0 GiB · D 0.01 GiB');
    expect(kept.groups).toEqual([
      { drive: 'E', bytes: gb(89) },
      { drive: 'D', bytes: RESIDUAL_BYTES },
    ]);
    expect(kept.hidden).toEqual([]);
    expect(kept.title).toBe('全部位置：E: 89.0 GiB · D: 0.01 GiB');

    // 差 1 字节也不行：RESIDUAL_BYTES - 1 视为残余
    const almost = formatAppLocations([
      { drive: 'E', bytes: gb(89) },
      { drive: 'D', bytes: RESIDUAL_BYTES - 1 },
    ]);
    expect(almost.text).toBe('单盘：E 89.0 GiB');
    expect(almost.hidden).toHaveLength(1);
  });

  it('同盘多位置合计，盘符去重冒号并统一大写；主行不含同盘残余位置', () => {
    const summed = formatAppLocations([
      { drive: 'E:', bytes: gb(40) },
      { drive: 'E', bytes: gb(30) },
      { drive: 'e::', bytes: GIB * 0.005 }, // 同盘残余：不计入主行合计，但盘仍因主要位置保留
      { drive: 'd', bytes: gb(20) },
    ]);
    expect(summed.groups).toEqual([
      { drive: 'E', bytes: gb(40) + gb(30) },
      { drive: 'D', bytes: gb(20) },
    ]);
    expect(summed.hidden).toEqual([]);
    expect(summed.text).toBe('跨盘：E 70.0 GiB · D 20.0 GiB');
    expect(summed.title).toBe('全部位置：E: 70.0 GiB · D: 20.0 GiB');
  });

  it('单盘模板：单盘：E 89.0 GiB（全角冒号，盘符不带冒号）', () => {
    const summary = formatAppLocations([{ drive: 'E:', bytes: gb(89) }]);
    expect(summary.text).toBe('单盘：E 89.0 GiB');
    expect(summary.title).toBe('全部位置：E: 89.0 GiB');
    expect(summary.groups).toEqual([{ drive: 'E', bytes: gb(89) }]);
    expect(summary.hidden).toEqual([]);
  });

  it('跨盘模板：跨盘：E 62.2 GiB · D 20.0 GiB；按字节降序，小数位按 formatGibValue（≥10 一位、<10 两位）', () => {
    const summary = formatAppLocations([
      { drive: 'D:', bytes: gb(20) },
      { drive: 'E', bytes: gb(62.2) },
      { drive: 'C:', bytes: gb(9.8) },
    ]);
    expect(summary.text).toBe('跨盘：E 62.2 GiB · D 20.0 GiB · C 9.80 GiB');
    expect(summary.title).toBe('全部位置：E: 62.2 GiB · D: 20.0 GiB · C: 9.80 GiB');
  });

  it('同字节时按盘符字母稳定排序，与输入顺序无关', () => {
    const summary = formatAppLocations([
      { drive: 'E:', bytes: gb(10) },
      { drive: 'c:', bytes: gb(10) },
      { drive: 'D', bytes: gb(10) },
    ]);
    expect(summary.groups.map((group) => group.drive)).toEqual(['C', 'D', 'E']);
    expect(summary.text).toBe('跨盘：C 10.0 GiB · D 10.0 GiB · E 10.0 GiB');
  });

  it('全部位置都极小 → 回退用全部位置，避免空行（title 仍列全部）', () => {
    const tiny = formatAppLocations([
      { drive: 'E', bytes: GIB * 0.001 },
      { drive: 'D', bytes: GIB * 0.004 },
    ]);
    expect(tiny.hidden).toEqual([]);
    expect(tiny.groups).toEqual([
      { drive: 'D', bytes: GIB * 0.004 },
      { drive: 'E', bytes: GIB * 0.001 },
    ]);
    expect(tiny.text).toBe('跨盘：D 0.00 GiB · E 0.00 GiB');
    expect(tiny.title).toBe('全部位置：D: 0.00 GiB · E: 0.00 GiB');

    const singleTiny = formatAppLocations([{ drive: 'D:', bytes: GIB * 0.004 }]);
    expect(singleTiny.text).toBe('单盘：D 0.00 GiB');
    expect(singleTiny.title).toBe('全部位置：D: 0.00 GiB');
  });

  it('空列表 → 暂无位置信息', () => {
    expect(formatAppLocations([])).toEqual({
      text: '暂无位置信息',
      title: '暂无位置信息',
      groups: [],
      hidden: [],
    });
  });
});
