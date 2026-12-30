/**
 * 清理名单 CSV（纯浏览器导出）：表头、转义、构建与下载。
 * 从 data.ts 拆出；公开面经 `src/lib/data.ts` 重新导出。
 */
import { GIB } from './format';
import type { CleanCandidate } from './bindings';
export const CLEAN_CSV_HEADER = '路径,大小(GiB),说明';
export const CLEAN_CSV_FILENAME = 'spacelume-cleanup-list.csv';

function csvCell(text: string): string {
  return `"${text.replace(/"/g, '""')}"`;
}

/**
 * 构建清理名单 CSV：UTF-8 BOM + 表头 `路径,大小(GiB),说明`；大小 GiB 保留 2 位小数；
 * 路径与说明按 CSV 规则用双引号包裹并转义双引号。真实 Tauri 由 Rust 侧按同一格式写文件。
 */
export function buildCleanCsv(candidates: readonly CleanCandidate[]): string {
  const lines = candidates.map((item) => {
    const size = (item.bytes / GIB).toFixed(2);
    return `${csvCell(item.path)},${size},${csvCell(item.note)}`;
  });
  const body = lines.length > 0 ? `\r\n${lines.join('\r\n')}` : '';
  return `\ufeff${CLEAN_CSV_HEADER}${body}`;
}

export function downloadCleanCsvInBrowser(
  candidates: readonly CleanCandidate[],
  filename: string = CLEAN_CSV_FILENAME,
): void {
  const blob = new Blob([buildCleanCsv(candidates)], { type: 'text/csv;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = filename;
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 2000);
}
