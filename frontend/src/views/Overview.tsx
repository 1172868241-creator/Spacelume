import { useState } from 'react';
import { AppCard } from '../components/AppCard';
import { CatLegend } from '../components/CatLegend';
import { DiskRow } from '../components/DiskRow';
import { ListIcon } from '../components/icons';
import { KpiCard } from '../components/KpiCard';
import { ManualCategoryDialog } from '../components/ManualCategoryDialog';
import type { ViewId } from '../components/Sidebar';
import { SpaceStack } from '../components/SpaceStack';
import { PageHeader } from '../components/Topbar';
import type { AppSummary, CategoryShare, DiskInfo, Overview as OverviewData, SpacelumeApi } from '../lib/data';
import { formatBytes, formatPercent, percentOf, splitBytes } from '../lib/format';

export interface OverviewViewProps {
  overview: OverviewData;
  categories: readonly CategoryShare[];
  /** 已按全局搜索词过滤、最多 6 个（由 App 准备）。 */
  apps: readonly AppSummary[];
  /** 总览右列磁盘行：在线的、最多 2 块。 */
  disks: readonly DiskInfo[];
  /** 应用 id → 真实图标 data URL；缺省或某项缺图时卡片回退为字形徽章。 */
  icons?: Readonly<Record<string, string>>;
  /** 所有在线磁盘里剩余最少的 free_bytes；没有在线磁盘时为 null。 */
  minFreeBytes: number | null;
  /** 用于「手动改分类」对话框（读取目录/应用目标、写入本机手动规则）。 */
  api: SpacelumeApi;
  showToast(text: string): void;
  /** 手动改分类变化后通知父级刷新总览 / 分类 / 磁盘占比（可选）。 */
  onCategoriesChanged?(): void;
  onNavigate(view: ViewId): void;
  onOpenApp(id: string): void;
}

/**
 * 总览页：自己的 PageHeader（标题 + 容量副标题）+ 3 个 KPI + 空间分布（长尾合并分段条 +
 * 两列三栏图例）+ 应用与游戏 top6 + 右列磁盘行与清理名单入口。
 * 搜索 / 重新扫描 / 主题 / 壁纸统一由 App 的 GlobalTopbar 提供，本视图不再接收这些操作 props。
 */
export function OverviewView({
  overview,
  categories,
  apps,
  disks,
  icons,
  minFreeBytes,
  api,
  showToast,
  onCategoriesChanged,
  onNavigate,
  onOpenApp,
}: OverviewViewProps) {
  const [manualOpen, setManualOpen] = useState(false);
  const usedPct = percentOf(overview.used_bytes, overview.total_bytes);
  const used = splitBytes(overview.used_bytes);
  const free = splitBytes(overview.free_bytes);
  const minFreeHint = minFreeBytes !== null ? `最少的一块只剩 ${formatBytes(minFreeBytes)}` : '暂无可用的磁盘信息';
  const openManual = (): void => setManualOpen(true);

  return (
    <section className="view" data-view="overview">
      <PageHeader
        title="总览"
        subtitle={`${overview.drives_online} 块磁盘在线 · 已用 ${formatBytes(overview.used_bytes)} / ${formatBytes(overview.total_bytes)} · 剩余 ${formatBytes(overview.free_bytes)}`}
      />

      <div className="kpis">
        <KpiCard
          label="已用空间"
          value={used.value}
          unit={used.unit}
          hint={`占全部磁盘的 ${formatPercent(usedPct)}`}
          barPct={usedPct}
        />
        <KpiCard label="剩余空间" value={free.value} unit={free.unit} hint={minFreeHint} />
        <KpiCard
          label="已合并的应用 / 游戏"
          value={String(overview.apps_count)}
          unit="个"
          hint={`跨 ${overview.drives_online} 块磁盘 · ${overview.locations_count} 处位置归到同一个名字`}
        />
      </div>

      <div className="cols">
        <div className="stack-col">
          <div className="card">
            <div className="card-head">
              <div>
                <div className="card-title">空间分布</div>
                <div className="card-sub">按已用空间 · 合计 {formatBytes(overview.used_bytes)}</div>
              </div>
              <div className="card-head-actions">
                <button type="button" className="link" title="为一级、二级目录或应用手动指定分类" onClick={openManual}>
                  手动改分类
                </button>
                <button type="button" className="link" onClick={() => onNavigate('categories')}>
                  查看分类
                </button>
              </div>
            </div>
            <SpaceStack categories={categories} onSelect={() => onNavigate('categories')} />
            <CatLegend categories={categories} onOtherUsedClick={openManual} />
          </div>

          <div className="card">
            <div className="card-head">
              <div>
                <div className="card-title">应用与游戏</div>
                <div className="card-sub">跨盘合并 · 文件夹名映射成中文</div>
              </div>
              <button type="button" className="link" onClick={() => onNavigate('apps')}>
                查看全部 {overview.apps_count} 个
              </button>
            </div>
            {apps.length > 0 ? (
              <div className="apps">
                {apps.map((app) => (
                  <AppCard key={app.id} app={app} icon={icons?.[app.id]} onOpen={onOpenApp} />
                ))}
              </div>
            ) : (
              <div className="empty">没有匹配的应用</div>
            )}
          </div>
        </div>

        <div className="stack-col">
          <div className="card">
            <div className="card-head">
              <div>
                <div className="card-title">磁盘</div>
                <div className="card-sub">按占用比例</div>
              </div>
              <button type="button" className="link" onClick={() => onNavigate('disks')}>
                分盘比较
              </button>
            </div>
            {disks.length > 0 ? (
              disks.map((disk) => <DiskRow key={disk.drive} disk={disk} />)
            ) : (
              <div className="empty">暂无可显示的磁盘</div>
            )}
          </div>

          <div className="card clean-entry">
            <div className="card-title">清理名单</div>
            <p className="list-tip">只生成清单，不修改或删除原文件</p>
            <button type="button" className="btn primary" onClick={() => onNavigate('list')}>
              <ListIcon />
              <span>打开清理名单</span>
            </button>
          </div>
        </div>
      </div>
      {manualOpen ? (
        <ManualCategoryDialog
          api={api}
          showToast={showToast}
          onClose={() => setManualOpen(false)}
          onChanged={onCategoriesChanged}
        />
      ) : null}
    </section>
  );
}
