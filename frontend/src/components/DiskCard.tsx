import type { DiskCategory, DiskInfo } from '../lib/data';
import { clampPercent, driveLabel, formatBytes, formatGibValue, formatPercent } from '../lib/format';

export interface DiskCardProps {
  disk: DiskInfo;
  categories: readonly DiskCategory[];
}

/** 卷标兜底：空串/纯空白显示「本地磁盘」（与 DiskRow 一致）。 */
function volumeName(disk: DiskInfo): string {
  const trimmed = disk.name.trim();
  return trimmed.length > 0 ? trimmed : '本地磁盘';
}

/**
 * 磁盘页大卡（docs/design.md §3.5）：盘符 + 卷名 + 已用/总容量；30px 百分比；8px 进度条；
 * 「主要分类」列表。卷名、容量行与分类名均单行省略并带 title（完整值悬停可见）。
 */
export function DiskCard({ disk, categories }: DiskCardProps) {
  const volume = volumeName(disk);
  const totalUsage = `已用 ${formatGibValue(disk.used_bytes)} GiB / ${formatGibValue(disk.total_bytes)} GiB`;
  const freeUsage = `剩余 ${formatGibValue(disk.free_bytes)} GiB`;

  return (
    <div className="card disk-big">
      <div className="disk-head">
        <span className="drive">{driveLabel(disk.drive)}</span>
        <span className="disk-name" title={volume}>
          {volume}
        </span>
        <span className="disk-total" title={totalUsage}>
          {totalUsage}
        </span>
      </div>
      <div className="big-percent">
        {formatPercent(disk.pct)}
        <small>{`已用 · ${freeUsage}`}</small>
      </div>
      <div className="meter">
        <i style={{ width: `${clampPercent(disk.pct)}%` }} />
      </div>
      <div className="d-section">主要分类</div>
      {categories.length > 0 ? (
        <div className="disk-cats">
          {categories.map((cat) => (
            <div className="catrow" key={cat.name} title={`${cat.name} ${formatBytes(cat.bytes)}`}>
              <span className="dot" style={{ background: cat.color }} />
              <span className="cname" title={cat.name}>
                {cat.name}
              </span>
              <span className="cval">{formatBytes(cat.bytes)}</span>
            </div>
          ))}
        </div>
      ) : (
        <div className="empty">暂无分类明细</div>
      )}
    </div>
  );
}
