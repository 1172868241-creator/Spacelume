import type { DiskInfo } from '../lib/data';
import { clampPercent, driveLabel, formatGibValue, formatPercent } from '../lib/format';

export interface DiskRowProps {
  disk: DiskInfo;
}

/** 卷标兜底：空串/纯空白显示「本地磁盘」。 */
function volumeName(disk: DiskInfo): string {
  const trimmed = disk.name.trim();
  return trimmed.length > 0 ? trimmed : '本地磁盘';
}

/**
 * 总览右列的磁盘小行（docs/design.md §3.2）：
 * 主标签行 = 盘符（accent/等宽）+ 卷标（如 `F: 新加卷`，卷标单行省略，整行 title 给完整
 * `盘符 卷标`；卷标为空显示「本地磁盘」），右侧百分比（tabular-nums、右对齐）；
 * 下方 6px 进度条；次级容量行单独一行 `已用 497.6 GiB / 剩余 433.9 GiB`
 * （12px+、line-height ≥ 1.35、tabular-nums、单行省略 + title）。
 */
export function DiskRow({ disk }: DiskRowProps) {
  const drive = driveLabel(disk.drive);
  const volume = volumeName(disk);
  const heading = `${drive} ${volume}`;
  const usage = `已用 ${formatGibValue(disk.used_bytes)} GiB / 剩余 ${formatGibValue(disk.free_bytes)} GiB`;

  return (
    <div className="disk">
      <div className="disk-top">
        <span className="disk-title" title={heading}>
          <span className="drive">{drive}</span>
          <span className="disk-name">{volume}</span>
        </span>
        <span className="disk-pct">{formatPercent(disk.pct)}</span>
      </div>
      <div className="meter">
        <i style={{ width: `${clampPercent(disk.pct)}%` }} />
      </div>
      <div className="disk-info" title={usage}>
        {usage}
      </div>
    </div>
  );
}
