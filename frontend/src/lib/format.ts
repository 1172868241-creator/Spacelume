/**
 * 展示格式化：字节 → GiB/TiB、百分比。
 * 规则见 docs/design.md。
 */

export const KIB = 1024;
export const MIB = 1024 * KIB;
export const GIB = 1024 * MIB;
export const TIB = 1024 * GIB;

function trimZeros(text: string): string {
  if (!text.includes('.')) return text;
  return text.replace(/\.?0+$/, '');
}

/**
 * 应用 / 清理名单 / 磁盘的 GiB 纯数字：
 * ≥ 10 保留 1 位小数；< 10 保留 2 位小数（0 → `0.00`，9.3 → `9.30`，118.4 → `118.4`）。
 */
export function formatGibValue(bytes: number): string {
  const gib = bytes / GIB;
  if (!Number.isFinite(gib)) return '0.00';
  return gib.toFixed(gib >= 10 ? 1 : 2);
}

/** `118.4 GiB` / `9.30 GiB` / 合计 `0.00 GiB`。 */
export function formatGib(bytes: number): string {
  return `${formatGibValue(bytes)} GiB`;
}

/**
 * 概览 / 分类 / 磁盘分类的大小：≥ 1 TiB 保留 2 位 TiB；≥ 1 GiB 转 GiB 并去掉尾零（最多 2 位）；
 * ≥ 1 MiB 转 MiB；否则 KiB / B。例如 `961.1 GiB`、`377.42 GiB`、`185 GiB`、`804.8 MiB`、`265.4 GiB`。
 */
export function splitBytes(bytes: number): { value: string; unit: string } {
  if (!Number.isFinite(bytes) || bytes <= 0) return { value: '0', unit: 'B' };
  if (bytes >= TIB) return { value: (bytes / TIB).toFixed(2), unit: 'TiB' };
  if (bytes >= GIB) return { value: trimZeros((bytes / GIB).toFixed(2)), unit: 'GiB' };
  if (bytes >= MIB) return { value: trimZeros((bytes / MIB).toFixed(2)), unit: 'MiB' };
  if (bytes >= KIB) return { value: trimZeros((bytes / KIB).toFixed(1)), unit: 'KiB' };
  return { value: String(Math.round(bytes)), unit: 'B' };
}

export function formatBytes(bytes: number): string {
  const { value, unit } = splitBytes(bytes);
  return `${value} ${unit}`;
}

/** 百分比数值（0–100）：part / total；total ≤ 0 或非有限数时为 0。 */
export function percentOf(part: number, total: number): number {
  if (!Number.isFinite(part) || !Number.isFinite(total) || total <= 0) return 0;
  return (part / total) * 100;
}

/** 输入 0–100 的百分数，输出 `61.4%`（默认 1 位小数）。 */
export function formatPercent(percent: number, digits = 1): string {
  if (!Number.isFinite(percent)) return `${(0).toFixed(digits)}%`;
  return `${percent.toFixed(digits)}%`;
}

/** 进度条宽度限幅到 0–100。 */
export function clampPercent(percent: number): number {
  if (!Number.isFinite(percent)) return 0;
  return Math.max(0, Math.min(100, percent));
}

/** 盘符展示：把后端可能带回的 `F:` / `F` 统一成 `F:`；不改变用于比较的盘符本身。 */
export function driveLabel(drive: string): string {
  return `${drive.replace(/:+$/, '')}:`;
}

/* ------------------------------------------------------------------ 应用位置摘要（docs/design.md §3.3） */

/** 卡片主行折叠残余位置的阈值：严格小于 0.01 GiB 的位置不计入卡片摘要。 */
export const RESIDUAL_BYTES = GIB * 0.01;

/** `formatAppLocations` 接受的最小位置形状（`AppLocation` 与 `AppLocationBrief` 都满足）。 */
export interface AppLocationInput {
  drive: string;
  bytes: number;
}

/** 同一盘符合计后的位置组；`drive` 为去重冒号、大写的裸盘符（如 `E`）。 */
export interface AppLocationGroup {
  drive: string;
  bytes: number;
}

export interface AppLocationSummary {
  /** 卡片主行文案：`单盘：E 89.0 GiB` / `跨盘：E 62.2 GiB · D 20.0 GiB` / `暂无位置信息`。 */
  text: string;
  /** 悬停完整信息：`全部位置：E: 89.0 GiB · D: 0.00 GiB`（含被主行折叠的残余盘）。 */
  title: string;
  /** 参与卡片主行文案的按盘合计（已过滤残余；全残余时回退为全部位置）。 */
  groups: readonly AppLocationGroup[];
  /** 被主行折叠掉的纯残余盘（仅用于 title；全残余回退时为空）。 */
  hidden: readonly AppLocationGroup[];
}

const EMPTY_LOCATION_SUMMARY: AppLocationSummary = {
  text: '暂无位置信息',
  title: '暂无位置信息',
  groups: [],
  hidden: [],
};

/** 裸盘符：`driveLabel` 去重冒号后转大写（`F` / `F:` → `F`）；比较/合并都用它。 */
function bareDrive(drive: string): string {
  return driveLabel(drive).replace(/:+$/, '').toUpperCase();
}

/** 按盘符合并求和；按总字节降序，同值按盘符字母升序（确定性，不依赖输入顺序）。 */
function groupByDrive(locations: readonly AppLocationInput[], keep: (bytes: number) => boolean): AppLocationGroup[] {
  const byDrive = new Map<string, number>();
  for (const loc of locations) {
    const bytes = Number.isFinite(loc.bytes) ? loc.bytes : 0;
    if (!keep(bytes)) continue;
    const key = bareDrive(loc.drive);
    byDrive.set(key, (byDrive.get(key) ?? 0) + bytes);
  }
  return [...byDrive.entries()]
    .map(([drive, bytes]): AppLocationGroup => ({ drive, bytes }))
    .sort((a, b) => {
      if (b.bytes !== a.bytes) return b.bytes - a.bytes;
      if (a.drive < b.drive) return -1;
      if (a.drive > b.drive) return 1;
      return 0;
    });
}

/**
 * 应用卡片底部位置摘要（docs/design.md §3.2/§3.3）。
 *
 * 1. 先过滤单个 `< 0.01 GiB` 的残余位置（按原始字节判断，不看四舍五入后的 0.00）；
 *    若过滤后为空（全部位置都极小），回退用全部位置避免空行；
 * 2. 同盘多位置合计（`driveLabel` 去重冒号并统一大写），按合计字节降序、同值按盘符字母；
 * 3. 1 个盘 → `单盘：E 89.0 GiB`；≥2 个盘 → `跨盘：E 62.2 GiB · D 20.0 GiB`；无位置 → `暂无位置信息`。
 * `title` 始终给出全部位置（含被折叠的残余），抽屉仍逐条列出全部位置，不折叠。
 */
export function formatAppLocations(locations: readonly AppLocationInput[]): AppLocationSummary {
  if (locations.length === 0) return EMPTY_LOCATION_SUMMARY;

  const allGroups = groupByDrive(locations, () => true);
  if (allGroups.length === 0) return EMPTY_LOCATION_SUMMARY;

  const majorGroups = groupByDrive(locations, (bytes) => bytes >= RESIDUAL_BYTES);
  // 全部位置都极小：回退用全部位置，避免卡片主行变成空信息。
  const groups = majorGroups.length > 0 ? majorGroups : allGroups;
  const shownDrives = new Set(groups.map((group) => group.drive));
  const hidden = allGroups.filter((group) => !shownDrives.has(group.drive));

  const parts = groups.map((group) => `${group.drive} ${formatGibValue(group.bytes)} GiB`);
  const text = groups.length === 1 ? `单盘：${parts[0] ?? ''}` : `跨盘：${parts.join(' · ')}`;
  const title = `全部位置：${allGroups
    .map((group) => `${group.drive}: ${formatGibValue(group.bytes)} GiB`)
    .join(' · ')}`;
  return { text, title, groups, hidden };
}
