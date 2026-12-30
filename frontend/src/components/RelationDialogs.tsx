/**
 * 关联画板对话框（docs/design.md §3.8）：
 * - `AddRelationDialog`：搜索已索引候选（250ms 防抖 + 只认最新序号）→ 单选一项 → 必填依据 → manual；
 * - `HiddenRelationsDialog`：列出已排除关联，每项「恢复」调用 reset；
 * - `RelationReasonDialog`：确认或补充依据（confirm）/ 排除这条关联（hide）共用可选依据表单；
 * - `TidyDialog`：把已勾选就绪节点加入已有合集或新建合集（先 createCollection 再 addCollectionMembers）。
 *
 * 统一复用 `CollectionDialogs.Modal`（遮罩、role="dialog"、Esc、点击遮罩、提交中不关）。
 * 提交失败一律把中文错误留在对话框内（红字 role="alert"），保留输入可重试；成功后由父级关闭并 toast。
 */
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import type {
  CollectionCandidate,
  CollectionSummary,
  RelationHit,
  RelationNode,
  RelationRef,
  SpacelumeApi,
} from '../lib/data';
import { errorMessage } from '../lib/data';
import { formatBytes } from '../lib/format';
import { relationDirectionLabel, relationIdentity, relationRefOf } from '../lib/relations';
import { candidateIdentity, Modal } from './CollectionDialogs';
import { CheckIcon, FolderOpenIcon, ImageIcon, SearchIcon } from './icons';

const SEARCH_DEBOUNCE_MS = 250;
const REASON_MAX_LENGTH = 180;
const COLLECTION_NAME_MAX_LENGTH = 80;

/* ------------------------------------------------------------------ 添加关联 */

export interface AddRelationDialogProps {
  api: SpacelumeApi;
  center: RelationNode;
  onCancel(): void;
  /** setRelationLink 成功后调用（父级负责关闭对话框、刷新图、选中新节点并 toast）。 */
  onAdded(other: RelationRef): void | Promise<void>;
}

export function AddRelationDialog({ api, center, onCancel, onAdded }: AddRelationDialogProps) {
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<CollectionCandidate[]>([]);
  const [searching, setSearching] = useState(false);
  const [searched, setSearched] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [selected, setSelected] = useState<CollectionCandidate | null>(null);
  const [reason, setReason] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const reasonRef = useRef<HTMLInputElement>(null);
  const searchSeqRef = useRef(0);
  const mountedRef = useRef(true);
  const submittingRef = useRef(false);
  const reasonId = useId();
  const centerId = candidateIdentity(center);
  const trimmedReason = reason.trim();
  const canSubmit = selected !== null && trimmedReason.length > 0 && !submitting;

  useEffect(() => {
    mountedRef.current = true;
    inputRef.current?.focus();
    return () => {
      mountedRef.current = false;
      // 卸载后作废在途搜索，晚到的结果不再写状态。
      searchSeqRef.current += 1;
    };
  }, []);

  useEffect(() => {
    // 每次查询变化（含清空/卸载）都作废旧查询；定时器只在最新查询时发出。
    searchSeqRef.current += 1;
    const seq = searchSeqRef.current;
    const trimmed = query.trim();
    if (trimmed.length === 0) {
      setResults([]);
      setSearching(false);
      setSearched(false);
      setSearchError(null);
      return;
    }
    setSearching(true);
    setSearched(false);
    setSearchError(null);
    const timer = window.setTimeout(() => {
      void api.searchCollectionCandidates(trimmed).then(
        (list) => {
          if (searchSeqRef.current !== seq) return;
          // 当前中心本身不作为可添加的关联对象。
          setResults(list.filter((item) => candidateIdentity(item) !== centerId));
          setSearching(false);
          setSearched(true);
        },
        (err: unknown) => {
          if (searchSeqRef.current !== seq) return;
          setResults([]);
          setSearching(false);
          setSearched(true);
          setSearchError(errorMessage(err));
        },
      );
    }, SEARCH_DEBOUNCE_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [api, centerId, query]);

  const toggleCandidate = (candidate: CollectionCandidate): void => {
    if (submitting) return;
    setSelected((prev) =>
      prev !== null && candidateIdentity(prev) === candidateIdentity(candidate) ? null : candidate,
    );
    if (submitError !== null) setSubmitError(null);
  };

  const handleSubmit = async (): Promise<void> => {
    if (submittingRef.current) return;
    if (selected === null) {
      setSubmitError('请先选择要关联的文件或目录');
      return;
    }
    const trimmed = reason.trim();
    if (trimmed.length === 0) {
      setSubmitError('请填写关联依据');
      return;
    }
    submittingRef.current = true;
    setSubmitting(true);
    setSubmitError(null);
    const otherRef = relationRefOf(selected);
    try {
      await api.setRelationLink(relationRefOf(center), otherRef, 'manual', trimmed);
      if (mountedRef.current) await onAdded(otherRef);
    } catch (err) {
      if (mountedRef.current) setSubmitError(errorMessage(err));
    } finally {
      submittingRef.current = false;
      if (mountedRef.current) setSubmitting(false);
    }
  };

  let resultBody: ReactNode;
  const trimmedQuery = query.trim();
  if (trimmedQuery.length === 0) {
    resultBody = <p className="empty">输入名称或路径搜索已索引的文件和目录</p>;
  } else if (searching) {
    resultBody = <p className="empty">正在搜索…</p>;
  } else if (searchError !== null) {
    resultBody = (
      <p className="empty form-error" role="alert">
        {searchError}
      </p>
    );
  } else if (searched && results.length === 0) {
    resultBody = <p className="empty">没有匹配的文件或目录</p>;
  } else {
    resultBody = (
      <div className="candidate-list" role="radiogroup" aria-label="搜索结果">
        {results.map((candidate) => {
          const identity = candidateIdentity(candidate);
          const active = selected !== null && candidateIdentity(selected) === identity;
          return (
            <button
              key={identity}
              type="button"
              role="radio"
              aria-checked={active}
              className={active ? 'candidate-row on' : 'candidate-row'}
              title={candidate.path}
              disabled={submitting}
              onClick={() => toggleCandidate(candidate)}
            >
              <span className="check" aria-hidden="true">
                <CheckIcon />
              </span>
              <span className="candidate-icon" aria-hidden="true">
                {candidate.folder ? <FolderOpenIcon /> : <ImageIcon />}
              </span>
              <span className="candidate-body">
                <span className="candidate-name" title={candidate.name}>
                  {candidate.name}
                </span>
                <span className="candidate-path" title={candidate.path}>
                  {candidate.path}
                </span>
              </span>
              {!candidate.folder ? <span className="candidate-size">{formatBytes(candidate.bytes)}</span> : null}
            </button>
          );
        })}
      </div>
    );
  }

  return (
    <Modal title="添加关联" wide busy={submitting} onClose={onCancel}>
      <p className="dialog-desc">
        从已索引的文件或目录中单选一项，作为“{center.name}”的关联对象。只记录关联，不改动原文件。
      </p>
      <label className="search dialog-search">
        <SearchIcon />
        <input
          ref={inputRef}
          type="text"
          value={query}
          placeholder="按名称或路径搜索已索引的文件或目录"
          aria-label="按名称或路径搜索已索引的文件或目录"
          autoComplete="off"
          disabled={submitting}
          onChange={(event) => setQuery(event.target.value)}
        />
      </label>
      <div className="candidate-results relation-candidate-results">{resultBody}</div>
      {selected !== null ? (
        <>
          <div className="relation-selected-target">
            <span className="relation-selected-label">已选关联对象</span>
            <span className="relation-selected-name" title={selected.name}>
              {selected.name}
            </span>
            <span className="relation-selected-path" title={selected.path}>
              {selected.path}
            </span>
          </div>
          <label className="dialog-field" htmlFor={reasonId}>
            <span className="dialog-label">关联依据</span>
            <input
              ref={reasonRef}
              id={reasonId}
              className="dialog-input"
              type="text"
              value={reason}
              maxLength={REASON_MAX_LENGTH}
              placeholder="说明它们为什么有关联"
              autoComplete="off"
              disabled={submitting}
              onChange={(event) => {
                setReason(event.target.value);
                if (submitError !== null) setSubmitError(null);
              }}
              onKeyDown={(event) => {
                if (event.key !== 'Enter' || event.nativeEvent.isComposing) return;
                event.preventDefault();
                void handleSubmit();
              }}
            />
          </label>
          <p className={trimmedReason.length === 0 ? 'relation-field-hint required' : 'relation-field-hint'}>
            {trimmedReason.length === 0
              ? '关联依据为必填项，填写后才能添加关联。'
              : `还可输入 ${REASON_MAX_LENGTH - Array.from(trimmedReason).length} 个字符`}
          </p>
        </>
      ) : null}
      {submitError !== null ? (
        <p className="form-error" role="alert">
          {submitError}
        </p>
      ) : null}
      <div className="dialog-foot">
        <span className="dialog-count">单选一个关联对象</span>
        <button type="button" className="btn" disabled={submitting} onClick={onCancel}>
          取消
        </button>
        <button
          type="button"
          className="btn primary"
          disabled={!canSubmit}
          onClick={() => {
            void handleSubmit();
          }}
        >
          添加关联
        </button>
      </div>
    </Modal>
  );
}

/* ------------------------------------------------------------------ 已排除 */

export interface HiddenRelationsDialogProps {
  api: SpacelumeApi;
  center: RelationRef;
  hidden: RelationHit[];
  onCancel(): void;
  /** reset 成功后调用（父级 toast 并关闭对话框，避免 toast 被遮罩压住）。 */
  onRestored(hit: RelationHit): void | Promise<void>;
}

export function HiddenRelationsDialog({ api, center, hidden, onCancel, onRestored }: HiddenRelationsDialogProps) {
  const [restoringKey, setRestoringKey] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const restoringRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleRestore = async (hit: RelationHit): Promise<void> => {
    if (restoringRef.current) return;
    restoringRef.current = true;
    setRestoringKey(relationIdentity(hit.node));
    setError(null);
    try {
      await api.setRelationLink(center, relationRefOf(hit.node), 'reset', '');
      if (mountedRef.current) await onRestored(hit);
    } catch (err) {
      if (mountedRef.current) setError(errorMessage(err));
    } finally {
      restoringRef.current = false;
      if (mountedRef.current) setRestoringKey(null);
    }
  };

  return (
    <Modal title="已排除的关联" busy={restoringKey !== null} onClose={onCancel}>
      <p className="dialog-desc">这些关联已从画布中排除。恢复后会重新显示，或回到原来的自动关联。</p>
      {hidden.length === 0 ? (
        <p className="empty">没有已排除的关联</p>
      ) : (
        <ul className="relation-hidden-list">
          {hidden.map((hit) => {
            const identity = relationIdentity(hit.node);
            return (
              <li key={identity} className="relation-hidden-item">
                <div className="relation-hidden-body">
                  <div className="relation-hidden-head">
                    <span className="relation-hidden-name" title={hit.node.name}>
                      {hit.node.name}
                    </span>
                    <span className="relation-type-chip">
                      {relationDirectionLabel(hit.relation_type, hit.incoming)}
                    </span>
                  </div>
                  <div className="relation-hidden-path" title={hit.node.path}>
                    {hit.node.path}
                  </div>
                  <div className="relation-hidden-reason" title={hit.reason}>
                    {hit.reason}
                  </div>
                </div>
                <button
                  type="button"
                  className="btn sm"
                  disabled={restoringKey !== null}
                  onClick={() => {
                    void handleRestore(hit);
                  }}
                >
                  恢复
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {error !== null ? (
        <p className="form-error" role="alert">
          {error}
        </p>
      ) : null}
      <div className="dialog-foot">
        <span className="dialog-count">已排除 {hidden.length} 项</span>
        <button type="button" className="btn" disabled={restoringKey !== null} onClick={onCancel}>
          关闭
        </button>
      </div>
    </Modal>
  );
}

/* ------------------------------------------------------------------ 确认 / 排除共用的依据表单 */

export interface RelationReasonDialogProps {
  api: SpacelumeApi;
  mode: 'confirm' | 'hide';
  center: RelationRef;
  hit: RelationHit;
  onCancel(): void;
  /** setRelationLink 成功后调用（父级负责关闭对话框、刷新图、toast）。 */
  onDone(): void | Promise<void>;
}

export function RelationReasonDialog({ api, mode, center, hit, onCancel, onDone }: RelationReasonDialogProps) {
  const [reason, setReason] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const mountedRef = useRef(true);
  const submittingRef = useRef(false);
  const inputId = useId();
  const confirmMode = mode === 'confirm';
  const title = confirmMode ? '确认或补充依据' : '排除这条关联';
  const submitLabel = confirmMode ? '确认关联' : '排除关联';
  const placeholder = confirmMode ? '可填写补充依据，留空则记为已核实' : '可填写排除原因，留空则记为已由你排除';
  const trimmed = reason.trim();

  useEffect(() => {
    mountedRef.current = true;
    textareaRef.current?.focus();
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleSubmit = async (): Promise<void> => {
    if (submittingRef.current) return;
    submittingRef.current = true;
    setSubmitting(true);
    setError(null);
    try {
      await api.setRelationLink(center, relationRefOf(hit.node), mode, trimmed);
      if (mountedRef.current) await onDone();
    } catch (err) {
      if (mountedRef.current) setError(errorMessage(err));
    } finally {
      submittingRef.current = false;
      if (mountedRef.current) setSubmitting(false);
    }
  };

  return (
    <Modal title={title} busy={submitting} onClose={onCancel}>
      <p className="dialog-desc">
        {confirmMode
          ? `确认“${hit.node.name}”与当前中心的关联。确认后保留在画布上，可补充依据；留空则记为已核实。`
          : `排除“${hit.node.name}”后，它会从画布移到「已排除」，可随时在「已排除」里恢复。留空则记为已由你排除。`}
      </p>
      <label className="dialog-field relation-reason-field" htmlFor={inputId}>
        <span className="dialog-label">{confirmMode ? '补充依据（可选）' : '排除原因（可选）'}</span>
        <textarea
          ref={textareaRef}
          id={inputId}
          className="dialog-input dialog-textarea"
          value={reason}
          maxLength={REASON_MAX_LENGTH}
          rows={3}
          placeholder={placeholder}
          disabled={submitting}
          onChange={(event) => {
            setReason(event.target.value);
            if (error !== null) setError(null);
          }}
        />
      </label>
      <p className="relation-field-hint">
        已填写 {Array.from(trimmed).length} / {REASON_MAX_LENGTH} 个字符
      </p>
      {error !== null ? (
        <p className="form-error" role="alert">
          {error}
        </p>
      ) : null}
      <div className="dialog-actions">
        <button type="button" className="btn" disabled={submitting} onClick={onCancel}>
          取消
        </button>
        <button
          type="button"
          className={confirmMode ? 'btn primary' : 'btn'}
          disabled={submitting}
          onClick={() => {
            void handleSubmit();
          }}
        >
          {submitting ? '正在保存…' : submitLabel}
        </button>
      </div>
    </Modal>
  );
}

/* ------------------------------------------------------------------ 集中整理 */

export interface TidyDialogProps {
  api: SpacelumeApi;
  /** 已勾选且就绪的可见邻居。 */
  nodes: RelationNode[];
  onCancel(): void;
  /** 成功加入（含新增 0 项）后调用；参数是后端返回的实际新增数量。 */
  onDone(added: number): void | Promise<void>;
}

type CollectionsLoad =
  { status: 'loading' } | { status: 'ready'; list: CollectionSummary[] } | { status: 'error'; message: string };

export function TidyDialog({ api, nodes, onCancel, onDone }: TidyDialogProps) {
  const [load, setLoad] = useState<CollectionsLoad>({ status: 'loading' });
  const [selectedId, setSelectedId] = useState('');
  const [newName, setNewName] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const loadSeqRef = useRef(0);
  const mountedRef = useRef(true);
  const submittingRef = useRef(false);
  const focusedRef = useRef(false);
  const createdRef = useRef<{ name: string; id: string } | null>(null);
  const selectRef = useRef<HTMLSelectElement>(null);
  const nameRef = useRef<HTMLInputElement>(null);
  const selectId = useId();
  const nameId = useId();
  const trimmedName = newName.trim();
  const canSubmit = !submitting && load.status === 'ready' && (trimmedName.length > 0 || selectedId !== '');

  const fetchList = useCallback(async (): Promise<void> => {
    const seq = loadSeqRef.current + 1;
    loadSeqRef.current = seq;
    setLoad({ status: 'loading' });
    try {
      const list = await api.listCollections();
      if (loadSeqRef.current !== seq) return;
      setLoad({ status: 'ready', list });
      setSelectedId((prev) => (prev !== '' && list.some((item) => item.id === prev) ? prev : (list[0]?.id ?? '')));
    } catch (err) {
      if (loadSeqRef.current !== seq) return;
      setLoad({ status: 'error', message: errorMessage(err) });
    }
  }, [api]);

  useEffect(() => {
    mountedRef.current = true;
    void fetchList();
    return () => {
      mountedRef.current = false;
      loadSeqRef.current += 1;
    };
  }, [fetchList]);

  // 合集列表就绪后把焦点放到合理的第一站：已有合集下拉，或新建名称输入框。
  useEffect(() => {
    if (focusedRef.current || load.status !== 'ready') return;
    focusedRef.current = true;
    if (load.list.length > 0) selectRef.current?.focus();
    else nameRef.current?.focus();
  }, [load]);

  const handleSubmit = async (): Promise<void> => {
    if (submittingRef.current) return;
    if (trimmedName.length === 0 && selectedId === '') {
      setError('请选择已有合集或填写新合集名称');
      return;
    }
    submittingRef.current = true;
    setSubmitting(true);
    setError(null);
    const items: CollectionCandidate[] = nodes.map((node) => ({
      volume: node.volume,
      key: node.key,
      path: node.path,
      name: node.name,
      folder: node.folder,
      kind: node.kind,
      bytes: node.bytes,
    }));
    try {
      let targetId: string;
      if (trimmedName.length > 0) {
        const cached = createdRef.current;
        if (cached !== null && cached.name === trimmedName) {
          // 上一次新建已成功但加成员失败：重试直接复用该合集，避免重复创建同名合集失败。
          targetId = cached.id;
        } else {
          const created = await api.createCollection(trimmedName);
          createdRef.current = { name: trimmedName, id: created.id };
          targetId = created.id;
        }
      } else {
        targetId = selectedId;
      }
      const added = await api.addCollectionMembers(targetId, items);
      if (mountedRef.current) await onDone(added);
    } catch (err) {
      if (mountedRef.current) setError(errorMessage(err));
    } finally {
      submittingRef.current = false;
      if (mountedRef.current) setSubmitting(false);
    }
  };

  return (
    <Modal title="集中整理" wide busy={submitting} onClose={onCancel}>
      <p className="dialog-desc">把已勾选的 {nodes.length} 项加入合集。只记录位置，原文件留在原位置。</p>
      <div className="relation-tidy-summary">
        <span className="dialog-label">将加入的节点</span>
        <ul className="relation-tidy-items">
          {nodes.map((node) => (
            <li key={relationIdentity(node)} title={node.path}>
              <span className="relation-tidy-name">{node.name}</span>
              <span className="relation-tidy-meta">{node.kind}</span>
            </li>
          ))}
        </ul>
      </div>
      {load.status === 'loading' ? (
        <p className="empty">正在读取合集列表…</p>
      ) : load.status === 'error' ? (
        <div className="relation-tidy-error">
          <p className="form-error" role="alert">
            {load.message}
          </p>
          <button
            type="button"
            className="btn sm"
            disabled={submitting}
            onClick={() => {
              focusedRef.current = false;
              void fetchList();
            }}
          >
            重试
          </button>
        </div>
      ) : (
        <>
          {load.list.length > 0 ? (
            <label className="dialog-field" htmlFor={selectId}>
              <span className="dialog-label">选择已有合集</span>
              <select
                ref={selectRef}
                id={selectId}
                className="dialog-input relation-select"
                value={selectedId}
                disabled={submitting}
                onChange={(event) => {
                  setSelectedId(event.target.value);
                  if (error !== null) setError(null);
                }}
              >
                {load.list.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.count === 0 ? `${item.name}（空合集）` : `${item.name}（${item.count} 项）`}
                  </option>
                ))}
              </select>
            </label>
          ) : (
            <p className="relation-tidy-empty">还没有合集，可在下方填写名称新建一个。</p>
          )}
          <label className="dialog-field relation-tidy-name-field" htmlFor={nameId}>
            <span className="dialog-label">新建合集名称</span>
            <input
              ref={nameRef}
              id={nameId}
              className="dialog-input"
              type="text"
              value={newName}
              maxLength={COLLECTION_NAME_MAX_LENGTH}
              placeholder="不填则加入上方所选合集，填写则新建合集"
              autoComplete="off"
              disabled={submitting}
              onChange={(event) => {
                const next = event.target.value;
                setNewName(next);
                if (createdRef.current !== null && createdRef.current.name !== next.trim()) createdRef.current = null;
                if (error !== null) setError(null);
              }}
              onKeyDown={(event) => {
                if (event.key !== 'Enter' || event.nativeEvent.isComposing) return;
                event.preventDefault();
                void handleSubmit();
              }}
            />
          </label>
          <p className="relation-field-hint">
            {trimmedName.length > 0
              ? '将新建合集并加入所选节点（忽略上方已选合集）。'
              : '不填新名称时，加入上方选择的已有合集。'}
          </p>
        </>
      )}
      {error !== null ? (
        <p className="form-error" role="alert">
          {error}
        </p>
      ) : null}
      <div className="dialog-foot">
        <span className="dialog-count">已选 {nodes.length} 项</span>
        <button type="button" className="btn" disabled={submitting} onClick={onCancel}>
          取消
        </button>
        <button
          type="button"
          className="btn primary"
          disabled={!canSubmit}
          onClick={() => {
            void handleSubmit();
          }}
        >
          {submitting ? '正在整理…' : '加入合集'}
        </button>
      </div>
    </Modal>
  );
}
