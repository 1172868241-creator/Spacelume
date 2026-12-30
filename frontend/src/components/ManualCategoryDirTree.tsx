/**
 * 「手动改分类」目录树（docs/scope.md §4.11 / docs/design.md §3.2）：
 * 初始一、二级目录由对话框传入；二级及更深行可在第 5 级以内按需展开（懒加载直接子目录）。
 * 每行含路径、大小/文件数/自动分类、12 类下拉与恢复按钮；下级行显示最近祖先目录规则的跟随提示。
 */
import type { CategoryDirRow } from '../lib/data';
import { ASSIGNABLE_CATEGORIES, MAX_MANUAL_DIR_DEPTH, dirLevelLabel, normalizeDirKey } from '../lib/categoryLabels';
import { formatBytes } from '../lib/format';

export interface ManualCategoryDirTreeProps {
  rows: CategoryDirRow[];
  needle: string;
  expanded: ReadonlySet<string>;
  loadingPaths: ReadonlySet<string>;
  childrenOf(row: CategoryDirRow): CategoryDirRow[];
  isLoaded(row: CategoryDirRow): boolean;
  canLoadDeeper: boolean;
  onToggle(row: CategoryDirRow, depth: number): void;
  onApply(key: string, category: string): void;
  busy: boolean;
}

function hasManual(value: string | null | undefined): value is string {
  return typeof value === 'string' && value.length > 0;
}

function rowMatches(
  row: CategoryDirRow,
  needle: string,
  childrenOf: (row: CategoryDirRow) => CategoryDirRow[],
): boolean {
  if (row.path.toLowerCase().includes(needle)) return true;
  return childrenOf(row).some((child) => rowMatches(child, needle, childrenOf));
}

interface AncestorRule {
  category: string;
  depth: number;
}

interface DirNodeProps extends ManualCategoryDirTreeProps {
  row: CategoryDirRow;
  depth: number;
  forceVisible: boolean;
  ancestorRule: AncestorRule | undefined;
}

function DirNode(props: DirNodeProps) {
  const {
    row,
    depth,
    needle,
    forceVisible,
    ancestorRule,
    expanded,
    loadingPaths,
    childrenOf,
    isLoaded,
    canLoadDeeper,
    onToggle,
    onApply,
    busy,
  } = props;
  const key = normalizeDirKey(row.path);
  const isOpen = expanded.has(key);
  const isLoading = loadingPaths.has(key);
  const rowManual = hasManual(row.manual) ? row.manual : undefined;
  const children = childrenOf(row);
  const loaded = depth === 1 || isLoaded(row);
  const selfMatches = needle.length > 0 && row.path.toLowerCase().includes(needle);
  const forced = forceVisible || needle.length === 0 || selfMatches;
  const visibleChildren =
    needle.length === 0 || forced ? children : children.filter((child) => rowMatches(child, needle, childrenOf));
  const canExpand =
    depth === 1
      ? children.length > 0
      : canLoadDeeper && depth < MAX_MANUAL_DIR_DEPTH && (!loaded || children.length > 0);
  const childLevel = dirLevelLabel(depth + 1);
  const nextAncestor: AncestorRule | undefined =
    rowManual !== undefined ? { category: rowManual, depth } : ancestorRule;

  const toggleLabel = isOpen ? `收起${childLevel}目录` : `展开${childLevel}目录`;
  const toggleText = isOpen
    ? `收起${childLevel}目录`
    : loaded
      ? `展开${childLevel}目录（${children.length}）`
      : `展开${childLevel}目录`;

  return (
    <li className="manual-cat-item">
      <div className={depth === 1 ? 'manual-cat-row' : 'manual-cat-row manual-cat-row-child'}>
        <div className="manual-cat-main">
          <span className="manual-cat-path" title={row.path}>
            {row.path}
          </span>
          <span className="manual-cat-meta">
            {formatBytes(row.bytes)} · {row.files} 个文件 · 自动分类：
            {row.auto_category}
            {rowManual !== undefined
              ? ` · 已手动改为「${rowManual}」`
              : ancestorRule !== undefined
                ? ` · 跟随${dirLevelLabel(ancestorRule.depth)}目录手动分类「${ancestorRule.category}」`
                : ''}
          </span>
        </div>
        <select
          className="dialog-input manual-cat-select"
          aria-label={`目录分类 ${row.path}`}
          value={rowManual ?? ''}
          disabled={busy}
          onChange={(event) => {
            const value = event.target.value;
            if (value !== (rowManual ?? '')) onApply(row.path, value);
          }}
        >
          <option value="">自动分类（{row.auto_category}）</option>
          {ASSIGNABLE_CATEGORIES.map((category) => (
            <option key={category} value={category}>
              {category}
            </option>
          ))}
        </select>
        {rowManual !== undefined ? (
          <button
            type="button"
            className="btn sm"
            disabled={busy}
            aria-label={`恢复目录 ${row.path}`}
            onClick={() => {
              onApply(row.path, '');
            }}
          >
            恢复
          </button>
        ) : null}
        {canExpand ? (
          <button
            type="button"
            className="btn sm manual-cat-toggle"
            aria-expanded={isOpen}
            aria-label={`${toggleLabel} ${row.path}`}
            disabled={busy || isLoading}
            onClick={() => {
              onToggle(row, depth);
            }}
          >
            {toggleText}
          </button>
        ) : null}
        {depth >= 2 && loaded && isOpen && children.length === 0 ? (
          <span className="manual-cat-meta">没有更深目录</span>
        ) : null}
      </div>
      {isOpen && visibleChildren.length > 0 ? (
        <ul className="manual-cat-children">
          {visibleChildren.map((child) => (
            <DirNode
              {...props}
              key={child.path}
              row={child}
              depth={depth + 1}
              forceVisible={forced}
              ancestorRule={nextAncestor}
            />
          ))}
        </ul>
      ) : null}
    </li>
  );
}

/** 目录树渲染：顶层按筛选词递归过滤（仅匹配已加载的层级）。 */
export function ManualCategoryDirTree(props: ManualCategoryDirTreeProps) {
  const { rows, needle, childrenOf } = props;
  const visibleRows = needle.length === 0 ? rows : rows.filter((row) => rowMatches(row, needle, childrenOf));
  if (visibleRows.length === 0) return null;
  return (
    <ul className="manual-cat-list">
      {visibleRows.map((row) => (
        <DirNode {...props} key={row.path} row={row} depth={1} forceVisible={false} ancestorRule={undefined} />
      ))}
    </ul>
  );
}

/** 当前已加载的目录树里是否存在匹配筛选词的行（供空态判断）。 */
export function hasVisibleDirRows(
  rows: CategoryDirRow[],
  needle: string,
  childrenOf: (row: CategoryDirRow) => CategoryDirRow[],
): boolean {
  if (needle.length === 0) return rows.length > 0;
  return rows.some((row) => rowMatches(row, needle, childrenOf));
}
