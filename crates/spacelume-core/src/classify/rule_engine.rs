//! `LocalClassifier::detect`（目录归属主判定链）与 `file_role`（文件级细化）。
//!
//! `detect` 按固定顺序依次尝试 测试样本边界 → 平台 → 专用数据 →
//! 伴随数据 → 产品目录 → 已核实伴随目录 → WeGame 游戏标识 → 工程/媒体/应用缓存/Resolve/
//! AppData 生成名 → 疑似项目。各子规则在对应模块
//! （`launcher_libraries`/`dedicated_data`/`companion_data`/`product_catalog`/
//! `verified_companions`）。

mod detect_appdata;
mod detect_context;
mod detect_early;
mod detect_project;
mod detect_wegame;

use crate::model::ci::{ci_eq, contains_ci, ends_with_ci, starts_with_ci};
use crate::model::models::Info;
use crate::model::paths;

use super::dedicated_data::MANAGER_ID;
use super::kind::Kind;
use super::markers::*;
use super::ownership::{FolderFacts, IndexedChild, LocalClassifier, Ownership, leaf};
use super::util::is_manager_file;
use super::verified_companions::ClassificationAreas;

/// `p` 中位于 `root`（按字符数）之后的部分。
/// 越界/更短时返回空串。
pub(super) fn rel_after_root<'a>(path: &'a str, root: &str) -> &'a str {
    let skip = root.chars().count();
    path.char_indices()
        .nth(skip)
        .map(|(byte, _)| &path[byte..])
        .unwrap_or("")
}

fn is_public_assets(name: &str) -> bool {
    ci_eq(name, "公共素材")
        || ci_eq(name, "公共素材库")
        || ci_eq(name, "Shared Media")
        || ci_eq(name, "Stock Footage")
        || ci_eq(name, "公共贴图")
}

/// 父路径是否位于已知的 AppData 本地/漫游目录或公共目录。
fn looks_like_app_data(f: &FolderFacts, areas: &ClassificationAreas) -> bool {
    let Some(parent) = paths::directory_name(&f.path) else {
        return false;
    };
    if parent.is_empty() {
        return false;
    }
    (!areas.local.is_empty() && ci_eq(parent, &areas.local))
        || (!areas.roaming.is_empty() && ci_eq(parent, &areas.roaming))
        || (!areas.common.is_empty() && ci_eq(parent, &areas.common))
        || ends_with_ci(parent, "\\AppData\\Local")
        || ends_with_ci(parent, "\\AppData\\Roaming")
}

impl LocalClassifier {
    /// 目录归属主判定链。
    pub(super) fn detect(
        &self,
        f: &mut FolderFacts,
        parent: Option<&FolderFacts>,
        children: &[IndexedChild],
        known: Option<&Ownership>,
    ) {
        let Some(parent) = parent else {
            return;
        };
        let mut ctx = detect_context::DetectContext {
            name: f.name().to_owned(),
            parent_name: parent.name().to_owned(),
            upper: parent.boundary.as_ref(),
            f,
            parent,
            children,
            known,
        };
        // 自建的自动化样本包含完整的模拟游戏平台和工程结构。
        // 仅在同时命中测试父目录、专用前缀和独立运行编号时识别该边界，保留全部文件计量。
        if detect_early::detect_qa_fixture(&mut ctx) {
            return;
        }
        if detect_early::detect_platform_stage(self, &mut ctx) {
            return;
        }
        if detect_wegame::detect_wegame_stage(self, &mut ctx) {
            return;
        }
        if detect_project::detect_project_media_stage(self, &mut ctx) {
            return;
        }
        detect_appdata::detect_appdata_fallback_stage(self, &mut ctx);
    }

    /// 文件级角色细化（高光录像 / 音乐缓存 / QQ 音乐 / 工程文件）。
    pub(super) fn file_role(
        &self,
        dir: &FolderFacts,
        file: &IndexedChild,
        current: Option<&Ownership>,
        ext: &str,
    ) -> Option<Ownership> {
        let Some(current) = current else {
            if dir.manager_store && is_manager_file(&file.name) {
                return Some(identify(
                    dir,
                    Kind::APP,
                    Info::TITLE,
                    MANAGER_ID,
                    "其他数据目录",
                    "已核实安装数据位置或便携程序、模式文件和配套数据库。只计索引和记录，不读取数据库内容。",
                    None,
                ));
            }
            if EXCHANGE.contains(ext)
                || EDITING.contains(ext)
                || DESIGN.contains(ext)
                || SOLUTIONS.contains(ext)
            {
                return Some(identify(
                    dir,
                    Kind::PENDING,
                    &leaf(&dir.path),
                    &format!("candidate:{}", dir.key),
                    "疑似项目",
                    "发现工程文件，配套资源不足。",
                    None,
                ));
            }
            return None;
        };
        if current.role == "公共素材库" {
            let kind = super::ownership::kind_for_ext(ext);
            if matches!(kind, Kind::PHOTO | Kind::VIDEO | Kind::MUSIC) {
                let mut refined = current.clone();
                refined.category = kind.to_owned();
                return Some(refined);
            }
            return None;
        }
        if current.role == "高光编辑资料"
            && (ci_eq(ext, ".mp4") || ci_eq(ext, ".mov") || ci_eq(ext, ".mkv"))
        {
            return Some(Ownership {
                category: Kind::VIDEO.to_owned(),
                title: "高光录像".to_owned(),
                role: "个人录像".to_owned(),
                owner: format!("media:aclos:{}", Info::id(&current.origin)),
                origin: current.origin.clone(),
                reason: "核实依据 · 高光工程中的录像格式，保留原件并关联录制工具".to_owned(),
                related: current.owner.clone(),
            });
        }
        if let Some(music) = self.music_role(dir, file, Some(current)) {
            return Some(music);
        }
        if let Some(qq) = self.qq.as_ref()
            && current.owner == qq.id
            && (current.role == "音乐缓存候选" || ends_with_ci(&current.origin, "QQMusicCache"))
        {
            if (MEDIA_EXTS.contains(ext) && !ci_eq(ext, ".jpg") && !ci_eq(ext, ".png"))
                || starts_with_ci(ext, ".qmc")
                || ci_eq(ext, ".mflac")
                || ci_eq(ext, ".mgg")
            {
                return Some(Ownership {
                    category: Kind::MUSIC.to_owned(),
                    title: "QQ 音乐 · 歌曲与离线资料".to_owned(),
                    role: "歌曲与离线资料".to_owned(),
                    owner: format!("music:{}", qq.id),
                    origin: current.origin.clone(),
                    reason: "存在音频或离线歌曲格式，保留用户资料。".to_owned(),
                    related: qq.id.clone(),
                });
            }
            if ci_eq(ext, ".lrc") || ci_eq(ext, ".jpg") || ci_eq(ext, ".png") {
                return Some(current.as_role("歌词与封面", None, None));
            }
            if !ci_eq(ext, ".cache")
                && !ci_eq(ext, ".tmp")
                && !contains_ci(&dir.path, "\\downloadproxyNew\\tp2p")
            {
                return Some(identify(
                    dir,
                    Kind::PENDING,
                    "QQ 音乐 · 待确认",
                    &format!("qq-pending:{}", qq.id),
                    "待确认",
                    "缓存位置中存在未知格式，不能确认可再生成。",
                    Some(qq),
                ));
            }
            return Some(current.as_role("音乐缓存（只读）", None, None));
        }
        if current.category == Kind::PROJECT {
            if matches!(
                current.role.as_str(),
                "项目依赖"
                    | "构建产物"
                    | "版本历史"
                    | "工程数据库"
                    | "导出成品"
                    | "代理媒体"
                    | "渲染缓存"
                    | "工程备份"
            ) {
                return Some(current.clone());
            }
            if EXCHANGE.contains(ext)
                || EDITING.contains(ext)
                || DESIGN.contains(ext)
                || SOLUTIONS.contains(ext)
            {
                return Some(current.as_role("工程文件", None, None));
            }
            if MEDIA_EXTS.contains(ext) {
                return Some(current.as_role("原始素材", None, None));
            }
            if ZIP_EXTS.contains(ext) {
                return Some(current.as_role("工程备份", None, None));
            }
        }
        Some(current.clone())
    }
}
