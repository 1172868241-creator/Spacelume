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

/** 手动改分类的作用域：一级/二级目录或应用。 */
export type ManualCategoryScope = 'dir' | 'app';
