import type { CategoryShare } from '../lib/data';
import { formatBytes, formatPercent, percentOf } from '../lib/format';

export interface CatRowProps {
  category: CategoryShare;
  maxBytes: number;
}

/**
 * 分类页行（docs/design.md §3.4）：9px 色点 + 名称（124px，单行省略 + title）+
 * 相对最大分类的 8px 条 + 大小（96px）+ 百分比（52px）；数值列 tabular-nums。
 */
export function CatRow({ category, maxBytes }: CatRowProps) {
  return (
    <div className="catrow">
      <span className="dot" style={{ background: category.color }} />
      <span className="cname" title={category.name}>
        {category.name}
      </span>
      <span className="cbar">
        <i
          style={{
            width: `${percentOf(category.bytes, maxBytes).toFixed(1)}%`,
            background: category.color,
          }}
        />
      </span>
      <span className="cval">{formatBytes(category.bytes)}</span>
      <span className="cpc">{formatPercent(category.pct)}</span>
    </div>
  );
}
