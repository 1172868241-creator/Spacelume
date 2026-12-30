import { useState } from 'react';
import { CacheFolderRow } from '../components/CacheFolderRow';
import { CleanRow } from '../components/CleanRow';
import { CheckIcon, DownloadIcon } from '../components/icons';
import { PageHeader } from '../components/Topbar';
import type { CacheFolder, CleanCandidate } from '../lib/data';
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
  /** 纯缓存文件夹（进入清理名单页后后台检测，不阻塞首屏）。 */
  cacheFolders: readonly CacheFolder[];
  cacheLoading: boolean;
  cacheError: string | null;
  onReloadCacheFolders(): void;
}

/**
 * 清理名单页（docs/design.md §3.6）：PageHeader + 两个标签（清理候选 / 纯缓存文件夹）。
 * 清理候选：候选行勾选（含懒加载缩略图/音频封面与
 * 独立的外部文件管理器入口）；底栏左侧「全选」勾选框（全选 / 半选混合态）+「已选 N 项 · X GiB」，
 * 右侧主按钮「导出 CSV 名单」；候选列表上方另有一个同回调、同禁用态的「导出 CSV 名单」主按钮，
 * 长列表滚到底之前也能直接导出（总览清理卡不放导出）。没有候选时显示空态
 * 「暂时没有可以清理的项目」，不显示导出按钮。纯缓存文件夹：只展示索引规则识别结果、
 * 大小/文件数和「打开位置」按钮，不提供任何删除动作。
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
  cacheFolders,
  cacheLoading,
  cacheError,
  onReloadCacheFolders,
}: CleanListViewProps) {
  const [tab, setTab] = useState<'candidates' | 'cache'>('candidates');
  const selected = candidates.filter((item) => selectedPaths.has(item.path));
  const selectedBytes = selected.reduce((sum, item) => sum + item.bytes, 0);
  const cacheBytes = cacheFolders.reduce((sum, item) => sum + item.bytes, 0);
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
      <div className="clean-tabs" role="tablist" aria-label="清理名单视图">
        <button
          type="button"
          role="tab"
          aria-selected={tab === 'candidates'}
          className={tab === 'candidates' ? 'clean-tab on' : 'clean-tab'}
          onClick={() => setTab('candidates')}
        >
          清理候选
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === 'cache'}
          className={tab === 'cache' ? 'clean-tab on' : 'clean-tab'}
          onClick={() => setTab('cache')}
        >
          纯缓存文件夹
        </button>
      </div>
      {tab === 'cache' ? (
        <>
          <p className="clean-cache-tip">
            按索引快照中的目录名与位置识别，不会自动删除任何文件；仅列出 ≥ 20 MiB
            的缓存文件夹。删除前请在文件管理器中确认目录内容并关闭相关应用。
          </p>
          {cacheLoading && cacheFolders.length === 0 ? (
            <div className="card">
              <div className="empty">正在检测纯缓存文件夹…</div>
            </div>
          ) : cacheError !== null ? (
            <div className="card">
              <div className="empty cache-error" role="alert">
                读取缓存文件夹失败：{cacheError}
                <button type="button" className="btn sm" onClick={onReloadCacheFolders}>
                  重试
                </button>
              </div>
            </div>
          ) : cacheFolders.length > 0 ? (
            <>
              <div className="clean-cache-summary">
                <span>
                  共 {cacheFolders.length} 个文件夹 · 合计 {formatGibValue(cacheBytes)} GiB
                </span>
                {cacheLoading ? <span>正在刷新…</span> : null}
              </div>
              <div className="card">
                {cacheFolders.map((folder) => (
                  <CacheFolderRow key={folder.path} folder={folder} onOpen={onOpenLocation} />
                ))}
              </div>
            </>
          ) : (
            <div className="card">
              <div className="empty">暂时没有检测到纯缓存文件夹</div>
            </div>
          )}
        </>
      ) : loading ? (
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
