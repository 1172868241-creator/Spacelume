//! 扫描编排 / 发现 / 增量 / 清理名单候选。
//!
//! 扫描编排、发现、增量刷新与清理名单候选的统一入口（流程见 `docs/architecture.md` §4/§9，
//! 清理规则见 `docs/scope.md` §4.5.1，实现在 `scan/clean.rs`）。
//!
//! # 子模块职责
//!
//! | 子模块 | 说明 |
//! |---|---|
//! | [`tree_reader`] | 实现 M3 `store::TreeSource`；真实文件树读取（只读 `win::ntfs`）、跳过原因、批读/并行属性读取、`populate` 生产者-消费者 |
//! | [`discovery`] | 应用发现：Steam / 注册表卸载项 / AppData `Packages` 商店应用 / 应用已知目录（`known_folders`）/ 手动偏好（含 App Paths/MSI/文件版本信息；逻辑在 `scan/discovery/registry.rs`，只读底层在 `win/registry.rs`/`win/file_version.rs`）；不做 `.lnk`；不读取图标展示字段 |
//! | [`refresh_coordinator`] | 刷新请求模型与合并队列（`RefreshOrigin`/`RefreshOutcome`/`RefreshCoordinator`/`for_volume`/`preserve_other_volumes`/`complete_missing`）；请求类型 [`ScanRequest`] 供 M5/M6 使用 |
//! | [`engine`] | [`ScanEngine`]（写连接复用 + 队列/取消 + 进度节流 + 事件回调）；同步 [`ScanEngine::scan_blocking`] 与后台 [`ScanEngine::rescan`] |
//! | [`clean`] | 清理名单候选 `list_candidates` / CSV 导出 `export_csv`（M6 `export_clean_list` 对接 `clean::export_csv`） |
//!
//! # 职责边界
//! - 账目完全来自 M3 `Store::update` → `store::accounting::account`（`entry`/`roll` 汇总根与卷
//!   读数），没有「尚未全量索引但先按根测量」的中间状态；`RootInfo` 的实测/状态由 `account`
//!   填写。快速发现路径不单独提供（见 [`engine`] 模块头）。
//! - 账目核对由 M3 `store::accounting` 的 `verify_volume_ledger` 完成；首页地图/核对页/对象页
//!   不在范围内，本模块不另建 `scope_ledger.rs`。
//! - 不提供隐私空间参数（scope §3/§4.6）。

pub mod clean;
pub mod discovery;
pub mod engine;
pub mod refresh_coordinator;
pub mod tree_reader;

#[cfg(test)]
mod tests;

pub use discovery::{DiscoveryEnv, discover as discover_apps, steam_roots};
pub use engine::{
    BUSY_MESSAGE, PROGRESS_INTERVAL_MS, ProgressThrottle, ScanClock, ScanEngine, ScanEngineConfig,
    ScanEvent, ScanObserver, ScanOutcome, busy_error, is_scanning_error, scan_blocking_once,
};
pub use refresh_coordinator::{RefreshCoordinator, RefreshOrigin, RefreshOutcome, ScanRequest};
pub use tree_reader::{TreeReader, volume_from_info};
