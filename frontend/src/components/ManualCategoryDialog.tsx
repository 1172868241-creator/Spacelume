/**
 * 「手动改分类」对话框（docs/design.md §3.2 / docs/scope.md §4.11）：
 * - 打开时读取 listManualCategoryTargets()：在线已索引卷的一级/二级目录 + 应用，各带字节、自动分类与手动规则；
 * - 目录页签列出一级目录（可展开二级目录，只到二级）；应用页签列出应用（可按名称/标识筛选）；
 * - 每行一个分类下拉（12 个可手动选择的固定分类，不含「其他已用」）；占位项 = 自动分类，
 *   已手动改过的行显示「恢复」按钮；保存成功 toast、重新读取目标列表并通知父级刷新统计；
 * - 只写自有数据库的手动规则表，不改动或移动任何用户文件。
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { ASSIGNABLE_CATEGORIES } from '../lib/categoryLabels';
import type { CategoryAppRow, CategoryDirRow, ManualCategoryTargets, SpacelumeApi } from '../lib/data';
import { errorMessage } from '../lib/data';
import { formatBytes } from '../lib/format';
import { Modal } from './CollectionDialogs';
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
  const mountedRef = useRef(true);
  const listSeqRef = useRef(0);
  const savingRef = useRef<string | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      // 卸载后作废在途列表请求，避免晚到的结果写入已卸载组件。
      listSeqRef.current += 1;
    };
  }, []);

  const load = useCallback(async (): Promise<void> => {
    const seq = listSeqRef.current + 1;
    listSeqRef.current = seq;
    setLoadError(null);
    try {
      const data = await api.listManualCategoryTargets();
      if (!mountedRef.current || listSeqRef.current !== seq) return;
      setTargets(data);
    } catch (err) {
      if (!mountedRef.current || listSeqRef.current !== seq) return;
      setTargets(null);
      setLoadError(errorMessage(err));
    }
  }, [api]);

  useEffect(() => {
    void load();
  }, [load]);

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
      await load();
      if (mountedRef.current) onChanged?.();
    } catch (err) {
      if (mountedRef.current) setActionError(errorMessage(err));
    } finally {
      savingRef.current = null;
      if (mountedRef.current) setSavingKey(null);
    }
  };

  const toggleExpanded = (path: string): void => {
    setExpanded((previous) => {
      const next = new Set(previous);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const needle = query.trim().toLowerCase();
  const filteredDirs = useMemo((): CategoryDirRow[] => {
    if (targets === null) return [];
    if (needle.length === 0) return targets.directories;
    const out: CategoryDirRow[] = [];
    for (const row of targets.directories) {
      const selfMatch = row.path.toLowerCase().includes(needle);
      const children = selfMatch
        ? row.children
        : row.children.filter((child) => child.path.toLowerCase().includes(needle));
      if (selfMatch || children.length > 0) out.push({ ...row, children });
    }
    return out;
  }, [targets, needle]);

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
    (targets?.directories.reduce(
      (sum, row) =>
        sum + (hasManual(row.manual) ? 1 : 0) + row.children.filter((child) => hasManual(child.manual)).length,
      0,
    ) ?? 0) + (targets?.apps.filter((row) => hasManual(row.manual)).length ?? 0);
  const busy = savingKey !== null;

  const renderCategorySelect = (
    scope: Scope,
    key: string,
    label: string,
    autoCategory: string,
    manual: string | undefined,
  ) => {
    return (
      <select
        className="dialog-input manual-cat-select"
        aria-label={label}
        value={manual ?? ''}
        disabled={busy}
        onChange={(event) => {
          const value = event.target.value;
          if (value !== (manual ?? '')) void apply(scope, key, value);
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
        为一级、二级目录或应用手动指定分类：只改分类统计（总览、分类页与磁盘占比），不改动或移动任何文件，可随时恢复自动分类。二级目录规则优先于一级目录，目录规则优先于应用规则。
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
                <h3 className="manual-cat-heading">一级目录（最多下钻到二级目录）</h3>
                {filteredDirs.length === 0 ? (
                  <p className="empty manual-cat-empty">
                    {needle.length > 0 ? '没有匹配的目录' : '当前没有可改分类的目录'}
                  </p>
                ) : (
                  <ul className="manual-cat-list">
                    {filteredDirs.map((row) => {
                      const isOpen = expanded.has(row.path);
                      const rowManual = hasManual(row.manual) ? row.manual : undefined;
                      return (
                        <li key={row.path} className="manual-cat-item">
                          <div className="manual-cat-row">
                            <div className="manual-cat-main">
                              <span className="manual-cat-path" title={row.path}>
                                {row.path}
                              </span>
                              <span className="manual-cat-meta">
                                {formatBytes(row.bytes)} · {row.files} 个文件 · 自动分类：
                                {row.auto_category}
                                {rowManual !== undefined ? ` · 已手动改为「${rowManual}」` : ''}
                              </span>
                            </div>
                            {renderCategorySelect(
                              'dir',
                              row.path,
                              `目录分类 ${row.path}`,
                              row.auto_category,
                              rowManual,
                            )}
                            {rowManual !== undefined ? (
                              <button
                                type="button"
                                className="btn sm"
                                disabled={busy}
                                aria-label={`恢复目录 ${row.path}`}
                                onClick={() => {
                                  void apply('dir', row.path, '');
                                }}
                              >
                                恢复
                              </button>
                            ) : null}
                            {row.children.length > 0 ? (
                              <button
                                type="button"
                                className="btn sm manual-cat-toggle"
                                aria-expanded={isOpen}
                                aria-label={`${isOpen ? '收起' : '展开'}二级目录 ${row.path}`}
                                onClick={() => toggleExpanded(row.path)}
                              >
                                {isOpen ? '收起二级目录' : `展开二级目录（${row.children.length}）`}
                              </button>
                            ) : null}
                          </div>
                          {isOpen ? (
                            <ul className="manual-cat-children">
                              {row.children.map((child) => {
                                const childManual = hasManual(child.manual) ? child.manual : undefined;
                                const inherited =
                                  childManual === undefined && rowManual !== undefined ? rowManual : undefined;
                                return (
                                  <li key={child.path} className="manual-cat-row manual-cat-row-child">
                                    <div className="manual-cat-main">
                                      <span className="manual-cat-path" title={child.path}>
                                        {child.path}
                                      </span>
                                      <span className="manual-cat-meta">
                                        {formatBytes(child.bytes)} · {child.files} 个文件 · 自动分类：
                                        {child.auto_category}
                                        {childManual !== undefined
                                          ? ` · 已手动改为「${childManual}」`
                                          : inherited !== undefined
                                            ? ` · 跟随一级目录手动分类「${inherited}」`
                                            : ''}
                                      </span>
                                    </div>
                                    {renderCategorySelect(
                                      'dir',
                                      child.path,
                                      `目录分类 ${child.path}`,
                                      child.auto_category,
                                      childManual,
                                    )}
                                    {childManual !== undefined ? (
                                      <button
                                        type="button"
                                        className="btn sm"
                                        disabled={busy}
                                        aria-label={`恢复目录 ${child.path}`}
                                        onClick={() => {
                                          void apply('dir', child.path, '');
                                        }}
                                      >
                                        恢复
                                      </button>
                                    ) : null}
                                  </li>
                                );
                              })}
                            </ul>
                          ) : null}
                        </li>
                      );
                    })}
                  </ul>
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
                          {renderCategorySelect('app', row.id, `应用分类 ${row.name}`, row.auto_category, rowManual)}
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
