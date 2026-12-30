import type { ReactNode } from 'react';

interface IconProps {
  children: ReactNode;
  strokeWidth?: number;
}

/** 内联线框图标基座：默认线宽 1.7、圆头圆角，尺寸由外层 CSS 控制。 */
function Icon({ children, strokeWidth = 1.7 }: IconProps) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {children}
    </svg>
  );
}

export function GridIcon() {
  return (
    <Icon>
      <rect x="3" y="3" width="7" height="9" rx="1.6" />
      <rect x="14" y="3" width="7" height="5" rx="1.6" />
      <rect x="14" y="12" width="7" height="9" rx="1.6" />
      <rect x="3" y="16" width="7" height="5" rx="1.6" />
    </Icon>
  );
}

export function AppsIcon() {
  return (
    <Icon>
      <rect x="3" y="3" width="7" height="7" rx="1.8" />
      <rect x="14" y="3" width="7" height="7" rx="1.8" />
      <rect x="3" y="14" width="7" height="7" rx="1.8" />
      <rect x="14" y="14" width="7" height="7" rx="1.8" />
    </Icon>
  );
}

export function TagIcon() {
  return (
    <Icon>
      <path d="M20.6 13.4 13.4 20.6a2 2 0 0 1-2.8 0L3 13V3h10l7.6 7.6a2 2 0 0 1 0 2.8Z" />
      <circle cx="7.5" cy="7.5" r="1.3" fill="currentColor" stroke="none" />
    </Icon>
  );
}

/** 变化：折线趋势线框（只读展示空间占用随时间的增减）。 */
export function HistoryIcon() {
  return (
    <Icon>
      <path d="M4 4v16h16" />
      <path d="m7 14 4-4 3 3 5-6" />
      <path d="M16 7h3v3" />
    </Icon>
  );
}

export function DiskIcon() {
  return (
    <Icon>
      <rect x="3" y="4" width="18" height="16" rx="2.2" />
      <path d="M3 12h18" />
      <circle cx="7" cy="16" r="1" fill="currentColor" stroke="none" />
      <circle cx="11" cy="16" r="1" fill="currentColor" stroke="none" />
    </Icon>
  );
}

export function ListIcon() {
  return (
    <Icon>
      <path d="M8 6h13M8 12h13M8 18h13" />
      <path d="M3.5 6h.01M3.5 12h.01M3.5 18h.01" strokeWidth="2.6" />
    </Icon>
  );
}

/** 合集：叠层卡片/书签线框（放入同一个清单只记位置，不移动文件）。 */
export function CollectionIcon() {
  return (
    <Icon>
      <path d="M12 3 3 7.5 12 12l9-4.5L12 3Z" />
      <path d="m3 12 9 4.5 9-4.5" />
      <path d="m3 16.5 9 4.5 9-4.5" />
    </Icon>
  );
}

/** 关联画板：中心节点向两个邻居放射的线框（只表达关联，不改动原文件）。 */
export function RelationIcon() {
  return (
    <Icon>
      <circle cx="6.5" cy="12" r="2.6" />
      <circle cx="18" cy="5.8" r="2.4" />
      <circle cx="18" cy="18.2" r="2.4" />
      <path d="m8.8 10.8 6.8-3.6M8.8 13.2l6.8 3.6" />
    </Icon>
  );
}

export function SearchIcon() {
  return (
    <Icon strokeWidth={1.8}>
      <circle cx="11" cy="11" r="7" />
      <path d="m20 20-3.6-3.6" />
    </Icon>
  );
}

export function RefreshIcon() {
  return (
    <Icon>
      <path d="M20 11a8 8 0 0 0-14.6-3.6L3 10" />
      <path d="M3 4v6h6" />
      <path d="M4 13a8 8 0 0 0 14.6 3.6L21 14" />
      <path d="M21 20v-6h-6" />
    </Icon>
  );
}

export function SunIcon() {
  return (
    <Icon>
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" />
    </Icon>
  );
}

export function MoonIcon() {
  return (
    <Icon>
      <path d="M20.5 14.6A8.6 8.6 0 0 1 9.4 3.5a8.6 8.6 0 1 0 11.1 11.1Z" />
    </Icon>
  );
}

export function ImageIcon() {
  return (
    <Icon>
      <rect x="3" y="4" width="18" height="16" rx="2.2" />
      <circle cx="8.5" cy="9.5" r="1.5" />
      <path d="m21 15-5-4.5L7 20" />
    </Icon>
  );
}

export function DownloadIcon() {
  return (
    <Icon>
      <path d="M12 3v12" />
      <path d="m7.5 10.5 4.5 4.5 4.5-4.5" />
      <path d="M4 20h16" />
    </Icon>
  );
}

export function CloseIcon() {
  return (
    <Icon strokeWidth={1.9}>
      <path d="M5 5l14 14M19 5 5 19" />
    </Icon>
  );
}

/** 外部文件管理器入口：打开的文件夹线框（与其余图标同款线宽/圆头）。 */
export function FolderOpenIcon() {
  return (
    <Icon>
      <path d="M3.2 18.4V6.6A1.6 1.6 0 0 1 4.8 5h4.4l2.1 2.4h7.9a1.6 1.6 0 0 1 1.6 1.6v1.4" />
      <path d="M3.2 18.4 5.6 12a1.4 1.4 0 0 1 1.3-.9h13.2a1 1 0 0 1 .95 1.3l-1.75 6a1.4 1.4 0 0 1-1.33 1H4.4a1.2 1.2 0 0 1-1.2-1Z" />
    </Icon>
  );
}

/** 清理名单勾选框里的勾（线宽 3）。 */
export function CheckIcon() {
  return (
    <Icon strokeWidth={3}>
      <path d="m5 12.5 4.5 4.5L19 7.5" />
    </Icon>
  );
}
