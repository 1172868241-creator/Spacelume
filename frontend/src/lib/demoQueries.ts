/**
 * 查询辅助：磁盘可用性、应用搜索匹配、错误文案统一。
 * 从 data.ts 拆出；公开面经 `src/lib/data.ts` 重新导出。
 */
import { driveLabel } from './format';
import type { AppSummary, DiskInfo } from './bindings';
/* ------------------------------------------------------------------ 查询辅助 */

const UNAVAILABLE_DISK_STATES: ReadonlySet<string> = new Set(['offline', 'unavailable', 'failed']);

/** 磁盘是否可用（offline / unavailable / failed 视为不可用；其余状态按在线处理）。 */
export function isDiskAvailable(disk: DiskInfo): boolean {
  return !UNAVAILABLE_DISK_STATES.has(disk.state.toLowerCase());
}

/**
 * 搜索匹配（只用于应用/游戏）：中文名、英文文件夹名、位置路径（+ 盘符）。
 * 传入的 `normalizedQuery` 必须是 trim + toLowerCase 后的值。
 */
export function matchesAppQuery(app: AppSummary, normalizedQuery: string): boolean {
  if (normalizedQuery.length === 0) return true;
  if (app.name.toLowerCase().includes(normalizedQuery)) return true;
  if (app.folder_name.toLowerCase().includes(normalizedQuery)) return true;
  return app.locations.some((loc) => {
    if (loc.path !== undefined && loc.path !== null && loc.path.toLowerCase().includes(normalizedQuery)) return true;
    return driveLabel(loc.drive).toLowerCase().includes(normalizedQuery);
  });
}

/** 把 Error / 字符串 / 其他 unknown 统一成可展示的中文短句。 */
export function errorMessage(error: unknown): string {
  if (error instanceof Error && error.message.length > 0) return error.message;
  if (typeof error === 'string' && error.length > 0) return error;
  return '发生未知错误';
}
