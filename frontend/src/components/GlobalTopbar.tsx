import type { ReactNode } from 'react';
import type { ScanProgressEvent, Theme } from '../lib/data';
import { buildScanStatus } from '../lib/scanStatus';
import { RefreshIcon } from './icons';
import { ThemeToggle } from './ThemeToggle';
import { SearchBox } from './Topbar';

export interface GlobalTopbarProps {
  /** 全局搜索词（由 App 持有；跨页保留）。 */
  query: string;
  onQueryChange(query: string): void;
  scanning: boolean;
  /** `scan://progress` 事件按盘符归并后的最新一行。 */
  scanProgress: Readonly<Record<string, ScanProgressEvent>>;
  /** `overview.scanned_at`：最近一次扫描完成时间（ISO-8601；可为 null）。 */
  scannedAt: string | null | undefined;
  onRescan(): void;
  theme: Theme;
  onToggleTheme(): void;
  /** 壁纸开关 + 壁纸面板（App 持有开关状态与数据）。 */
  wallpaperPicker: ReactNode;
}

/**
 * 全局顶栏（docs/design.md §3.0）：在 App 的 `<main>` 内、各视图之上只渲染一次。
 * 只放全局搜索框 + 状态徽章 + 紧凑「重新扫描」图标按钮 + 主题切换 + 壁纸开关；
 * 不放页面标题/副标题（各视图自己的 PageHeader 负责）。
 */
export function GlobalTopbar({
  query,
  onQueryChange,
  scanning,
  scanProgress,
  scannedAt,
  onRescan,
  theme,
  onToggleTheme,
  wallpaperPicker,
}: GlobalTopbarProps) {
  // 纯展示：每次渲染用当前时间重新格式化 scanned_at（测试通过 lib/scanStatus 注入 now 覆盖文案）。
  const status = buildScanStatus({ scanning, progress: scanProgress, scannedAt });
  const rescanLabel = scanning ? '正在刷新…' : '重新扫描';

  return (
    <header className="global-topbar" data-tauri-drag-region>
      {/* 显式空白拖拽区：顶栏左侧 flex 余量（无底色、无边框、不占额外视觉空间）；按钮/搜索框不带该属性。 */}
      <div className="drag-spacer" data-tauri-drag-region aria-hidden="true" />
      <SearchBox value={query} onChange={onQueryChange} placeholder="搜索应用或游戏…" label="搜索应用或游戏" />
      <span className="scan-badge" data-state={status.state} role="status" aria-live="polite" title={status.title}>
        <i className="scan-dot" aria-hidden="true" />
        <span className="scan-text">{status.text}</span>
      </span>
      <button
        type="button"
        className="btn icon"
        title={rescanLabel}
        aria-label={rescanLabel}
        disabled={scanning}
        onClick={onRescan}
      >
        <RefreshIcon />
      </button>
      <ThemeToggle theme={theme} onToggle={onToggleTheme} />
      {wallpaperPicker}
    </header>
  );
}
