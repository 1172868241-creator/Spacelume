/**
 * 全局顶栏状态徽章的纯展示逻辑（docs/design.md §3.0）。
 *
 * 扫描中：从 `scanProgress` 汇总活动盘进度，数字千分位、失败原因进 `title`；
 * 扫描结束：把 `overview.scanned_at`（ISO-8601，真实库为 UTC，demo 为 +08:00）转成本地时区，
 * 当天 `更新于 HH:mm`、跨天 `更新于 MM-DD HH:mm`；无效/缺失回退「数据已更新」。
 *
 * `now` 可注入，单测不依赖运行机器的真实日期与时区。
 */
import type { ScanProgressEvent, ScanState } from './data';
import { driveLabel } from './format';

export type ScanBadgeState = 'scanning' | 'updated' | 'idle';

export interface ScanStatusBadge {
  state: ScanBadgeState;
  scanning: boolean;
  /** 徽章主文案（可能被 CSS 省略，完整信息在 title）。 */
  text: string;
  /** 悬停提示：扫描中各盘状态/失败原因，或完整本地日期时间。 */
  title: string;
}

export interface ScanStatusInput {
  scanning: boolean;
  progress: Readonly<Record<string, ScanProgressEvent>>;
  scannedAt: string | null | undefined;
  /** 当前时间；缺省为 `new Date()`，测试可注入固定值。 */
  now?: Date;
}

/** 扫描进度行里的状态中文名。 */
export const SCAN_STATE_LABELS: Record<ScanState, string> = {
  pending: '待扫描',
  scanning: '扫描中',
  done: '完成',
  failed: '失败',
};

/** 非负整数加千分位逗号（`177662` → `177,662`）；确定性实现，不依赖 Intl/ICU。 */
export function formatScanCount(count: number): string {
  if (!Number.isFinite(count)) return '0';
  const value = Math.max(0, Math.trunc(count));
  return String(value).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
}

function pad2(value: number): string {
  return String(value).padStart(2, '0');
}

function isSameLocalDay(a: Date, b: Date): boolean {
  return a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();
}

/**
 * 把 `scanned_at` 格式成本地时间：当天 `更新于 HH:mm`、跨天 `更新于 MM-DD HH:mm`；无效返回 null。
 * `title` 固定给完整 `更新于 YYYY-MM-DD HH:mm`（本地时区）。
 */
export function formatScanTimestamp(
  scannedAt: string | null | undefined,
  now: Date,
): { text: string; title: string } | null {
  if (typeof scannedAt !== 'string' || scannedAt.trim().length === 0) return null;
  const date = new Date(scannedAt);
  if (Number.isNaN(date.getTime())) return null;
  const time = `${pad2(date.getHours())}:${pad2(date.getMinutes())}`;
  const monthDay = `${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`;
  const text = isSameLocalDay(date, now) ? `更新于 ${time}` : `更新于 ${monthDay} ${time}`;
  const title = `更新于 ${date.getFullYear()}-${monthDay} ${time}`;
  return { text, title };
}

/** 单块盘的 title 摘要：盘符 + 状态 + 已发现文件数；失败行把原因放前面。 */
function describeScanRow(row: ScanProgressEvent): string {
  const drive = driveLabel(row.drive);
  const label = SCAN_STATE_LABELS[row.state];
  const seen = formatScanCount(row.files_seen);
  if (row.state === 'failed') {
    const reason = row.error !== undefined && row.error.trim().length > 0 ? row.error.trim() : '未知原因';
    return `${drive} ${label}：${reason}（已发现 ${seen} 个文件）`;
  }
  return `${drive} ${label} · 已发现 ${seen} 个文件`;
}

function compareDrive(a: ScanProgressEvent, b: ScanProgressEvent): number {
  const left = driveLabel(a.drive);
  const right = driveLabel(b.drive);
  if (left < right) return -1;
  if (left > right) return 1;
  return 0;
}

/** 汇总出 `GlobalTopbar` 状态徽章的文案、状态与 title。 */
export function buildScanStatus({ scanning, progress, scannedAt, now = new Date() }: ScanStatusInput): ScanStatusBadge {
  if (!scanning) {
    const formatted = formatScanTimestamp(scannedAt, now);
    if (formatted === null) {
      return { state: 'idle', scanning: false, text: '数据已更新', title: '数据已更新' };
    }
    return { state: 'updated', scanning: false, text: formatted.text, title: formatted.title };
  }

  const rows = Object.values(progress);
  if (rows.length === 0) {
    return { state: 'scanning', scanning: true, text: '扫描中 · 准备中…', title: '正在准备扫描' };
  }

  const title = `正在扫描：${[...rows].sort(compareDrive).map(describeScanRow).join('；')}`;

  const active = rows.filter((row) => row.state === 'scanning').sort(compareDrive);
  const focus = active[0];
  if (focus !== undefined) {
    return {
      state: 'scanning',
      scanning: true,
      text: `扫描中 · ${driveLabel(focus.drive)} ${formatScanCount(focus.files_seen)} 个文件`,
      title,
    };
  }

  const doneCount = rows.filter((row) => row.state === 'done').length;
  if (doneCount > 0) {
    return { state: 'scanning', scanning: true, text: `扫描中 · ${doneCount}/${rows.length} 块完成`, title };
  }

  return { state: 'scanning', scanning: true, text: '扫描中 · 准备中…', title };
}
