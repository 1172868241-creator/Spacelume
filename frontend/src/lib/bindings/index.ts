/**
 * 契约类型 barrel（手写的薄薄一层，不是生成物）：统一 re-export `bindings/*.ts`。
 *
 * 生成物由 Rust DTO 经 ts-rs 产出（真源：`crates/spacelume-core/src/query.rs`、`ipc.rs`、
 * `wallpapers.rs`）；前端业务代码只从本 barrel 或 `lib/data.ts` 取类型，不直接引用
 * `bindings/Xxx.ts` 的具体文件名，避免 Rust 类型改名时到处改 import。
 * 重新生成：`pnpm gen:contract`（内部 `cargo test -p spacelume-core export_bindings`）。
 */
export type { AppDetail } from './AppDetail';
export type { AppKind } from './AppKind';
export type { AppLocation } from './AppLocation';
export type { AppLocationBrief } from './AppLocationBrief';
export type { AppSummary } from './AppSummary';
export type { CacheFolder } from './CacheFolder';
export type { CategoryShare } from './CategoryShare';
export type { CleanCandidate } from './CleanCandidate';
export type { CollectionCandidate } from './CollectionCandidate';
export type { CollectionDetail } from './CollectionDetail';
export type { CollectionMember } from './CollectionMember';
export type { CollectionSummary } from './CollectionSummary';
export type { DiskCategory } from './DiskCategory';
export type { DiskDetail } from './DiskDetail';
export type { DiskInfo } from './DiskInfo';
export type { FileItem } from './FileItem';
export type { FilePage } from './FilePage';
export type { HistoryChange } from './HistoryChange';
export type { HistoryPoint } from './HistoryPoint';
export type { HistoryReport } from './HistoryReport';
export type { ImportedWallpaper } from './ImportedWallpaper';
export type { CategoryAppRow } from './CategoryAppRow';
export type { CategoryDirRow } from './CategoryDirRow';
export type { ManualCategoryTargets } from './ManualCategoryTargets';
export type { Overview } from './Overview';
export type { ReferenceHint } from './ReferenceHint';
export type { ReferenceReport } from './ReferenceReport';
export type { RelationGraph } from './RelationGraph';
export type { RelationHit } from './RelationHit';
export type { RelationNode } from './RelationNode';
export type { RelationRef } from './RelationRef';
export type { ScanDoneEvent } from './ScanDoneEvent';
export type { ScanFailure } from './ScanFailure';
export type { ScanProgressEvent } from './ScanProgressEvent';
export type { ScanState } from './ScanState';
export type { Settings } from './Settings';
export type { Theme } from './Theme';
export type { WallpaperItem } from './WallpaperItem';
export type { WallpaperKind } from './WallpaperKind';
export type { WallpaperList } from './WallpaperList';
export type { WallpaperTuning } from './WallpaperTuning';
export type { WindowSettings } from './WindowSettings';
