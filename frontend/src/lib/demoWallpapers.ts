/**
 * 内置壁纸定义（顺序 / 名称 / background-position）与示例壁纸列表。
 * 从 data.ts 拆出；公开面经 `src/lib/data.ts` 重新导出。
 */
import type { WallpaperItem } from './bindings';
export interface BuiltinWallpaperDef {
  file: string;
  name: string;
  position: string;
}

/** 内置壁纸顺序 / 名称 / background-position（docs/design.md §2.7）。 */
export const BUILTIN_WALLPAPER_DEFS: readonly BuiltinWallpaperDef[] = [
  { file: 'star-city.jpg', name: '星空之城 4K', position: '50% 42%' },
  { file: 'sunset-cityscape.jpg', name: 'Sunset Cityscape', position: '32% 50%' },
  { file: 'your-name.jpg', name: '你的名字', position: '50% 35%' },
  { file: 'walk-in-rain.jpg', name: 'Walk in the rain', position: '50% 55%' },
];

export const DEFAULT_WALLPAPER_ID = 'builtin:star-city.jpg';
export const SOLID_WALLPAPER_ID = 'solid';

/** 演示用壁纸列表：内置 4 张 + 纯色（用户壁纸目录在示例模式为空）。 */
export function demoWallpapers(): WallpaperItem[] {
  return [
    ...BUILTIN_WALLPAPER_DEFS.map((def): WallpaperItem => ({
      id: `builtin:${def.file}`,
      name: def.name,
      kind: 'builtin',
      url: `/wallpapers/${def.file}`,
    })),
    { id: SOLID_WALLPAPER_ID, name: '纯色背景', kind: 'solid' },
  ];
}
