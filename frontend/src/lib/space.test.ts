import { describe, expect, it } from 'vitest';
import { demoCategories, type CategoryShare } from './data';
import {
  buildSpaceSegments,
  TAIL_SEGMENT_COLOR,
  TAIL_SEGMENT_KEY,
  TAIL_SEGMENT_NAME,
  TAIL_THRESHOLD_PCT,
} from './space';

/** 构造分类；bytes 直接用「单位字节」，pct 字段不参与分段计算。 */
function cat(name: string, bytes: number, color = '#123456'): CategoryShare {
  return { name, bytes, color, pct: 0 };
}

describe('buildSpaceSegments：长尾合并', () => {
  it('demo 数据：13 类合并为 11 段，末尾「其他」汇总 < 1.5% 的三类并保留明细', () => {
    const categories = demoCategories();
    const segments = buildSpaceSegments(categories);
    expect(segments.map((segment) => segment.name)).toEqual([
      '视频',
      '游戏',
      '项目',
      '其他已用',
      '数据文件',
      '照片',
      '文档',
      '应用',
      '音乐',
      'AI 模型',
      '其他',
    ]);
    expect(segments).toHaveLength(11);
    expect(segments.length).toBeLessThan(categories.length);

    const tail = segments[segments.length - 1];
    expect(tail?.isTail).toBe(true);
    expect(tail?.key).toBe(TAIL_SEGMENT_KEY);
    expect(tail?.name).toBe(TAIL_SEGMENT_NAME);
    expect(tail?.color).toBe(TAIL_SEGMENT_COLOR);
    expect(tail?.color).toBe('var(--cat-tail)');
    expect(tail?.members.map((member) => member.name)).toEqual(['Windows 系统', '备份与归档', '下载']);

    // 合并段 bytes = 被合并小类之和
    const smallBytes = categories
      .filter((item) => ['Windows 系统', '备份与归档', '下载'].includes(item.name))
      .reduce((sum, item) => sum + item.bytes, 0);
    expect(tail?.bytes).toBe(smallBytes);
    expect(tail?.members.reduce((sum, member) => sum + member.bytes, 0)).toBe(smallBytes);

    // 保留成员明细用于 title / aria-label
    expect(tail?.label).toBe('其他：Windows 系统 26.7 GiB (1.3%) · 备份与归档 17.6 GiB (0.9%) · 下载 2.1 GiB (0.1%)');

    // 真实大类「其他已用」保留自己（不因同属中性色被并入「其他」）
    const otherUsed = segments.find((segment) => segment.name === '其他已用');
    expect(otherUsed).toBeDefined();
    expect(otherUsed?.isTail).toBe(false);
    expect(otherUsed?.color).toBe('#8d99ad');

    // 普通段 label 含分类名/大小/占比
    expect(segments[0]?.isTail).toBe(false);
    expect(segments[0]?.label).toBe('视频 780 GiB (38.8%)');
  });

  it('阈值默认 1.5%；恰等于阈值不合并（pct < threshold 才合并）', () => {
    expect(TAIL_THRESHOLD_PCT).toBe(1.5);
    // 15 / 1000 = 1.5% 恰等于阈值 → 保留；没有小类 → 不生成「其他」
    const exact = buildSpaceSegments([cat('大类', 985), cat('边界', 15)]);
    expect(exact.map((segment) => segment.name)).toEqual(['大类', '边界']);
    expect(exact.some((segment) => segment.isTail)).toBe(false);
    expect(exact[1]?.isTail).toBe(false);

    // 14.9 / 1000 = 1.49% < 1.5% → 合并
    const below = buildSpaceSegments([cat('大类', 985.1), cat('小类', 14.9)]);
    expect(below.map((segment) => segment.name)).toEqual(['大类', '其他']);
    expect(below[1]?.bytes).toBe(14.9);
    expect(below[1]?.isTail).toBe(true);
  });

  it('thresholdPct 可覆盖；tailColor 可覆盖', () => {
    // 默认 10% < 1.5% 不成立；覆盖 thresholdPct: 10 后 10% 恰等于阈值不合并
    const exact = buildSpaceSegments([cat('A', 900), cat('B', 100)], { thresholdPct: 10, tailColor: 'var(--my-tail)' });
    expect(exact.map((segment) => segment.name)).toEqual(['A', 'B']);

    const merged = buildSpaceSegments([cat('A', 910), cat('B', 90)], { thresholdPct: 10, tailColor: 'var(--my-tail)' });
    expect(merged.map((segment) => segment.name)).toEqual(['A', '其他']);
    expect(merged[1]?.color).toBe('var(--my-tail)');
    expect(merged[1]?.label).toBe('其他：B 90 B (9.0%)');
  });

  it('没有小类时不生成「其他」；按字节降序输出', () => {
    const segments = buildSpaceSegments([cat('小', 20), cat('大', 60), cat('中', 20)]);
    expect(segments.map((segment) => segment.name)).toEqual(['大', '小', '中']);
    expect(segments.every((segment) => !segment.isTail)).toBe(true);
    expect(segments.every((segment) => segment.members.length === 0)).toBe(true);
  });

  it('排序稳定：同字节按输入顺序；长尾「其他」固定末尾，成员按字节降序、同值按输入顺序', () => {
    // 合计 1000；C 最大，A/B 同字节 → 先 A 后 B（输入顺序）；长尾 X/Y 各 0.3% 且同字节 → 先 X 后 Y
    const segments = buildSpaceSegments([cat('A', 300), cat('B', 300), cat('C', 394), cat('X', 3), cat('Y', 3)]);
    expect(segments.map((segment) => segment.name)).toEqual(['C', 'A', 'B', '其他']);
    expect(segments[3]?.members.map((member) => member.name)).toEqual(['X', 'Y']);

    // 长尾段字节比部分普通段大，仍固定放末尾
    const bigTail = buildSpaceSegments([cat('大', 9850), cat('小1', 140), cat('小2', 10)]);
    expect(bigTail.map((segment) => segment.name)).toEqual(['大', '其他']);
    // 小1 占 1.4% < 1.5% 被合并；小2 0.1% 被合并 → 其他 1.5%
    expect(bigTail[1]?.bytes).toBe(150);
  });

  it('跳过 bytes <= 0 的类别（零值、负数、非有限值）', () => {
    const segments = buildSpaceSegments([
      cat('零', 0),
      cat('负', -100),
      cat('有效', 100),
      cat('另一个有效', 100),
      cat('NaN', Number.NaN),
    ]);
    expect(segments.map((segment) => segment.name)).toEqual(['有效', '另一个有效']);
    expect(segments.every((segment) => segment.bytes > 0)).toBe(true);

    expect(buildSpaceSegments([cat('零', 0), cat('负', -1)])).toEqual([]);
    expect(buildSpaceSegments([])).toEqual([]);
  });

  it('全部类别都低于阈值 → 只生成一个「其他」段，含全部成员', () => {
    // 覆盖 thresholdPct: 60 → 三类（50% / 33.3% / 16.7%）都小于阈值，全部并入「其他」
    const segments = buildSpaceSegments([cat('A', 3), cat('B', 2), cat('C', 1)], { thresholdPct: 60 });
    expect(segments).toHaveLength(1);
    expect(segments[0]?.isTail).toBe(true);
    expect(segments[0]?.name).toBe('其他');
    expect(segments[0]?.bytes).toBe(6);
    expect(segments[0]?.members.map((member) => member.name)).toEqual(['A', 'B', 'C']);
    expect(segments[0]?.label).toBe('其他：A 3 B (50.0%) · B 2 B (33.3%) · C 1 B (16.7%)');
  });

  it('普通段保留自己的数据色与 isTail=false', () => {
    const segments = buildSpaceSegments([cat('照片', 80, '#7cc4ff'), cat('小', 20, '#ffb86b')], { thresholdPct: 25 });
    expect(segments.map((segment) => segment.name)).toEqual(['照片', '其他']);
    expect(segments[0]?.color).toBe('#7cc4ff');
    expect(segments[0]?.isTail).toBe(false);
    expect(segments[1]?.members[0]?.color).toBe('#ffb86b');
    expect(segments[1]?.color).toBe('var(--cat-tail)');
  });
});
