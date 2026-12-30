/**
 * 合集与引用文档页（docs/design.md §3.7）。
 *
 * 数据流：
 * - 首次挂载 `listCollections()`，自动选中第一个（或保持上次选中）；选中变化后 `getCollection(id)`；
 * - 列表/详情请求都有递增令牌，切换、刷新或卸载后过期结果直接丢弃；
 * - 新建/重命名/解散/添加成员/移出成功后刷新列表与详情；解散后尽量选中相邻合集；
 * - 首次列表加载失败与详情加载失败各自显示中文错误 + 「重试」。
 *
 * 成员缩略图复用 `useFilePreviews` + `FileThumb`（只请求 ready 且非目录的当前成员路径；
 * 切换合集/刷新后旧路径自动清理）；引用面板按需调用 `getFileReferences(path)`，带竞态保护，
 * 切换成员/切换合集/刷新成员/卸载后丢弃过期结果。
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useFilePreviews } from '../app/useFilePreviews';
import { AddMembersDialog, CollectionConfirmDialog, CollectionNameDialog } from '../components/CollectionDialogs';
import { FileThumb } from '../components/FileThumb';
import { CollectionIcon, FolderOpenIcon, ImageIcon, RelationIcon, SearchIcon } from '../components/icons';
import { PageHeader } from '../components/Topbar';
import type {
  CollectionDetail,
  CollectionMember,
  CollectionSummary,
  ReferenceHint,
  ReferenceReport,
  SpacelumeApi,
} from '../lib/data';
import { errorMessage } from '../lib/data';
import { formatBytes } from '../lib/format';
import { RelationBoard } from './RelationBoard';
import type { RelationBoardTarget } from './RelationBoard';

export interface CollectionsViewProps {
  api: SpacelumeApi;
  /** 在系统文件管理器中打开所在位置（复用 App 的外部打开回调，不执行文件、不改动文件）。 */
  onOpenLocation(path: string): void;
  showToast(text: string): void;
}

type DialogState =
  | { kind: 'create' }
  | { kind: 'rename'; collection: CollectionSummary }
  | { kind: 'dissolve'; collection: CollectionSummary }
  | { kind: 'remove'; collection: CollectionSummary; member: CollectionMember }
  | null;

type ReferenceState =
  | { status: 'loading'; member: CollectionMember }
  | { status: 'ready'; member: CollectionMember; report: ReferenceReport }
  | { status: 'unsupported'; member: CollectionMember }
  | { status: 'error'; member: CollectionMember; message: string };

interface AddTarget {
  id: string;
  name: string;
}

function memberIdentity(member: Pick<CollectionMember, 'volume' | 'key'>): string {
  return `${member.volume}\u0000${member.key}`;
}

/** 只有盘符绝对路径（`C:\...` / `C:/...`）的本地线索才提供外部打开入口。 */
function isDriveAbsolutePath(path: string): boolean {
  return /^[A-Za-z]:[\\/]/.test(path);
}

function targetText(hint: ReferenceHint): { text: string; fromPath: boolean } {
  if (hint.path.length > 0) return { text: hint.path, fromPath: true };
  const parts = [hint.document, hint.instance].filter((part) => part.length > 0);
  if (parts.length > 0) return { text: parts.join(' · '), fromPath: false };
  return { text: '未定位到本机路径', fromPath: false };
}

function ReferenceHintRow({ hint, onOpenLocation }: { hint: ReferenceHint; onOpenLocation(path: string): void }) {
  const target = targetText(hint);
  const canOpen = target.fromPath && isDriveAbsolutePath(hint.path);
  const referenceType = hint.reference_type.length > 0 ? hint.reference_type : '引用';
  return (
    <li className="reference-item">
      <span className="reference-type">{referenceType}</span>
      <span className="reference-item-body">
        <span className={target.fromPath ? 'reference-target' : 'reference-target fallback'} title={target.text}>
          {target.text}
        </span>
        {hint.field.length > 0 ? (
          <span className="reference-field" title={hint.field}>
            {hint.field}
          </span>
        ) : null}
      </span>
      {canOpen ? (
        <button
          type="button"
          className="loc-open"
          title="打开线索位置"
          aria-label="打开线索位置"
          onClick={() => onOpenLocation(hint.path)}
        >
          <FolderOpenIcon />
        </button>
      ) : null}
    </li>
  );
}

function ReferenceReportView({
  report,
  onOpenLocation,
}: {
  report: ReferenceReport;
  onOpenLocation(path: string): void;
}) {
  return (
    <>
      <div className="reference-meta">
        <span className="reference-format">{report.format}</span>
        {report.incomplete ? <span className="reference-flag">记录不完整</span> : null}
        {report.truncated ? <span className="reference-flag">仅解析了部分记录</span> : null}
      </div>
      {report.tools.length > 0 ? (
        <div className="reference-tools" aria-label="工具">
          {report.tools.map((tool, index) => (
            <span key={`${tool}-${index}`} className="reference-tool">
              {tool}
            </span>
          ))}
        </div>
      ) : null}
      {report.note.length > 0 ? <p className="reference-note">{report.note}</p> : null}
      {report.references.length > 0 ? (
        <ul className="reference-list">
          {report.references.map((hint, index) => (
            <ReferenceHintRow
              key={`${hint.field}-${hint.path}-${hint.document}-${hint.instance}-${index}`}
              hint={hint}
              onOpenLocation={onOpenLocation}
            />
          ))}
        </ul>
      ) : report.note.length === 0 ? (
        <p className="reference-empty">没有发现结构化引用线索</p>
      ) : null}
    </>
  );
}

export function CollectionsView({ api, onOpenLocation, showToast }: CollectionsViewProps) {
  const [collections, setCollections] = useState<CollectionSummary[]>([]);
  const [listLoading, setListLoading] = useState(true);
  const [listError, setListError] = useState<string | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [detail, setDetail] = useState<CollectionDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [listQuery, setListQuery] = useState('');
  const [memberQuery, setMemberQuery] = useState('');
  const [dialog, setDialog] = useState<DialogState>(null);
  const [addTarget, setAddTarget] = useState<AddTarget | null>(null);
  const [reference, setReference] = useState<ReferenceState | null>(null);
  // 关联画板状态放在 CollectionsView 内部：侧栏切换/全局搜索导致本组件卸载即自动退出画板；
  // 返回合集（置回 null）时合集选中、成员详情与筛选状态都原样保留。
  const [boardTarget, setBoardTarget] = useState<RelationBoardTarget | null>(null);

  const listTokenRef = useRef(0);
  const detailTokenRef = useRef(0);
  const refTokenRef = useRef(0);
  const selectedIdRef = useRef<string | null>(null);
  const referenceRef = useRef<ReferenceState | null>(null);

  const applyReference = useCallback((next: ReferenceState | null): void => {
    referenceRef.current = next;
    setReference(next);
  }, []);

  const clearReference = useCallback((): void => {
    refTokenRef.current += 1;
    applyReference(null);
  }, [applyReference]);

  const loadDetail = useCallback(
    async (id: string): Promise<void> => {
      const token = detailTokenRef.current + 1;
      detailTokenRef.current = token;
      setDetail(null);
      setDetailLoading(true);
      setDetailError(null);
      clearReference();
      try {
        const next = await api.getCollection(id);
        if (detailTokenRef.current !== token) return;
        setDetail(next);
        setDetailLoading(false);
      } catch (err) {
        if (detailTokenRef.current !== token) return;
        setDetailError(errorMessage(err));
        setDetailLoading(false);
      }
    },
    [api, clearReference],
  );

  /**
   * 刷新合集列表并决定选中项：优先 `preferId`（存在时），否则保持上次选中，再否则选第一个。
   * 返回最新列表；失败或已被更新的请求取代时返回 null。
   */
  const loadList = useCallback(
    async (preferId?: string): Promise<CollectionSummary[] | null> => {
      const token = listTokenRef.current + 1;
      listTokenRef.current = token;
      setListError(null);
      try {
        const list = await api.listCollections();
        if (listTokenRef.current !== token) return null;
        setCollections(list);
        setListLoading(false);
        setSelectedId((prev) => {
          if (preferId !== undefined && list.some((item) => item.id === preferId)) return preferId;
          if (prev !== null && list.some((item) => item.id === prev)) return prev;
          return list[0]?.id ?? null;
        });
        return list;
      } catch (err) {
        if (listTokenRef.current !== token) return null;
        setListError(errorMessage(err));
        setListLoading(false);
        return null;
      }
    },
    [api],
  );

  // 首次挂载（以及 api 变化）加载列表；卸载时作废所有在途请求的结果。
  useEffect(() => {
    setListLoading(true);
    void loadList();
    return () => {
      listTokenRef.current += 1;
      detailTokenRef.current += 1;
      refTokenRef.current += 1;
    };
  }, [loadList]);

  // 选中变化：同步 ref 供异步回调判断；清空成员筛选与引用面板并加载详情。
  useEffect(() => {
    selectedIdRef.current = selectedId;
    if (selectedId === null) {
      detailTokenRef.current += 1;
      setDetail(null);
      setDetailLoading(false);
      setDetailError(null);
      clearReference();
      return;
    }
    setMemberQuery('');
    void loadDetail(selectedId);
  }, [selectedId, loadDetail, clearReference]);

  const activeDetail = detail !== null && detail.id === selectedId ? detail : null;
  const members = useMemo(() => activeDetail?.members ?? [], [activeDetail]);

  // 成员缩略图：只请求当前详情里 ready 且非目录的成员路径；路径变化后 hook 自动清理旧预览。
  const previewPaths = useMemo(
    () => members.filter((member) => member.ready && !member.folder).map((member) => member.path),
    [members],
  );
  const { previews, request: requestPreview } = useFilePreviews(api, previewPaths);

  const normalizedListQuery = listQuery.trim().toLowerCase();
  const visibleCollections = useMemo(
    () =>
      normalizedListQuery.length === 0
        ? collections
        : collections.filter((item) => item.name.toLowerCase().includes(normalizedListQuery)),
    [collections, normalizedListQuery],
  );

  const normalizedMemberQuery = memberQuery.trim().toLowerCase();
  const visibleMembers = useMemo(
    () =>
      normalizedMemberQuery.length === 0
        ? members
        : members.filter(
            (member) =>
              member.name.toLowerCase().includes(normalizedMemberQuery) ||
              member.path.toLowerCase().includes(normalizedMemberQuery),
          ),
    [members, normalizedMemberQuery],
  );

  const openReference = useCallback(
    (member: CollectionMember): void => {
      const token = refTokenRef.current + 1;
      refTokenRef.current = token;
      applyReference({ status: 'loading', member });
      void api.getFileReferences(member.path).then(
        (report) => {
          if (refTokenRef.current !== token) return;
          applyReference(report === null ? { status: 'unsupported', member } : { status: 'ready', member, report });
        },
        (err: unknown) => {
          if (refTokenRef.current !== token) return;
          applyReference({ status: 'error', member, message: errorMessage(err) });
        },
      );
    },
    [api, applyReference],
  );

  /** 「引用」：点同一成员收起面板（并作废在途请求）；点其他成员重新请求。 */
  const handleReferenceClick = (member: CollectionMember): void => {
    if (!member.ready || member.folder) return;
    const current = referenceRef.current;
    if (current !== null && memberIdentity(current.member) === memberIdentity(member)) {
      clearReference();
      return;
    }
    openReference(member);
  };

  /* ------------------------------ 操作 ------------------------------ */

  const handleCreateSubmit = async (name: string): Promise<void> => {
    const created = await api.createCollection(name);
    setDialog(null);
    await loadList(created.id);
  };

  const handleRenameSubmit = async (name: string): Promise<void> => {
    const target = dialog?.kind === 'rename' ? dialog.collection : null;
    if (target === null) return;
    await api.renameCollection(target.id, name);
    setDialog(null);
    await loadList(target.id);
    if (selectedIdRef.current === target.id) await loadDetail(target.id);
  };

  const handleDissolveConfirm = async (): Promise<void> => {
    const target = dialog?.kind === 'dissolve' ? dialog.collection : null;
    if (target === null) return;
    const index = collections.findIndex((item) => item.id === target.id);
    const rest = collections.filter((item) => item.id !== target.id);
    const neighbor = index >= 0 ? rest[Math.min(index, rest.length - 1)] : undefined;
    await api.dissolveCollection(target.id);
    setDialog(null);
    showToast('已解散合集');
    await loadList(neighbor?.id);
  };

  const handleRemoveConfirm = async (): Promise<void> => {
    const target = dialog?.kind === 'remove' ? dialog : null;
    if (target === null) return;
    let removed: boolean;
    try {
      removed = await api.removeCollectionMember(target.collection.id, target.member.volume, target.member.key);
    } catch (err) {
      const message = errorMessage(err);
      showToast(`移出失败：${message}`);
      throw err;
    }
    setDialog(null);
    showToast(removed ? '已移出合集成员' : '该成员已不在合集中');
    const activeId = selectedIdRef.current;
    await loadList(activeId ?? undefined);
    if (activeId !== null && selectedIdRef.current === activeId) await loadDetail(activeId);
  };

  const handleMembersAdded = (added: number): void => {
    const target = addTarget;
    setAddTarget(null);
    if (target === null) return;
    showToast(added > 0 ? `已添加 ${added} 项，原文件留在原位置` : '所选内容都已在这个合集中');
    void (async () => {
      await loadList(target.id);
      if (selectedIdRef.current === target.id) await loadDetail(target.id);
    })();
  };

  const openBoard = (member: CollectionMember): void => {
    if (!member.ready) return;
    setBoardTarget({ volume: member.volume, key: member.key, path: member.path, name: member.name });
  };

  /* ------------------------------ 派生展示 ------------------------------ */

  const pendingCount = members.filter((member) => !member.ready).length;
  const listRetry = (): void => {
    setListLoading(true);
    void loadList();
  };
  // detailLoading 覆盖首次加载；选中刚变化但 effect 尚未把 loading 置 true 的那一帧也按加载中处理，
  // 避免旧合集详情或引导空态闪现。
  const showDetailLoading = activeDetail === null && detailError === null && (detailLoading || selectedId !== null);

  if (boardTarget !== null) {
    return (
      <RelationBoard
        key={`${boardTarget.volume}\u0000${boardTarget.key}`}
        api={api}
        target={boardTarget}
        onBack={() => setBoardTarget(null)}
        onOpenLocation={onOpenLocation}
        showToast={showToast}
        onCollectionsChanged={() => {
          const activeId = selectedIdRef.current;
          void (async () => {
            const list = await loadList(activeId ?? undefined);
            if (list === null || activeId === null) return;
            if (list.some((item) => item.id === activeId)) await loadDetail(activeId);
          })();
        }}
      />
    );
  }

  return (
    <section className="view" data-view="collections">
      <PageHeader
        title="合集"
        subtitle="把分散在不同磁盘的文件和目录收进同一个清单——只记录位置，不复制、不移动原文件"
      />
      <div className="collections-layout">
        <aside className="card collection-side">
          <div className="collection-side-head">
            <h2 className="collection-side-title">我的合集</h2>
            <button type="button" className="btn primary sm" onClick={() => setDialog({ kind: 'create' })}>
              新建合集
            </button>
          </div>
          <label className="search collection-search">
            <SearchIcon />
            <input
              type="text"
              value={listQuery}
              placeholder="搜索合集"
              aria-label="搜索合集"
              onChange={(event) => setListQuery(event.target.value)}
            />
          </label>
          {listError !== null ? (
            <div className="collection-error">
              <p className="form-error" role="alert">
                {listError}
              </p>
              <button type="button" className="btn sm" onClick={listRetry}>
                重试
              </button>
            </div>
          ) : listLoading ? (
            <p className="empty">正在读取合集…</p>
          ) : collections.length === 0 ? (
            <div className="collection-empty">
              <p className="collection-empty-text">还没有合集</p>
              <button type="button" className="btn primary sm" onClick={() => setDialog({ kind: 'create' })}>
                新建合集
              </button>
            </div>
          ) : visibleCollections.length === 0 ? (
            <p className="empty">没有匹配的合集</p>
          ) : (
            <div className="collection-list">
              {visibleCollections.map((item) => {
                const active = item.id === selectedId;
                const meta = item.count === 0 ? '空合集' : `${item.count} 项 · ${item.volumes} 块磁盘`;
                return (
                  <button
                    key={item.id}
                    type="button"
                    className={active ? 'collection-item active' : 'collection-item'}
                    aria-current={active ? 'true' : undefined}
                    title={item.name}
                    onClick={() => {
                      if (item.id !== selectedId) setSelectedId(item.id);
                    }}
                  >
                    <CollectionIcon />
                    <span className="collection-item-body">
                      <span className="collection-item-name" title={item.name}>
                        {item.name}
                      </span>
                      <span className="collection-item-meta">{meta}</span>
                    </span>
                  </button>
                );
              })}
            </div>
          )}
        </aside>

        <section className="card collection-main" aria-label="合集详情">
          {showDetailLoading ? (
            <p className="empty">正在读取合集内容…</p>
          ) : detailError !== null && selectedId !== null ? (
            <div className="collection-error">
              <p className="form-error" role="alert">
                {detailError}
              </p>
              <button
                type="button"
                className="btn sm"
                onClick={() => {
                  void loadDetail(selectedId);
                }}
              >
                重试
              </button>
            </div>
          ) : activeDetail === null ? (
            <div className="collection-guide">
              <p className="collection-guide-text">
                {collections.length === 0
                  ? '还没有合集，新建一个合集开始整理分散在磁盘上的文件。'
                  : '从左侧选择一个合集，查看成员与引用文档。'}
              </p>
            </div>
          ) : (
            <>
              <div className="collection-head">
                <div className="collection-head-text">
                  <h2 className="collection-title" title={activeDetail.name}>
                    {activeDetail.name}
                  </h2>
                  <div className="collection-summary">
                    <span>
                      {activeDetail.count} 项 · {activeDetail.volumes} 块磁盘
                    </span>
                    {pendingCount > 0 ? (
                      <span className="collection-check-warning">{pendingCount} 项待核对</span>
                    ) : null}
                  </div>
                </div>
                <div className="collection-head-actions">
                  <button
                    type="button"
                    className="btn primary sm"
                    onClick={() => setAddTarget({ id: activeDetail.id, name: activeDetail.name })}
                  >
                    添加成员
                  </button>
                  <button
                    type="button"
                    className="btn sm"
                    onClick={() => setDialog({ kind: 'rename', collection: activeDetail })}
                  >
                    重命名
                  </button>
                  <button
                    type="button"
                    className="btn sm"
                    onClick={() => setDialog({ kind: 'dissolve', collection: activeDetail })}
                  >
                    解散
                  </button>
                </div>
              </div>

              {reference !== null ? (
                <section className="reference-panel" aria-label="引用文档">
                  <div className="reference-head">
                    <div className="reference-head-text">
                      <div className="reference-title">引用文档</div>
                      <div className="reference-member-name" title={reference.member.name}>
                        {reference.member.name}
                      </div>
                      <div className="reference-member-path" title={reference.member.path}>
                        {reference.member.path}
                      </div>
                    </div>
                    <button type="button" className="btn sm" onClick={clearReference}>
                      收起
                    </button>
                  </div>
                  {reference.status === 'loading' ? <p className="reference-state">正在读取引用文档…</p> : null}
                  {reference.status === 'unsupported' ? (
                    <p className="reference-state">该文件不是可解析的引用文档</p>
                  ) : null}
                  {reference.status === 'error' ? (
                    <>
                      <p className="form-error" role="alert">
                        {reference.message}
                      </p>
                      <div className="reference-actions">
                        <button type="button" className="btn sm" onClick={() => openReference(reference.member)}>
                          重试
                        </button>
                      </div>
                    </>
                  ) : null}
                  {reference.status === 'ready' ? (
                    <ReferenceReportView report={reference.report} onOpenLocation={onOpenLocation} />
                  ) : null}
                </section>
              ) : null}

              <label className="search collection-filter">
                <SearchIcon />
                <input
                  type="text"
                  value={memberQuery}
                  placeholder="搜索成员名称或路径"
                  aria-label="搜索成员名称或路径"
                  onChange={(event) => setMemberQuery(event.target.value)}
                />
              </label>

              {members.length === 0 ? (
                <div className="collection-empty">
                  <p className="collection-empty-text">还没有成员</p>
                  <p className="collection-empty-hint">
                    点击「添加成员」从已索引的文件和目录里挑选，原文件留在原位置。
                  </p>
                </div>
              ) : visibleMembers.length === 0 ? (
                <p className="empty">没有匹配的成员</p>
              ) : (
                <ul className="member-list">
                  {visibleMembers.map((member) => {
                    const identity = memberIdentity(member);
                    const referenceActive = reference !== null && memberIdentity(reference.member) === identity;
                    return (
                      <li key={identity} className="member-row">
                        {member.ready && !member.folder ? (
                          <FileThumb path={member.path} src={previews[member.path]} onRequest={requestPreview} />
                        ) : (
                          <span className="collection-member-icon" aria-hidden="true">
                            {member.folder ? <FolderOpenIcon /> : <ImageIcon />}
                          </span>
                        )}
                        <div className="member-body">
                          <div className="member-name" title={member.name}>
                            {member.name}
                          </div>
                          <div className="member-path" title={member.path}>
                            {member.path}
                          </div>
                          {member.state !== 'present' ? (
                            <div className="member-state">
                              {member.state_label.length > 0 ? member.state_label : '待核对'}
                            </div>
                          ) : null}
                        </div>
                        {member.ready && member.bytes > 0 ? (
                          <span className="member-size">{formatBytes(member.bytes)}</span>
                        ) : null}
                        <div className="member-actions">
                          <button
                            type="button"
                            className={referenceActive ? 'btn sm on' : 'btn sm'}
                            aria-pressed={referenceActive}
                            disabled={!member.ready || member.folder}
                            onClick={() => handleReferenceClick(member)}
                          >
                            引用
                          </button>
                          <button
                            type="button"
                            className="btn sm"
                            title="查看关联"
                            aria-label="查看关联"
                            disabled={!member.ready}
                            onClick={() => openBoard(member)}
                          >
                            <RelationIcon />
                            关联
                          </button>
                          <button
                            type="button"
                            className="btn sm"
                            disabled={!member.ready}
                            onClick={() => onOpenLocation(member.path)}
                          >
                            打开所在位置
                          </button>
                          <button
                            type="button"
                            className="btn sm"
                            onClick={() => setDialog({ kind: 'remove', collection: activeDetail, member })}
                          >
                            移出
                          </button>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </>
          )}
        </section>
      </div>

      {dialog?.kind === 'create' ? (
        <CollectionNameDialog mode="create" onCancel={() => setDialog(null)} onSubmit={handleCreateSubmit} />
      ) : null}
      {dialog?.kind === 'rename' ? (
        <CollectionNameDialog
          mode="rename"
          initialName={dialog.collection.name}
          onCancel={() => setDialog(null)}
          onSubmit={handleRenameSubmit}
        />
      ) : null}
      {dialog?.kind === 'dissolve' ? (
        <CollectionConfirmDialog
          title="解散合集"
          description={`确定要解散“${dialog.collection.name}”吗？解散后只删除合集的记录，原文件留在原位置，不影响其他合集与磁盘统计。`}
          confirmLabel="解散合集"
          onCancel={() => setDialog(null)}
          onConfirm={handleDissolveConfirm}
        />
      ) : null}
      {dialog?.kind === 'remove' ? (
        <CollectionConfirmDialog
          title="移出成员"
          description={`确定要把“${dialog.member.name}”从“${dialog.collection.name}”中移出吗？移出后只从当前合集里去掉这条记录，原文件留在原位置，不影响其他合集与磁盘统计。`}
          confirmLabel="移出"
          onCancel={() => setDialog(null)}
          onConfirm={handleRemoveConfirm}
        />
      ) : null}
      {addTarget !== null ? (
        <AddMembersDialog
          api={api}
          collectionId={addTarget.id}
          collectionName={addTarget.name}
          onCancel={() => setAddTarget(null)}
          onAdded={handleMembersAdded}
        />
      ) : null}
    </section>
  );
}
