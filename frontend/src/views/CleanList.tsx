import { CleanRow } from '../components/CleanRow';
import { CheckIcon, DownloadIcon } from '../components/icons';
import { PageHeader } from '../components/Topbar';
import type { CleanCandidate } from '../lib/data';
import { formatGibValue } from '../lib/format';

export interface CleanListViewProps {
  candidates: readonly CleanCandidate[];
  /** 清理名单仍在后台读取时显示加载态，避免误显示为空名单。 */
  loading: boolean;
  selectedPaths: ReadonlySet<string>;
  exporting: boolean;
  /** 已加载的缩略图/音频封面（路径 → PNG data URL）；缺省显示占位图标。 */
  previews: Readonly<Record<string, string>>;
  /** 候选行缩略图接近视口时触发懒加载。 */
  onPreviewRequest(path: string): void;
  /** 行尾按钮：在文件管理器中打开所在位置。 */
  onOpenLocation(path: string): void;
  onToggle(path: string): void;
  onToggleAll(): void;
  onExport(): void;
}

/**
 * 清理名单页（docs/design.md §3.6）：PageHeader + 候选行勾选（含懒加载缩略图/音频封面与
 * 独立的外部文件管理器入口）；底栏左侧「全选」勾选框（全选 / 半选混合态）+「已选 N 项 · X GiB」，
 * 右侧主按钮「导出 CSV 名单」；候选列表上方另有一个同回调、同禁用态的「导出 CSV 名单」主按钮，
 * 长列表滚到底之前也能直接导出（总览清理卡不放导出）。没有候选时显示空态
 * 「暂时没有可以清理的项目」，不显示导出按钮。
 */
export function CleanListView({
  candidates,
  loading,
  selectedPaths,
  exporting,
  previews,
  onPreviewRequest,
  onOpenLocation,
  onToggle,
  onToggleAll,
  onExport,
}: CleanListViewProps) {
  const selected = candidates.filter((item) => selectedPaths.has(item.path));
  const selectedBytes = selected.reduce((sum, item) => sum + item.bytes, 0);
  const allSelected = candidates.length > 0 && selected.length === candidates.length;
  const partiallySelected = selected.length > 0 && !allSelected;
  const selectAllState: true | false | 'mixed' = allSelected ? true : partiallySelected ? 'mixed' : false;
  const exportButton = (
    <button type="button" className="btn primary" disabled={exporting} onClick={onExport}>
      <DownloadIcon />
      <span>导出 CSV 名单</span>
    </button>
  );

  return (
    <section className="view" data-view="list">
      <PageHeader title="清理名单" subtitle="勾选想清理的项目，导出 CSV 名单——文件还在原地，怎么处理由你决定" />
      {loading ? (
        <div className="card">
          <div className="empty">正在读取清理名单…</div>
        </div>
      ) : candidates.length > 0 ? (
        <>
          <div className="clean-actions">{exportButton}</div>
          <div className="card">
            {candidates.map((item) => (
              <CleanRow
                key={item.path}
                candidate={item}
                checked={selectedPaths.has(item.path)}
                preview={previews[item.path]}
                onToggle={onToggle}
                onPreviewRequest={onPreviewRequest}
                onOpen={onOpenLocation}
              />
            ))}
            <div className="clean-foot">
              <button
                type="button"
                role="checkbox"
                aria-checked={selectAllState}
                aria-label="全选清理项目"
                className={selected.length > 0 ? 'check-all on' : 'check-all'}
                onClick={onToggleAll}
              >
                <span className="check">
                  {partiallySelected ? <span className="check-indeterminate" /> : <CheckIcon />}
                </span>
                <span>全选</span>
              </button>
              <span className="sel">
                已选 {selected.length} 项 · {formatGibValue(selectedBytes)} GiB
              </span>
              {exportButton}
            </div>
          </div>
        </>
      ) : (
        <div className="card">
          <div className="empty">暂时没有可以清理的项目</div>
        </div>
      )}
    </section>
  );
}
