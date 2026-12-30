/**
 * 合集专用对话框（docs/design.md §3.7）：
 * - 通用 `Modal`：`position: fixed` 遮罩 + `role="dialog" aria-modal="true" aria-labelledby`，
 *   Esc 关闭、点击遮罩空白关闭（提交中不关闭）；
 * - `CollectionNameDialog`：新建/重命名共用的名称表单（标签「合集名称」、maxLength 80、Enter 提交、
 *   名称为空在本地拦下不调用 API、提交失败的中文错误留在对话框内）；
 * - `CollectionConfirmDialog`：解散合集 / 移出成员的确认（默认聚焦「取消」，提交失败红字留在对话框）；
 * - `AddMembersDialog`：按名称/路径搜索已索引候选（250ms 防抖 + 只认最新查询的竞态保护），
 *   跨搜索保留已选（`Map` 按 volume + key 去重），提交后把实际新增数量交回父级 toast 与刷新。
 */
import { useEffect, useId, useRef, useState } from 'react';
import type { FormEvent, ReactNode } from 'react';
import type { CollectionCandidate, SpacelumeApi } from '../lib/data';
import { errorMessage } from '../lib/data';
import { formatBytes } from '../lib/format';
import { CheckIcon, FolderOpenIcon, ImageIcon, SearchIcon } from './icons';

const SEARCH_DEBOUNCE_MS = 250;
const NAME_MAX_LENGTH = 80;

export function candidateIdentity(candidate: Pick<CollectionCandidate, 'volume' | 'key'>): string {
  return `${candidate.volume}\u0000${candidate.key}`;
}

/* ------------------------------------------------------------------ 通用模态 */

interface ModalProps {
  title: string;
  wide?: boolean;
  busy?: boolean;
  onClose(): void;
  children: ReactNode;
}

/** 通用模态外壳：供合集与关联画板对话框共用（遮罩/Esc/提交中不关闭/无障碍属性）。 */
export function Modal({ title, wide = false, busy = false, onClose, children }: ModalProps) {
  const titleId = useId();

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent): void => {
      // 输入法组合期间的 Esc 用于取消候选词，不关闭对话框。
      if (event.key !== 'Escape' || event.isComposing) return;
      if (busy) return;
      onClose();
    };
    document.addEventListener('keydown', handleKeyDown);
    return () => document.removeEventListener('keydown', handleKeyDown);
  }, [busy, onClose]);

  return (
    <div
      className="dialog-scrim"
      onMouseDown={(event) => {
        if (event.target !== event.currentTarget || busy) return;
        onClose();
      }}
    >
      <div
        className={wide ? 'dialog-card wide' : 'dialog-card'}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
      >
        <h2 id={titleId} className="dialog-title" title={title}>
          {title}
        </h2>
        {children}
      </div>
    </div>
  );
}

/* ------------------------------------------------------------------ 名称对话框 */

export interface CollectionNameDialogProps {
  mode: 'create' | 'rename';
  /** 重命名时的当前名称；新建时为空串。 */
  initialName?: string;
  onCancel(): void;
  /** 收到 trim 后的名称；reject 时对话框保持打开并显示中文错误。 */
  onSubmit(name: string): Promise<void>;
}

export function CollectionNameDialog({ mode, initialName = '', onCancel, onSubmit }: CollectionNameDialogProps) {
  const [name, setName] = useState(initialName);
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const mountedRef = useRef(true);
  const submittingRef = useRef(false);
  const inputId = useId();
  const title = mode === 'create' ? '新建合集' : '重命名合集';
  const submitLabel = mode === 'create' ? '创建空合集' : '保存名称';

  useEffect(() => {
    mountedRef.current = true;
    inputRef.current?.focus();
    return () => {
      mountedRef.current = false;
    };
  }, []);

  // 提交锁用 ref 同步判断，避免快速双击/重复 Enter 在状态更新前发出两次请求。
  const submitName = async (): Promise<void> => {
    if (submittingRef.current) return;
    const trimmed = name.trim();
    if (trimmed.length === 0) {
      setError('请输入合集名称');
      return;
    }
    if (Array.from(trimmed).length > NAME_MAX_LENGTH) {
      setError('合集名称不能超过 80 个字符');
      return;
    }
    submittingRef.current = true;
    setSubmitting(true);
    setError(null);
    try {
      await onSubmit(trimmed);
    } catch (err) {
      if (mountedRef.current) {
        setError(errorMessage(err));
      }
    } finally {
      submittingRef.current = false;
      if (mountedRef.current) setSubmitting(false);
    }
  };

  const handleSubmit = (event: FormEvent<HTMLFormElement>): void => {
    event.preventDefault();
    void submitName();
  };

  return (
    <Modal title={title} busy={submitting} onClose={onCancel}>
      <form className="dialog-form" onSubmit={handleSubmit}>
        <label className="dialog-field" htmlFor={inputId}>
          <span className="dialog-label">合集名称</span>
          <input
            ref={inputRef}
            id={inputId}
            className="dialog-input"
            type="text"
            value={name}
            maxLength={NAME_MAX_LENGTH}
            autoComplete="off"
            disabled={submitting}
            onChange={(event) => {
              setName(event.target.value);
              if (error !== null) setError(null);
            }}
            onKeyDown={(event) => {
              if (event.key !== 'Enter' || event.nativeEvent.isComposing) return;
              event.preventDefault();
              void submitName();
            }}
          />
        </label>
        {error !== null ? (
          <p className="form-error" role="alert">
            {error}
          </p>
        ) : null}
        <div className="dialog-actions">
          <button type="button" className="btn" disabled={submitting} onClick={onCancel}>
            取消
          </button>
          <button type="submit" className="btn primary" disabled={submitting}>
            {submitLabel}
          </button>
        </div>
      </form>
    </Modal>
  );
}

/* ------------------------------------------------------------------ 确认对话框 */

export interface CollectionConfirmDialogProps {
  title: string;
  description: string;
  confirmLabel: string;
  onCancel(): void;
  /** reject 时对话框保持打开并显示中文错误（父级可同时 toast）。 */
  onConfirm(): Promise<void>;
}

export function CollectionConfirmDialog({
  title,
  description,
  confirmLabel,
  onCancel,
  onConfirm,
}: CollectionConfirmDialogProps) {
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const mountedRef = useRef(true);
  const submittingRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    // 破坏性操作默认聚焦「取消」，避免误按 Enter 直接执行。
    cancelRef.current?.focus();
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const handleConfirm = async (): Promise<void> => {
    if (submittingRef.current) return;
    submittingRef.current = true;
    setSubmitting(true);
    setError(null);
    try {
      await onConfirm();
    } catch (err) {
      if (mountedRef.current) {
        setError(errorMessage(err));
      }
    } finally {
      submittingRef.current = false;
      if (mountedRef.current) setSubmitting(false);
    }
  };

  return (
    <Modal title={title} busy={submitting} onClose={onCancel}>
      <p className="dialog-desc">{description}</p>
      {error !== null ? (
        <p className="form-error" role="alert">
          {error}
        </p>
      ) : null}
      <div className="dialog-actions">
        <button ref={cancelRef} type="button" className="btn" disabled={submitting} onClick={onCancel}>
          取消
        </button>
        <button
          type="button"
          className="btn danger"
          disabled={submitting}
          onClick={() => {
            void handleConfirm();
          }}
        >
          {confirmLabel}
        </button>
      </div>
    </Modal>
  );
}

/* ------------------------------------------------------------------ 添加成员对话框 */

export interface AddMembersDialogProps {
  api: SpacelumeApi;
  collectionId: string;
  collectionName: string;
  onCancel(): void;
  /** 提交成功后由父级关闭对话框、刷新并 toast；参数是后端返回的实际新增数量（可能为 0）。 */
  onAdded(added: number): void;
}

export function AddMembersDialog({ api, collectionId, collectionName, onCancel, onAdded }: AddMembersDialogProps) {
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<CollectionCandidate[]>([]);
  const [searching, setSearching] = useState(false);
  const [searched, setSearched] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [selected, setSelected] = useState<Map<string, CollectionCandidate>>(() => new Map());
  const [submitting, setSubmitting] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const searchSeqRef = useRef(0);
  const mountedRef = useRef(true);
  const submittingRef = useRef(false);
  const title = `添加到“${collectionName}”`;
  const selectedCount = selected.size;

  useEffect(() => {
    mountedRef.current = true;
    inputRef.current?.focus();
    return () => {
      mountedRef.current = false;
      // 卸载后作废在途搜索（即使 Promise 之后才 settle 也不会再写状态）。
      searchSeqRef.current += 1;
    };
  }, []);

  useEffect(() => {
    // 每次查询变化（含清空/卸载）都作废旧查询的在途结果；定时器只发最新查询。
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
          setResults(list);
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
  }, [api, query]);

  const toggleCandidate = (candidate: CollectionCandidate): void => {
    const identity = candidateIdentity(candidate);
    setSelected((prev) => {
      const next = new Map(prev);
      if (next.has(identity)) next.delete(identity);
      else next.set(identity, candidate);
      return next;
    });
  };

  const allVisibleSelected =
    results.length > 0 && results.every((candidate) => selected.has(candidateIdentity(candidate)));

  /** 全选当前搜索结果（保留此前其他查询已选）；当前结果全部已选时仅取消当前结果。 */
  const toggleAllVisible = (): void => {
    setSelected((prev) => {
      const next = new Map(prev);
      const everySelected = results.length > 0 && results.every((candidate) => next.has(candidateIdentity(candidate)));
      if (everySelected) {
        for (const candidate of results) next.delete(candidateIdentity(candidate));
      } else {
        for (const candidate of results) next.set(candidateIdentity(candidate), candidate);
      }
      return next;
    });
  };

  const handleSubmit = async (): Promise<void> => {
    if (submittingRef.current || selectedCount === 0) return;
    submittingRef.current = true;
    const items = [...selected.values()];
    setSubmitting(true);
    setSubmitError(null);
    try {
      const added = await api.addCollectionMembers(collectionId, items);
      if (mountedRef.current) onAdded(added);
    } catch (err) {
      if (mountedRef.current) {
        setSubmitError(errorMessage(err));
      }
    } finally {
      submittingRef.current = false;
      if (mountedRef.current) setSubmitting(false);
    }
  };

  const trimmedQuery = query.trim();
  let resultBody: ReactNode;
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
      <>
        <div className="candidate-toolbar">
          <span className="candidate-toolbar-count">共 {results.length} 项</span>
          <button
            type="button"
            className="btn sm"
            disabled={submitting}
            title={
              allVisibleSelected ? '取消选择当前搜索结果（不影响其他搜索已选项）' : '选择当前全部搜索结果（保留已选）'
            }
            onClick={toggleAllVisible}
          >
            {allVisibleSelected ? '取消全选' : '全选'}
          </button>
        </div>
        <div className="candidate-list" role="group" aria-label="搜索结果">
          {results.map((candidate) => {
            const identity = candidateIdentity(candidate);
            const active = selected.has(identity);
            return (
              <button
                key={identity}
                type="button"
                className={active ? 'candidate-row on' : 'candidate-row'}
                aria-pressed={active}
                title={candidate.path}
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
      </>
    );
  }

  return (
    <Modal title={title} wide busy={submitting} onClose={onCancel}>
      <label className="search dialog-search">
        <SearchIcon />
        <input
          ref={inputRef}
          type="text"
          value={query}
          placeholder="按名称或路径搜索已索引的文件或目录"
          aria-label="按名称或路径搜索已索引的文件或目录"
          autoComplete="off"
          onChange={(event) => setQuery(event.target.value)}
        />
      </label>
      <div className="candidate-results">{resultBody}</div>
      {submitError !== null ? (
        <p className="form-error" role="alert">
          {submitError}
        </p>
      ) : null}
      <div className="dialog-foot">
        <span className="dialog-count">已选 {selectedCount} 项</span>
        <button type="button" className="btn" disabled={submitting} onClick={onCancel}>
          取消
        </button>
        <button
          type="button"
          className="btn primary"
          disabled={selectedCount === 0 || submitting}
          onClick={() => {
            void handleSubmit();
          }}
        >
          加入合集 · {selectedCount}
        </button>
      </div>
    </Modal>
  );
}
