import { useCallback, useState } from 'react';
import {
  isDiskAvailable,
  type AppSummary,
  type CategoryShare,
  type CleanCandidate,
  type DiskCategory,
  type DiskInfo,
  type Overview,
  type SpacelumeApi,
} from '../lib/data';

export type AppPhase = 'loading' | 'ready' | 'error';

/** 一次完整查询的结果：启动加载与扫描完成后的刷新共用同一形状。 */
export interface AppDataSnapshot {
  overview: Overview;
  disks: DiskInfo[];
  apps: AppSummary[];
  categories: CategoryShare[];
  cleanCandidates: CleanCandidate[];
}

export interface AppDataController {
  phase: AppPhase;
  loadError: string | null;
  overview: Overview | null;
  disks: DiskInfo[];
  apps: AppSummary[];
  categories: CategoryShare[];
  diskCategories: Record<string, DiskCategory[]>;
  cleanCandidates: CleanCandidate[];
  /** 整体写入一次查询结果（依次更新 overview、disks、apps、categories、cleanCandidates）。 */
  applySnapshot(snapshot: AppDataSnapshot): void;
  /** 取每块在线盘的分类拆分（get_disk_categories）；单盘失败只让该盘分类为空。 */
  loadDiskCategories(diskList: readonly DiskInfo[]): Promise<void>;
  /** 启动完成 / 刷新完成：主区进入 ready。 */
  markReady(): void;
  /** 启动失败：记录错误文案并切到错误态。 */
  markError(message: string): void;
  /** 刷新成功：清掉旧的加载错误。 */
  clearLoadError(): void;
}

/** 启动加载后留在内存中的查询数据。 */
export function useAppData(api: SpacelumeApi): AppDataController {
  const [phase, setPhase] = useState<AppPhase>('loading');
  const [loadError, setLoadError] = useState<string | null>(null);
  const [overview, setOverview] = useState<Overview | null>(null);
  const [disks, setDisks] = useState<DiskInfo[]>([]);
  const [apps, setApps] = useState<AppSummary[]>([]);
  const [categories, setCategories] = useState<CategoryShare[]>([]);
  const [diskCategories, setDiskCategories] = useState<Record<string, DiskCategory[]>>({});
  const [cleanCandidates, setCleanCandidates] = useState<CleanCandidate[]>([]);

  const applySnapshot = useCallback((snapshot: AppDataSnapshot): void => {
    setOverview(snapshot.overview);
    setDisks(snapshot.disks);
    setApps(snapshot.apps);
    setCategories(snapshot.categories);
    setCleanCandidates(snapshot.cleanCandidates);
  }, []);

  /** 取每块在线盘的分类拆分（get_disk_categories）；单盘失败只让该盘分类为空。 */
  const loadDiskCategories = useCallback(
    async (diskList: readonly DiskInfo[]): Promise<void> => {
      const available = diskList.filter(isDiskAvailable);
      const loaded = await Promise.all(
        available.map(async (disk): Promise<readonly [string, DiskCategory[]]> => {
          try {
            return [disk.drive, await api.getDiskCategories(disk.drive)] as const;
          } catch {
            return [disk.drive, []] as const;
          }
        }),
      );
      const next: Record<string, DiskCategory[]> = {};
      for (const [drive, list] of loaded) next[drive] = list;
      setDiskCategories(next);
    },
    [api],
  );

  const markReady = useCallback((): void => {
    setPhase('ready');
  }, []);

  const markError = useCallback((message: string): void => {
    setLoadError(message);
    setPhase('error');
  }, []);

  const clearLoadError = useCallback((): void => {
    setLoadError(null);
  }, []);

  return {
    phase,
    loadError,
    overview,
    disks,
    apps,
    categories,
    diskCategories,
    cleanCandidates,
    applySnapshot,
    loadDiskCategories,
    markReady,
    markError,
    clearLoadError,
  };
}
