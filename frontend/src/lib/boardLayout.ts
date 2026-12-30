/**
 * 关联画板布局纯函数（docs/design.md §3.8）：
 * 按邻居数量计算画布尺寸、中心卡片与左右两列邻居卡片坐标、三次贝塞尔连线 path 与胶囊标签中点。
 *
 * 坐标单位与 SVG viewBox 一致（CSS px）；卡片坐标对应绝对定位的 left/top。
 * 不产生 NaN/负尺寸；邻居数量再多也只增列高（同列垂直堆叠，间距 = rowGap）。
 */

export interface BoardPoint {
  x: number;
  y: number;
}

export interface BoardCardSize {
  width: number;
  height: number;
}

export interface BoardLayoutOptions {
  centerWidth?: number;
  centerHeight?: number;
  cardWidth?: number;
  cardHeight?: number;
  /** 中心列与两侧邻居列之间的水平间距（连线走廊）。 */
  columnGap?: number;
  /** 同列相邻卡片之间的垂直间距。 */
  rowGap?: number;
  /** 画布四周留白。 */
  sidePadding?: number;
  /** 画布最小高度。 */
  minHeight?: number;
}

export interface BoardCenterPlacement extends BoardCardSize, BoardPoint {
  side: 'center';
}

export interface BoardNeighborPlacement extends BoardCardSize, BoardPoint {
  side: 'left' | 'right';
  /** 对应可见邻居在原列表中的下标（从 0 开始，偶数在右列、奇数在左列）。 */
  index: number;
}

export interface BoardEdge {
  index: number;
  side: 'left' | 'right';
  start: BoardPoint;
  end: BoardPoint;
  control1: BoardPoint;
  control2: BoardPoint;
  /** 三次贝塞尔 path 字符串（`M ... C ...`），无 NaN。 */
  path: string;
  /** 曲线 t=0.5 处的点，用于放置类型胶囊。 */
  label: BoardPoint;
}

export interface BoardLayout {
  width: number;
  height: number;
  center: BoardCenterPlacement;
  neighbors: BoardNeighborPlacement[];
  edges: BoardEdge[];
}

export const BOARD_DEFAULTS = {
  centerWidth: 212,
  centerHeight: 112,
  cardWidth: 224,
  cardHeight: 108,
  columnGap: 120,
  rowGap: 14,
  sidePadding: 20,
  minHeight: 500,
} as const;

export const BOARD_MIN_ZOOM = 50;
export const BOARD_MAX_ZOOM = 150;
export const BOARD_ZOOM_STEP = 10;

function positive(value: number | undefined, fallback: number): number {
  return value !== undefined && Number.isFinite(value) && value > 0 ? value : fallback;
}

function nonNegative(value: number | undefined, fallback: number): number {
  return value !== undefined && Number.isFinite(value) && value >= 0 ? value : fallback;
}

function round1(value: number): number {
  return Math.round(value * 10) / 10;
}

function fmt(value: number): string {
  const rounded = round1(Number.isFinite(value) ? value : 0);
  return Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(1);
}

function point(x: number, y: number): BoardPoint {
  return { x: round1(x), y: round1(y) };
}

/** 三次贝塞尔在 t=0.5 处的坐标：(P0 + 3·P1 + 3·P2 + P3) / 8。 */
function cubicMidpoint(start: BoardPoint, control1: BoardPoint, control2: BoardPoint, end: BoardPoint): BoardPoint {
  return point(
    (start.x + 3 * control1.x + 3 * control2.x + end.x) / 8,
    (start.y + 3 * control1.y + 3 * control2.y + end.y) / 8,
  );
}

/** 规范化邻居数量：NaN/负数/小数回退或取整到非负整数。 */
export function normalizeNeighborCount(count: number): number {
  if (!Number.isFinite(count) || count <= 0) return 0;
  return Math.floor(count);
}

/**
 * 计算画板布局。
 * 邻居按原顺序左右交替分列：index 0 在右列、index 1 在左列……每列按 `rowGap` 自上而下堆叠并整体垂直居中；
 * 中心卡片位于画布正中。画布宽度固定为「两侧留白 + 两列卡片 + 中心卡片 + 两条连线走廊」。
 */
export function computeBoardLayout(count: number, options: BoardLayoutOptions = {}): BoardLayout {
  const total = normalizeNeighborCount(count);
  const centerWidth = positive(options.centerWidth, BOARD_DEFAULTS.centerWidth);
  const centerHeight = positive(options.centerHeight, BOARD_DEFAULTS.centerHeight);
  const cardWidth = positive(options.cardWidth, BOARD_DEFAULTS.cardWidth);
  const cardHeight = positive(options.cardHeight, BOARD_DEFAULTS.cardHeight);
  const columnGap = positive(options.columnGap, BOARD_DEFAULTS.columnGap);
  const rowGap = nonNegative(options.rowGap, BOARD_DEFAULTS.rowGap);
  const sidePadding = nonNegative(options.sidePadding, BOARD_DEFAULTS.sidePadding);
  const minHeight = positive(options.minHeight, BOARD_DEFAULTS.minHeight);

  const width = sidePadding * 2 + cardWidth * 2 + centerWidth + columnGap * 2;
  const rightCount = Math.ceil(total / 2);
  const leftCount = Math.floor(total / 2);
  const columnHeight = (columnCount: number): number =>
    columnCount === 0 ? 0 : columnCount * cardHeight + (columnCount - 1) * rowGap;
  const contentHeight = Math.max(centerHeight, columnHeight(rightCount), columnHeight(leftCount));
  const height = Math.max(minHeight, contentHeight + sidePadding * 2);

  const center: BoardCenterPlacement = {
    side: 'center',
    x: round1((width - centerWidth) / 2),
    y: round1((height - centerHeight) / 2),
    width: centerWidth,
    height: centerHeight,
  };
  const leftX = sidePadding;
  const rightX = width - sidePadding - cardWidth;
  const rightStartY = (height - columnHeight(rightCount)) / 2;
  const leftStartY = (height - columnHeight(leftCount)) / 2;
  const step = cardHeight + rowGap;

  const neighbors: BoardNeighborPlacement[] = [];
  const edges: BoardEdge[] = [];
  for (let index = 0; index < total; index += 1) {
    const side: 'left' | 'right' = index % 2 === 0 ? 'right' : 'left';
    const row = Math.floor(index / 2);
    const x = side === 'right' ? rightX : leftX;
    const y = side === 'right' ? rightStartY + row * step : leftStartY + row * step;
    const placement: BoardNeighborPlacement = {
      side,
      index,
      x: round1(x),
      y: round1(y),
      width: cardWidth,
      height: cardHeight,
    };
    neighbors.push(placement);

    // 连线从中心卡片边缘出发，落到邻居卡片朝向中心的一侧边缘中点。
    const centerMidY = center.y + center.height / 2;
    const neighborMidY = placement.y + placement.height / 2;
    const start = side === 'right' ? point(center.x + center.width, centerMidY) : point(center.x, centerMidY);
    const end =
      side === 'right' ? point(placement.x, neighborMidY) : point(placement.x + placement.width, neighborMidY);
    const span = Math.abs(end.x - start.x);
    const handle = Math.max(36, span * 0.55);
    const direction = side === 'right' ? 1 : -1;
    const control1 = point(start.x + direction * handle, start.y);
    const control2 = point(end.x - direction * handle, end.y);
    const path = `M ${fmt(start.x)} ${fmt(start.y)} C ${fmt(control1.x)} ${fmt(control1.y)} ${fmt(control2.x)} ${fmt(control2.y)} ${fmt(end.x)} ${fmt(end.y)}`;
    edges.push({
      index,
      side,
      start,
      end,
      control1,
      control2,
      path,
      label: cubicMidpoint(start, control1, control2, end),
    });
  }

  return { width: round1(width), height: round1(height), center, neighbors, edges };
}

/** 把缩放百分比夹在 50–150；非法值回退 100。 */
export function clampBoardZoom(percent: number, min = BOARD_MIN_ZOOM, max = BOARD_MAX_ZOOM): number {
  const safe = Number.isFinite(percent) ? Math.round(percent) : 100;
  return Math.min(max, Math.max(min, safe));
}

/**
 * 适应窗口：容器宽度 / 画布宽度，向下取整为整数百分比并夹在 50–150
 * （不向上取整，避免缩放后比容器宽出不到 1px 而出现横向滚动条）。
 * 容器或画布宽度不可用（≤0、非有限数，例如未布局的 jsdom）时回退 100。
 */
export function fitBoardZoom(
  containerWidth: number,
  boardWidth: number,
  min = BOARD_MIN_ZOOM,
  max = BOARD_MAX_ZOOM,
): number {
  if (!Number.isFinite(containerWidth) || !Number.isFinite(boardWidth) || containerWidth <= 0 || boardWidth <= 0) {
    return 100;
  }
  return clampBoardZoom(Math.floor((containerWidth / boardWidth) * 100), min, max);
}

/**
 * 进入画板或切换中心时的初始缩放：画布宽于容器时缩小到刚好容纳（不低于最小缩放），
 * 容器足够宽时保持 100%（不自动放大）；容器宽度不可用（如未布局）时回退 100。
 */
export function initialBoardZoom(containerWidth: number, boardWidth: number): number {
  if (!Number.isFinite(containerWidth) || !Number.isFinite(boardWidth) || containerWidth <= 0 || boardWidth <= 0) {
    return 100;
  }
  if (containerWidth >= boardWidth) return 100;
  return fitBoardZoom(containerWidth, boardWidth);
}
