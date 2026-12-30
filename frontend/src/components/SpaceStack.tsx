import type { CategoryShare } from '../lib/data';
import { buildSpaceSegments } from '../lib/space';

export interface SpaceStackProps {
  categories: readonly CategoryShare[];
  /** 点击任意分段（总览传 `() => onNavigate('categories')`）。 */
  onSelect?(): void;
}

/**
 * 总览空间分布的分段条（docs/design.md §3.2）：按 `lib/space.ts` 的 `buildSpaceSegments`
 * 把占比 < 1.5% 的长尾并入末尾「其他」段；每段是可点击的 `<button class="stack-seg">`，
 * `flex-grow = bytes`、`flex-basis: 0`、`min-width: 6px`，不再是一排不可点的 `<span>`。
 */
export function SpaceStack({ categories, onSelect }: SpaceStackProps) {
  const segments = buildSpaceSegments(categories);
  return (
    <div className="stack">
      {segments.map((segment) => (
        <button
          key={segment.key}
          type="button"
          className="stack-seg"
          style={{ flexGrow: segment.bytes, flexBasis: 0, minWidth: '6px', background: segment.color }}
          title={segment.label}
          aria-label={segment.label}
          onClick={() => onSelect?.()}
        />
      ))}
    </div>
  );
}
