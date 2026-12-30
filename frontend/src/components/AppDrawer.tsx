import { useEffect, useRef } from 'react';
import type { AppDetail } from '../lib/data';
import { driveLabel, formatGibValue, percentOf } from '../lib/format';
import { AppIcon } from './AppIcon';
import { CloseIcon, FolderOpenIcon } from './icons';

export interface AppDrawerProps {
  open: boolean;
  app: AppDetail | null;
  /** 应用真实图标的 data URL；缺省或加载失败时由 AppIcon 回退到字形徽章。 */
  icon?: string;
  loading: boolean;
  error: string | null;
  onClose(): void;
  /** 每个位置行尾的外部文件管理器入口；缺省时不渲染该按钮（旧调用/测试可不传）。 */
  onOpenLocation?: (path: string) => void;
}

/**
 * 右侧应用详情抽屉（430px / ≤92vw，docs/design.md §3.3）：
 * 头部 44px 应用图标（`AppIcon`：优先真实图标 `img.app-icon.d-glyph`，缺图或加载失败回退为
 * 与卡片同一视觉语言的中性字形徽章：`--accent-soft` 底 / `--accent` 字 / `--border` 描边，
 * 不按应用换色）+ 中文名 + 等宽英文名（均单行省略 + title）；
 * 大数字（GiB · 应用/游戏）；「合并了 N 个位置」逐位置列出全部位置（含 < 0.01 GiB 的小残余，
 * 卡片摘要里折叠的残余在这里不折叠）+ 路径 + 大小 + 行尾 30px「在文件管理器中打开位置」图标按钮
 * （仅打开外部文件管理器定位，不关闭抽屉、不写文件）+ 占比条（`--accent`）；底部只读说明。
 * 遮罩、关闭按钮、Esc 的关闭由 App 配合处理；
 * 打开时焦点落到关闭按钮。
 */
export function AppDrawer({ open, app, icon, loading, error, onClose, onOpenLocation }: AppDrawerProps) {
  const closeRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (open) closeRef.current?.focus();
  }, [open, app]);

  const maxLocationBytes = app !== null ? app.locations.reduce((max, loc) => Math.max(max, loc.bytes), 0) : 0;

  return (
    <aside
      className={open ? 'drawer on' : 'drawer'}
      id="drawer"
      role="dialog"
      aria-modal="true"
      aria-hidden={!open}
      aria-labelledby={app !== null ? 'drawer-title' : undefined}
    >
      <button
        ref={closeRef}
        type="button"
        className="drawer-close"
        title="关闭"
        aria-label="关闭详情"
        tabIndex={open ? 0 : -1}
        onClick={onClose}
      >
        <CloseIcon />
      </button>
      <div className="drawer-body">
        {app !== null ? (
          <>
            <div className="d-head">
              <AppIcon app={app} icon={icon} sizeClass="d-glyph" />
              <div className="d-head-text">
                <div className="d-name" id="drawer-title" title={app.name}>
                  {app.name}
                </div>
                <div className="d-en" title={app.folder_name}>
                  {app.folder_name}
                </div>
              </div>
            </div>
            <div className="d-total">
              <b>{formatGibValue(app.bytes)}</b>
              <span>GiB · {app.kind}</span>
            </div>
            <div className="d-section">合并了 {app.locations.length} 个位置</div>
            {app.locations.map((loc, index) => (
              <div className="d-loc" key={`${loc.drive}-${loc.path}-${index}`}>
                <div className="d-loc-top">
                  <span className="drive">{driveLabel(loc.drive)}</span>
                  <span className="d-loc-path" title={loc.path}>
                    {loc.path}
                  </span>
                  <span className="d-loc-size">{formatGibValue(loc.bytes)} GiB</span>
                  {onOpenLocation !== undefined ? (
                    <button
                      type="button"
                      className="loc-open"
                      title="在文件管理器中打开位置"
                      aria-label="在文件管理器中打开位置"
                      onClick={() => onOpenLocation(loc.path)}
                    >
                      <FolderOpenIcon />
                    </button>
                  ) : null}
                </div>
                <div className="meter">
                  <i style={{ width: `${percentOf(loc.bytes, maxLocationBytes).toFixed(1)}%` }} />
                </div>
              </div>
            ))}
            <div className="d-note">
              只读展示，不会改动任何文件。同一个应用的文件夹可能分布在多块磁盘上，这里按应用合并计算。
            </div>
          </>
        ) : loading ? (
          <div className="drawer-state">正在读取应用详情…</div>
        ) : error !== null ? (
          <div className="drawer-state">读取应用详情失败：{error}</div>
        ) : null}
      </div>
    </aside>
  );
}
