/**
 * 空间分布分段条的纯计算（docs/design.md §3.2 SpaceStack）。
 *
 * - 跳过 `bytes <= 0`（及非有限值）的类别；
 * - 占比 `< thresholdPct`（默认 `TAIL_THRESHOLD_PCT = 1.5`）的小类合并为末尾一个「其他」段，
 *   颜色 `var(--cat-tail)`；恰等于阈值不合并；没有小类时不生成「其他」；
 * - 真实大类（如「其他已用」）保留自己，不因同属中性色而被合并；
 * - 合并段保留成员明细与 tooltip 文案；输出按字节降序、同值按原始顺序稳定排序，「其他」固定末尾。
 */
import type { CategoryShare } from './data';
import { formatBytes, formatPercent, percentOf } from './format';

export const TAIL_THRESHOLD_PCT = 1.5;
export const TAIL_SEGMENT_KEY = 'tail';
export const TAIL_SEGMENT_NAME = '其他';
export const TAIL_SEGMENT_COLOR = 'var(--cat-tail)';

/** 浮点容差：避免 15/1000*100 这类恰好等于阈值的值因二进制误差被误判为 `< 阈值`。 */
const PCT_EPSILON = 1e-9;

export interface SpaceSegmentMember {
  name: string;
  bytes: number;
  /** 占全部有效类别合计的百分比（0～100）。 */
  pct: number;
  color: string;
}

export interface SpaceSegment {
  /** React key：普通段 `cat:<name>`，长尾段固定 `tail`。 */
  key: string;
  name: string;
  bytes: number;
  /** 占全部有效类别合计的百分比（0～100）。 */
  pct: number;
  /** CSS 颜色：普通段为分类数据色，长尾段为 `var(--cat-tail)` 或选项覆盖值。 */
  color: string;
  isTail: boolean;
  /** 被合并的小类明细（仅长尾段非空，按字节降序、同值按原始顺序）。 */
  members: readonly SpaceSegmentMember[];
  /** `title` / `aria-label` 文案：普通段 `名称 大小 (占比%)`；长尾段带 `其他：` 与逐项明细。 */
  label: string;
}

export interface BuildSpaceSegmentsOptions {
  /** 覆盖合并阈值（百分比），便于测试边界；默认 1.5。 */
  thresholdPct?: number;
  /** 覆盖长尾段颜色；默认 `var(--cat-tail)`。 */
  tailColor?: string;
}

interface IndexedCategory {
  item: CategoryShare;
  index: number;
  pct: number;
}

function compareByBytesDesc(a: { bytes: number; index: number }, b: { bytes: number; index: number }): number {
  if (b.bytes !== a.bytes) return b.bytes - a.bytes;
  return a.index - b.index;
}

function segmentLabel(name: string, bytes: number, pct: number): string {
  return `${name} ${formatBytes(bytes)} (${formatPercent(pct)})`;
}

export function buildSpaceSegments(
  categories: readonly CategoryShare[],
  options: BuildSpaceSegmentsOptions = {},
): SpaceSegment[] {
  const threshold = options.thresholdPct ?? TAIL_THRESHOLD_PCT;
  const tailColor = options.tailColor ?? TAIL_SEGMENT_COLOR;

  const valid = categories
    .map((item, index) => ({ item, index }))
    .filter(({ item }) => Number.isFinite(item.bytes) && item.bytes > 0);
  const total = valid.reduce((sum, { item }) => sum + item.bytes, 0);
  if (total <= 0) return [];

  const indexed: IndexedCategory[] = valid.map(({ item, index }) => ({
    item,
    index,
    pct: percentOf(item.bytes, total),
  }));

  const regular: { seg: SpaceSegment; index: number }[] = [];
  const tails: IndexedCategory[] = [];
  for (const entry of indexed) {
    if (entry.pct < threshold - PCT_EPSILON) {
      tails.push(entry);
      continue;
    }
    regular.push({
      index: entry.index,
      seg: {
        key: `cat:${entry.item.name}`,
        name: entry.item.name,
        bytes: entry.item.bytes,
        pct: entry.pct,
        color: entry.item.color,
        isTail: false,
        members: [],
        label: segmentLabel(entry.item.name, entry.item.bytes, entry.pct),
      },
    });
  }
  regular.sort((a, b) =>
    compareByBytesDesc({ bytes: a.seg.bytes, index: a.index }, { bytes: b.seg.bytes, index: b.index }),
  );

  const segments = regular.map(({ seg }) => seg);
  if (tails.length > 0) {
    const orderedTails = [...tails].sort((a, b) =>
      compareByBytesDesc({ bytes: a.item.bytes, index: a.index }, { bytes: b.item.bytes, index: b.index }),
    );
    const members: SpaceSegmentMember[] = orderedTails.map(({ item, pct }) => ({
      name: item.name,
      bytes: item.bytes,
      pct,
      color: item.color,
    }));
    const bytes = members.reduce((sum, member) => sum + member.bytes, 0);
    const pct = percentOf(bytes, total);
    const label = `${TAIL_SEGMENT_NAME}：${members
      .map((member) => segmentLabel(member.name, member.bytes, member.pct))
      .join(' · ')}`;
    segments.push({
      key: TAIL_SEGMENT_KEY,
      name: TAIL_SEGMENT_NAME,
      bytes,
      pct,
      color: tailColor,
      isTail: true,
      members,
      label,
    });
  }
  return segments;
}
