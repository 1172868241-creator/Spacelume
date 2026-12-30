//! 分类 / 归属 / 产品目录 / Steam：磁盘条目的归属判定与产品、伴随数据识别。
//!
//! # 固定 13 类口径
//!
//! 固定 13 类展示名与顺序见 [`kind::Kind::CATEGORIES`] 与 [`kind`] 模块注释的映射表：
//! 照片、视频、音乐、其他已用、游戏、项目、文档、应用、Windows 系统、AI 模型、数据文件、
//! 备份与归档、下载。
//! 归属分类索引值（决策/落库沿用稳定值）→ 展示分类名用 [`kind::Kind::category`]；不在固定分类内的
//! 分类值（`待确认`/`共享占用`/`占用差额` 及旧版 `媒体`）统一并入「其他已用」。
//!
//! # 模块布局
//!
//! | 模块 | 职责 |
//! |---|---|
//! | [`kind`] | `Kind` 常量、归属分类判断与固定 13 类展示映射 |
//! | [`ownership`] | `ReviewRule`/`Ownership`/`FolderFacts`/`IndexedChild`/`Definitions`/`LocalClassifier` 主结构与归属编排 |
//! | [`rule_engine`] | 目录归属主判定链与文件级角色细化 |
//! | [`markers`] | 分类规则用的文件名/扩展名/目录名集合、判定辅助与工程类型判断 |
//! | [`companion_data`] | 应用伴随数据的目录结构识别 |
//! | [`dedicated_data`] | 本应用自身数据目录、OpenAI Codex 专用目录与外置 Mod 目录识别 |
//! | [`launcher_libraries`] | 游戏平台启动器与游戏库识别 |
//! | [`verified_companions`] | 位置锚点与结构匹配的已核实伴随目录识别 |
//! | [`product_catalog`] | 产品目录、中文名与别名映射 |
//! | [`product_artwork`] | Unity 应用/游戏识别用的美术资源过滤规则 |
//! | [`steam`] | Steam 本地清单（VDF/ACF）解析、库路径发现与已安装游戏清单读取 |
//! | [`package_evidence`] | `package_root` 证据装载（MSIX/WinRT 包归属） |
//! | `model::paths` / [`fs`] | 纯路径辅助与安全只读文件系统访问 |
//! | [`ownership::ReviewRule`] | 人工纠正规则 DTO |
//!
//! # 跨模块契约（store / scan）
//!
//! - [`ownership::DecisionRepository`]：`Definitions` 的 decision 表读写注入。
//! - [`ownership::EvidenceSource`]：`evidence_below` 的 `entry` 存在性查询注入。
//! - `LocalClassifier::load_game_evidence(RailEvidenceRow)`、`load_platforms(PlatformLocation,
//!   members)`、`load_package_evidence(PackageEvidenceRow)`：SQL 加载器拆成数据输入；
//!   SQL 文本见各类型文档与 [`launcher_libraries`] 的常量。
//! - 偏好字典用 `model::CiMap<Preference>`；`LocalClassifier::new` 不要直接依赖 `store`/`win`。
//! - `Steam::install_roots(registry_candidates)`：注册表读取由 `win/` 提供候选值，本模块不写 unsafe。

pub mod companion_data;
pub mod dedicated_data;
pub mod fs;
pub mod kind;
pub mod launcher_libraries;
pub mod markers;
pub mod ownership;
pub mod package_evidence;
pub mod product_artwork;
pub mod product_catalog;
pub mod rule_engine;
pub mod steam;
pub mod util;
pub mod verified_companions;

#[cfg(test)]
mod classifier_tests;

pub use kind::Kind;
pub use ownership::{
    CLASSIFIER_EDITION, DecisionRepository, Definitions, EvidenceSource, FolderFacts, IndexedChild,
    LocalClassifier, Ownership, RailEvidenceRow, ReviewRule,
};
pub use package_evidence::PackageEvidenceRow;
pub use product_artwork::ignore as artwork_ignore;
pub use product_catalog::ProductCatalog;
pub use steam::{LocalKv, Steam};
pub use verified_companions::ClassificationAreas;
