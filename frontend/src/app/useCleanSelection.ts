import { useCallback, useState } from 'react';
import { errorMessage, type CleanCandidate, type SpacelumeApi } from '../lib/data';

export interface CleanSelectionArgs {
  api: SpacelumeApi;
  cleanCandidates: readonly CleanCandidate[];
  showToast(text: string): void;
}

export interface CleanSelectionController {
  selectedPaths: ReadonlySet<string>;
  exporting: boolean;
  toggleSelected(path: string): void;
  toggleAllClean(): void;
  handleExportClean(): void;
  /** 启动加载完成后清空全部勾选。 */
  resetSelection(): void;
  /** 刷新后剪掉已不存在的候选勾选，保留仍然有效的勾选。 */
  pruneSelection(cleanList: readonly CleanCandidate[]): void;
}

/** 清理名单勾选状态、全选/半选与 CSV 导出调用边界（只导出，不删文件）。 */
export function useCleanSelection({ api, cleanCandidates, showToast }: CleanSelectionArgs): CleanSelectionController {
  const [selectedPaths, setSelectedPaths] = useState<Set<string>>(() => new Set<string>());
  const [exporting, setExporting] = useState(false);

  const toggleSelected = useCallback((path: string): void => {
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  }, []);

  /** 全选 / 半选：已全选则清空，否则全选；半选态由 CleanListView 按 selectedPaths 计算。 */
  const toggleAllClean = useCallback((): void => {
    setSelectedPaths((prev) => {
      const allSelected = cleanCandidates.length > 0 && cleanCandidates.every((candidate) => prev.has(candidate.path));
      return allSelected ? new Set<string>() : new Set(cleanCandidates.map((candidate) => candidate.path));
    });
  }, [cleanCandidates]);

  const handleExportClean = useCallback((): void => {
    if (exporting) return;
    const paths = cleanCandidates
      .filter((candidate) => selectedPaths.has(candidate.path))
      .map((candidate) => candidate.path);
    if (paths.length === 0) {
      showToast('先勾选要清理的项目');
      return;
    }
    setExporting(true);
    void (async () => {
      try {
        const saved = await api.exportCleanList(paths);
        if (saved) showToast(`已导出 ${paths.length} 项`);
      } catch (error) {
        showToast(`导出失败：${errorMessage(error)}`);
      } finally {
        setExporting(false);
      }
    })();
  }, [api, cleanCandidates, exporting, selectedPaths, showToast]);

  const resetSelection = useCallback((): void => {
    setSelectedPaths(new Set<string>());
  }, []);

  const pruneSelection = useCallback((cleanList: readonly CleanCandidate[]): void => {
    setSelectedPaths((prev) => {
      const valid = new Set(cleanList.map((candidate) => candidate.path));
      const next = new Set<string>();
      for (const path of prev) {
        if (valid.has(path)) next.add(path);
      }
      return next;
    });
  }, []);

  return {
    selectedPaths,
    exporting,
    toggleSelected,
    toggleAllClean,
    handleExportClean,
    resetSelection,
    pruneSelection,
  };
}
