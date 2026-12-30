//! SQLite 存储层：单库、单写者、只读快照查询的持久化边界。
//!
//! # 单库与连接模型（`docs/architecture.md` §5）
//! - 唯一写入连接/主库：[`Store`]（项目根 `date\spacelume.db`，`user_version=1`，WAL、
//!   `synchronous=FULL`、`secure_delete=ON`）；索引与元数据都存于这一个库。
//! - 只读连接：[`ReadStore`]（`SQLITE_OPEN_READ_ONLY` + `query_only=ON` + 可选 `mmap_size`），供
//!   查询门面 / MCP / CLI 使用；打开即进入 `BEGIN DEFERRED` 读事务，单连接内看到同一快照。
//! - 写事务：显式 `BEGIN IMMEDIATE` / `COMMIT`（`busy_timeout=6000`）；写者唯一（进程内
//!   [`Store::lock_writer`] 租约，跨进程靠 SQLite 写锁；被占用时用 [`is_busy_error`] 识别）。
//! - 打开路径前一律先调用 `win::check_database_path`。
//!
//! # 模块职责
//!
//! | 模块 | 主要类型 / 入口 | 职责 |
//! |---|---|---|
//! | [`db`] | [`Store`] / [`ReadStore`] | 连接管理、打开校验、PRAGMA、只读连接，以及 `meta`/`preferences`/`review_log`/快照读写 |
//! | [`index_sql`] | `DecisionRepository` / `EvidenceSource` / `JournalIndex` | schema/索引/版本校验（含合集辅助表补齐）、`head`/`mark_dirty`/`drop_old`/`issues` |
//! | [`index_writes`] | [`EntryRow`] | 参数化写入语句：`insert_entry`/`insert_decision`/`assign_entry` |
//! | [`file_index`] | [`UpdateRequest`] | 全量/增量发布、快照恢复、发布副本：`Store::update`/`Store::restore`/`input_stamp`/`scan_revision`/`check_storage`、扫描期 dirty 捕获 |
//! | [`accounting`] | `begin_work`/`parents`/`assign`/`resolve_links`/`summarize`/`account`/`compact` | 硬链接去重与分类落库 |
//! | [`index_reconciler`] | [`TreeSource`] / [`FolderRow`] | 增量对账：`scope`/`reconcile`/`replay_during_scan`/`find_folder`/`expand_new`；`TreeSource` trait 由扫描层实现 |
//! | [`index_queries`] | [`RelatedPlace`]/[`IndexedDetail`]/[`RootRow`]/[`CategoryTotal`]/[`FileQuery`] | 浏览分页、位置、连接与详情查询，以及 `root_rows`/`category_totals`/`charged_files` |
//! | [`index_search`] | — | 跨盘搜索（应用对象 + 文件/目录子串），结果去隐私；索引始终写 `search_alias`，不做索引回退 |
//! | [`search_visibility`] | — | 搜索可见性排除条件；恒为空 |
//! | [`package_index`] | `PACKAGE_SCHEMA`/`merge_registered`/`package_totals` | 包/登记项索引与证据装载：`rail_evidence_rows`/`platform_locations`/`platform_members`/`package_evidence_rows` |
//! | [`review_store`] | `Store::reviews`/`rule_revision`/`save_reviews`/`undo_reviews` | 人工纠正规则日志（`ReviewRule` 复用 `classify::ReviewRule`） |
//! | [`large_items`] | [`LargeItemPolicy`] / [`LargePage`] | 大文件候选 SQL + 实时身份核对（策略过滤由调用方注入）：`ReadStore::large_items`、`large_candidates` |
//! | [`space_evidence`] | `measure_self`、`kind_of_data` | 空间占用证据：仅 `ManagerFootprint`/`MeasureSelf` |
//! | [`volume_changes`] | `begin`/`covered`/`compare`/`cleanup` | 卷修订对比（DTO 在 `model::VolumeChanges`） |
//! | [`startup_changes`] | `Store::spot_changes` | 启动期变更抽查 |
//! | [`catalog`] | `CATALOG_SCHEMA` | 入口覆盖索引定义（`by_size`/`by_empty_charge`） |
//! | [`snapshot_json`] | `write_snapshot`/`write_volume`/`decode_snapshot`/`valid_volume` | 快照 JSON 编解码与字段校验 |
//!
//! 本模块承载索引与元数据存储，并定义合集辅助表 `collections`/`members` 与人工关联规则表
//! `link_choices` 的 schema；合集读写与成员核对在 [`crate::collections`] 中实现，关联图与规则
//! 在 [`crate::relations`] 中实现。回收站与用量统计不在存储范围内。
//!
//! # 约定
//! - 索引、元数据与规则日志都存于同一个库，库结构版本由 `SCHEMA_VERSION` 校验。
//! - 隐私空间功能不在范围内：搜索不做隐私排除，可见性条件恒为空。
//! - 索引发布在单个写事务内完成。
//!
//! # 调用方接入速览
//! - **扫描**：`Store::open(default_database_path())` → `Store::update(snapshot, tree, &UpdateRequest)`；
//!   其中 `tree` 实现 [`TreeSource`]，`UpdateRequest` 承载可选的更新参数。
//!   分类器证据查询、`assign`/`account`/`reconcile` 已在 store 内部接好。
//! - **查询门面**：`ReadStore::open(path)` → `read_snapshot()` / `root_rows` /
//!   `category_totals` / `connections` / `detail` / `charged_files` / `large_items` / `search` /
//!   `browse_page`；`Store::load_startup()` 按快照 → 恢复 → 偏好顺序返回 `StartupState`。
//! - **USN**：`ReadStore` 与 `Store` 都实现 `win::JournalIndex`（`exists`、`head_matches`、
//!   `visit_folders`）；`ChangeJournal::replay(v, &read_store, …)`。
//! - **MCP**：查询工具只用 [`ReadStore`]；`rescan` 用 [`Store`] 跑 `update`。
//! - **Tauri**：只走 `query.rs`/`scan`/`wallpapers` 门面，不直接碰 `store` 的内部连接。

pub mod accounting;
pub mod catalog;
pub mod db;
pub mod file_index;
pub mod index_queries;
pub mod index_reconciler;
pub mod index_search;
pub mod index_sql;
pub mod index_writes;
pub mod large_items;
pub mod package_index;
pub mod review_store;
pub mod search_visibility;
pub mod snapshot_json;
pub mod space_evidence;
pub mod startup_changes;
pub mod volume_changes;

#[cfg(test)]
mod tests;

pub use db::{
    DB_FILE_NAME, ReadStore, SCHEMA_VERSION, Store, default_data_directory, default_database_path,
    is_busy_error,
};
pub use file_index::{
    RECOVERY_WARNING, UpdateRequest, check_storage, input_stamp, require_space, scan_revision,
};
pub use index_queries::{
    CategoryTotal, FilePageResult, FileQuery, FileRecord, FileSort, IndexedDetail, RelatedPlace,
    RootRow, active_generation,
};
pub use index_reconciler::{FolderRow, TreeSource};
pub use index_writes::EntryRow;
pub use large_items::{LARGE_MINIMUM, LargeCandidate, LargeFile, LargeItemPolicy, LargePage};
pub use snapshot_json::{decode_snapshot, valid_volume};
