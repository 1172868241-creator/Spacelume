import { SearchIcon } from './icons';

export interface PageHeaderProps {
  title: string;
  subtitle: string;
}

/**
 * 各视图顶部的主区标题：只渲染本页 h1 + 副标题（docs/design.md §3）。
 * 搜索、重新扫描、主题、壁纸等全局操作统一在 GlobalTopbar，页面标题不再重复出现两次。
 */
export function PageHeader({ title, subtitle }: PageHeaderProps) {
  return (
    <header className="page-head">
      <h1>{title}</h1>
      <p className="sub" title={subtitle}>
        {subtitle}
      </p>
    </header>
  );
}

export interface SearchBoxProps {
  value: string;
  onChange(value: string): void;
  placeholder: string;
  label: string;
}

/** 全局搜索框（位于 GlobalTopbar 内；只过滤应用/游戏：中文名、英文文件夹名、位置路径）。 */
export function SearchBox({ value, onChange, placeholder, label }: SearchBoxProps) {
  return (
    <label className="search">
      <SearchIcon />
      <input
        className="search-input"
        type="text"
        value={value}
        placeholder={placeholder}
        aria-label={label}
        onChange={(event) => onChange(event.target.value)}
      />
    </label>
  );
}
