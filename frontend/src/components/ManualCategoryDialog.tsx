/**
 * 「手动改分类」对话框（docs/design.md §3.2 / docs/scope.md §4.11）：
 * - 打开时读取 listManualCategoryTargets()：在线已索引卷的一级/二级目录、全部目录规则条数与应用；
 * - 目录页签初始只展示一、二级目录；二级及更深目录按需调用 listManualCategoryChildren 展开，
 *   最多到盘符根下第 5 级（应用页签列出应用，可按名称/标识筛选）；
 * - 每行一个分类下拉（12 个可手动选择的固定分类，不含「其他已用」）；占位项 = 自动分类，
 *   已手动改过的行显示「恢复」按钮；保存成功 toast、重新读取目标列表并通知父级刷新统计；
 * - 只写自有数据库的手动规则表，不改动或移动任何用户文件。
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ASSIGNABLE_CATEGORIES, MAX_MANUAL_DIR_DEPTH, manualDirDepth, normalizeDirKey } from '../lib/categoryLabels';
import type { CategoryAppRow, CategoryDirRow, ManualCategoryTargets, SpacelumeApi } from '../lib/data';
import { errorMessage } from '../lib/data';
import { formatBytes } from '../lib/format';
import { Modal } from './CollectionDialogs';
import { ManualCategoryDirTree, hasVisibleDirRows } from './ManualCategoryDirTree';
import { SearchIcon } from './icons';

export interface ManualCategoryDialogProps {
  api: SpacelumeApi;
  showToast(text: string): void;
  onClose(): void;
  /** 改分类或恢复成功后通知父级刷新总览 / 分类 / 磁盘占比（可选）。 */
  onChanged?(): void;
}

type Scope = 'dir' | 'app';
type Tab = 'dir' | 'app';

interface RefreshItem {
  key: string;
  rows: CategoryDirRow[] | null;
  error: unknown;
}

function savingId(scope: Scope, key: string): string {
  return `${scope}:${key.toLowerCase()}`;
}

function hasManual(value: string | null | undefined): value is string {
  return typeof value === 'string' && value.length > 0;
}

export function ManualCategoryDialog({ api, showToast, onClose, onChanged }: ManualCategoryDialogProps) {
  const [targets, setTargets] = useState<ManualCategoryTargets | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [savingKey, setSavingKey] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>('dir');
  const [query, setQuery] = useState('');
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => new Set());
  const [lazyChildren, setLazyChildren] = useState<Readonly<Record<string, CategoryDirRow[]>>>({});
  const [loadingPaths, setLoadingPaths] = useState<ReadonlySet<string>>(() => new Set());
  const mountedRef = useRef(true);
  const expandedRef = useRef<ReadonlySet<string>>(expanded);
  const loadingKeysRef = useRef<Set<string>>(new Set());
  const listSeqRef = useRef(0);
  const loadEpochRef = useRef(0);
  const savingRef = useRef<string | null>(null);

  useEffect(() => {
    expandedRef.current = expanded;
  }, [expanded]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      // 卸载后作废在途列表与懒加载请求，避免晚到的结果写入已卸载组件。
      listSeqRef.current += 1;
      loadEpochRef.current += 1;
    };
  }, []);

  const load = useCallback(async (): Promise<boolean> => {
    const seq = listSeqRef.current + 1;
    listSeqRef.current = seq;
    loadEpochRef.current += 1;
    setLoadError(null);
    try {
      const data = await api.listManualCategoryTargets();
      if (!mountedRef.current || listSeqRef.current !== seq) return false;
      setTargets(data);
      return true;
    } catch (err) {
      if (!mountedRef.current || listSeqRef.current !== seq) return false;
      setTargets(null);
      setLoadError(errorMessage(err));
      return false;
    }
  }, [api]);

  useEffect(() => {
    void load();
  }, [load]);

  /** 保存成功后重新读取当前仍处于展开状态的二级及更深目录（保持树的一致性）。 */
  const refreshExpandedChildren = useCallback(async (): Promise<void> => {
    const fetcher = api.listManualCategoryChildren;
    const keys = [...expandedRef.current].filter((key) => {
      const depth = manualDirDepth(key);
      return depth >= 2 && depth < MAX_MANUAL_DIR_DEPTH;
    });
    if (fetcher === undefined || keys.length === 0) {
      if (mountedRef.current) setLazyChildren({});
      return;
    }
    const epoch = loadEpochRef.current;
    const settled = await Promise.all(
      keys.map(async (key): Promise<RefreshItem> => {
        try {
          const rows = await fetcher(key);
          return { key, rows, error: null };
        } catch (error) {
          return { key, rows: null, error };
        }
      }),
    );
    if (!mountedRef.current || loadEpochRef.current !== epoch) return;
    const next: Record<string, CategoryDirRow[]> = {};
    const failed: string[] = [];
    let firstError: unknown = null;
    for (const item of settled) {
      if (item.rows !== null) {
        next[item.key] = item.rows;
      } else {
        failed.push(item.key);
        if (firstError === null) firstError = item.error;
      }
    }
    setLazyChildren(next);
    if (failed.length > 0) {
      setExpanded((previous) => {
        const updated = new Set(previous);
        for (const key of failed) updated.delete(key);
        expandedRef.current = updated;
        return updated;
      });
      if (firstError !== null) setActionError(errorMessage(firstError));
    }
  }, [api]);

  const apply = async (scope: Scope, key: string, category: string): Promise<void> => {
    if (savingRef.current !== null) return;
    const id = savingId(scope, key);
    savingRef.current = id;
    setSavingKey(id);
    setActionError(null);
    try {
      await api.setManualCategory(scope, key, category);
      if (!mountedRef.current) return;
      showToast(category.length > 0 ? `已归入「${category}」` : '已恢复自动分类');
      const reloaded = await load();
      if (!mountedRef.current) return;
      if (reloaded) await refreshExpandedChildren();
      if (mountedRef.current) onChanged?.();
    } catch (err) {
      if (mountedRef.current) setActionError(errorMessage(err));
    } finally {
      savingRef.current = null;
      if (mountedRef.current) setSavingKey(null);
    }
  };

  const loadLazyChildren = (row: CategoryDirRow, key: string): void => {
    const fetcher = api.listManualCategoryChildren;
    if (fetcher === undefined) {
      setActionError('当前版本不支持展开更深目录。');
      setExpanded((previous) => {
        const updated = new Set(previous);
        updated.delete(key);
        expandedRef.current = updated;
        return updated;
      });
      return;
    }
    if (loadingKeysRef.current.has(key)) return;
    loadingKeysRef.current.add(key);
    setLoadingPaths((previous) => new Set(previous).add(key));
    const epoch = loadEpochRef.current;
    void (async () => {
      try {
        const rows = await fetcher(row.path);
        if (!mountedRef.current || loadEpochRef.current !== epoch) return;
        setLazyChildren((previous) => ({ ...previous, [key]: rows }));
      } catch (err) {
        if (!mountedRef.current || loadEpochRef.current !== epoch) return;
        setExpanded((previous) => {
          const updated = new Set(previous);
          updated.delete(key);
          expandedRef.current = updated;
          return updated;
        });
        setActionError(errorMessage(err));
      } finally {
        loadingKeysRef.current.delete(key);
        if (mountedRef.current) {
          setLoadingPaths((previous) => {
            const updated = new Set(previous);
            updated.delete(key);
            return updated;
          });
        }
      }
    })();
  };

  const toggleExpanded = (row: CategoryDirRow, depth: number): void => {
    const key = normalizeDirKey(row.path);
    const wasOpen = expanded.has(key);
    setExpanded((previous) => {
      const next = new Set(previous);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      expandedRef.current = next;
      return next;
    });
    if (wasOpen || depth === 1) return;
    if (Object.prototype.hasOwnProperty.call(lazyChildren, key)) return;
    loadLazyChildren(row, key);
  };

  const needle = query.trim().toLowerCase();

  const childrenOf = (row: CategoryDirRow): CategoryDirRow[] => {
    return lazyChildren[normalizeDirKey(row.path)] ?? row.children;
  };

  const isLoaded = (row: CategoryDirRow): boolean => {
    if (manualDirDepth(row.path) === 1) return true;
    return Object.prototype.hasOwnProperty.call(lazyChildren, normalizeDirKey(row.path));
  };

  const filteredApps = useMemo((): CategoryAppRow[] => {
    if (targets === null) return [];
    if (needle.length === 0) return targets.apps;
    return targets.apps.filter(
      (row) => row.name.toLowerCase().includes(needle) || row.id.toLowerCase().includes(needle),
    );
  }, [targets, needle]);

  const totalDirs = targets?.directories.length ?? 0;
  const totalChildren = targets?.directories.reduce((sum, row) => sum + row.children.length, 0) ?? 0;
  const totalApps = targets?.apps.length ?? 0;
  const manualCount =
    (targets?.manual_dir_count ?? 0) + (targets?.apps.filter((row) => hasManual(row.manual)).length ?? 0);
  const busy = savingKey !== null;
  const canLoadDeeper = api.listManualCategoryChildren !== undefined;
  const visibleDirs = targets !== null && hasVisibleDirRows(targets.directories, needle, childrenOf);

  const renderAppSelect = (id: string, label: string, autoCategory: string, manual: string | undefined) => {
    return (
      <select
        className="dialog-input manual-cat-select"
        aria-label={label}
        value={manual ?? ''}
        disabled={busy}
        onChange={(event) => {
          const value = event.target.value;
          if (value !== (manual ?? '')) void apply('app', id, value);
        }}
      >
        <option value="">自动分类（{autoCategory}）</option>
        {ASSIGNABLE_CATEGORIES.map((category) => (
          <option key={category} value={category}>
            {category}
          </option>
        ))}
      </select>
    );
  };

  return (
    <Modal title="手动改分类" wide busy={busy} onClose={onClose}>
      <p className="manual-cat-intro">
        为一级至五级目录或应用手动指定分类：只改分类统计（总览、分类页与磁盘占比），不改动或移动任何文件，可随时恢复自动分类。更深的目录规则优先于更浅的目录规则，目录规则优先于应用规则。
      </p>

      {targets === null && loadError === null ? <p className="empty">正在读取可改分类的目录与应用…</p> : null}

      {loadError !== null ? (
        <div className="manual-cat-error" role="alert">
          <p className="form-error">读取可改分类列表失败：{loadError}</p>
          <button
            type="button"
            className="btn sm"
            onClick={() => {
              void load();
            }}
          >
            重试
          </button>
        </div>
      ) : null}

      {targets !== null ? (
        <>
          <div className="manual-cat-toolbar">
            <div className="manual-cat-tabs" role="group" aria-label="改分类对象">
              <button
                type="button"
                className={tab === 'dir' ? 'btn sm on' : 'btn sm'}
                aria-pressed={tab === 'dir'}
                onClick={() => {
                  setTab('dir');
                  setQuery('');
                }}
              >
                目录（{totalDirs}）
              </button>
              <button
                type="button"
                className={tab === 'app' ? 'btn sm on' : 'btn sm'}
                aria-pressed={tab === 'app'}
                onClick={() => {
                  setTab('app');
                  setQuery('');
                }}
              >
                应用（{totalApps}）
              </button>
            </div>
            <span className="manual-cat-summary">已手动改分类 {manualCount} 项</span>
          </div>
          <label className="search manual-cat-filter">
            <SearchIcon />
            <input
              type="text"
              value={query}
              placeholder={tab === 'dir' ? '筛选目录路径' : '筛选应用名称或标识'}
              aria-label={tab === 'dir' ? '筛选目录' : '筛选应用'}
              autoComplete="off"
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
          {actionError !== null ? (
            <p className="form-error manual-cat-action-error" role="alert">
              {actionError}
            </p>
          ) : null}
          <div className="manual-cat-body">
            {tab === 'dir' ? (
              <section aria-label="目录列表">
                <h3 className="manual-cat-heading">一级目录（最多下钻到五级目录）</h3>
                {!visibleDirs ? (
                  <p className="empty manual-cat-empty">
                    {needle.length > 0 ? '没有匹配的目录' : '当前没有可改分类的目录'}
                  </p>
                ) : (
                  <ManualCategoryDirTree
                    rows={targets.directories}
                    needle={needle}
                    expanded={expanded}
                    loadingPaths={loadingPaths}
                    childrenOf={childrenOf}
                    isLoaded={isLoaded}
                    canLoadDeeper={canLoadDeeper}
                    onToggle={toggleExpanded}
                    onApply={(key, category) => {
                      void apply('dir', key, category);
                    }}
                    busy={busy}
                  />
                )}
              </section>
            ) : (
              <section aria-label="应用列表">
                <h3 className="manual-cat-heading">应用（按占用大小）</h3>
                {filteredApps.length === 0 ? (
                  <p className="empty manual-cat-empty">
                    {needle.length > 0 ? '没有匹配的应用' : '当前没有可改分类的应用'}
                  </p>
                ) : (
                  <ul className="manual-cat-list">
                    {filteredApps.map((row) => {
                      const rowManual = hasManual(row.manual) ? row.manual : undefined;
                      return (
                        <li key={row.id} className="manual-cat-row">
                          <div className="manual-cat-main">
                            <span className="manual-cat-path" title={row.name}>
                              {row.name}
                            </span>
                            <span className="manual-cat-meta">
                              {formatBytes(row.bytes)} · 自动分类：{row.auto_category}
                              {rowManual !== undefined ? ` · 已手动改为「${rowManual}」` : ''}
                            </span>
                          </div>
                          {renderAppSelect(row.id, `应用分类 ${row.name}`, row.auto_category, rowManual)}
                          {rowManual !== undefined ? (
                            <button
                              type="button"
                              className="btn sm"
                              disabled={busy}
                              aria-label={`恢复应用 ${row.name}`}
                              onClick={() => {
                                void apply('app', row.id, '');
                              }}
                            >
                              恢复
                            </button>
                          ) : null}
                        </li>
                      );
                    })}
                  </ul>
                )}
              </section>
            )}
          </div>
          <div className="dialog-foot">
            <span className="dialog-count">
              共 {totalDirs} 个一级目录 · {totalChildren} 个二级目录 · {totalApps} 个应用
            </span>
            <button type="button" className="btn" disabled={busy} onClick={onClose}>
              关闭
            </button>
          </div>
        </>
      ) : null}

      {targets === null && loadError !== null ? (
        <div className="dialog-foot">
          <button type="button" className="btn" onClick={onClose}>
            关闭
          </button>
        </div>
      ) : null}
    </Modal>
  );
}
