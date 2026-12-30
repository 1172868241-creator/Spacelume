//! 模型与 DTO：领域数据结构、格式化工具与视图状态。
//!
//! 模块职责：
//! - `models`：核心模型与 DTO（快照、卷、应用位置、已安装应用、偏好、进度等）与 `Info` 格式化/JSON 工具；
//! - `app_purpose`：应用/游戏的用途归类（应用 vs 游戏）；
//! - `disk_breakdown`：按顶层位置的分类聚合（`DiskBreakdown` / `StoragePart`）；
//! - `index_pages`：索引分页视口（`RowRange`）与导航/分析页模型；
//! - `search_order`：对象搜索的排序与分页切片（`SearchOrder` / `Slice`）；
//! - `search_text`：名称查找的 Unicode 折叠键、包含判定与 SQLite 别名/模式；
//! - `startup_state`：启动时的快照/偏好加载与后台卷读取（`StartupState` / `StartupVolumes`）；
//! - `cancel`：协作式取消信号（`CancelFlag` / `OperationCancelled`）；
//! - `time`：UTC 时间转换辅助（Unix 秒、100ns tick、FILETIME、公历日期与 ISO-8601 文本）；
//! - `ci`：大小写不敏感的 `CiMap` / `CiSet` 与比较、前缀/后缀/包含工具，供 classify/store/scan 复用；
//! - `paths`：纯字符串 Windows 路径工具（判定、归一化、拼接、文件名/扩展名/目录名）。
//!
//! 行为真源为 `docs/`。

pub mod app_purpose;
pub mod cancel;
pub mod ci;
pub mod disk_breakdown;
pub mod index_pages;
pub mod models;
pub mod paths;
pub mod search_order;
pub mod search_text;
pub mod startup_state;
pub mod time;

pub use app_purpose::AppPurpose;
pub use cancel::{CancelFlag, OperationCancelled};
pub use ci::{CiMap, CiSet, ci_cmp, ci_eq, ci_key, contains_ci, ends_with_ci, starts_with_ci};
pub use disk_breakdown::{DiskBreakdown, StoragePart};
pub use index_pages::{AnalysisPage, AnalysisRow, NavFrame, RowRange};
pub use models::{
    DiskCapacity, FolderAnchor, Info, Installed, ManagerFootprint, PackageCoverage, Preference,
    ProgressInfo, RootInfo, Snapshot, Volume, VolumeChanges,
};
pub use search_order::{SearchOrder, Slice};
pub use search_text::SearchText;
pub use startup_state::{StartupState, StartupVolumes};
