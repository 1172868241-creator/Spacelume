import type { CacheFolder } from '../lib/data';
import { formatGibValue } from '../lib/format';
import { FolderOpenIcon } from './icons';

export interface CacheFolderRowProps {
  folder: CacheFolder;
  /** 点击行尾按钮：在文件管理器中打开该文件夹所在位置。 */
  onOpen(path: string): void;
}

/** 纯缓存文件夹行：展示路径、类型/说明、大小/文件数，并提供外部文件管理器打开入口。 */
export function CacheFolderRow({ folder, onOpen }: CacheFolderRowProps) {
  return (
    <div className="cache-folder-row">
      <span className="cache-folder-icon" aria-hidden="true">
        <FolderOpenIcon />
      </span>
      <div className="cache-folder-body">
        <span className="cache-folder-path" title={folder.path}>
          {folder.path}
        </span>
        <span className="cache-folder-meta">
          <span className="cache-folder-kind">{folder.kind}</span>
          <span className="cache-folder-note" title={folder.note}>
            {folder.note}
          </span>
        </span>
      </div>
      <span className="cache-folder-size">
        <span className="cache-folder-bytes">{formatGibValue(folder.bytes)} GiB</span>
        <span className="cache-folder-files">{folder.files.toLocaleString('zh-CN')} 个文件</span>
      </span>
      <button
        type="button"
        className="cache-open-btn"
        title="在文件管理器中打开所在位置"
        aria-label="在文件管理器中打开所在位置"
        onClick={() => onOpen(folder.path)}
      >
        <FolderOpenIcon />
        <span>打开位置</span>
      </button>
    </div>
  );
}
