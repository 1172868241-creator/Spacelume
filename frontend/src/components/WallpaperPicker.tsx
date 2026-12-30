import { useRef, type ChangeEvent } from 'react';
import { DEFAULT_WALLPAPER_ID, type DataMode, type WallpaperItem, type WallpaperTuning } from '../lib/data';
import { WALLPAPER_TUNING_FIELDS, wallpaperPosition, wallpaperSource } from '../lib/wallpaper';
import { CheckIcon, CloseIcon, ImageIcon } from './icons';

export interface WallpaperPickerProps {
  open: boolean;
  items: readonly WallpaperItem[];
  /** 当前预览的壁纸标识（面板打开时是暂存预览，不一定等于已保存值）。 */
  currentId: string;
  /** 当前暂存的五项壁纸参数。 */
  tuning: WallpaperTuning;
  mode: DataMode;
  importing: boolean;
  applying: boolean;
  onToggle(): void;
  onSelect(item: WallpaperItem): void;
  onImport(): void;
  onPickLocalFile(file: File): void;
  onTuningChange(next: WallpaperTuning): void;
  onApply(): void;
  onCancel(): void;
  onReset(): void;
}

/**
 * 壁纸按钮 + 「壁纸设置」面板（docs/design.md §2.7、docs/scope.md §4.14）：
 * 「壁纸」分区：内置 4 张 + 用户目录图片 + 纯色（2 列缩略图 + 名称、选中标记）、
 * 当前预览壁纸名称与「选择本地图片…」；「调节」分区：背景模糊 / 磨砂强度 / 玻璃透明度 /
 * 色彩浓度 / 边缘高光五行的可见标签、数值文本与 range 滑块；底部 恢复默认 | 取消 | 应用。
 * 组件本身无状态：所有改动都通过回调交给控制器暂存/预览/应用/取消；应用失败时面板保持打开。
 */
export function WallpaperPicker({
  open,
  items,
  currentId,
  tuning,
  mode,
  importing,
  applying,
  onToggle,
  onSelect,
  onImport,
  onPickLocalFile,
  onTuningChange,
  onApply,
  onCancel,
  onReset,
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

  const currentItem = items.find((item) => item.id === currentId);
  const currentName =
    currentItem?.name ?? items.find((item) => item.id === DEFAULT_WALLPAPER_ID)?.name ?? '星空之城 4K';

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
        <div className="wall-panel" role="dialog" aria-label="壁纸设置">
          <div className="wall-head">
            <span className="wall-title">壁纸设置</span>
            <button
              type="button"
              className="wall-close"
              aria-label="关闭壁纸设置"
              title="关闭壁纸设置"
              disabled={applying}
              onClick={onCancel}
            >
              <CloseIcon />
            </button>
          </div>

          <div className="wall-section">
            <div className="wall-section-title">壁纸</div>
            <div className="wall-current" title={`当前壁纸：${currentName}`}>{`当前壁纸：${currentName}`}</div>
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
                    disabled={applying}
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
            <button
              type="button"
              className="btn wall-import"
              disabled={importing || applying}
              onClick={handleImportClick}
            >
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
                disabled={applying}
                onChange={handleFileChange}
              />
            ) : null}
          </div>

          <div className="wall-section">
            <div className="wall-section-title">调节</div>
            {WALLPAPER_TUNING_FIELDS.map((field) => {
              const value = tuning[field.key];
              const inputId = `wall-tuning-${field.key}`;
              return (
                <div className="wall-slider" key={field.key}>
                  <div className="wall-slider-head">
                    <label className="wall-slider-label" htmlFor={inputId}>
                      {field.label}
                    </label>
                    <span className="wall-slider-value">{`${String(value)}${field.unit === 'px' ? ' px' : '%'}`}</span>
                  </div>
                  <input
                    id={inputId}
                    className="wall-range"
                    type="range"
                    min={field.min}
                    max={field.max}
                    step={1}
                    value={value}
                    disabled={applying}
                    onChange={(event) => {
                      onTuningChange({ ...tuning, [field.key]: Number(event.currentTarget.value) });
                    }}
                  />
                </div>
              );
            })}
          </div>

          <div className="wall-actions">
            <button type="button" className="btn" disabled={applying} onClick={onReset}>
              恢复默认
            </button>
            <button type="button" className="btn" disabled={applying} onClick={onCancel}>
              取消
            </button>
            <button type="button" className="btn primary" disabled={applying} onClick={onApply}>
              应用
            </button>
          </div>
        </div>
      ) : null}
    </>
  );
}
