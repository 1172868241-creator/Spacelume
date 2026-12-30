//! 本应用自身数据目录与 OpenAI Codex 专用目录的识别，以及外置 Mod 目录
//! （XXMI / 着色器 + Mod 配置）的识别。
//!
//! 说明：
//! - `is_manager_file(name)` 实现在 [`super::util::is_manager_file`]
//!   （由 `rule_engine::file_role` 使用）。
//! - 额外信号集合在 [`super::markers::ADDED_SIGNALS`]。
//! - 归属键保持稳定值 `product:Windows空间管理器-本机数据`（品牌变化时只更新显示名）。

use crate::model::ci::ci_eq;
use crate::model::models::{Info, Installed};
use crate::model::paths;

use super::kind::Kind;
use super::markers::{identify, project_type};
use super::ownership::{FolderFacts, IndexedChild, LocalClassifier, Ownership};
use super::product_catalog::ProductCatalog;

/// 本应用自身数据目录的归属键。
pub const MANAGER_ID: &str = "product:Windows空间管理器-本机数据";

/// OpenAI Codex 的 MSIX 包族名。
pub const OPENAI_FAMILY: &str = "OpenAI.Codex_2p2nqsd0c76g0";

fn unique_openai(
    entries: &[&Installed],
    accepts: impl Fn(&Installed) -> bool,
) -> Option<Installed> {
    let matches: Vec<&Installed> = entries
        .iter()
        .copied()
        .filter(|a| accepts(a))
        .take(2)
        .collect();
    if matches.len() == 1 {
        Some(matches[0].clone())
    } else {
        None
    }
}

impl LocalClassifier {
    /// 按包身份（而不是名称相似度）识别 OpenAI 桌面版（包族名保留 Codex，显示名可为 ChatGPT/Codex）
    /// 与独立 `codex.exe` 命令行；同名备份/发布者不符的不算。
    pub(super) fn index_openai(&mut self) {
        let entries: Vec<&Installed> = self
            .apps
            .values()
            .filter(|a| {
                !a.offline
                    && !a.only_manual
                    && (ci_eq(&a.publisher, "OpenAI")
                        || ci_eq(&a.publisher, "OpenAI, L.L.C.")
                        || ci_eq(&a.publisher, "OpenAI, LLC"))
            })
            .collect();
        let family_id = format!("msix:{OPENAI_FAMILY}");
        let desktop = unique_openai(&entries, |a| {
            ci_eq(&a.package_family, OPENAI_FAMILY)
                && ci_eq(&a.id, &family_id)
                && (ci_eq(&a.name, "ChatGPT")
                    || ci_eq(&a.name, "Codex")
                    || ci_eq(&a.name, "OpenAI Codex"))
        });
        let cli = unique_openai(&entries, |a| {
            a.package_family.is_empty()
                && ci_eq(paths::file_name(&a.exe), "codex.exe")
                && (ci_eq(&a.name, "Codex CLI") || ci_eq(&a.name, "OpenAI Codex CLI"))
        });
        self.desktop_openai = desktop;
        self.standalone_cli = cli;
    }

    /// 本应用数据目录与 Codex 专用目录。
    pub(super) fn dedicated_data(
        &self,
        f: &mut FolderFacts,
        parent: &FolderFacts,
        children: &[IndexedChild],
    ) -> bool {
        if children.is_empty() {
            return false;
        }
        let code = self.verified_paths.get(&f.path).cloned();
        let has = |name: &str, is_folder: bool| {
            children
                .iter()
                .any(|c| c.folder == is_folder && ci_eq(&c.name, name))
        };
        if code.as_deref() == Some("manager-store") || ci_eq(f.name(), "Data") {
            if !has("space.db", false) || !has("index.db", false) {
                return false;
            }
            if code.as_deref() != Some("manager-store")
                && !(self.evidence_below(parent.id, &["portable.mode"])
                    && (self.evidence_below(parent.id, &["Spacelume.exe"])
                        || self.evidence_below(parent.id, &["SpaceManager.exe"])))
            {
                return false;
            }
            f.manager_store = true;
            f.protect = true;
            return true; // 不吞掉同一文件夹里的其他个人文件。
        }
        let role = match code.as_deref() {
            Some("codex-host") if has("bin", true) && has("runtimes", true) => "开发运行环境",
            Some("codex-web") if has("web", true) => "本机工作数据",
            Some("codex-runtime") if has("codex-primary-runtime", true) => "开发运行环境",
            Some("codex-work")
                if has("sessions", true) && (has("skills", true) || has("plugins", true)) =>
            {
                "本机工作数据"
            }
            _ => return false,
        };
        f.protect = true;
        if code.as_deref() == Some("codex-work")
            && self.desktop_openai.is_some()
            && self.standalone_cli.is_some()
        {
            let (Some(desktop), Some(cli)) =
                (self.desktop_openai.as_ref(), self.standalone_cli.as_ref())
            else {
                return false;
            };
            let parties = Ownership::merge_links(&[desktop.id.as_str(), cli.id.as_str()]);
            let b = Ownership::shared(
                "桌面版与命令行的工作数据",
                "同时登记了桌面应用和独立 Codex CLI，公共配置与会话仅计一次。",
                &parties,
                &f.path,
            );
            f.boundary = Some(b);
            return true;
        }
        let app = self.desktop_openai.as_ref().or_else(|| {
            if code.as_deref() == Some("codex-work") {
                self.standalone_cli.as_ref()
            } else {
                None
            }
        });
        let reason = if app.is_none() {
            "当前账户的 Codex 工作目录与专用组件。没有唯一的桌面应用登记。"
        } else if self.desktop_openai.is_some() {
            "已核实 OpenAI 桌面应用的包身份和当前显示名。沿用 Codex 目录的会话、配置和扩展可能也由命令行使用。"
        } else {
            "已登记的 Codex CLI 与专用工作目录。"
        };
        let title = app
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "Codex 工作数据".to_owned());
        let owner = app
            .map(|a| a.id.clone())
            .unwrap_or_else(|| "local-app:Codex".to_owned());
        let b = identify(f, Kind::APP, &title, &owner, role, reason, None);
        f.boundary = Some(b);
        true
    }

    /// XXMI 启动器结构或 Mod+着色器文件结构（且不是工程/仓库）才认定为外置 Mod。
    pub(super) fn external_mod(&self, f: &mut FolderFacts, members: &[IndexedChild]) -> bool {
        if members.len() < 3 {
            return false;
        }
        let has = |name: &str, is_folder: bool| {
            members
                .iter()
                .any(|x| x.folder == is_folder && ci_eq(&x.name, name))
        };
        let launcher = has("XXMI_Launcher.exe", false)
            && has("XXMI Launcher Config.json", false)
            && has("Resources", true);
        let files = !launcher
            && members.len() >= 4
            && has("d3dx.ini", false)
            && has("d3d11.dll", false)
            && has("Mods", true)
            && has("ShaderFixes", true);
        if (!launcher && !files)
            || has(".git", true)
            || has(".svn", true)
            || !project_type(f, members).is_empty()
        {
            return false;
        }
        let endfield = launcher && ci_eq(f.name(), "XXMI-Endfield");
        let clean_name = Info::clean(f.name(), 256);
        let label = if endfield {
            "终末地 Mod 整合包".to_owned()
        } else if launcher {
            format!("XXMI · {clean_name}")
        } else {
            format!("{clean_name} · 外置 Mod")
        };
        let mut b = identify(
            f,
            Kind::GAME,
            &label,
            &format!("game-mod:{}", f.key),
            "外置 Mod",
            if launcher {
                "XXMI 启动程序、配置清单与资源目录同时存在，单独计量外置内容。"
            } else {
                "Mod、着色器目录与配套配置、运行组件同时存在，未指定游戏本体。"
            },
            None,
        );
        if endfield {
            b.related = self.canonical_owner(ProductCatalog::ENDFIELD);
        }
        f.boundary = Some(b);
        f.protect = true;
        true
    }
}

/// `is_manager_file` 的便捷导出（实现见 `super::util::is_manager_file`）。
pub fn is_manager_file(name: &str) -> bool {
    super::util::is_manager_file(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_old() {
        assert_eq!(MANAGER_ID, "product:Windows空间管理器-本机数据");
        assert_eq!(OPENAI_FAMILY, "OpenAI.Codex_2p2nqsd0c76g0");
        assert!(is_manager_file("space.db"));
        assert!(is_manager_file("index.db-wal"));
        assert!(super::super::markers::ADDED_SIGNALS.contains("portable.mode"));
        assert!(super::super::markers::ADDED_SIGNALS.contains("SPACELUME.EXE"));
        assert!(super::super::markers::ADDED_SIGNALS.contains("XXMI Launcher Config.json"));
    }
}
