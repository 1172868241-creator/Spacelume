import type { CategoryShare } from '../lib/data';
import { formatBytes, formatPercent, percentOf } from '../lib/format';

export interface CatLegendProps {
  categories: readonly CategoryShare[];
  /** 点击「其他已用」行时打开手动改分类；未提供时该行不可点击。 */
  onOtherUsedClick?: () => void;
}

/**
 * 总览「空间分布」下方的两列分类图例（docs/design.md §3.2）：
 * 固定三列网格「8px 色点 | 分类名（单行省略 + title）| 92px 数值（右对齐、tabular-nums）」；
 * 去掉了名称后的 4px 迷你条；固定分类全部显示，按大小降序，整项 title 给出名称/大小/占比。
 */
export function CatLegend({ categories, onOtherUsedClick }: CatLegendProps) {
  const sorted = [...categories].sort((a, b) => b.bytes - a.bytes);
  const total = sorted.reduce((sum, item) => sum + item.bytes, 0);
  return (
    <div className="catlist">
      {sorted.map((item) => {
        const label = `${item.name} ${formatBytes(item.bytes)} (${formatPercent(percentOf(item.bytes, total))})`;
        const clickable = item.name === '其他已用' && onOtherUsedClick !== undefined;
        if (clickable) {
          return (
            <button
              type="button"
              className="cat cat-clickable"
              key={item.name}
              title={`${label} · 点击打开手动改分类`}
              onClick={onOtherUsedClick}
            >
              <span className="dot" style={{ background: item.color }} />
              <span className="name" title={item.name}>
                {item.name}
              </span>
              <span className="val">{formatBytes(item.bytes)}</span>
            </button>
          );
        }
        return (
          <div className="cat" key={item.name} title={label}>
            <span className="dot" style={{ background: item.color }} />
            <span className="name" title={item.name}>
              {item.name}
            </span>
            <span className="val">{formatBytes(item.bytes)}</span>
          </div>
        );
      })}
    </div>
  );
}
