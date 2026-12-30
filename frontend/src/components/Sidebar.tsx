import type { ReactNode } from 'react';
import { clampPercent, formatBytes, formatPercent, percentOf, splitBytes } from '../lib/format';
import { AppsIcon, CollectionIcon, DiskIcon, GridIcon, HistoryIcon, ListIcon, TagIcon } from './icons';

export type ViewId = 'overview' | 'history' | 'apps' | 'categories' | 'disks' | 'list' | 'collections';

interface NavItemDef {
  id: ViewId;
  label: string;
  icon: ReactNode;
  badge?: 'apps' | 'disks';
}

const NAV_ITEMS: readonly NavItemDef[] = [
  { id: 'overview', label: '总览', icon: <GridIcon /> },
  { id: 'history', label: '变化', icon: <HistoryIcon /> },
  { id: 'apps', label: '应用与游戏', icon: <AppsIcon />, badge: 'apps' },
  { id: 'categories', label: '分类', icon: <TagIcon /> },
  { id: 'disks', label: '磁盘', icon: <DiskIcon />, badge: 'disks' },
  { id: 'list', label: '清理名单', icon: <ListIcon /> },
  { id: 'collections', label: '合集', icon: <CollectionIcon /> },
];

export interface SidebarProps {
  view: ViewId;
  onNavigate(view: ViewId): void;
  appsCount: number;
  drivesOnline: number;
  usedBytes: number;
  totalBytes: number;
  freeBytes: number;
}

/** 侧栏：品牌 + 7 个导航项（应用数 / 在线磁盘数 badge）+ 底部「全部磁盘」统计卡。 */
export function Sidebar({ view, onNavigate, appsCount, drivesOnline, usedBytes, totalBytes, freeBytes }: SidebarProps) {
  const usedPct = percentOf(usedBytes, totalBytes);
  const usage = splitBytes(usedBytes);

  return (
    <aside className="side" data-tauri-drag-region>
      {/* 顶部 18px 可拖拽空白条：替代原 padding-top，让无边框窗口在侧栏顶部也能拖动。 */}
      <div className="side-drag" data-tauri-drag-region aria-hidden="true" />
      {/* 品牌行（含 Logo/文字周围的留白）整体可拖拽：`deep` 只对非可点击后代生效；下方导航按钮是 clickable 元素，drag.js 会阻断拖拽。 */}
      <div className="brand" data-tauri-drag-region="deep">
        <div className="logo">S</div>
        <div>
          <div className="brand-name">Spacelume</div>
          <div className="brand-sub">磁盘空间分析</div>
        </div>
      </div>

      <nav className="nav" aria-label="主导航">
        {NAV_ITEMS.map((item) => {
          const active = item.id === view;
          const badge = item.badge === 'apps' ? appsCount : item.badge === 'disks' ? drivesOnline : null;
          return (
            <button
              key={item.id}
              type="button"
              className={active ? 'nav-item active' : 'nav-item'}
              aria-label={item.label}
              aria-current={active ? 'page' : undefined}
              title={item.label}
              onClick={() => onNavigate(item.id)}
            >
              {item.icon}
              <span>{item.label}</span>
              {badge !== null ? <span className="badge">{badge}</span> : null}
            </button>
          );
        })}
      </nav>

      <div className="side-foot">
        <div className="side-card">
          <div className="sc-top">
            <span>全部磁盘</span>
            <span className="online">
              <i />
              {drivesOnline} 块在线
            </span>
          </div>
          <div className="sc-value">
            <b>
              {usage.value}
              <small>{usage.unit}</small>
            </b>
            <span>{formatPercent(usedPct)}</span>
          </div>
          <div className="track">
            <i style={{ width: `${clampPercent(usedPct)}%` }} />
          </div>
          <div className="sc-sub">
            共 {formatBytes(totalBytes)} · 剩余 {formatBytes(freeBytes)}
          </div>
        </div>
      </div>
    </aside>
  );
}
