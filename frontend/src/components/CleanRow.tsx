import type { CleanCandidate } from '../lib/data';
import { formatGibValue } from '../lib/format';
import { FileThumb } from './FileThumb';
import { CheckIcon, FolderOpenIcon } from './icons';

export interface CleanRowProps {
  candidate: CleanCandidate;
  checked: boolean;
  /** 已加载的缩略图/音频封面（PNG data URL）；缺省、空串或加载失败时显示占位。 */
  preview?: string;
  onToggle(path: string): void;
  /** 缩略图接近视口时触发懒加载请求（同一路径由上层去重）。 */
  onPreviewRequest(path: string): void;
  /** 点击行尾独立按钮：在文件管理器中打开所在位置（不改变勾选）。 */
  onOpen(path: string): void;
}

/**
 * 清理名单候选行（docs/design.md §3.6）：
 * 外层 `.clean-row` 承载行间分隔线；内部左侧是勾选按钮（整行可点切换勾选，自定义 16px 勾选框
 * + 44px 缩略图/音频封面或占位 + 等宽路径 + 说明 + 右侧大小，原 `.clean-item` 结构保留）；
 * 行尾是勾选按钮外部的独立 30px「在文件管理器中打开所在位置」图标按钮，点击不触发勾选。
 */
export function CleanRow({ candidate, checked, preview, onToggle, onPreviewRequest, onOpen }: CleanRowProps) {
  return (
    <div className={checked ? 'clean-row on' : 'clean-row'}>
      <button
        type="button"
        role="checkbox"
        aria-checked={checked}
        className={checked ? 'clean-item on' : 'clean-item'}
        onClick={() => onToggle(candidate.path)}
      >
        <span className="check">
          <CheckIcon />
        </span>
        <FileThumb path={candidate.path} src={preview} onRequest={onPreviewRequest} />
        <span className="clean-body">
          <span className="clean-path" title={candidate.path}>
            {candidate.path}
          </span>
          <span className="clean-note" title={candidate.note}>
            {candidate.note}
          </span>
        </span>
        <span className="clean-size">{formatGibValue(candidate.bytes)} GiB</span>
      </button>
      <button
        type="button"
        className="clean-open"
        title="在文件管理器中打开所在位置"
        aria-label="在文件管理器中打开所在位置"
        onClick={() => onOpen(candidate.path)}
      >
        <FolderOpenIcon />
      </button>
    </div>
  );
}
