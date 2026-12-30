/**
 * 手动改分类可选的固定分类（与 Rust `category_labels::ASSIGNABLE_CATEGORIES` 顺序一致；
 * 固定 13 类中排除兜底的「其他已用」）。
 */
export const ASSIGNABLE_CATEGORIES = [
  '照片',
  '视频',
  '音乐',
  '游戏',
  '项目',
  '文档',
  '应用',
  'Windows 系统',
  'AI 模型',
  '数据文件',
  '备份与归档',
  '下载',
] as const;

/** 手动改分类的作用域：盘符根下第 1–5 级目录或应用。 */
export type ManualCategoryScope = 'dir' | 'app';

/** 目录手动分类支持的最大层级（盘符根不算层级，`X:\a` 为第 1 级；与 Rust 侧 `MAX_DIR_DEPTH` 一致）。 */
export const MAX_MANUAL_DIR_DEPTH = 5;

/** 规范化目录键：去首尾空白、`/`→`\`、去尾部反斜杠、小写（与 Rust `normalized_dir_key` 一致）。 */
export function normalizeDirKey(path: string): string {
  return path.trim().replace(/\//g, '\\').replace(/\\+$/, '').toLowerCase();
}

/** 盘符根下目录层级（`G:\data` → 1；非法路径返回 0）。 */
export function manualDirDepth(path: string): number {
  const unified = normalizeDirKey(path);
  if (!/^[a-z]:\\/.test(unified)) return 0;
  const segments = unified.slice(3).split('\\');
  if (segments.some((segment) => segment.length === 0 || segment === '.' || segment === '..')) return 0;
  return segments.length;
}

/** 是否为可手动分类的有效目录路径（盘符根下第 1 至第 5 级目录，无非法段）。 */
export function isValidManualDirPath(path: string): boolean {
  const depth = manualDirDepth(path);
  return depth >= 1 && depth <= MAX_MANUAL_DIR_DEPTH;
}

/** 盘符根下第 1–5 级目录的中文层级名（`1` → 一级，…，`5` → 五级）。 */
export function dirLevelLabel(depth: number): string {
  return ['一级', '二级', '三级', '四级', '五级'][depth - 1] ?? `${depth} 级`;
}
