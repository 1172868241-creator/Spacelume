/**
 * Tauri 适配器与运行环境检测：一一映射 docs/architecture.md §7 的 `#[tauri::command]`。
 * 从 data.ts 拆出；公开面经 `src/lib/data.ts` 重新导出。
 */
import type {
  AppDetail,
  AppKind,
  AppSummary,
  CacheFolder,
  CategoryDirRow,
  CategoryShare,
  CleanCandidate,
  CollectionCandidate,
  CollectionDetail,
  CollectionSummary,
  DiskCategory,
  DiskInfo,
  HistoryReport,
  ImportedWallpaper,
  ManualCategoryTargets,
  Overview,
  ReferenceReport,
  RelationGraph,
  RelationRef,
  ScanDoneEvent,
  ScanProgressEvent,
  Settings,
  WallpaperList,
} from './bindings';
import type { HistoryDays, RelationLinkAction, ScanHandlers, SpacelumeApi } from './apiTypes';
import { CLEAN_CSV_FILENAME } from './csv';
import { createDemoApi } from './demoApi';
interface TauriWindow extends Window {
  __TAURI_INTERNALS__?: unknown;
}

/** 检测 Tauri 运行时（window.__TAURI_INTERNALS__）。 */
export function isTauriRuntime(): boolean {
  if (typeof window === 'undefined') return false;
  return (window as TauriWindow).__TAURI_INTERNALS__ !== undefined;
}

async function tauriInvoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  if (args === undefined) return invoke<T>(command);
  return invoke<T>(command, args);
}

/** 用户壁纸项：后端返回绝对路径 path，前端补上 `convertFileSrc(path)` 的 asset URL。 */
async function resolveWallpaperUrls(list: WallpaperList): Promise<WallpaperList> {
  const needsConvert = list.items.some(
    (item) =>
      item.kind === 'user' &&
      item.path !== undefined &&
      item.path !== null &&
      (item.url === undefined || item.url === null),
  );
  if (!needsConvert) return list;
  const { convertFileSrc } = await import('@tauri-apps/api/core');
  return {
    ...list,
    items: list.items.map((item) =>
      item.kind === 'user' &&
      item.path !== undefined &&
      item.path !== null &&
      (item.url === undefined || item.url === null)
        ? { ...item, url: convertFileSrc(item.path) }
        : item,
    ),
  };
}

/**
 * Tauri 数据源：一一映射 docs/architecture.md §7 的 `#[tauri::command]`。
 * 这些方法要求 src-tauri 注册同名命令（M6）：
 * - get_overview() / list_disks() / list_apps(query?, kind?) / list_app_icons(ids) / get_app(id)
 * - get_file_thumbnail(path) / open_in_file_manager(path)
 * - list_categories() / get_disk_categories(drive) / list_clean_candidates()
 * - get_history(days)（空间占用历史变化：7/30/90 天）
 * - list_manual_category_targets() / set_manual_category(scope, key, category)（手动改分类）
 * - list_collections() / get_collection(id) / search_collection_candidates(query, limit?)
 * - create_collection(name) / rename_collection(id, name) / dissolve_collection(id)
 * - add_collection_members(id, items) / remove_collection_member(id, volume, key)
 * - get_file_references(path)（只读解析引用文档，不支持/不可读返回 null）
 * - get_relations(volume, key, path) / set_relation_link(center, other, action, reason)
 * - export_clean_list(paths, save_path)  ← JS: { paths, savePath }
 * - rescan(full) / get_settings() / set_settings(settings) / show_main_window()
 * - list_wallpapers() / import_wallpaper(source_path)  ← JS: { sourcePath }
 * 事件：scan://progress、scan://done。
 */
export function createTauriApi(): SpacelumeApi {
  return {
    mode: 'tauri',
    getOverview(): Promise<Overview> {
      return tauriInvoke<Overview>('get_overview');
    },
    listDisks(): Promise<DiskInfo[]> {
      return tauriInvoke<DiskInfo[]>('list_disks');
    },
    listApps(query?: string, kind?: AppKind): Promise<AppSummary[]> {
      return tauriInvoke<AppSummary[]>('list_apps', { query: query ?? null, kind: kind ?? null });
    },
    listAppIcons(ids: string[]): Promise<Record<string, string>> {
      return tauriInvoke<Record<string, string>>('list_app_icons', { ids });
    },
    getFileThumbnail(path: string): Promise<string | null> {
      return tauriInvoke<string | null>('get_file_thumbnail', { path });
    },
    openInFileManager(path: string): Promise<void> {
      return tauriInvoke<void>('open_in_file_manager', { path });
    },
    showMainWindow(): Promise<void> {
      return tauriInvoke<void>('show_main_window');
    },
    getApp(id: string): Promise<AppDetail> {
      return tauriInvoke<AppDetail>('get_app', { id });
    },
    listCollections(): Promise<CollectionSummary[]> {
      return tauriInvoke<CollectionSummary[]>('list_collections');
    },
    getCollection(id: string): Promise<CollectionDetail> {
      return tauriInvoke<CollectionDetail>('get_collection', { id });
    },
    createCollection(name: string): Promise<CollectionSummary> {
      return tauriInvoke<CollectionSummary>('create_collection', { name });
    },
    renameCollection(id: string, name: string): Promise<CollectionSummary> {
      return tauriInvoke<CollectionSummary>('rename_collection', { id, name });
    },
    dissolveCollection(id: string): Promise<void> {
      return tauriInvoke<void>('dissolve_collection', { id });
    },
    addCollectionMembers(id: string, items: CollectionCandidate[]): Promise<number> {
      return tauriInvoke<number>('add_collection_members', { id, items });
    },
    removeCollectionMember(id: string, volume: string, key: string): Promise<boolean> {
      return tauriInvoke<boolean>('remove_collection_member', { id, volume, key });
    },
    searchCollectionCandidates(query: string, limit?: number): Promise<CollectionCandidate[]> {
      // Rust Option<u32>：缺省传 null（与 list_apps 的 query ?? null 一致）
      return tauriInvoke<CollectionCandidate[]>('search_collection_candidates', {
        query,
        limit: limit ?? null,
      });
    },
    getFileReferences(path: string): Promise<ReferenceReport | null> {
      return tauriInvoke<ReferenceReport | null>('get_file_references', { path });
    },
    getRelations(volume: string, key: string, path: string): Promise<RelationGraph> {
      return tauriInvoke<RelationGraph>('get_relations', { volume, key, path });
    },
    setRelationLink(
      center: RelationRef,
      other: RelationRef,
      action: RelationLinkAction,
      reason: string,
    ): Promise<void> {
      return tauriInvoke<void>('set_relation_link', { center, other, action, reason });
    },
    listCategories(): Promise<CategoryShare[]> {
      return tauriInvoke<CategoryShare[]>('list_categories');
    },
    getHistory(days: HistoryDays): Promise<HistoryReport> {
      return tauriInvoke<HistoryReport>('get_history', { days });
    },
    getDiskCategories(drive: string): Promise<DiskCategory[]> {
      return tauriInvoke<DiskCategory[]>('get_disk_categories', { drive });
    },
    listManualCategoryTargets(): Promise<ManualCategoryTargets> {
      return tauriInvoke<ManualCategoryTargets>('list_manual_category_targets');
    },
    listManualCategoryChildren(path: string): Promise<CategoryDirRow[]> {
      return tauriInvoke<CategoryDirRow[]>('list_manual_category_children', { path });
    },
    setManualCategory(scope: 'dir' | 'app', key: string, category: string): Promise<void> {
      return tauriInvoke<void>('set_manual_category', { scope, key, category });
    },
    listCleanCandidates(): Promise<CleanCandidate[]> {
      return tauriInvoke<CleanCandidate[]>('list_clean_candidates');
    },
    listCacheFolders(): Promise<CacheFolder[]> {
      return tauriInvoke<CacheFolder[]>('list_cache_folders');
    },
    async exportCleanList(paths: string[]): Promise<boolean> {
      // 前端弹保存对话框（plugin-dialog save），后端只校验路径并写 CSV
      const { save } = await import('@tauri-apps/plugin-dialog');
      const savePath = await save({
        defaultPath: CLEAN_CSV_FILENAME,
        filters: [{ name: 'CSV 文件', extensions: ['csv'] }],
      });
      if (savePath === null) return false;
      await tauriInvoke<void>('export_clean_list', { paths, savePath });
      return true;
    },
    async rescan(full = false): Promise<void> {
      await tauriInvoke<void>('rescan', { full });
    },
    getSettings(): Promise<Settings> {
      return tauriInvoke<Settings>('get_settings');
    },
    async setSettings(settings: Settings): Promise<void> {
      await tauriInvoke<void>('set_settings', { settings });
    },
    async listWallpapers(): Promise<WallpaperList> {
      const list = await tauriInvoke<WallpaperList>('list_wallpapers');
      return resolveWallpaperUrls(list);
    },
    async importWallpaper(sourcePath?: string): Promise<ImportedWallpaper | null> {
      let source = sourcePath;
      if (source === undefined) {
        // 前端弹选图对话框（plugin-dialog open），扩展名限制为 v1 支持的 6 种
        const { open } = await import('@tauri-apps/plugin-dialog');
        const picked = await open({
          multiple: false,
          directory: false,
          filters: [{ name: '图片', extensions: ['jpg', 'jpeg', 'png', 'webp', 'bmp', 'gif'] }],
        });
        if (picked === null) return null;
        source = Array.isArray(picked) ? picked[0] : picked;
        if (source === undefined) return null;
      }
      return tauriInvoke<ImportedWallpaper>('import_wallpaper', { sourcePath: source });
    },
    async subscribeScan(handlers: ScanHandlers): Promise<() => void> {
      const { listen } = await import('@tauri-apps/api/event');
      const unlistenProgress = await listen<ScanProgressEvent>('scan://progress', (event) => {
        handlers.onProgress(event.payload);
      });
      const unlistenDone = await listen<ScanDoneEvent>('scan://done', (event) => {
        handlers.onDone(event.payload);
      });
      return () => {
        unlistenProgress();
        unlistenDone();
      };
    },
  };
}

/** 当前运行环境对应的数据源：Tauri 走 invoke，纯浏览器走示例数据。 */
export function createSpacelumeApi(): SpacelumeApi {
  return isTauriRuntime() ? createTauriApi() : createDemoApi();
}
