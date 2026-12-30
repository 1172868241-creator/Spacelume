import type { ScanProgressEvent } from '../lib/data';
import { driveLabel } from '../lib/format';
import { SCAN_STATE_LABELS } from '../lib/scanStatus';

export interface ScanProgressPanelProps {
  progress: Readonly<Record<string, ScanProgressEvent>>;
}

/** 首次无 DB 时主区的扫描进度：每块盘的状态（待扫描/扫描中/完成/失败）+ 已发现文件数。 */
export function ScanProgressPanel({ progress }: ScanProgressPanelProps) {
  const rows = Object.values(progress);
  if (rows.length === 0) {
    return <p className="state-detail">正在准备扫描，请稍候…</p>;
  }
  return (
    <div className="scan-panel">
      {rows.map((row) => (
        <div className="scan-row" key={row.drive}>
          <span className="drive">{driveLabel(row.drive)}</span>
          <span>{row.error ?? `已发现 ${row.files_seen} 个文件`}</span>
          <span className="scan-state">{SCAN_STATE_LABELS[row.state]}</span>
        </div>
      ))}
    </div>
  );
}
