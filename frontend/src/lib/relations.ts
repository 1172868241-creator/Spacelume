/**
 * 关联画板的纯展示辅助（无副作用、无 DOM）：
 * 节点身份/引用映射、就绪判定、方向标签与状态徽章口径（docs/design.md §3.8）。
 */
import type { RelationHit, RelationNode, RelationRef } from './bindings';

/** 节点身份键：volume + key（与目录位无关）。 */
export function relationIdentity(node: Pick<RelationNode, 'volume' | 'key'>): string {
  return `${node.volume}\u0000${node.key}`;
}

/** 从节点取出后端写接口需要的 `RelationRef`。 */
export function relationRefOf(node: Pick<RelationNode, 'volume' | 'key' | 'path' | 'folder'>): RelationRef {
  return { volume: node.volume, key: node.key, path: node.path, folder: node.folder };
}

/** 节点就绪：在线且未缺失；缺失/离线节点不可设为中心、打开位置或勾选。 */
export function isNodeReady(node: Pick<RelationNode, 'online' | 'missing'>): boolean {
  return node.online && !node.missing;
}

/** 关联命中就绪：命中本身与目标节点都未缺失，且目标在线。 */
export function isHitReady(hit: Pick<RelationHit, 'node' | 'missing'>): boolean {
  return !hit.missing && isNodeReady(hit.node);
}

/** 连线胶囊方向文案：入边 `← 类型`（邻居指向中心），出边 `类型 →`（中心指向邻居）。 */
export function relationDirectionLabel(relationType: string, incoming: boolean): string {
  const label = relationType.trim().length > 0 ? relationType : '关联';
  return incoming ? `← ${label}` : `${label} →`;
}

export type RelationTone = 'confirmed' | 'manual' | 'automatic' | 'uncertain' | 'missing' | 'offline';

export interface RelationStatus {
  label: string;
  tone: RelationTone;
}

/**
 * 命中状态徽章口径（优先级：离线 → 未找到 → 待核实 → 已确认 → 人工添加 → 有记录）。
 */
export function relationStatusOf(hit: RelationHit): RelationStatus {
  if (!hit.node.online) return { label: '磁盘离线', tone: 'offline' };
  if (hit.missing || hit.node.missing) return { label: '未找到', tone: 'missing' };
  if (hit.uncertain) return { label: '待核实', tone: 'uncertain' };
  if (hit.action === 'confirm') return { label: '已确认', tone: 'confirmed' };
  if (hit.action === 'manual') return { label: '人工添加', tone: 'manual' };
  return { label: '有记录', tone: 'automatic' };
}

/** 卡片上替代大小的状态文案；就绪且不存疑时为 null（此时显示大小或留空）。 */
export function relationCardStateLabel(hit: RelationHit): string | null {
  if (!hit.node.online) return '磁盘离线';
  if (hit.missing || hit.node.missing) return '未找到';
  if (hit.uncertain) return '待核实';
  return null;
}

/** 连线/卡片是否使用虚线：依据不确定、缺失或离线。 */
export function isHitDashed(hit: RelationHit): boolean {
  return hit.uncertain || hit.missing || hit.node.missing || !hit.node.online;
}

function comparablePath(path: string): string {
  return path
    .trim()
    .replace(/[\\/]+$/, '')
    .toLowerCase();
}

/** 两条路径是否指向同一位置（忽略首尾空白、末尾斜杠与大小写），用于合并重复展示的依据来源。 */
export function sameDisplayPath(a: string, b: string): boolean {
  return comparablePath(a) === comparablePath(b);
}

/**
 * 路径的父目录名（用于区分同名节点）：取最后一段的上一段目录名。
 * 只有盘符/根或没有父目录段时返回空串；如 `E:\SteamLibrary\steamapps\shadercache\730` → `shadercache`。
 */
export function parentDirLabel(path: string): string {
  const segments = path
    .trim()
    .replace(/[\\/]+$/, '')
    .split(/[\\/]+/);
  if (segments.length < 3) return '';
  return segments[segments.length - 2] ?? '';
}

/**
 * 路径中间省略：保留盘符（或 UNC 前缀）与尽可能多的末尾完整目录段，过长时以 `…` 省略中段；
 * 例如 `E:\SteamLibrary\steamapps\shadercache\730` → `E:\…\shadercache\730`。
 * 本身不超长、只有 ≤2 段或预算小到无法容纳省略号/末段时原样返回。
 */
export function abbreviatePath(path: string, maxChars = 26): string {
  const trimmed = path.trim();
  if (trimmed.length <= maxChars || maxChars < 12) return trimmed;
  const driveMatch = /^([A-Za-z]:[\\/]|\\\\)/.exec(trimmed);
  const prefix = driveMatch === null ? '' : (driveMatch[1] ?? '');
  const separator = '\\';
  const rest = trimmed.slice(prefix.length);
  const segments = rest.split(/[\\/]+/).filter((segment) => segment.length > 0);
  if (segments.length <= 2) return trimmed;
  // 预算为尾部目录段可用字符数：前缀 + `…` + 分隔符之外的剩余长度。
  const budget = maxChars - prefix.length - 1 - separator.length;
  if (budget <= 0) return trimmed;
  let tail = '';
  for (let index = segments.length - 1; index >= 1; index -= 1) {
    const segment = segments[index] ?? '';
    const candidate = tail.length === 0 ? segment : `${segment}${separator}${tail}`;
    if (candidate.length > budget) break;
    tail = candidate;
  }
  if (tail.length === 0) {
    const last = segments[segments.length - 1] ?? '';
    return `${prefix}…${separator}${last.slice(-Math.max(1, budget))}`;
  }
  return `${prefix}…${separator}${tail}`;
}
