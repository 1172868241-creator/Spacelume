import { describe, expect, it } from 'vitest';
import {
  BOARD_DEFAULTS,
  BOARD_MAX_ZOOM,
  BOARD_MIN_ZOOM,
  BOARD_ZOOM_STEP,
  clampBoardZoom,
  computeBoardLayout,
  fitBoardZoom,
  initialBoardZoom,
  normalizeNeighborCount,
} from './boardLayout';
import type { BoardNeighborPlacement } from './boardLayout';

function tile(layout: ReturnType<typeof computeBoardLayout>, index: number): BoardNeighborPlacement {
  const item = layout.neighbors[index];
  if (item === undefined) throw new Error(`缺少第 ${index} 个邻居`);
  return item;
}

function isFiniteNumber(value: number): boolean {
  return Number.isFinite(value);
}

describe('boardLayout：画布 / 节点 / 连线 / 标签坐标', () => {
  it('0 个邻居：无连线、画布尺寸为正、中心卡片居中', () => {
    const layout = computeBoardLayout(0);
    expect(layout.neighbors).toEqual([]);
    expect(layout.edges).toEqual([]);
    expect(layout.width).toBeGreaterThan(0);
    expect(layout.height).toBeGreaterThanOrEqual(BOARD_DEFAULTS.minHeight);
    expect(layout.center.side).toBe('center');
    expect(layout.center.x).toBeGreaterThan(0);
    expect(layout.center.y).toBeGreaterThan(0);
    expect(layout.center.x * 2 + layout.center.width).toBeCloseTo(layout.width, 5);
    expect(layout.center.y * 2 + layout.center.height).toBeCloseTo(layout.height, 5);
  });

  it('1 个邻居：位于右列，连线从中心右缘到邻居左缘且为三次贝塞尔；标签中点落在画布内', () => {
    const layout = computeBoardLayout(1);
    expect(layout.neighbors).toHaveLength(1);
    expect(layout.edges).toHaveLength(1);
    const first = tile(layout, 0);
    const edge = layout.edges[0];
    if (edge === undefined) throw new Error('缺少连线');
    expect(first.side).toBe('right');
    expect(first.index).toBe(0);
    expect(first.x).toBeGreaterThan(layout.center.x + layout.center.width);
    expect(edge.path).toMatch(/^M [\d.-]+ [\d.-]+ C [\d.-]+ [\d.-]+ [\d.-]+ [\d.-]+ [\d.-]+ [\d.-]+$/);
    expect(edge.path).not.toContain('NaN');
    expect(edge.start.x).toBeCloseTo(layout.center.x + layout.center.width, 5);
    expect(edge.start.y).toBeCloseTo(layout.center.y + layout.center.height / 2, 5);
    expect(edge.end.x).toBeCloseTo(first.x, 5);
    expect(edge.end.y).toBeCloseTo(first.y + first.height / 2, 5);
    expect(edge.label.x).toBeGreaterThan(edge.start.x);
    expect(edge.label.x).toBeLessThan(edge.end.x);
    expect(edge.label.x).toBeGreaterThanOrEqual(0);
    expect(edge.label.x).toBeLessThanOrEqual(layout.width);
    expect(edge.label.y).toBeGreaterThanOrEqual(0);
    expect(edge.label.y).toBeLessThanOrEqual(layout.height);
  });

  it('2 个与 5 个邻居：左右交替分列（偶数下标右列、奇数下标左列），两侧对称且同列不重叠', () => {
    const two = computeBoardLayout(2);
    expect(two.neighbors.map((item) => item.side)).toEqual(['right', 'left']);
    const right = tile(two, 0);
    const left = tile(two, 1);
    expect(left.x + left.width).toBeLessThan(two.center.x);
    expect(right.x).toBeGreaterThan(two.center.x + two.center.width);
    expect(two.center.x - (left.x + left.width)).toBeCloseTo(right.x - (two.center.x + two.center.width), 5);
    expect(two.edges[1]?.side).toBe('left');
    expect(two.edges[1]?.start.x).toBeCloseTo(two.center.x, 5);
    expect(two.edges[1]?.end.x).toBeCloseTo(left.x + left.width, 5);

    const five = computeBoardLayout(5);
    expect(five.neighbors.map((item) => item.side)).toEqual(['right', 'left', 'right', 'left', 'right']);
    const rights = five.neighbors.filter((item) => item.side === 'right');
    for (let index = 1; index < rights.length; index += 1) {
      const previous = rights[index - 1];
      const current = rights[index];
      if (previous === undefined || current === undefined) throw new Error('缺少同列邻居');
      expect(current.x).toBe(previous.x);
      expect(current.y).toBeGreaterThanOrEqual(previous.y + previous.height);
    }
    const sumX = five.center.x * 2 + five.center.width;
    expect(sumX).toBeCloseTo(five.width, 5);
  });

  it('24 个邻居：坐标全部有限、画布随列高增长、连线/标签一一对应，任意两张卡片不重叠', () => {
    const layout = computeBoardLayout(24);
    expect(layout.neighbors).toHaveLength(24);
    expect(layout.edges).toHaveLength(24);
    expect(layout.height).toBeGreaterThan(computeBoardLayout(4).height);
    for (const item of layout.neighbors) {
      expect(isFiniteNumber(item.x)).toBe(true);
      expect(isFiniteNumber(item.y)).toBe(true);
      expect(isFiniteNumber(item.width)).toBe(true);
      expect(isFiniteNumber(item.height)).toBe(true);
      expect(item.x).toBeGreaterThanOrEqual(0);
      expect(item.y).toBeGreaterThanOrEqual(0);
      expect(item.x + item.width).toBeLessThanOrEqual(layout.width);
      expect(item.y + item.height).toBeLessThanOrEqual(layout.height);
    }
    for (let first = 0; first < layout.neighbors.length; first += 1) {
      const a = layout.neighbors[first];
      if (a === undefined) throw new Error('缺少邻居');
      for (let second = first + 1; second < layout.neighbors.length; second += 1) {
        const b = layout.neighbors[second];
        if (b === undefined) throw new Error('缺少邻居');
        const overlapX = a.x < b.x + b.width && b.x < a.x + a.width;
        const overlapY = a.y < b.y + b.height && b.y < a.y + a.height;
        expect(overlapX && overlapY).toBe(false);
      }
    }
    layout.edges.forEach((edge, index) => {
      expect(edge.index).toBe(index);
      expect(edge.path).toMatch(/^M /);
      expect(edge.path).not.toContain('NaN');
      expect(edge.path).not.toContain('Infinity');
      expect(isFiniteNumber(edge.label.x)).toBe(true);
      expect(isFiniteNumber(edge.label.y)).toBe(true);
      expect(edge.label.x).toBeGreaterThanOrEqual(0);
      expect(edge.label.x).toBeLessThanOrEqual(layout.width);
    });
  });

  it('非法输入容错：NaN/负数/小数邻居数量规范化，非法或负的选项回退默认且无 NaN/负尺寸', () => {
    expect(normalizeNeighborCount(2.9)).toBe(2);
    expect(normalizeNeighborCount(-3)).toBe(0);
    expect(normalizeNeighborCount(Number.NaN)).toBe(0);
    const layout = computeBoardLayout(Number.NaN, {
      cardWidth: -10,
      cardHeight: 0,
      centerWidth: Number.NaN,
      centerHeight: Number.POSITIVE_INFINITY,
      columnGap: 0,
      rowGap: -5,
      sidePadding: -1,
      minHeight: 0,
    });
    expect(layout.neighbors).toEqual([]);
    expect(layout.width).toBeGreaterThan(0);
    expect(layout.height).toBeGreaterThan(0);
    expect(isFiniteNumber(layout.center.x)).toBe(true);
    expect(isFiniteNumber(layout.center.y)).toBe(true);
    expect(layout.center.width).toBe(BOARD_DEFAULTS.centerWidth);
    expect(layout.center.height).toBe(BOARD_DEFAULTS.centerHeight);
    const one = computeBoardLayout(1, { rowGap: -5, minHeight: 0 });
    expect(one.neighbors).toHaveLength(1);
    expect(one.height).toBeGreaterThan(0);
    expect(one.edges[0]?.path).not.toContain('NaN');
  });

  it('自定义卡片尺寸与间距生效：placement 宽高与中心/邻居坐标随之变化', () => {
    const layout = computeBoardLayout(2, {
      centerWidth: 200,
      centerHeight: 100,
      cardWidth: 180,
      cardHeight: 70,
      columnGap: 80,
      rowGap: 10,
      sidePadding: 20,
      minHeight: 300,
    });
    expect(layout.center.width).toBe(200);
    expect(layout.center.height).toBe(100);
    expect(layout.neighbors.every((item) => item.width === 180 && item.height === 70)).toBe(true);
    expect(layout.width).toBe(20 * 2 + 180 * 2 + 200 + 80 * 2);
    expect(tile(layout, 0).x).toBe(layout.width - 20 - 180);
    expect(tile(layout, 1).x).toBe(20);
    expect(tile(layout, 0).y).toBe(tile(layout, 1).y);
  });
});

describe('boardLayout：缩放口径', () => {
  it('clampBoardZoom 夹在 50–150、取整；非法值回退 100', () => {
    expect(clampBoardZoom(100)).toBe(100);
    expect(clampBoardZoom(10)).toBe(BOARD_MIN_ZOOM);
    expect(clampBoardZoom(999)).toBe(BOARD_MAX_ZOOM);
    expect(clampBoardZoom(73.6)).toBe(74);
    expect(clampBoardZoom(Number.NaN)).toBe(100);
    expect(BOARD_MIN_ZOOM).toBe(50);
    expect(BOARD_MAX_ZOOM).toBe(150);
    expect(BOARD_ZOOM_STEP).toBe(10);
  });

  it('fitBoardZoom 按容器宽度 / 画布宽度算整数百分比并夹在范围；宽度不可用时回退 100', () => {
    const layout = computeBoardLayout(3);
    expect(fitBoardZoom(layout.width, layout.width)).toBe(100);
    expect(fitBoardZoom(layout.width / 2, layout.width)).toBe(50);
    expect(fitBoardZoom(layout.width * 1.2, layout.width)).toBe(120);
    expect(fitBoardZoom(layout.width * 4, layout.width)).toBe(150);
    expect(fitBoardZoom(layout.width * 0.1, layout.width)).toBe(50);
    expect(fitBoardZoom(0, layout.width)).toBe(100);
    expect(fitBoardZoom(layout.width, 0)).toBe(100);
    expect(fitBoardZoom(Number.NaN, layout.width)).toBe(100);
    // 向下取整：缩放后画布宽度不超过容器（900/940≈95.74% → 95%，940×95%=893 ≤ 900）。
    expect(fitBoardZoom(layout.width * 0.9574, layout.width)).toBe(95);
    expect(layout.width * 0.95).toBeLessThanOrEqual(layout.width * 0.9574);
  });

  it('initialBoardZoom 仅在画布宽于容器时缩小，容器更宽不放大，宽度不可用时回退 100', () => {
    const layout = computeBoardLayout(3);
    expect(initialBoardZoom(layout.width - 52, layout.width)).toBe(94);
    expect(initialBoardZoom(layout.width, layout.width)).toBe(100);
    expect(initialBoardZoom(layout.width * 2, layout.width)).toBe(100);
    expect(initialBoardZoom(layout.width * 0.1, layout.width)).toBe(BOARD_MIN_ZOOM);
    expect(initialBoardZoom(0, layout.width)).toBe(100);
    expect(initialBoardZoom(layout.width, 0)).toBe(100);
    expect(initialBoardZoom(Number.NaN, layout.width)).toBe(100);
    // 真实默认视口（画布内宽 854、画布宽 940）→ 90%（854/940≈90.85%），缩放后 846 ≤ 854，不产生横向滚动条。
    expect(initialBoardZoom(layout.width - 86, layout.width)).toBe(90);
    expect(layout.width * 0.9).toBeLessThanOrEqual(layout.width - 86);
  });
});
