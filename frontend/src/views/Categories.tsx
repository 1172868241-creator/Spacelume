import { CatRow } from '../components/CatRow';
import { PageHeader } from '../components/Topbar';
import type { CategoryShare } from '../lib/data';
import { formatBytes } from '../lib/format';

export interface CategoriesViewProps {
  /** 按大小降序的固定 13 个分类。 */
  categories: readonly CategoryShare[];
  usedBytes: number;
}

/** 分类页（docs/design.md §3.4）：PageHeader + 单卡 13 行，每行色点 + 名称 + 相对最大分类的条 + 大小 + 百分比。 */
export function CategoriesView({ categories, usedBytes }: CategoriesViewProps) {
  const maxBytes = categories.reduce((max, item) => Math.max(max, item.bytes), 0);
  return (
    <section className="view" data-view="categories">
      <PageHeader title="分类" subtitle={`全部磁盘按分类汇总 · 合计 ${formatBytes(usedBytes)}`} />
      <div className="card">
        {categories.length > 0 ? (
          <div className="catrows">
            {categories.map((item) => (
              <CatRow key={item.name} category={item} maxBytes={maxBytes} />
            ))}
          </div>
        ) : (
          <div className="empty">暂无分类数据</div>
        )}
      </div>
    </section>
  );
}
