import type { AppSummary } from '../lib/data';
import { formatAppLocations, formatGibValue } from '../lib/format';
import { AppIcon } from './AppIcon';

export interface AppCardProps {
  app: AppSummary;
  /** 应用真实图标的 data URL；缺省或加载失败时由 AppIcon 回退到字形徽章。 */
  icon?: string;
  onOpen(id: string): void;
}

/**
 * 应用卡片（docs/design.md §3.3）：34px 应用图标（缺图或加载失败回退为中性字形徽章）+ 右侧大小；中文名；等宽英文文件夹名；
 * 底部一行规范位置摘要（`单盘：…` / `跨盘：…`），不再使用盘符 chip / `+N`。
 *
 * 图标优先显示后端按应用 id 解析的真实图标（`img.app-icon`，`icon` prop），
 * 没有图标或图片加载失败时回退到同尺寸/同底色/同圆角/同字重的中性字形徽章（`AppIcon`，
 * 字形来自 `appGlyph`；底色/字色/描边走 CSS token，不按应用换色）。整卡是按钮，点击打开详情抽屉。
 */
export function AppCard({ app, icon, onOpen }: AppCardProps) {
  const locations = formatAppLocations(app.locations);

  return (
    <button type="button" className="app-card" aria-label={`查看 ${app.name} 详情`} onClick={() => onOpen(app.id)}>
      <span className="app-top">
        <AppIcon app={app} icon={icon} />
        <span className="app-size">
          {formatGibValue(app.bytes)}
          <small>GiB</small>
        </span>
      </span>
      <span className="app-name" title={app.name}>
        {app.name}
      </span>
      <span className="app-en" title={app.folder_name}>
        {app.folder_name}
      </span>
      <span className="app-locs" title={locations.title}>
        {locations.text}
      </span>
    </button>
  );
}
