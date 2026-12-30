import { DiskCard } from '../components/DiskCard';
import { RefreshIcon } from '../components/icons';
import { PageHeader } from '../components/Topbar';
import { isDiskAvailable, type DiskCategory, type DiskInfo } from '../lib/data';
import { driveLabel, formatBytes } from '../lib/format';

export interface DisksViewProps {
  drivesOnline: number;
  totalBytes: number;
  /** list_disks() 原样返回（示例为 F/G 两块；真实模式为全部磁盘）。 */
  disks: readonly DiskInfo[];
  /** key = disk.drive 原样字符串；缺失表示还没取到该盘分类。 */
  categoriesByDrive: Readonly<Record<string, readonly DiskCategory[]>>;
  /** 仅用于离线盘错误卡上的「重试」按钮（不是顶栏的全局重新扫描）。 */
  rescanning: boolean;
  onRetry(): void;
}

/**
 * 磁盘页（docs/design.md §3.5）：PageHeader + 两列大卡（盘符 + 卷名 + 已用/总量 + 30px 百分比 +
 * 8px 进度条 + 主要分类）；离线盘显示错误卡与重试。搜索/主题/壁纸/重新扫描在全局顶栏。
 */
export function DisksView({ drivesOnline, totalBytes, disks, categoriesByDrive, rescanning, onRetry }: DisksViewProps) {
  const shownFewer = drivesOnline > disks.length && disks.length > 0 && disks.length <= 2;
  const countPhrase = disks.length === 1 ? '一块' : '两块';
  const subtitle = shownFewer
    ? `${drivesOnline} 块磁盘在线 · 合计 ${formatBytes(totalBytes)} · 这里展示占用最多的${countPhrase}`
    : `${drivesOnline} 块磁盘在线 · 合计 ${formatBytes(totalBytes)}`;

  return (
    <section className="view" data-view="disks">
      <PageHeader title="磁盘" subtitle={subtitle} />
      {disks.length > 0 ? (
        <div className="disk-grid">
          {disks.map((disk) =>
            isDiskAvailable(disk) ? (
              <DiskCard key={disk.drive} disk={disk} categories={categoriesByDrive[disk.drive] ?? []} />
            ) : (
              <div className="card disk-big disk-error" key={disk.drive}>
                <div className="disk-head">
                  <span className="drive">{driveLabel(disk.drive)}</span>
                  <span className="disk-name" title={disk.name.trim() || '本地磁盘'}>
                    {disk.name.trim() || '本地磁盘'}
                  </span>
                </div>
                <p className="disk-error-msg">读取失败：该磁盘当前不可用</p>
                <button type="button" className="btn" disabled={rescanning} onClick={onRetry}>
                  <RefreshIcon />
                  <span>重试</span>
                </button>
              </div>
            ),
          )}
        </div>
      ) : (
        <div className="empty">暂无可显示的磁盘</div>
      )}
    </section>
  );
}
