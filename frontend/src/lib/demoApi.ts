/**
 * 浏览器示例数据源（createDemoApi）：所有接口立即 resolve。
 * 从 data.ts 拆出；公开面经 `src/lib/data.ts` 重新导出。
 */
import type {
  AppDetail,
  AppKind,
  AppSummary,
  CacheFolder,
  CategoryShare,
  CleanCandidate,
  DiskCategory,
  DiskInfo,
  HistoryReport,
  ImportedWallpaper,
  Overview,
  Settings,
  WallpaperList,
  WallpaperTuning,
} from './bindings';
import type { HistoryDays, ScanHandlers, SpacelumeApi } from './apiTypes';
import { downloadCleanCsvInBrowser } from './csv';
import { createDemoCategoryLabels } from './demoCategoryLabels';
import { createDemoCollections } from './demoCollections';
import { createDemoRelations } from './demoRelations';
import { demoHistory } from './demoHistory';
import {
  DEMO_DISK_CATEGORY_DEFS,
  DEMO_FREE_GIB,
  DEMO_USED_GIB,
  demoAppDetails,
  demoApps,
  demoCacheFolders,
  demoCategories,
  demoCleanCandidates,
  demoDisks,
  gib,
} from './demoData';
import { matchesAppQuery } from './demoQueries';
import { DEFAULT_WALLPAPER_ID, demoWallpapers } from './demoWallpapers';
import {
  readStored,
  THEME_STORAGE_KEY,
  WALLPAPER_STORAGE_KEY,
  WALLPAPER_TUNING_STORAGE_KEY,
  writeStored,
} from './storage';
import { normalizeWallpaperTuning } from './wallpaper';

/** 读取 localStorage 里的壁纸参数：缺省/坏 JSON/非对象 → 默认；字段级容错与 clamp 见 normalize。 */
function readStoredTuning(): WallpaperTuning {
  const raw = readStored(WALLPAPER_TUNING_STORAGE_KEY);
  if (raw === null) return normalizeWallpaperTuning(undefined);
  try {
    const parsed: unknown = JSON.parse(raw);
    return normalizeWallpaperTuning(parsed);
  } catch {
    return normalizeWallpaperTuning(undefined);
  }
}
/**
 * 浏览器示例数据源：所有接口立即 resolve。主题 / 壁纸选择记忆在 localStorage（模拟 settings.json），
 * 壁纸 current 的最终权威仍由 `listWallpapers().current` 给出（无效标识回退默认）。
 */
export function createDemoApi(): SpacelumeApi {
  return {
    mode: 'demo',
    ...createDemoCollections(),
    ...createDemoCategoryLabels(),
    ...createDemoRelations(),
    async getOverview(): Promise<Overview> {
      const used = gib(DEMO_USED_GIB);
      const free = gib(DEMO_FREE_GIB);
      return {
        scanned_at: '2026-12-29T06:00:00+08:00',
        drives_online: 5,
        used_bytes: used,
        total_bytes: used + free,
        free_bytes: free,
        apps_count: 12,
        locations_count: 24,
        categories: demoCategories(),
      };
    },
    async listDisks(): Promise<DiskInfo[]> {
      return demoDisks();
    },
    async listApps(query?: string, kind?: AppKind): Promise<AppSummary[]> {
      const normalized = (query ?? '').trim().toLowerCase();
      return demoApps().filter((app) => (kind === undefined || app.kind === kind) && matchesAppQuery(app, normalized));
    },
    async getApp(id: string): Promise<AppDetail> {
      const detail = demoAppDetails().find((app) => app.id === id);
      if (detail === undefined) throw new Error('未找到该应用');
      return detail;
    },
    async listCategories(): Promise<CategoryShare[]> {
      return demoCategories();
    },
    async getHistory(days: HistoryDays): Promise<HistoryReport> {
      return demoHistory(days);
    },
    async getDiskCategories(drive: string): Promise<DiskCategory[]> {
      const letter = drive.replace(/:+$/, '').toUpperCase();
      const defs = DEMO_DISK_CATEGORY_DEFS[letter];
      return defs === undefined ? [] : defs.map((item) => ({ ...item }));
    },
    async listCleanCandidates(): Promise<CleanCandidate[]> {
      return demoCleanCandidates();
    },
    async listCacheFolders(): Promise<CacheFolder[]> {
      return demoCacheFolders();
    },
    async exportCleanList(paths: string[]): Promise<boolean> {
      const wanted = new Set(paths);
      const picked = demoCleanCandidates().filter((item) => wanted.has(item.path));
      downloadCleanCsvInBrowser(picked);
      return true;
    },
    async rescan(_full?: boolean): Promise<void> {
      // 示例模式不执行真实扫描；App 点击重新扫描时已直接提示，不会走到这里
    },
    async getSettings(): Promise<Settings> {
      return {
        theme: readStored(THEME_STORAGE_KEY) === 'light' ? 'light' : 'dark',
        wallpaper: readStored(WALLPAPER_STORAGE_KEY) ?? DEFAULT_WALLPAPER_ID,
        wallpaper_tuning: readStoredTuning(),
        window: { width: 1500, height: 940 },
      };
    },
    async setSettings(settings: Settings): Promise<void> {
      writeStored(THEME_STORAGE_KEY, settings.theme === 'light' ? 'light' : 'dark');
      writeStored(WALLPAPER_STORAGE_KEY, settings.wallpaper);
      writeStored(WALLPAPER_TUNING_STORAGE_KEY, JSON.stringify(normalizeWallpaperTuning(settings.wallpaper_tuning)));
    },
    async listWallpapers(): Promise<WallpaperList> {
      const items = demoWallpapers();
      const stored = readStored(WALLPAPER_STORAGE_KEY);
      const current = stored !== null && items.some((item) => item.id === stored) ? stored : DEFAULT_WALLPAPER_ID;
      return { items, current };
    },
    async importWallpaper(_sourcePath?: string): Promise<ImportedWallpaper | null> {
      // 纯浏览器没有可写回的用户壁纸目录；由 WallpaperPicker 的 <input type=file> 做会话内预览。
      return null;
    },
    async subscribeScan(_handlers: ScanHandlers): Promise<() => void> {
      return () => {};
    },
  };
}
