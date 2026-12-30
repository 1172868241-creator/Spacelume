/**
 * 数据访问层公共入口：类型与 Tauri 命令契约对齐 docs/architecture.md §6/§7 与
 * crates/spacelume-core/src/query.rs、wallpapers.rs。所有字节数均为整数 bytes。
 *
 * - Tauri 模式：检测 `window.__TAURI_INTERNALS__`，每个方法映射到 §7 的同名 invoke 命令；
 * - 浏览器示例模式（`pnpm start:dev` / Vitest）：返回示例数据。
 *
 * 本文件只做公开面的重新导出；具体实现按职责拆在同目录下的独立模块：
 * - apiTypes.ts      契约类型（DataMode / ScanHandlers / SpacelumeApi）
 * - demoData.ts      示例数据（分类 / 磁盘 / 应用 / 清理名单）
 * - demoWallpapers.ts 内置壁纸定义与示例壁纸列表
 * - demoHistory.ts   「变化」页示例数据（合成时间序列与增减）
 * - demoQueries.ts   查询辅助（isDiskAvailable / matchesAppQuery / errorMessage）
 * - csv.ts           清理名单 CSV 构建与浏览器下载
 * - storage.ts       浏览器示例模式的 localStorage 记忆
 * - demoApi.ts       浏览器示例数据源
 * - tauriApi.ts      Tauri 适配器与运行环境检测
 *
 * Tauri v2 的 invoke 参数在 JS 侧用 camelCase 对应 Rust 的 snake_case 参数：
 * `save_path` ↔ `savePath`、`source_path` ↔ `sourcePath`；命令名本身保持 snake_case。
 * 真实接线由 M6 完成，联调时 src-tauri 只需注册 §7 的同名命令与 `scan://progress` / `scan://done` 事件。
 */

/*
 * 契约类型唯一真源是 Rust：
 *   - 查询 DTO：crates/spacelume-core/src/query.rs
 *   - IPC（设置/扫描事件）：crates/spacelume-core/src/ipc.rs
 *   - 壁纸：crates/spacelume-core/src/wallpapers.rs
 * 测试构建派生 ts-rs，经 `pnpm gen:contract` 生成 src/lib/bindings/*.ts，再由 barrel 统一导出。
 * **不要在本文件手写这些 interface**；改 Rust 字段后重跑生成并提交 bindings。
 */

export type {
  AppDetail,
  AppKind,
  AppLocation,
  AppLocationBrief,
  AppSummary,
  CacheFolder,
  CategoryShare,
  CategoryAppRow,
  CategoryDirRow,
  ManualCategoryTargets,
  CleanCandidate,
  CollectionCandidate,
  CollectionDetail,
  CollectionMember,
  CollectionSummary,
  DiskCategory,
  DiskDetail,
  DiskInfo,
  FileItem,
  FilePage,
  HistoryChange,
  HistoryPoint,
  HistoryReport,
  ImportedWallpaper,
  Overview,
  ReferenceHint,
  ReferenceReport,
  RelationGraph,
  RelationHit,
  RelationNode,
  RelationRef,
  ScanDoneEvent,
  ScanFailure,
  ScanProgressEvent,
  ScanState,
  Settings,
  Theme,
  WallpaperItem,
  WallpaperKind,
  WallpaperList,
  WallpaperTuning,
  WindowSettings,
} from './bindings';

export type { DataMode, HistoryDays, RelationLinkAction, ScanHandlers, SpacelumeApi } from './apiTypes';

export {
  MIB,
  appGlyph,
  demoAppDetails,
  demoApps,
  demoCacheFolders,
  demoCategories,
  demoCleanCandidates,
  demoDisks,
} from './demoData';

export type { BuiltinWallpaperDef } from './demoWallpapers';
export { BUILTIN_WALLPAPER_DEFS, DEFAULT_WALLPAPER_ID, SOLID_WALLPAPER_ID, demoWallpapers } from './demoWallpapers';

export { errorMessage, isDiskAvailable, matchesAppQuery } from './demoQueries';

export { CLEAN_CSV_FILENAME, CLEAN_CSV_HEADER, buildCleanCsv, downloadCleanCsvInBrowser } from './csv';

export { createDemoApi } from './demoApi';

export { demoHistory } from './demoHistory';

export { createTauriApi, createSpacelumeApi, isTauriRuntime } from './tauriApi';
