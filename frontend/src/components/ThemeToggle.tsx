import type { Theme } from '../lib/data';
import { MoonIcon, SunIcon } from './icons';

export interface ThemeToggleProps {
  theme: Theme;
  onToggle(): void;
}

/** 深/浅色切换：深色时显示太阳（点击切到浅色），浅色时显示月亮（点击切到深色）。 */
export function ThemeToggle({ theme, onToggle }: ThemeToggleProps) {
  const label = theme === 'dark' ? '切换到浅色主题' : '切换到深色主题';
  return (
    <button type="button" className="btn icon" title={label} aria-label={label} onClick={onToggle}>
      {theme === 'dark' ? <SunIcon /> : <MoonIcon />}
    </button>
  );
}
