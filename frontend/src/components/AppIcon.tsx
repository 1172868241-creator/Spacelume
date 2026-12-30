import { useState } from 'react';
import { appGlyph, type AppSummary } from '../lib/data';

export interface AppIconProps {
  /** 只用字形徽章与展示所需的最小字段，`AppCard`（`AppSummary`）与 `AppDrawer`（`AppDetail`）都可传。 */
  app: Pick<AppSummary, 'id' | 'name'>;
  /** 应用真实图标的 data URL；缺省、空串或加载失败时回退到字形徽章。 */
  icon?: string;
  /** 额外尺寸类：抽屉传 `d-glyph`（44px），卡片不传（34px）。 */
  sizeClass?: string;
}

/**
 * 应用 / 游戏图标：有可用图标时显示装饰性 `<img>`（`alt=""`、不拖拽），
 * 无图标、空串或加载失败时显示与卡片 / 抽屉既有视觉一致的中性字形徽章（`appGlyph`）。
 * 失败按当前 src 记录（`failedSrc`）：icon 换成新 URL 后会重新尝试加载新图。
 */
export function AppIcon({ app, icon, sizeClass }: AppIconProps) {
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  const src = icon ?? '';
  const hasImage = src.length > 0 && src !== failedSrc;
  const suffix = sizeClass !== undefined && sizeClass.length > 0 ? ` ${sizeClass}` : '';

  if (!hasImage) {
    return (
      <span className={`glyph${suffix}`} aria-hidden="true">
        {appGlyph(app)}
      </span>
    );
  }

  return (
    <img
      className={`app-icon${suffix}`}
      src={src}
      alt=""
      aria-hidden="true"
      draggable={false}
      onError={() => setFailedSrc(src)}
    />
  );
}
