//! 位置注入（[`ClassificationAreas`]）、已核实位置锚点注册、`touch_evidence` 与
//! `verified_companion` 规则（聊天/浏览器/驱动/开发工具等）。
//!
//! 约定：
//! - `ClassificationAreas` 从环境变量派生默认位置，也可显式传参覆盖（`windows` 供归属判定用，
//!   `temp` 已去尾随 `\`）；字段均为 `pub`，离线样本可直接覆盖为合成根目录。
//! - 证据存在性查询通过 [`crate::classify::ownership::EvidenceSource`] 注入。
//! - 精确匹配的伴随应用由本模块的自由函数登记到 `companion_apps`。

mod anchors;
mod context;
mod parent_anchors;
mod structures;

use crate::model::ci::{CiMap, ci_eq, contains_ci, ends_with_ci, starts_with_ci};
use crate::model::models::{Installed, Snapshot};
use crate::model::paths;

use super::kind::Kind;
use super::markers::{EVIDENCE_NAMES, identify};
use super::ownership::{FolderFacts, IndexedChild, LocalClassifier, Ownership};
use super::util::is_antigravity_name;

/// 已知文件夹位置（离线样本可注入同一测试根）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassificationAreas {
    pub profile: String,
    pub account: String,
    pub appdata: String,
    pub local: String,
    pub roaming: String,
    pub local_low: String,
    pub common: String,
    pub programs: String,
    /// Windows 系统目录（环境 `WINDIR`/`SystemRoot`，默认 `C:\Windows`）。
    pub windows: String,
    /// 临时目录（已去尾随 `\`；测试可覆盖）。
    pub temp: String,
}

impl Default for ClassificationAreas {
    fn default() -> Self {
        Self::from_env()
    }
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn non_empty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

impl ClassificationAreas {
    /// 从环境变量读取默认位置（不访问真实用户目录内容，只读环境字符串）。
    pub fn from_env() -> Self {
        Self::new(None, None, None)
    }

    /// 构造位置集合：`Account=文件名(Profile)`；`profile==None` 时 `Local/Roaming/AppData` 来自环境，
    /// 否则由 `profile\AppData` 组合；`LocalLow=profile\AppData\LocalLow`。
    pub fn new(profile: Option<&str>, common: Option<&str>, programs: Option<&str>) -> Self {
        let env_profile = env("USERPROFILE");
        let env_local = env("LOCALAPPDATA");
        let env_roaming = env("APPDATA");
        let env_common = env("ProgramData");
        let env_programs = env("ProgramFiles");
        let profile_str = profile
            .map(str::to_owned)
            .unwrap_or_else(|| env_profile.clone());
        let account = paths::file_name(&profile_str).to_owned();
        let (appdata, local, roaming) = match profile {
            None => {
                let appdata = paths::directory_name(&env_local).unwrap_or("").to_owned();
                (appdata, env_local.clone(), env_roaming.clone())
            }
            Some(p) => {
                let appdata = paths::combine(p, "AppData");
                let local = paths::combine(&appdata, "Local");
                let roaming = paths::combine(&appdata, "Roaming");
                (appdata, local, roaming)
            }
        };
        let local_low = paths::combine(&profile_str, "AppData\\LocalLow");
        let common_str = common.map(str::to_owned).unwrap_or(env_common);
        let programs_str = programs.map(str::to_owned).unwrap_or(env_programs);
        let windows = non_empty(env("WINDIR"))
            .or_else(|| non_empty(env("SystemRoot")))
            .unwrap_or_else(|| "C:\\Windows".to_owned());
        let temp = non_empty(env("TMP"))
            .or_else(|| non_empty(env("TEMP")))
            .or_else(|| non_empty(env_profile))
            .or_else(|| non_empty(windows.clone()))
            .unwrap_or_default();
        let temp = temp.trim_end_matches('\\').to_owned();
        Self {
            profile: profile_str,
            account,
            appdata,
            local,
            roaming,
            local_low,
            common: common_str,
            programs: programs_str,
            windows,
            temp,
        }
    }
}

fn exact_companion(
    apps: &CiMap<Installed>,
    accepts: impl Fn(&Installed) -> bool,
) -> Option<Installed> {
    let matches: Vec<&Installed> = apps
        .values()
        .filter(|a| !a.offline && !a.only_manual && accepts(a))
        .take(2)
        .collect();
    if matches.len() == 1 {
        Some(matches[0].clone())
    } else {
        None
    }
}

/// 该文件名是否属于归属边界线索；经 [`super::markers::affects_boundary`] 供增量分类使用。
pub fn touch_evidence(name: &str) -> bool {
    EVIDENCE_NAMES.contains(name)
        || super::markers::ADDED_SIGNALS.contains(name)
        || ends_with_ci(name, ".idx")
        || ends_with_ci(name, ".val")
        || starts_with_ci(name, "iconcache_")
        || starts_with_ci(name, "thumbcache_")
        || starts_with_ci(name, "Cumora ")
        || ci_eq(name, "icudtl.dat")
        || ci_eq(name, "system_core_deploy.log")
        || ci_eq(name, "server_config.ini")
        || ci_eq(name, "update-info.json")
        || ci_eq(name, "Antigravity-x64.exe")
        || ci_eq(name, "Antigravity-arm64.exe")
}

/// 登记应用类伴随目录边界并置保护位；`installed=true` 时要求存在已登记且非离线、非仅手动的应用。
fn app_boundary(
    f: &mut FolderFacts,
    companion_apps: &CiMap<Installed>,
    name: &str,
    role: &str,
    why: &str,
    installed: bool,
) -> bool {
    let app = companion_apps.get(name);
    if installed && app.map(|a| a.only_manual || a.offline).unwrap_or(true) {
        return false;
    }
    let title = app
        .map(|a| a.name.clone())
        .unwrap_or_else(|| name.to_owned());
    let owner = app
        .map(|a| a.id.clone())
        .unwrap_or_else(|| format!("local-app:{name}"));
    let b = identify(
        f,
        Kind::APP,
        &title,
        &owner,
        role,
        &format!("核实依据 · {why}"),
        None,
    );
    f.boundary = Some(b);
    f.protect = true;
    true
}

/// 登记系统数据类目录边界并置保护位。
fn system_data(f: &mut FolderFacts, title: &str, id: &str, role: &str, why: &str) -> bool {
    let b = identify(
        f,
        Kind::SYSTEM,
        title,
        &format!("system:{id}"),
        role,
        &format!("核实依据 · {why}"),
        None,
    );
    f.boundary = Some(b);
    f.protect = true;
    true
}

impl LocalClassifier {
    /// 注册已核实的位置锚点、已核实游戏以及精确匹配的伴随应用。
    pub(super) fn register_companions(&mut self, data: &Snapshot) {
        let a = self.areas.clone();
        let mut paths_to_code: Vec<(String, &'static str)> = Vec::new();
        let mut push = |base: &str, relative: &str, code: &'static str| {
            paths_to_code.push((paths::combine(base, relative), code));
        };
        push(&a.roaming, "Tencent\\xwechat", "wechat");
        push(&a.roaming, "QQEX", "qqex");
        push(&a.roaming, "QQ", "qq");
        push(&a.appdata, "ACLOS\\aclos-highlight", "highlight");
        push(&a.common, &paths::combine(&a.account, "Figma"), "figma");
        push(&a.common, "Microsoft\\Windows Defender", "defender");
        push(&a.local, "antigravity-updater", "antigravity");
        push(&a.local, "Programs\\CumoraLocal", "cumora");
        push(&a.local, "Programs", "programs");
        push(&a.programs, "NVIDIA Corporation\\Installer2", "nvidia");
        push(&a.profile, ".cache\\puppeteer", "puppeteer");
        push(&a.local, "Microsoft\\Windows\\Explorer", "explorer");
        push(&a.common, "Blackmagic Design\\DaVinci Resolve", "resolve");
        push(&a.local_low, "Hypergryph\\Endfield", "endfield");
        push(&a.local, "JetBrains", "jetbrains");
        push(&a.common, "Tencent\\WeType", "wetype-maintenance");
        push(&a.local_low, "Tencent\\WeType", "wetype");
        push(&a.local, "NVIDIA\\GLCache", "opengl");
        push(&a.local, "D3DSCache", "direct3d");
        push(&a.local, "Programs\\Python", "python");
        push(&a.local, "YHMX\\SpaceManager", "manager-store");
        push(&a.profile, ".codex", "codex-work");
        push(&a.profile, ".cache\\codex-runtimes", "codex-runtime");
        push(&a.roaming, "Codex", "codex-web");
        push(&a.local, "OpenAI\\Codex", "codex-host");
        for (path, code) in paths_to_code {
            self.verified_paths.insert(&path, code.to_owned());
        }
        self.index_openai();

        for v in &data.volumes {
            if !(v.online && v.index_error.is_none()) {
                continue;
            }
            for p in &v.breakdown {
                if p.kind == Kind::GAME
                    && p.role == "游戏本体"
                    && p.owner == format!("product:{}", p.title)
                {
                    self.verified_games.insert(&p.title);
                }
            }
        }

        let filee = exact_companion(&self.apps, |a| {
            ci_eq(&a.name, "Filee") && ci_eq(paths::file_name(&a.exe), "Filee.exe")
        });
        match filee {
            Some(app) => {
                self.companion_apps.insert("Filee", app);
            }
            None => {
                self.companion_apps.remove("Filee");
            }
        }
        let wetype = exact_companion(&self.apps, |a| {
            ci_eq(&a.name, "微信输入法") && ci_eq(paths::file_name(&a.exe), "wetype_server.exe")
        });
        match wetype {
            Some(app) => {
                self.companion_apps.insert("微信输入法", app);
            }
            None => {
                self.companion_apps.remove("微信输入法");
            }
        }
        let antigravity = exact_companion(&self.apps, |a| {
            is_antigravity_name(&a.name)
                && ci_eq(paths::file_name(&a.exe), "Antigravity.exe")
                && contains_ci(&a.publisher, "Google")
        });
        match antigravity {
            Some(app) => {
                self.companion_apps.insert("Antigravity", app);
            }
            None => {
                self.companion_apps.remove("Antigravity");
            }
        }
    }

    /// 已核实伴随目录识别。
    ///
    /// 前提：只有**已知位置锚点**下的目录、或配对文件结构（puppeteer/Unity 等）才被认；
    /// `parent.boundary` 非空时整段跳过（所以不会覆盖上层已确定的归属）。
    pub(super) fn verified_companion(
        &self,
        f: &mut FolderFacts,
        parent: Option<&FolderFacts>,
        children: &[IndexedChild],
        known: Option<&Ownership>,
    ) -> bool {
        let Some(parent) = parent else {
            return false;
        };
        let name = f.name().to_owned();
        if known.is_some() || parent.boundary.is_some() || children.is_empty() || name == ".git" {
            return false;
        }
        let parent_name = parent.name().to_owned();
        let code = self.verified_paths.get(&f.path).cloned();
        let parent_code = self.verified_paths.get(&parent.path).cloned();
        let mut ctx = context::VerifiedContext {
            f,
            parent,
            children,
            name,
            parent_name,
            code,
            parent_code,
        };
        if let Some(result) = anchors::check_anchor_rules(self, &mut ctx) {
            return result;
        }
        if let Some(result) = parent_anchors::check_parent_anchor_rules(self, &mut ctx) {
            return result;
        }
        structures::check_structure_rules(self, &mut ctx).unwrap_or(false)
    }
}
