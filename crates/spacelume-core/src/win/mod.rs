//! Windows 平台层（Win32 / WinRT / NTFS / USN / 卷容量 / 已注册包）。
//!
//! **整个工程唯一允许写 `unsafe` 的目录**；每处 `unsafe` 必须带 `// Safety:` 说明。
//!
//! | 模块 | 职责 |
//! |---|---|
//! | [`ntfs`] | `DiskItem` / `FileKey` / `FileFact` / `Ntfs` 全量（FindFirstFileExW、文件 ID、ADS、硬链接、重解析点、`SafeParents`、`VolumeAt`）；平台读数 [`VolumeInfo`] 以免 `win/` 反向依赖 `model::Volume` |
//! | [`ntfs_batch::NtfsBatch`] | 目录批量预读（FileIdExtdDirectoryInfo）+ `NtQueryInformationByName` FileStatInformation 快速核对；不适用时返回 `None` 让调用方回退流式枚举 |
//! | [`change_feed`] | [`ChangeFeed`]（`ReadDirectoryChangesW` 监听回调合并）与 [`ChangeJournal`]（USN 查询/重放） |
//! | [`mft_branches::MftBranches`] | MFT 父链核实（`confirm_new_branches` / `decode_parents` / `linked_to_known`）；[`MftBranches::decode_parents`] 是纯函数并已测 |
//! | [`disk_capacity`] | `DiskCapacity` 数据类 + `DiskReading`（`GetDiskSpaceInformationW` 动态解析、自洽性校验与回退） |
//! | [`registered_packages`] | WinRT `PackageManager` 只读枚举（`windows` crate）；`RegisteredPackage::inspect` 做路径/卷/最终路径复核 |
//! | [`local_program`] | `get_tick_count_64`、`is_main_executable` |
//! | [`backup_files`] | `check_database_path`：打开数据库前检查主库及伴随日志 |
//! | [`registry`] | [`steam_registry_candidates`]（Steam 原始候选）+ v1.1 只读注册表快照 [`read_registry_snapshot`]（HKCU/HKLM × 64/32 的 Uninstall 与 App Paths）与 [`msi_install_location`]/[`product_code_guid`]（`MsiGetProductInfoW`，只查 `InstallLocation`） |
//! | [`file_version`] | 只读 exe 版本资源（`GetFileVersionInfoSizeW`/`GetFileVersionInfoW`/`VerQueryValueW`）；失败/损坏/超限返回空，不 panic、不记路径 |
//! | [`file_manager`] | 外部文件管理器入口：校验本机路径后不经 shell 启动系统 `explorer.exe` 打开目录或 `/select,` 定位文件（Arke 接管时由系统转交）；不执行目标文件、不写用户文件 |
//! | [`dwm`] | [`dwm::set_rounded_corners`]：请求 Win11 DWM 给无边框主窗口加系统圆角；Win10 返回失败 HRESULT，调用方只记警告 |
//! | [`icon`] | 只读文件图标提取（`PrivateExtractIconsW` → `SHGetFileInfoW` 回退）与图片转 PNG；资源经 RAII 释放，失败/超限返回 `None` |
//! | [`thumbnail_io`] | 缩略图只读文件访问：严格校验盘符路径、父级与最终路径一致后，用共享只读句柄限量读取前缀或整文件 |
//! | [`shell_thumbnail`] | 视频缩略图：后台 STA 线程初始化 COM，经 `IShellItemImageFactory::GetImage` 取缩略图位图并转 PNG |
//!
//! ## 上层如何调用（M3 / M4 / M6 接线提示）
//!
//! * **扫描（M4）**：`ntfs::normalize` / `inside` / `safe_parents` → `ntfs::enumerate`（先 `DiskItem` 轻枚举）；
//!   大目录且增量刷新时用 `NtfsBatch::new()` / `try_read` 走批读快速路径，逐项 `confirm` 通过才用
//!   `DiskItem::batch_fact`，否则 `ntfs::open` + `ntfs::fact_handle`（或 `ntfs::fact(路径)`）。
//!   目录句柄与卷读数用 `ntfs::volume_at` / `ntfs::drives` 得到 [`VolumeInfo`]，字段为
//!   `id/root/label/format/online/removable/total/free/available/cluster/last_seen/capacity`；
//!   USN 断点用 `journal/cursor/generation` 三个字段承载（`model::Volume` 可原样映射/内嵌）。
//! * **增量（M4）**：`ChangeFeed::new(&volume_info, ignore_dir, test_root, None)` → 定时
//!   `take_for_publication(false)` / `capture()` / `confirm(batch)` / `requeue(dirs)` / `acknowledge(epoch)` /
//!   `lost()` / `stop_and_capture()`。没有权限时 `ChangeJournal::current` / `replay` 返回
//!   `Err(SpacelumeError::Unsupported(_))`，调用方直接走目录 mtime 剪枝回退；`Ok(None)` 也表示回退。
//!   `ChangeJournal::replay` 需要 `store` 实现 [`JournalIndex`]（一次只读连接内核对 head 并遍历 entry 文件夹行）。
//! * **存储（M3）**：`Store` / `IndexSql` 打开数据库前调用 [`check_database_path`]；
//!   `Ok(true)` → 读写打开已有库，`Ok(false)` → `ReadWriteCreate`；`Err` 拒绝打开。
//! * **发现（M4）**：`PackageCatalog::current(&cancel, None)` 只读枚举当前用户包；
//!   `RegisteredPackage::inspect(&volume_info, &scope)` 复核登记位置；包条目的 `location/family/full_name/title/role`
//!   对应 `RegisteredPackage` 字段。取消通过 [`CancelToken::check`] 返回的中断错误向上传播。
//! * **取消**：[`CancelToken`] 提供协作式取消；取消错误为
//!   `SpacelumeError::Io(kind = Interrupted)`，用 [`is_cancelled_error`] 识别。

mod bytes;
mod handle;
mod util;

pub mod backup_files;
pub mod cancel;
pub mod change_feed;
pub mod disk_capacity;
pub mod dwm;
pub mod file_manager;
pub mod file_version;
pub mod icon;
pub mod local_program;
pub mod mft_branches;
pub mod ntfs;
pub mod ntfs_batch;
pub mod registered_packages;
pub mod registry;
pub mod shell_thumbnail;
pub mod thumbnail_io;
pub mod webview;

pub use backup_files::check_database_path;
pub use cancel::{CancelToken, cancelled_error, is_cancelled_error};
pub use change_feed::{ChangeFeed, ChangeJournal, Clock, JournalCursor, JournalIndex};
pub use disk_capacity::{DiskCapacity, DiskReading};
pub use file_version::FileVersionInfo;
pub use local_program::{get_tick_count_64, is_main_executable};
pub use mft_branches::MftBranches;
pub use ntfs::{DiskItem, FileFact, FileKey, VolumeInfo};
pub use ntfs_batch::NtfsBatch;
pub use registered_packages::{PackageCatalog, RegisteredPackage, optional_field};
pub use registry::{
    AppPathEntry, RegistryHive, RegistrySnapshot, RegistryView, UninstallEntry,
    msi_install_location, product_code_guid, read_registry_snapshot, steam_registry_candidates,
};
