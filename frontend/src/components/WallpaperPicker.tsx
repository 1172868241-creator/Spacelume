import { useRef, type ChangeEvent } from 'react';
import type { DataMode, WallpaperItem } from '../lib/data';
import { wallpaperPosition, wallpaperSource } from '../lib/wallpaper';
import { CheckIcon, ImageIcon } from './icons';

export interface WallpaperPickerProps {
  open: boolean;
  items: readonly WallpaperItem[];
  currentId: string;
  mode: DataMode;
  importing: boolean;
  onToggle(): void;
  onSelect(item: WallpaperItem): void;
  onImport(): void;
  onPickLocalFile(file: File): void;
}

/**
 * 壁纸按钮 + 约 280px 的壁纸面板（docs/design.md §2.7 正式版）：
 * 内置 4 张 + 用户目录图片 + 纯色，2 列缩略图 + 名称；底部「选择本地图片…」。
 * Tauri 模式：选择本地图片 → App 调 open() + import_wallpaper；纯浏览器示例模式：
 * 触发隐藏的 <input type=file>，只在本次会话做本地预览（不落盘）。
 */
export function WallpaperPicker({
  open,
  items,
  currentId,
  mode,
  importing,
  onToggle,
  onSelect,
  onImport,
  onPickLocalFile,
}: WallpaperPickerProps) {
  const fileInputRef = useRef<HTMLInputElement>(null);

  const handleImportClick = (): void => {
    if (mode === 'tauri') {
      onImport();
    } else {
      fileInputRef.current?.click();
    }
  };

  const handleFileChange = (event: ChangeEvent<HTMLInputElement>): void => {
    const input = event.currentTarget;
    const file = input.files?.[0];
    input.value = '';
    if (file !== undefined) onPickLocalFile(file);
  };

  return (
    <>
      <button
        type="button"
        className="btn icon"
        title="壁纸"
        aria-label="壁纸"
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={onToggle}
      >
        <ImageIcon />
      </button>
      {open ? (
        <div className="wall-panel" role="dialog" aria-label="壁纸">
          <div className="wall-head">
            <span className="wall-title">壁纸</span>
          </div>
          <div className="wall-grid">
            {items.map((item) => {
              const active = item.id === currentId;
              const src = wallpaperSource(item);
              const isSolid = item.kind === 'solid';
              return (
                <button
                  key={item.id}
                  type="button"
                  className={active ? 'wall-item on' : 'wall-item'}
                  aria-pressed={active}
                  title={item.name}
                  onClick={() => onSelect(item)}
                >
                  <span
                    className={isSolid ? 'wall-thumb solid' : 'wall-thumb'}
                    style={
                      isSolid || src === null
                        ? undefined
                        : {
                            backgroundImage: `url("${src}")`,
                            backgroundPosition: wallpaperPosition(item),
                          }
                    }
                  />
                  <span className="wall-name">{item.name}</span>
                  {active ? (
                    <span className="wall-check">
                      <CheckIcon />
                    </span>
                  ) : null}
                </button>
              );
            })}
          </div>
          <button type="button" className="btn wall-import" disabled={importing} onClick={handleImportClick}>
            <ImageIcon />
            <span>选择本地图片…</span>
          </button>
          {mode === 'demo' ? (
            <input
              ref={fileInputRef}
              className="wall-file"
              type="file"
              accept=".jpg,.jpeg,.png,.webp,.bmp,.gif,image/jpeg,image/png,image/webp,image/bmp,image/gif"
              aria-label="选择本地壁纸图片"
              tabIndex={-1}
              onChange={handleFileChange}
            />
          ) : null}
        </div>
      ) : null}
    </>
  );
}
