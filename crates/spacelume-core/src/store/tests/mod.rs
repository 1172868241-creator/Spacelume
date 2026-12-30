//! 存储层契约测试（合成数据）：全部在 `std::env::temp_dir()` 下自建随机子目录或内存库中运行，
//! 不读写真实用户盘或真实 `date` 数据目录；`TempDir` 析构只清理自己的合成目录。
//!
//! 按主题拆分为子模块，便于按契约领域阅读与追加测试：
//!
//! - `common`：共享夹具与合成目录树（`FakeTree` 实现 `TreeSource`、`build_tree` 的目录布局 DSL、
//!   `root_of`/`base_volume`、`MIB`/`BIG`/`GIB` 与基线期望值常量），各主题通过
//!   `use super::common::*;` 复用这一份定义。
//! - `schema`：schema/PRAGMA/版本、打开校验（版本不符、损坏、孤立日志）、默认路径、只读连接、
//!   内存库不落盘。
//! - `meta_snapshot`：meta/preferences、快照保存/回退、`package_root` 覆盖汇总、大文件策略、
//!   `ReviewRule` 存储往返。
//! - `journal`：`JournalIndex` head 校验与目录遍历（`Store` 与 `ReadStore`）。
//! - `update`：全量 Update 落库与只读查询门面（分类汇总/明细/文件分页/搜索/浏览）。
//! - `update_incremental`：增量核对与代际变化、主快照落后恢复与启动顺序（publication 副本/校正）、
//!   StartupChanges 抽查。

mod common;
mod journal;
mod meta_snapshot;
mod schema;
mod update;
mod update_incremental;
