//! 分类 `Kind` 常量与固定展示分类映射口径。
//!
//! # 固定分类（`docs/scope.md` F2 / `docs/design.md` §2.4）
//!
//! 固定 13 类展示名：**照片、视频、音乐、其他已用、游戏、项目、文档、应用、Windows 系统、
//! AI 模型、数据文件、备份与归档、下载**。归属分类索引值（`decision.kind`、`StoragePart.kind`）
//! 保持稳定，既有数据库、人工归属和跨盘核对继续使用同一标识；需要展示分类时统一走
//! [`Kind::category`]：
//!
//! | 分类索引值 | 展示名 `Kind::display` | 固定分类 `Kind::category` |
//! |---|---|---|
//! | `照片` | 照片 | 照片 |
//! | `视频` | 视频 | 视频 |
//! | `音乐` | 音乐 | 音乐 |
//! | `AI 模型` | AI 模型 | AI 模型 |
//! | `数据文件` | 数据文件 | 数据文件 |
//! | `下载与安装包` | 下载 | 下载 |
//! | `系统` | Windows 系统 | Windows 系统 |
//! | `应用` | 应用 | 应用 |
//! | `游戏` | 游戏 | 游戏 |
//! | `项目` | 项目 | 项目 |
//! | `文档` | 文档 | 文档 |
//! | `备份与归档` | 备份与归档 | 备份与归档 |
//! | `待确认`（已找到，尚未分类） | 已找到，尚未分类 | **其他已用**（兜底） |
//! | `共享占用` | 共享占用 | **其他已用**（兜底） |
//! | `占用差额` | 文件统计以外的占用 | **其他已用**（兜底） |
//! | `其他已用`/`其他`/空/未知（含旧版 `媒体`） | 原样 | **其他已用**（兜底） |
//!
//! 旧版索引值 `媒体`（照片视频音乐）不再产生；升级后首次扫描按新的分类器版本整卷重分类。

use crate::model::ci::ci_eq;

/// 归属分类常量、分类判断与展示名/固定分类映射。
pub struct Kind;

impl Kind {
    /// 索引值：应用。
    pub const APP: &'static str = "应用";
    /// 索引值：游戏。
    pub const GAME: &'static str = "游戏";
    /// 索引值：项目。
    pub const PROJECT: &'static str = "项目";
    /// 索引值：照片。
    pub const PHOTO: &'static str = "照片";
    /// 索引值：视频。
    pub const VIDEO: &'static str = "视频";
    /// 索引值：音乐。
    pub const MUSIC: &'static str = "音乐";
    /// 索引值：文档。
    pub const DOCS: &'static str = "文档";
    /// 索引值：下载与安装包（展示名「下载」）。
    pub const DOWNLOADS: &'static str = "下载与安装包";
    /// 索引值：备份与归档。
    pub const ARCHIVE: &'static str = "备份与归档";
    /// 索引值：系统（展示名「Windows 系统」）。
    pub const SYSTEM: &'static str = "系统";
    /// 索引值：AI 模型权重。
    pub const AI_MODELS: &'static str = "AI 模型";
    /// 索引值：数据文件（数据集 / 列式数据等）。
    pub const DATA_FILES: &'static str = "数据文件";
    /// 索引值：待确认（展示名「已找到，尚未分类」；归入其他已用）。
    pub const PENDING: &'static str = "待确认";
    /// 索引值：共享占用（用于多路径/多归属共享；归入其他已用）。
    pub const SHARED: &'static str = "共享占用";
    /// 索引值：占用差额（文件统计以外的占用；归入其他已用）。
    pub const RESIDUAL: &'static str = "占用差额";

    /// 个人文件主类。
    pub const MAIN: [&'static str; 11] = [
        Self::APP,
        Self::GAME,
        Self::PROJECT,
        Self::DOCS,
        Self::PHOTO,
        Self::VIDEO,
        Self::MUSIC,
        Self::AI_MODELS,
        Self::DATA_FILES,
        Self::DOWNLOADS,
        Self::ARCHIVE,
    ];

    /// 可手动选择的类别。
    pub const SELECTABLE: [&'static str; 12] = [
        Self::GAME,
        Self::APP,
        Self::PROJECT,
        Self::PHOTO,
        Self::VIDEO,
        Self::MUSIC,
        Self::AI_MODELS,
        Self::DATA_FILES,
        Self::DOCS,
        Self::DOWNLOADS,
        Self::ARCHIVE,
        Self::PENDING,
    ];

    // ---- 固定 13 类展示名（`docs/design.md` §2.4） ----
    /// 固定分类：照片。
    pub const CATEGORY_PHOTO: &'static str = "照片";
    /// 固定分类：视频。
    pub const CATEGORY_VIDEO: &'static str = "视频";
    /// 固定分类：音乐。
    pub const CATEGORY_MUSIC: &'static str = "音乐";
    /// 固定分类：其他已用。
    pub const CATEGORY_OTHER_USED: &'static str = "其他已用";
    /// 固定分类：游戏。
    pub const CATEGORY_GAMES: &'static str = "游戏";
    /// 固定分类：项目。
    pub const CATEGORY_PROJECTS: &'static str = "项目";
    /// 固定分类：文档。
    pub const CATEGORY_DOCS: &'static str = "文档";
    /// 固定分类：应用。
    pub const CATEGORY_APPS: &'static str = "应用";
    /// 固定分类：Windows 系统。
    pub const CATEGORY_WINDOWS_SYSTEM: &'static str = "Windows 系统";
    /// 固定分类：AI 模型。
    pub const CATEGORY_AI_MODELS: &'static str = "AI 模型";
    /// 固定分类：数据文件。
    pub const CATEGORY_DATA_FILES: &'static str = "数据文件";
    /// 固定分类：备份与归档。
    pub const CATEGORY_BACKUP_ARCHIVE: &'static str = "备份与归档";
    /// 固定分类：下载。
    pub const CATEGORY_DOWNLOADS: &'static str = "下载";

    /// 固定 13 类（顺序同 `docs/design.md` §2.4 色板，也是并列时的稳定序）。
    pub const CATEGORIES: [&'static str; 13] = [
        Self::CATEGORY_PHOTO,
        Self::CATEGORY_VIDEO,
        Self::CATEGORY_MUSIC,
        Self::CATEGORY_OTHER_USED,
        Self::CATEGORY_GAMES,
        Self::CATEGORY_PROJECTS,
        Self::CATEGORY_DOCS,
        Self::CATEGORY_APPS,
        Self::CATEGORY_WINDOWS_SYSTEM,
        Self::CATEGORY_AI_MODELS,
        Self::CATEGORY_DATA_FILES,
        Self::CATEGORY_BACKUP_ARCHIVE,
        Self::CATEGORY_DOWNLOADS,
    ];

    /// 分类名是否匹配（忽略大小写）。
    pub fn is(s: &str, name: &str) -> bool {
        ci_eq(s, name)
    }

    /// 展示名（独立于索引值）。
    pub fn display(name: &str) -> &str {
        match name {
            Self::DOWNLOADS => "下载",
            Self::SYSTEM => "Windows 系统",
            Self::PENDING => "已找到，尚未分类",
            Self::RESIDUAL => "文件统计以外的占用",
            other => other,
        }
    }

    /// 展示名反向映射到索引值（仅「下载」与内部值不同；其余同名字面量原样返回）。
    pub fn from_display(label: &str) -> &str {
        match label {
            "下载" => Self::DOWNLOADS,
            other => other,
        }
    }

    /// 是否为个人文件主类（区分大小写）。
    pub fn personal(name: &str) -> bool {
        Self::MAIN.contains(&name)
    }

    /// 是否为个人主类或系统（区分大小写）。
    pub fn on_home(name: &str) -> bool {
        Self::personal(name) || name == Self::SYSTEM
    }

    /// 是否属于分页分类：个人主类、系统、待确认或共享占用。
    pub fn paged(name: &str) -> bool {
        Self::on_home(name) || name == Self::PENDING || name == Self::SHARED
    }

    /// 是否为按文件判定的分类：文档、照片、视频、音乐、AI 模型、数据文件、下载、备份与归档或待确认。
    pub fn by_file(name: &str) -> bool {
        matches!(
            name,
            Self::DOCS
                | Self::PHOTO
                | Self::VIDEO
                | Self::MUSIC
                | Self::AI_MODELS
                | Self::DATA_FILES
                | Self::DOWNLOADS
                | Self::ARCHIVE
                | Self::PENDING
        )
    }

    /// 把归属分类（索引值或展示名，以及 `DiskBreakdown`/`AppPurpose` 的常量）映射到固定 13 类展示名。
    /// 不在固定分类内的值（待确认/共享占用/占用差额、旧版 `媒体`、空、未知）并入「其他已用」。
    pub fn category(kind: &str) -> &'static str {
        match kind {
            Self::PHOTO => Self::CATEGORY_PHOTO,
            Self::VIDEO => Self::CATEGORY_VIDEO,
            Self::MUSIC => Self::CATEGORY_MUSIC,
            Self::AI_MODELS => Self::CATEGORY_AI_MODELS,
            Self::DATA_FILES => Self::CATEGORY_DATA_FILES,
            Self::DOWNLOADS | Self::CATEGORY_DOWNLOADS => Self::CATEGORY_DOWNLOADS,
            Self::SYSTEM | Self::CATEGORY_WINDOWS_SYSTEM => Self::CATEGORY_WINDOWS_SYSTEM,
            Self::APP => Self::CATEGORY_APPS,
            Self::GAME => Self::CATEGORY_GAMES,
            Self::PROJECT => Self::CATEGORY_PROJECTS,
            Self::DOCS => Self::CATEGORY_DOCS,
            Self::ARCHIVE => Self::CATEGORY_BACKUP_ARCHIVE,
            _ => Self::CATEGORY_OTHER_USED,
        }
    }

    /// 某展示名是否属于固定分类。
    pub fn is_category(name: &str) -> bool {
        Self::CATEGORIES.contains(&name)
    }
}

#[cfg(test)]
mod tests;
