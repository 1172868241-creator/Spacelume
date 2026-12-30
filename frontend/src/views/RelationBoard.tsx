/**
 * 关联画板视图（docs/design.md §3.8）：以某个合集成员为中心展示一层本地关联线索。
 *
 * - 画板替换合集页主区内容（侧栏保留），由 `CollectionsView` 在内部维护进入/返回状态；
 *   侧栏切换或全局搜索导致 `CollectionsView` 卸载时自动退出画板。
 * - 图状态：加载「正在核对关联…」/ 错误「暂时无法核对此位置」+ 原因 + 重试 / 就绪 / 空态「暂无关联」。
 * - 所有写操作（确认、排除、恢复、撤销人工记录、添加关联）成功后一律重新 `getRelations`，不在本地猜结果。
 * - 仅就绪可见邻居可勾选、设为中心、打开位置；缺失/离线节点只提供「撤销人工记录」（如果有规则）。
 */
import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import {
  AddRelationDialog,
  HiddenRelationsDialog,
  RelationReasonDialog,
  TidyDialog,
} from '../components/RelationDialogs';
import type { RelationGraph, RelationHit, RelationNode, RelationRef, SpacelumeApi } from '../lib/data';
import { errorMessage } from '../lib/data';
import {
  BOARD_MAX_ZOOM,
  BOARD_MIN_ZOOM,
  BOARD_ZOOM_STEP,
  clampBoardZoom,
  computeBoardLayout,
  fitBoardZoom,
  initialBoardZoom,
} from '../lib/boardLayout';
import { formatBytes } from '../lib/format';
import {
  abbreviatePath,
  isHitDashed,
  isHitReady,
  isNodeReady,
  parentDirLabel,
  relationCardStateLabel,
  relationDirectionLabel,
  relationIdentity,
  relationRefOf,
  relationStatusOf,
  sameDisplayPath,
} from '../lib/relations';

export interface RelationBoardTarget {
  volume: string;
  key: string;
  path: string;
  name: string;
}

export interface RelationBoardProps {
  api: SpacelumeApi;
  /** 进入画板时的中心成员（来自合集成员行）。 */
  target: RelationBoardTarget;
  /** 返回合集页（不卸载 CollectionsView，保留之前选中的合集）。 */
  onBack(): void;
  /** 在系统文件管理器中打开所在位置（复用 App 的外部打开回调）。 */
  onOpenLocation(path: string): void;
  showToast(text: string): void;
  /** 「集中整理」新建或加入合集成功后通知父级刷新合集列表（可选）。 */
  onCollectionsChanged?(): void;
}

type GraphState =
  { status: 'loading' } | { status: 'ready'; graph: RelationGraph } | { status: 'error'; message: string };

type BoardDialog =
  | { kind: 'add' }
  | { kind: 'hidden' }
  | { kind: 'confirm'; hit: RelationHit }
  | { kind: 'hide'; hit: RelationHit }
  | { kind: 'tidy' }
  | null;

function nodeSizeText(node: RelationNode): string {
  if (node.bytes > 0) return formatBytes(node.bytes);
  return '未统计';
}

function targetOfNode(node: RelationNode): RelationBoardTarget {
  return { volume: node.volume, key: node.key, path: node.path, name: node.name };
}

const LIMITED_HINT = '部分文档超出核对范围，结果可能不完整。';

/** 节点标题下的父目录小字（如 `…\shadercache`），用于区分同名节点；无父目录段时不渲染。 */
function NodeParent({ path }: { path: string }) {
  const parent = parentDirLabel(path);
  if (parent.length === 0) return null;
  return (
    <span className="relation-node-parent" title={path}>
      {`…\\${parent}`}
    </span>
  );
}

/**
 * 依据面板的路径：未被省略时直接显示；过长时中间省略，点击可展开/收起完整路径
 * （title 与 aria-label 始终带完整路径）。按节点路径作 key 重新挂载，切换节点即收起。
 */
function InspectorPath({ path }: { path: string }) {
  const [expanded, setExpanded] = useState(false);
  const abbreviated = abbreviatePath(path);
  if (abbreviated === path) {
    return (
      <p className="relation-inspector-path" title={path}>
        {path}
      </p>
    );
  }
  return (
    <button
      type="button"
      className={expanded ? 'relation-inspector-path expanded' : 'relation-inspector-path'}
      title={path}
      aria-expanded={expanded}
      aria-label={expanded ? '收起完整路径' : '展开完整路径'}
      onClick={() => setExpanded((value) => !value)}
    >
      {expanded ? path : abbreviated}
      <span className="relation-path-hint" aria-hidden="true">
        {expanded ? '收起' : '展开'}
      </span>
    </button>
  );
}

export function RelationBoard({
  api,
  target,
  onBack,
  onOpenLocation,
  showToast,
  onCollectionsChanged,
}: RelationBoardProps) {
  const [current, setCurrent] = useState<RelationBoardTarget>(target);
  const [history, setHistory] = useState<RelationBoardTarget[]>([]);
  const [graphState, setGraphState] = useState<GraphState>({ status: 'loading' });
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [checkedIds, setCheckedIds] = useState<ReadonlySet<string>>(() => new Set<string>());
  const [dialog, setDialog] = useState<BoardDialog>(null);
  const [zoom, setZoom] = useState(100);
  const [undoing, setUndoing] = useState(false);
  const loadTokenRef = useRef(0);
  const mountedRef = useRef(true);
  const viewportRef = useRef<HTMLDivElement>(null);
  const rawId = useId();
  const markerId = `relation-arrow-${rawId.replace(/[^a-zA-Z0-9_-]/g, '')}`;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      // 卸载后作废在途的图请求，避免晚到的结果写入已卸载组件。
      loadTokenRef.current += 1;
    };
  }, []);

  /**
   * 请求并应用一个中心的关联图。返回是否成功应用（被更新的请求取代或卸载后返回 false）。
   * 成功后按最新可见就绪邻居裁剪勾选集合；选中项由当前图派生，被排除/移除后自动失效。
   */
  const loadGraph = useCallback(
    async (next: RelationBoardTarget): Promise<boolean> => {
      const token = loadTokenRef.current + 1;
      loadTokenRef.current = token;
      setGraphState({ status: 'loading' });
      try {
        const graph = await api.getRelations(next.volume, next.key, next.path);
        if (loadTokenRef.current !== token) return false;
        setGraphState({ status: 'ready', graph });
        const readyIds = new Set(graph.items.filter((hit) => isHitReady(hit)).map((hit) => relationIdentity(hit.node)));
        setCheckedIds((prev) => {
          if (prev.size === 0) return prev;
          let changed = false;
          const kept = new Set<string>();
          for (const id of prev) {
            if (readyIds.has(id)) kept.add(id);
            else changed = true;
          }
          return changed ? kept : prev;
        });
        return true;
      } catch (err) {
        if (loadTokenRef.current !== token) return false;
        setGraphState({ status: 'error', message: errorMessage(err) });
        return false;
      }
    },
    [api],
  );

  // 当前中心变化（首次进入、设为中心、上一个中心）：清空选中/勾选/对话框并加载新图。
  useEffect(() => {
    setSelectedId(null);
    setCheckedIds(new Set<string>());
    setDialog(null);
    void loadGraph(current);
  }, [current, loadGraph]);

  const graph = graphState.status === 'ready' ? graphState.graph : null;
  const loading = graphState.status === 'loading';
  const centerNode = graph?.center ?? null;
  const items = useMemo<RelationHit[]>(() => graph?.items ?? [], [graph]);
  const hidden = graph?.hidden ?? [];
  const centerId = centerNode !== null ? relationIdentity(centerNode) : relationIdentity(current);
  const selectedHit =
    selectedId !== null ? (items.find((hit) => relationIdentity(hit.node) === selectedId) ?? null) : null;
  const centerSelected = centerNode !== null && selectedId === centerId;
  const centerRef: RelationRef | null = centerNode !== null ? relationRefOf(centerNode) : null;
  const centerName = centerNode?.name ?? current.name;
  const crossDisk = centerNode !== null ? items.filter((hit) => hit.node.volume !== centerNode.volume).length : 0;
  const checkedNodes = useMemo(
    () => items.filter((hit) => isHitReady(hit) && checkedIds.has(relationIdentity(hit.node))).map((hit) => hit.node),
    [items, checkedIds],
  );
  const layout = useMemo(
    () => computeBoardLayout(items.length, items.length === 0 ? { minHeight: 240 } : {}),
    [items.length],
  );
  // 默认 100% 在默认窗口宽度下会裁到右侧卡片：首次进入或切换中心后，画布宽于视口时自动适配
  // （只缩小不放大）；同一中心重新核对/写操作刷新不改动用户手动调整的缩放。
  // 必须在绘制前同步应用，避免首帧先显示 100% 再跳变，也避免与用户点击缩放产生竞态。
  const fittedCenterRef = useRef('');
  useLayoutEffect(() => {
    if (graph === null || loading) return;
    const centerKey = `${graph.center.volume}\u0000${graph.center.key}`;
    if (fittedCenterRef.current === centerKey) return;
    fittedCenterRef.current = centerKey;
    const width = viewportRef.current?.clientWidth ?? 0;
    setZoom(initialBoardZoom(width, layout.width));
  }, [graph, loading, layout.width]);
  const scale = zoom / 100;

  const subtitle =
    graphState.status === 'ready'
      ? `${centerName} · ${items.length} 项关联${crossDisk > 0 ? ` · ${crossDisk} 项跨盘` : ''}`
      : graphState.status === 'loading'
        ? `${centerName} · 正在核对关联`
        : `${centerName} · 暂时无法核对`;

  /* ------------------------------ 历史 / 切换中心 ------------------------------ */

  const handleSetCenter = (node: RelationNode): void => {
    if (!isNodeReady(node)) return;
    if (relationIdentity(node) === relationIdentity(current)) return;
    setHistory((prev) => [...prev, { ...current }]);
    // 同步进入加载态，避免切换中心后的第一帧仍显示上一个中心的旧图。
    setGraphState({ status: 'loading' });
    setCurrent(targetOfNode(node));
  };

  const handleHistoryBack = (): void => {
    const previous = history[history.length - 1];
    if (previous === undefined) return;
    setHistory((prev) => prev.slice(0, -1));
    setGraphState({ status: 'loading' });
    setCurrent(previous);
  };

  const handleRecheck = (): void => {
    if (loading) return;
    void loadGraph(current);
  };

  /* ------------------------------ 勾选 / 打开 / 缩放 ------------------------------ */

  const toggleChecked = (hit: RelationHit): void => {
    if (!isHitReady(hit)) return;
    const id = relationIdentity(hit.node);
    setCheckedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const handleOpen = (node: RelationNode): void => {
    if (!isNodeReady(node)) return;
    onOpenLocation(node.path);
  };

  const handleZoomOut = (): void => setZoom((prev) => clampBoardZoom(prev - BOARD_ZOOM_STEP));
  const handleZoomIn = (): void => setZoom((prev) => clampBoardZoom(prev + BOARD_ZOOM_STEP));
  const handleZoomReset = (): void => setZoom(100);
  const handleZoomFit = (): void => {
    const width = viewportRef.current?.clientWidth ?? 0;
    setZoom(fitBoardZoom(width, layout.width));
  };

  /* ------------------------------ 写操作回调（成功后一律重新 getRelations） ------------------------------ */

  const handleAdded = async (other: RelationRef): Promise<void> => {
    setDialog(null);
    showToast('已添加关联');
    setSelectedId(relationIdentity(other));
    await loadGraph(current);
  };

  const handleConfirmed = async (): Promise<void> => {
    setDialog(null);
    showToast('已确认关联');
    await loadGraph(current);
  };

  const handleHidden = async (): Promise<void> => {
    const hiddenId = dialog?.kind === 'hide' ? relationIdentity(dialog.hit.node) : null;
    setDialog(null);
    if (hiddenId !== null) setSelectedId((prev) => (prev === hiddenId ? null : prev));
    showToast('已排除这条关联');
    await loadGraph(current);
  };

  const handleRestored = async (_hit: RelationHit): Promise<void> => {
    setDialog(null);
    showToast('已恢复这条关联');
    await loadGraph(current);
  };

  const handleTidyDone = async (added: number): Promise<void> => {
    setDialog(null);
    setCheckedIds(new Set<string>());
    showToast(added > 0 ? `已添加 ${added} 项，原文件留在原位置` : '所选内容都已在这个合集中');
    onCollectionsChanged?.();
  };

  const handleUndoManual = async (hit: RelationHit): Promise<void> => {
    if (centerRef === null || undoing) return;
    setUndoing(true);
    try {
      await api.setRelationLink(centerRef, relationRefOf(hit.node), 'reset', '');
      if (!mountedRef.current) return;
      showToast('已撤销人工记录');
      await loadGraph(current);
    } catch (err) {
      if (mountedRef.current) showToast(`撤销失败：${errorMessage(err)}`);
    } finally {
      if (mountedRef.current) setUndoing(false);
    }
  };

  /* ------------------------------ 依据面板内容 ------------------------------ */

  let inspectorBody: ReactNode;
  if (graph !== null && centerNode !== null && centerSelected) {
    inspectorBody = (
      <>
        <div className="relation-inspector-head">
          <h2 className="relation-inspector-title" title={centerNode.name}>
            {centerNode.name}
          </h2>
          <div className="relation-badges">
            <span className="relation-badge center">当前中心</span>
            <span className="relation-badge record">{centerNode.kind}</span>
          </div>
        </div>
        <InspectorPath key={`center\u0000${centerNode.path}`} path={centerNode.path} />
        <dl className="relation-facts">
          <div>
            <dt>类型</dt>
            <dd>{centerNode.kind}</dd>
          </div>
          <div>
            <dt>大小</dt>
            <dd>{nodeSizeText(centerNode)}</dd>
          </div>
        </dl>
        <p className="relation-inspector-note">这是当前中心。点击画布中其他卡片可查看对应关联的依据。</p>
        <div className="relation-inspector-actions">
          <button type="button" className="btn sm" onClick={() => handleOpen(centerNode)}>
            打开所在位置
          </button>
        </div>
      </>
    );
  } else if (selectedHit !== null && centerNode !== null) {
    const node = selectedHit.node;
    const ready = isHitReady(selectedHit);
    const status = relationStatusOf(selectedHit);
    const action = selectedHit.action;
    const isAutomatic = action === 'automatic';
    const hasManualRecord = action === 'manual' || action === 'confirm';
    inspectorBody = (
      <>
        <div className="relation-inspector-head">
          <h2 className="relation-inspector-title" title={node.name}>
            {node.name}
          </h2>
        </div>
        <InspectorPath key={node.path} path={node.path} />
        <dl className="relation-facts">
          <div>
            <dt>类型</dt>
            <dd>{node.kind}</dd>
          </div>
          <div>
            <dt>大小</dt>
            <dd>{nodeSizeText(node)}</dd>
          </div>
        </dl>
        <div className="relation-badges">
          <span className="relation-badge type">
            {relationDirectionLabel(selectedHit.relation_type, selectedHit.incoming)}
          </span>
          <span className={`relation-badge ${status.tone}`}>{status.label}</span>
        </div>
        <div className="relation-reason-block">
          <div className="relation-section-label">关联理由</div>
          <p className="relation-reason">{selectedHit.reason.length > 0 ? selectedHit.reason : '没有填写关联理由。'}</p>
        </div>
        {selectedHit.source.length > 0 && !sameDisplayPath(selectedHit.source, node.path) ? (
          <div className="relation-reason-block">
            <div className="relation-section-label">依据来源</div>
            <p className="relation-source" title={selectedHit.source}>
              {selectedHit.source}
            </p>
          </div>
        ) : null}
        <div className="relation-inspector-actions">
          <button
            type="button"
            className="btn sm"
            disabled={!ready}
            title={ready ? '以这个对象为中心重新核对关联' : '该对象缺失或离线，不可设为中心'}
            onClick={() => handleSetCenter(node)}
          >
            设为中心
          </button>
          <button
            type="button"
            className="btn sm"
            disabled={!ready}
            title={ready ? '在文件管理器中打开所在位置' : '该对象缺失或离线，不可打开位置'}
            onClick={() => handleOpen(node)}
          >
            打开所在位置
          </button>
          {isAutomatic && ready ? (
            <>
              <button type="button" className="btn sm" onClick={() => setDialog({ kind: 'confirm', hit: selectedHit })}>
                确认或补充依据
              </button>
              <button type="button" className="btn sm" onClick={() => setDialog({ kind: 'hide', hit: selectedHit })}>
                排除这条关联
              </button>
            </>
          ) : null}
          {hasManualRecord ? (
            <button
              type="button"
              className="btn sm"
              disabled={undoing}
              onClick={() => {
                void handleUndoManual(selectedHit);
              }}
            >
              {undoing ? '正在撤销…' : '撤销人工记录'}
            </button>
          ) : null}
        </div>
      </>
    );
  } else {
    inspectorBody = <p className="relation-inspector-hint">点击画布中的卡片，在这里查看关联类型、理由与依据来源。</p>;
  }

  /* ------------------------------ 渲染 ------------------------------ */

  return (
    <section className="view relation-view" data-view="relations">
      <header className="page-head relation-head">
        <div className="relation-head-text">
          <h1>关联画板</h1>
          <p className="sub" title={subtitle}>
            {subtitle}
          </p>
          <p className="relation-head-note">仅展示与本项直接相关的本地线索；原文件留在原位置，不会移动或修改。</p>
        </div>
        <div className="relation-head-actions">
          {graph !== null && graph.limited ? (
            <span className="relation-limited" role="status" title={LIMITED_HINT} aria-label={LIMITED_HINT}>
              <span className="relation-limited-dot" aria-hidden="true" />
              部分结果
            </span>
          ) : null}
          <button type="button" className="btn sm" onClick={onBack}>
            返回合集
          </button>
          {history.length > 0 ? (
            <button type="button" className="btn sm" onClick={handleHistoryBack}>
              上一个中心
            </button>
          ) : null}
          <button type="button" className="btn sm" disabled={loading} onClick={handleRecheck}>
            重新核对
          </button>
          <button
            type="button"
            className="btn sm primary"
            disabled={graphState.status !== 'ready'}
            onClick={() => setDialog({ kind: 'add' })}
          >
            添加关联
          </button>
          <button
            type="button"
            className="btn sm"
            disabled={graphState.status !== 'ready' || checkedNodes.length === 0}
            onClick={() => setDialog({ kind: 'tidy' })}
          >
            集中整理
          </button>
          {checkedNodes.length > 0 ? (
            <span className="relation-selected-count">已选 {checkedNodes.length} 项</span>
          ) : null}
          {graph !== null && hidden.length > 0 ? (
            <button type="button" className="btn sm" onClick={() => setDialog({ kind: 'hidden' })}>
              已排除 {hidden.length}
            </button>
          ) : null}
        </div>
      </header>

      {graphState.status === 'loading' ? (
        <div className="card relation-state" role="status">
          <p className="relation-state-title">正在核对关联…</p>
          <p className="relation-state-desc">正在本地索引中查找同一应用位置与结构化引用线索。</p>
        </div>
      ) : graphState.status === 'error' ? (
        <div className="card relation-state" role="alert">
          <p className="relation-state-title">暂时无法核对此位置</p>
          <p className="relation-state-desc">{graphState.message}</p>
          <button
            type="button"
            className="btn primary"
            onClick={() => {
              void loadGraph(current);
            }}
          >
            重试
          </button>
        </div>
      ) : graph !== null && centerNode !== null ? (
        <div className="relation-layout">
          <div className="card relation-board-card">
            {graph.missing > 0 || graph.unmatched.length > 0 ? (
              <details className="relation-unmatched">
                <summary>未定位线索 {Math.max(graph.missing, graph.unmatched.length)} 条</summary>
                {graph.unmatched.length > 0 ? (
                  <ul>
                    {graph.unmatched.map((line, index) => (
                      <li key={`${index}\u0000${line}`} title={line}>
                        {line}
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="relation-unmatched-empty">没有返回具体的未定位线索。</p>
                )}
              </details>
            ) : null}

            <div
              className="relation-canvas"
              ref={viewportRef}
              role="region"
              aria-label="关联画布"
              data-zoom={String(zoom)}
            >
              <div
                className="relation-stage-wrap"
                style={{ width: layout.width * scale, height: layout.height * scale }}
              >
                <div
                  className="relation-stage"
                  style={{
                    width: layout.width,
                    height: layout.height,
                    transform: `scale(${scale})`,
                    transformOrigin: 'top left',
                  }}
                >
                  <svg
                    className="relation-edges"
                    width={layout.width}
                    height={layout.height}
                    viewBox={`0 0 ${layout.width} ${layout.height}`}
                    aria-hidden="true"
                    focusable="false"
                  >
                    <defs>
                      <marker
                        id={markerId}
                        viewBox="0 0 10 10"
                        refX="8.4"
                        refY="5"
                        markerWidth="7"
                        markerHeight="7"
                        orient="auto-start-reverse"
                      >
                        <path d="M 0 0 L 10 5 L 0 10 Z" className="relation-arrow-head" />
                      </marker>
                    </defs>
                    {items.map((hit, index) => {
                      const edge = layout.edges[index];
                      if (edge === undefined) return null;
                      const identity = relationIdentity(hit.node);
                      const classes = ['relation-edge'];
                      if (hit.incoming) classes.push('incoming');
                      else classes.push('outgoing');
                      if (isHitDashed(hit)) classes.push('dashed');
                      if (selectedId === identity) classes.push('selected');
                      return (
                        <path
                          key={identity}
                          d={edge.path}
                          className={classes.join(' ')}
                          data-direction={hit.incoming ? 'incoming' : 'outgoing'}
                          markerEnd={hit.incoming ? undefined : `url(#${markerId})`}
                          markerStart={hit.incoming ? `url(#${markerId})` : undefined}
                        />
                      );
                    })}
                  </svg>

                  <button
                    type="button"
                    className={
                      centerSelected ? 'relation-node relation-center selected' : 'relation-node relation-center'
                    }
                    style={{
                      left: layout.center.x,
                      top: layout.center.y,
                      width: layout.center.width,
                      height: layout.center.height,
                    }}
                    aria-pressed={centerSelected}
                    title={centerNode.path}
                    onClick={() => setSelectedId(centerId)}
                  >
                    <span className="relation-node-top">
                      <span className="relation-node-tag">当前中心</span>
                      <span className="relation-node-kind">{centerNode.kind}</span>
                    </span>
                    <span className="relation-node-name" title={centerNode.name}>
                      {centerNode.name}
                    </span>
                    <NodeParent path={centerNode.path} />
                    <span className="relation-node-meta">{nodeSizeText(centerNode)}</span>
                  </button>

                  {items.map((hit, index) => {
                    const placement = layout.neighbors[index];
                    if (placement === undefined) return null;
                    const node = hit.node;
                    const identity = relationIdentity(node);
                    const ready = isHitReady(hit);
                    const selected = selectedId === identity;
                    const dashed = isHitDashed(hit);
                    const stateLabel = relationCardStateLabel(hit);
                    const classes = ['relation-node', 'relation-neighbor-card'];
                    if (selected) classes.push('selected');
                    if (dashed) classes.push('dashed');
                    return (
                      <div
                        key={identity}
                        className="relation-neighbor"
                        style={{
                          left: placement.x,
                          top: placement.y,
                          width: placement.width,
                          height: placement.height,
                        }}
                      >
                        <button
                          type="button"
                          className={classes.join(' ')}
                          aria-pressed={selected}
                          title={node.path}
                          onClick={() => setSelectedId(identity)}
                        >
                          <span className="relation-node-top">
                            <span className="relation-node-kind">{node.kind}</span>
                          </span>
                          <span className="relation-node-name" title={node.name}>
                            {node.name}
                          </span>
                          <NodeParent path={node.path} />
                          <span
                            className={
                              stateLabel !== null ? 'relation-node-meta relation-node-state' : 'relation-node-meta'
                            }
                          >
                            {stateLabel ?? nodeSizeText(node)}
                          </span>
                        </button>
                        <input
                          type="checkbox"
                          className="relation-node-check"
                          aria-label={`勾选 ${node.name}`}
                          title={ready ? `勾选 ${node.name}` : '缺失或离线的节点不可勾选'}
                          checked={ready && checkedIds.has(identity)}
                          disabled={!ready}
                          onChange={() => toggleChecked(hit)}
                          onClick={(event) => event.stopPropagation()}
                        />
                      </div>
                    );
                  })}

                  {items.map((hit, index) => {
                    const edge = layout.edges[index];
                    if (edge === undefined) return null;
                    const label = relationDirectionLabel(hit.relation_type, hit.incoming);
                    const classes = ['relation-pill'];
                    if (isHitDashed(hit)) classes.push('dashed');
                    return (
                      <span
                        key={`pill-${relationIdentity(hit.node)}`}
                        className={classes.join(' ')}
                        style={{ left: edge.label.x, top: edge.label.y }}
                        title={label}
                      >
                        {label}
                      </span>
                    );
                  })}
                </div>
              </div>
            </div>

            {items.length === 0 ? (
              <div className="relation-empty" role="status">
                <p className="relation-empty-title">暂无关联</p>
                <p className="relation-empty-desc">
                  没有发现同一应用位置或结构化引用线索，可点击「添加关联」手动补充。
                </p>
              </div>
            ) : null}

            <div className="relation-zoom" role="toolbar" aria-label="画布缩放">
              <button
                type="button"
                className="btn sm relation-zoom-btn"
                title="缩小"
                aria-label="缩小"
                disabled={zoom <= BOARD_MIN_ZOOM}
                onClick={handleZoomOut}
              >
                −
              </button>
              <button
                type="button"
                className="btn sm relation-zoom-value"
                title="重置为 100%"
                aria-label={`当前缩放 ${zoom}%，点击重置为 100%`}
                onClick={handleZoomReset}
              >
                {zoom}%
              </button>
              <button
                type="button"
                className="btn sm relation-zoom-btn"
                title="放大"
                aria-label="放大"
                disabled={zoom >= BOARD_MAX_ZOOM}
                onClick={handleZoomIn}
              >
                ＋
              </button>
              <button type="button" className="btn sm" title="按画布容器宽度适应窗口" onClick={handleZoomFit}>
                适应窗口
              </button>
            </div>
          </div>

          <aside className="card relation-inspector" aria-label="关联依据">
            <div className="relation-inspector-heading">依据</div>
            {inspectorBody}
          </aside>
        </div>
      ) : null}

      {dialog?.kind === 'add' && graph !== null && centerRef !== null ? (
        <AddRelationDialog api={api} center={graph.center} onCancel={() => setDialog(null)} onAdded={handleAdded} />
      ) : null}
      {dialog?.kind === 'hidden' && graph !== null && centerRef !== null ? (
        <HiddenRelationsDialog
          api={api}
          center={centerRef}
          hidden={graph.hidden}
          onCancel={() => setDialog(null)}
          onRestored={handleRestored}
        />
      ) : null}
      {dialog?.kind === 'confirm' && centerRef !== null ? (
        <RelationReasonDialog
          api={api}
          mode="confirm"
          center={centerRef}
          hit={dialog.hit}
          onCancel={() => setDialog(null)}
          onDone={handleConfirmed}
        />
      ) : null}
      {dialog?.kind === 'hide' && centerRef !== null ? (
        <RelationReasonDialog
          api={api}
          mode="hide"
          center={centerRef}
          hit={dialog.hit}
          onCancel={() => setDialog(null)}
          onDone={handleHidden}
        />
      ) : null}
      {dialog?.kind === 'tidy' ? (
        <TidyDialog api={api} nodes={checkedNodes} onCancel={() => setDialog(null)} onDone={handleTidyDone} />
      ) : null}
    </section>
  );
}
