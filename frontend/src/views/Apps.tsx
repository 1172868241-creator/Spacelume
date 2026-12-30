import { AppCard } from '../components/AppCard';
import { Segmented, type AppKindFilter } from '../components/Segmented';
import { PageHeader } from '../components/Topbar';
import type { AppSummary } from '../lib/data';

export interface AppsViewProps {
  /** 已经按类型分段 + 全局搜索词过滤、按大小降序（由 App 准备）。 */
  apps: readonly AppSummary[];
  /** 应用 id → 真实图标 data URL；缺省或某项缺图时卡片回退为字形徽章。 */
  icons?: Readonly<Record<string, string>>;
  kind: AppKindFilter;
  onKindChange(kind: AppKindFilter): void;
  onOpenApp(id: string): void;
}

/**
 * 应用与游戏页（docs/design.md §3.3）：自己的 PageHeader + 全部/应用/游戏分段筛选 +
 * 应用卡栅格 + 空态。搜索框已统一到全局顶栏，本页不再有页内搜索。
 */
export function AppsView({ apps, icons, kind, onKindChange, onOpenApp }: AppsViewProps) {
  return (
    <section className="view" data-view="apps">
      <PageHeader title="应用与游戏" subtitle="散落在多块磁盘、多个目录里的文件，合并到同一个应用 / 游戏名下" />
      <div className="toolbar">
        <Segmented value={kind} onChange={onKindChange} />
        <span className="hint">按占用大小排序 · 点击卡片查看合并明细</span>
      </div>
      {apps.length > 0 ? (
        <div className="apps">
          {apps.map((app) => (
            <AppCard key={app.id} app={app} icon={icons?.[app.id]} onOpen={onOpenApp} />
          ))}
        </div>
      ) : (
        <div className="empty">没有匹配的应用，换个关键词试试</div>
      )}
    </section>
  );
}
