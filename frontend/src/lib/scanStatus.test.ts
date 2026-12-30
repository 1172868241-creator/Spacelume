import { describe, expect, it } from 'vitest';
import type { ScanProgressEvent } from './data';
import { buildScanStatus, formatScanCount, formatScanTimestamp } from './scanStatus';

/** 用本地时间构造 Date，避免测试依赖运行机器的真实时区。 */
function local(year: number, month: number, day: number, hour: number, minute: number): Date {
  return new Date(year, month - 1, day, hour, minute, 0, 0);
}

function pad2(value: number): string {
  return String(value).padStart(2, '0');
}

/** 用与实现不同的写法算出本地期望文案（getFullYear/getMonth/… 同源但独立拼装）。 */
function expectedLocal(date: Date): { time: string; monthDay: string; fullDate: string } {
  const time = `${pad2(date.getHours())}:${pad2(date.getMinutes())}`;
  const monthDay = `${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`;
  return { time, monthDay, fullDate: `${date.getFullYear()}-${monthDay}` };
}

function row(partial: Partial<ScanProgressEvent> & { drive: string }): ScanProgressEvent {
  return { state: 'scanning', files_seen: 0, bytes_seen: 0, ...partial };
}

describe('formatScanCount：千分位', () => {
  it('非负整数加千分位逗号', () => {
    expect(formatScanCount(0)).toBe('0');
    expect(formatScanCount(999)).toBe('999');
    expect(formatScanCount(1000)).toBe('1,000');
    expect(formatScanCount(177662)).toBe('177,662');
    expect(formatScanCount(1234567)).toBe('1,234,567');
  });

  it('负数/小数/非有限值安全收敛，不抛错', () => {
    expect(formatScanCount(-5)).toBe('0');
    expect(formatScanCount(1234.9)).toBe('1,234');
    expect(formatScanCount(Number.NaN)).toBe('0');
    expect(formatScanCount(Number.POSITIVE_INFINITY)).toBe('0');
  });
});

describe('formatScanTimestamp：本地时区时间戳', () => {
  it('同一本地日期 → 更新于 HH:mm；title 给完整本地日期时间', () => {
    const scanned = local(2026, 12, 29, 9, 5);
    const now = local(2026, 12, 29, 18, 30);
    const expected = expectedLocal(scanned);
    const formatted = formatScanTimestamp(scanned.toISOString(), now);
    expect(formatted).toEqual({
      text: `更新于 ${expected.time}`,
      title: `更新于 ${expected.fullDate} ${expected.time}`,
    });
  });

  it('跨天 → 更新于 MM-DD HH:mm；跨年也成立', () => {
    const scanned = local(2026, 12, 28, 23, 7);
    const now = local(2026, 12, 29, 0, 1);
    const expected = expectedLocal(scanned);
    const formatted = formatScanTimestamp(scanned.toISOString(), now);
    expect(formatted).toEqual({
      text: `更新于 ${expected.monthDay} ${expected.time}`,
      title: `更新于 ${expected.fullDate} ${expected.time}`,
    });

    const lastYear = local(2025, 12, 31, 23, 59);
    const newYear = local(2026, 1, 1, 0, 2);
    const yearExpected = expectedLocal(lastYear);
    expect(formatScanTimestamp(lastYear.toISOString(), newYear)?.text).toBe(
      `更新于 ${yearExpected.monthDay} ${yearExpected.time}`,
    );
  });

  it('+08:00 偏移输入按本地时区换算（不直接把字符串截成 HH:mm）', () => {
    const scanned = new Date('2026-12-29T06:00:00+08:00');
    const now = new Date(scanned.getTime() + 10 * 60 * 1000);
    const expected = expectedLocal(scanned);
    expect(formatScanTimestamp('2026-12-29T06:00:00+08:00', now)).toEqual({
      text: `更新于 ${expected.time}`,
      title: `更新于 ${expected.fullDate} ${expected.time}`,
    });
  });

  it('null / undefined / 空串 / 无效日期 → null', () => {
    const now = local(2026, 12, 29, 12, 0);
    expect(formatScanTimestamp(null, now)).toBeNull();
    expect(formatScanTimestamp(undefined, now)).toBeNull();
    expect(formatScanTimestamp('', now)).toBeNull();
    expect(formatScanTimestamp('   ', now)).toBeNull();
    expect(formatScanTimestamp('not-a-date', now)).toBeNull();
  });
});

describe('buildScanStatus：扫描中', () => {
  it('没有任何进度行 → 扫描中 · 准备中…', () => {
    const status = buildScanStatus({ scanning: true, progress: {}, scannedAt: '2026-12-29T06:00:00+08:00' });
    expect(status).toEqual({
      state: 'scanning',
      scanning: true,
      text: '扫描中 · 准备中…',
      title: '正在准备扫描',
    });
  });

  it('有 scanning 行 → 扫描中 · C: 177,662 个文件（盘符规范化、千分位）', () => {
    const status = buildScanStatus({
      scanning: true,
      progress: { C: row({ drive: 'C:', files_seen: 177662, bytes_seen: 1024 }) },
      scannedAt: null,
    });
    expect(status.state).toBe('scanning');
    expect(status.scanning).toBe(true);
    expect(status.text).toBe('扫描中 · C: 177,662 个文件');
    expect(status.title).toBe('正在扫描：C: 扫描中 · 已发现 177,662 个文件');
  });

  it('盘符不带冒号也规范成 C:；多个活动盘按盘符稳定取第一块，title 汇总各盘', () => {
    const status = buildScanStatus({
      scanning: true,
      progress: {
        'D:': row({ drive: 'D:', files_seen: 500 }),
        C: row({ drive: 'C', files_seen: 1234 }),
        'E:': row({ drive: 'E:', state: 'pending' }),
      },
      scannedAt: null,
    });
    expect(status.text).toBe('扫描中 · C: 1,234 个文件');
    expect(status.title).toBe(
      '正在扫描：C: 扫描中 · 已发现 1,234 个文件；D: 扫描中 · 已发现 500 个文件；E: 待扫描 · 已发现 0 个文件',
    );
  });

  it('暂无 scanning 行但有完成行 → 扫描中 · 1/5 块完成（分母为全部进度行）', () => {
    const status = buildScanStatus({
      scanning: true,
      progress: {
        'C:': row({ drive: 'C:', state: 'done', files_seen: 12 }),
        'D:': row({ drive: 'D:', state: 'pending' }),
        'E:': row({ drive: 'E:', state: 'pending' }),
        'F:': row({ drive: 'F:', state: 'pending' }),
        'G:': row({ drive: 'G:', state: 'failed', error: '拒绝访问' }),
      },
      scannedAt: null,
    });
    expect(status.state).toBe('scanning');
    expect(status.text).toBe('扫描中 · 1/5 块完成');
    // title 汇总各盘进度与失败原因
    expect(status.title).toContain('C: 完成 · 已发现 12 个文件');
    expect(status.title).toContain('G: 失败：拒绝访问（已发现 0 个文件）');
  });

  it('多块完成只统计 state=done；失败行没有 error 时用「未知原因」', () => {
    const status = buildScanStatus({
      scanning: true,
      progress: {
        'C:': row({ drive: 'C:', state: 'done', files_seen: 3 }),
        'D:': row({ drive: 'D:', state: 'done', files_seen: 4 }),
        'E:': row({ drive: 'E:', state: 'failed' }),
      },
      scannedAt: null,
    });
    expect(status.text).toBe('扫描中 · 2/3 块完成');
    expect(status.title).toContain('E: 失败：未知原因（已发现 0 个文件）');
  });

  it('只有 pending/failed 行（无 scanning、无 done）时回退「扫描中 · 准备中…」，仍带 title 明细', () => {
    const status = buildScanStatus({
      scanning: true,
      progress: {
        'C:': row({ drive: 'C:', state: 'pending' }),
        'D:': row({ drive: 'D:', state: 'failed', error: '设备未就绪' }),
      },
      scannedAt: null,
    });
    expect(status.state).toBe('scanning');
    expect(status.text).toBe('扫描中 · 准备中…');
    expect(status.title).toBe('正在扫描：C: 待扫描 · 已发现 0 个文件；D: 失败：设备未就绪（已发现 0 个文件）');
  });
});

describe('buildScanStatus：完成后回落时间戳', () => {
  it('scanning=false 且 scanned_at 有效 → 状态 updated，按本地时间显示', () => {
    const scanned = new Date('2026-12-29T06:00:00+08:00');
    const now = new Date(scanned.getTime() + 5 * 60 * 1000);
    const expected = expectedLocal(scanned);
    const status = buildScanStatus({
      scanning: false,
      progress: {},
      scannedAt: '2026-12-29T06:00:00+08:00',
      now,
    });
    expect(status).toEqual({
      state: 'updated',
      scanning: false,
      text: `更新于 ${expected.time}`,
      title: `更新于 ${expected.fullDate} ${expected.time}`,
    });
  });

  it('scanning=false 且跨天 → 更新于 MM-DD HH:mm；随新的 scanned_at 变化', () => {
    // 用本地时间构造固定日期，避免在 UTC 等其它时区的 runner 上出现同日/跨日差异。
    const first = local(2026, 12, 28, 23, 30);
    const second = local(2026, 12, 29, 1, 6);
    const now = local(2026, 12, 29, 9, 0);
    const statusA = buildScanStatus({
      scanning: false,
      progress: {},
      scannedAt: first.toISOString(),
      now,
    });
    expect(statusA.state).toBe('updated');
    expect(statusA.text).toMatch(/^更新于 \d{2}-\d{2} \d{2}:\d{2}$/);
    const e1 = expectedLocal(first);
    expect(statusA.text).toBe(`更新于 ${e1.monthDay} ${e1.time}`);

    const statusB = buildScanStatus({
      scanning: false,
      progress: {},
      scannedAt: second.toISOString(),
      now,
    });
    const e2 = expectedLocal(second);
    expect(statusB.text).toBe(`更新于 ${e2.time}`);
    expect(statusB.title).toBe(`更新于 ${e2.fullDate} ${e2.time}`);
    expect(statusB.text).not.toBe(statusA.text);
  });

  it('scanned_at 缺失或无效 → 回退「数据已更新」', () => {
    for (const scannedAt of [null, undefined, '', 'not-a-date']) {
      const status = buildScanStatus({ scanning: false, progress: {}, scannedAt, now: local(2026, 12, 29, 12, 0) });
      expect(status).toEqual({ state: 'idle', scanning: false, text: '数据已更新', title: '数据已更新' });
    }
  });
});
