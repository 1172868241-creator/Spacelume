//! 应用伴随数据的目录结构识别
//! （聊天资料/浏览器资料/驱动缓存/开发运行环境/NVIDIA/Office/微信/QQ 音乐等）。
//!
//! 约定：
//! - `is_private_data(path)` 依赖 `shader_data(path)` 的**纯路径判断**
//!   （着色器/图形缓存目录名或 `.dxvk-cache` 后缀）。
//! - 位置常量使用注入的 [`ClassificationAreas`]（默认从环境变量取；
//!   离线样本可显式提供同一测试根内的目录）。
//! - 多条件里共享的子串匹配（`within(path, area)`）不区分大小写。

use crate::model::ci::{CiMap, ci_eq, contains_ci, ends_with_ci, starts_with_ci};
use crate::model::models::Installed;

use super::kind::Kind;
use super::markers::identify;
use super::ownership::{FolderFacts, IndexedChild, LocalClassifier, Ownership};

mod appdata_links;
mod rules;

pub(super) use appdata_links::AppDataLinks;

use rules::{CompanionAction, CompanionFacts, RULES};

/// 按标准产品名唯一匹配伴随应用的名称表（标准键 → 可接受的显示名）。
const COMPANION_FINDS: &[(&str, &[&str])] = &[
    ("微信", &["微信", "WeChat", "Weixin"]),
    ("QQ", &["QQ", "腾讯QQ", "腾讯 QQ"]),
    ("WorkBuddy", &["WorkBuddy", "腾讯 WorkBuddy"]),
    ("DeepSeek Harness", &["DeepSeek Harness"]),
    ("Node.js", &["Node.js", "NodeJS"]),
    ("Blender", &["Blender"]),
    (
        "PyCharm",
        &[
            "PyCharm",
            "PyCharm Community Edition",
            "PyCharm Professional",
        ],
    ),
    ("豆包工作", &["豆包工作", "DoubaoWork"]),
    ("粉笔", &["粉笔", "粉笔课堂"]),
    (
        "米哈游启动器",
        &["米哈游启动器", "miHoYo Launcher", "HoYoPlay"],
    ),
    ("Google Chrome", &["Google Chrome"]),
    ("Microsoft Edge", &["Microsoft Edge"]),
    ("Figma", &["Figma"]),
    ("WhaleChat", &["WhaleChat", "Nearnook"]),
    ("Antigravity", &["Antigravity", "Google Antigravity"]),
    ("WeGame", &["WeGame", "腾讯WeGame"]),
];

/// 按显示名前缀唯一匹配伴随应用的前缀表。
const COMPANION_VERSIONED: &[(&str, &str)] = &[
    ("NVIDIA App", "NVIDIA App "),
    ("NVIDIA 图形驱动程序", "NVIDIA 图形驱动程序 "),
    ("PyCharm", "PyCharm "),
    ("WPS Office", "WPS Office ("),
];

/// 着色器/图形缓存目录名。
const SHADER_FOLDERS: &[&str] = &[
    "shadercache",
    "shader cache",
    "shadercaches",
    "shaderscache",
    "dxcache",
    "glcache",
    "d3dscache",
    "computecache",
    "optixcache",
    "gpucache",
    "vulkancache",
    "dxcachestorage",
    "dawnwebgpucache",
    "dawngraphitecache",
    "shader-cache",
    "shader_cache",
    "grshadercache",
    "d3dshadercache",
    "nvidiaglcache",
];

/// 路径任一段（按 `\` 拆）是着色器/图形缓存目录名，或以 `.dxvk-cache` 结尾。
pub(crate) fn shader_data(path: &str) -> bool {
    !path.is_empty()
        && (path
            .split('\\')
            .any(|part| SHADER_FOLDERS.iter().any(|f| ci_eq(part, f)))
            || ends_with_ci(path, ".dxvk-cache"))
}

/// 隐私敏感数据目录（只读保护判断用）。
pub fn is_private_data(path: &str) -> bool {
    if shader_data(path) {
        return true;
    }
    const FOLDERS: &[&str] = &[
        "xwechat",
        "QQ",
        "QQEX",
        "WeType",
        "aclos-highlight",
        "LocalHistory",
        "sdkdata",
        "Endfield",
        "WindowsApps",
        "xwechat_files",
        "Tencent Files",
        "WeChat Files",
        ".codex",
        ".workbuddy",
        ".dsh",
        ".ssh",
        ".gnupg",
        ".aws",
        ".azure",
        "User Data",
        ".gemini",
        ".config",
        ".kube",
        "Credentials",
        "Login Data",
        "Vault",
    ];
    path.split('\\')
        .any(|part| FOLDERS.iter().any(|f| ci_eq(part, f)))
}

fn unique_exact(apps: &CiMap<Installed>, names: &[&str]) -> Option<Installed> {
    let hits: Vec<&Installed> = apps
        .values()
        .filter(|a| !a.offline && names.iter().any(|n| ci_eq(&a.name, n)))
        .take(2)
        .collect();
    if hits.len() == 1 {
        Some(hits[0].clone())
    } else {
        None
    }
}

fn unique_versioned(apps: &CiMap<Installed>, prefix: &str) -> Option<Installed> {
    let hits: Vec<&Installed> = apps
        .values()
        .filter(|x| !x.offline && starts_with_ci(&x.name, prefix))
        .take(2)
        .collect();
    if hits.len() == 1 {
        Some(hits[0].clone())
    } else {
        None
    }
}

/// 解析华硕奥创主应用：显示名精确为 `Armoury Crate`，且 id 或 package_family 含
/// `ArmouryCrate` 的唯一非离线应用；同名子包（如 `ASUSAmbientHAL64_...`）不参与。
fn armoury_crate_target(apps: &CiMap<Installed>) -> Option<Installed> {
    let hits: Vec<&Installed> = apps
        .values()
        .filter(|a| {
            !a.offline
                && ci_eq(&a.name, "Armoury Crate")
                && (contains_ci(&a.id, "ArmouryCrate")
                    || contains_ci(&a.package_family, "ArmouryCrate"))
        })
        .take(2)
        .collect();
    if let [app] = hits.as_slice() {
        return Some((*app).clone());
    }
    unique_exact(apps, &["ASUS Framework Service"])
}

impl LocalClassifier {
    /// 在离线应用被排除后按名称唯一匹配
    /// 伴随应用；`resolve`/`qq` 直接登记。
    pub(super) fn index_companions(&mut self) {
        for (id, names) in COMPANION_FINDS {
            if let Some(app) = unique_exact(&self.apps, names) {
                self.companion_apps.insert(id, app);
            }
        }
        for (label, prefix) in COMPANION_VERSIONED {
            if let Some(app) = unique_versioned(&self.apps, prefix) {
                self.companion_apps.insert(label, app);
            }
        }
        if let Some(resolve) = self.resolve.clone() {
            self.companion_apps.insert("DaVinci Resolve", resolve);
        }
        if let Some(qq) = self.qq.clone() {
            self.companion_apps.insert("QQ音乐", qq);
        }
        if let Some(armoury) = armoury_crate_target(&self.apps) {
            self.companion_apps.insert("Armoury Crate", armoury);
        }
        if let Some(rockstar) = unique_exact(&self.apps, &["Rockstar Games Launcher"]) {
            self.companion_apps
                .insert("Rockstar Games Launcher", rockstar);
        }
        if let Some(ea) = unique_exact(&self.apps, &["EA app"]) {
            self.companion_apps.insert("EA app", ea);
        }
        if let Some(uu) = unique_exact(&self.apps, &["UU加速器"]) {
            self.companion_apps.insert("UU加速器", uu);
        }
        if let Some(hikari) = unique_exact(&self.apps, &["HIKARI FIELD CLIENT"]) {
            self.companion_apps.insert("HIKARI FIELD CLIENT", hikari);
        }
    }

    /// 构建通用 AppData 应用数据别名索引（`register_companions` 之后调用，锚点已登记）。
    pub(super) fn index_appdata_links(&mut self) {
        appdata_links::index(self);
    }

    /// 通用 AppData 应用数据目录归属（`docs/scope.md` §4.16）；由 `detect_platform_stage`
    /// 在全部专用/伴随/产品/已核实规则之后调用。
    pub(super) fn link_appdata(
        &self,
        f: &mut FolderFacts,
        parent: &FolderFacts,
        rows: &[IndexedChild],
        known: Option<&Ownership>,
        upper: Option<&Ownership>,
    ) -> bool {
        appdata_links::try_link(self, f, parent, rows, known, upper)
    }

    /// 将当前目录登记为某产品的伴随目录（始终置保护位）。若上层是应用但 Owner 不同
    /// （或未登记产品）→ 不认；`require_installed` 为真且未找到对应已登记产品时也不认。
    fn link_companion(
        &self,
        f: &mut FolderFacts,
        above: Option<&Ownership>,
        product: &str,
        role: &str,
        evidence: &str,
        require_installed: bool,
    ) -> bool {
        let app = self.companion_apps.get(product);
        if require_installed && app.is_none() {
            return false;
        }
        let fallback_owner = format!("local-app:{product}");
        let owner = app
            .map(|a| a.id.clone())
            .unwrap_or_else(|| fallback_owner.clone());
        if let Some(a) = above
            && a.category == Kind::APP
            && a.owner != owner
        {
            return false;
        }
        let title = app
            .map(|a| a.name.clone())
            .unwrap_or_else(|| product.to_owned());
        let b = identify(f, Kind::APP, &title, &owner, role, evidence, None);
        f.boundary = Some(b);
        f.protect = true;
        true
    }

    /// 将当前目录登记为某产品的游戏库/游戏本体（`Kind::GAME`，始终置保护位）。
    /// 与 [`Self::link_companion`] 相同：上层是其它应用边界时不抢归，`require_installed`
    /// 为真且未找到已登记产品时不认；未安装时 owner 退回 `local-game:{product}`。
    fn link_game(
        &self,
        f: &mut FolderFacts,
        above: Option<&Ownership>,
        product: &str,
        role: &str,
        evidence: &str,
        require_installed: bool,
    ) -> bool {
        let app = self.companion_apps.get(product);
        if require_installed && app.is_none() {
            return false;
        }
        let owner = app
            .map(|a| a.id.clone())
            .unwrap_or_else(|| format!("local-game:{product}"));
        if let Some(a) = above
            && a.category == Kind::APP
            && a.owner != owner
        {
            return false;
        }
        let title = app
            .map(|a| a.name.clone())
            .unwrap_or_else(|| product.to_owned());
        let b = identify(f, Kind::GAME, &title, &owner, role, evidence, None);
        f.boundary = Some(b);
        f.protect = true;
        true
    }

    /// 应用伴随数据的目录结构识别。只依据目录结构、专用程序和已安装产品匹配；聊天库、模型、
    /// 离线媒体不进入清理规则（只读保护）。
    ///
    /// 目录结构规则表见 `rules::RULES`（子模块 `companion_data/rules.rs`）：逐条判定，
    /// 命中即执行对应动作并返回结果。
    pub(super) fn companion(
        &self,
        f: &mut FolderFacts,
        parent: &FolderFacts,
        rows: &[IndexedChild],
        known: Option<&Ownership>,
    ) -> bool {
        let above = parent.boundary.as_ref();
        if known.is_some()
            || matches!(
                above.map(|a| a.category.as_str()),
                Some(Kind::SHARED) | Some(Kind::SYSTEM) | Some(Kind::GAME) | Some(Kind::PROJECT)
            )
            || above.map(|a| a.reason.starts_with("人工")).unwrap_or(false)
        {
            return false;
        }
        let path = f.path.clone();
        let name = f.name().to_owned();
        let ancestor = parent.name().to_owned();
        if let Some(result) = companion_app_child_role(f, above, &name) {
            return result;
        }
        let facts = CompanionFacts::new(&name, &ancestor, &parent.path, &path, rows, &self.areas);
        for rule in RULES {
            let Some(action) = rule(&facts) else {
                continue;
            };
            return self.apply_companion_action(f, above, &name, action);
        }
        false
    }

    /// 执行 [`rules::CompanionAction`]：`Link` 转调 [`Self::link_companion`]（`protect` 恒为 `true`）；
    /// 三条特殊规则直接 `identify` 并改 `f`。
    /// 入参：`f` 当前目录事实、`above` 父目录边界、`name` 当前目录名、`action` 规则表命中的动作。
    fn apply_companion_action(
        &self,
        f: &mut FolderFacts,
        above: Option<&Ownership>,
        name: &str,
        action: CompanionAction,
    ) -> bool {
        match action {
            CompanionAction::Link {
                product,
                role,
                evidence,
                require_installed,
            } => self.link_companion(f, above, product, role, evidence, require_installed),
            CompanionAction::Game {
                product,
                role,
                evidence,
                require_installed,
            } => self.link_game(f, above, product, role, evidence, require_installed),
            CompanionAction::Temp => {
                let b = identify(
                    f,
                    Kind::SYSTEM,
                    "当前账户临时目录",
                    "system:temp",
                    "临时目录（仅计量）",
                    "当前账户标准临时目录，含运行中资料，不能按分类直接清理",
                    None,
                );
                f.boundary = Some(b);
                f.protect = true;
                true
            }
            CompanionAction::PackageCache => {
                let b = identify(
                    f,
                    Kind::SYSTEM,
                    "Windows 安装程序缓存",
                    "system:package-cache",
                    "安装维护组件",
                    "系统安装维护位置，只读保护",
                    None,
                );
                f.boundary = Some(b);
                f.protect = true;
                true
            }
            CompanionAction::WorkbuddyWorkspace => {
                let app = self.companion_apps.get("WorkBuddy");
                let b = identify(
                    f,
                    Kind::PROJECT,
                    name,
                    &format!("project:{}", f.key),
                    "工作区资料",
                    "WorkBuddy 工作区及专用标记，保留独立工程和交付物",
                    app,
                );
                f.boundary = Some(b);
                true
            }
        }
    }
}

/// 父目录已归属应用（`Kind::APP`）时的子目录角色判定（保持分支顺序与忽略大小写的名称匹配）。
/// 入参：`f` 当前目录事实、`above` 父目录边界、`name` 当前目录名。
/// 返回 `Some(true/false)` 表示该分支已命中并直接作为 `companion` 的结果；`None` 表示父目录
/// 不是已归属应用，继续走 [`rules::RULES`] 的目录结构规则。
fn companion_app_child_role(
    f: &mut FolderFacts,
    above: Option<&Ownership>,
    name: &str,
) -> Option<bool> {
    let a = above.filter(|a| a.category == Kind::APP)?;
    let is = |value: &str| ci_eq(name, value);
    if matches!(
        a.role.as_str(),
        "聊天与用户资料" | "消息数据库" | "聊天附件" | "聊天缓存（只读）"
    ) {
        if is("msg") || is("file") || is("FileRecv") || is("resource") {
            let b = a.as_role("聊天附件", None, None);
            f.boundary = Some(b);
        } else if is("db_storage") || is("db") {
            let b = a.as_role("消息数据库", None, None);
            f.boundary = Some(b);
        } else if is("cache") {
            let b = a.as_role("聊天缓存（只读）", None, None);
            f.boundary = Some(b);
        }
        return Some(true);
    }
    if matches!(
        a.role.as_str(),
        "本机工作数据" | "会话与用户资料" | "模型资源" | "扩展组件" | "依赖包存储" | "开发运行环境"
    ) {
        if is("sessions") || is("profiles") {
            let b = a.as_role("会话与用户资料", None, None);
            f.boundary = Some(b);
        } else if is("skills") || is("plugins") || is("extensions") {
            let b = a.as_role("扩展组件", None, None);
            f.boundary = Some(b);
        } else if is("cache") || is("caches") {
            let b = a.as_role("应用缓存（只读）", None, None);
            f.boundary = Some(b);
        } else if is("models") || ends_with_ci(name, "-models") {
            let b = a.as_role("模型资源", None, None);
            f.boundary = Some(b);
        }
        return Some(true);
    }
    Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shader_and_private_data_paths() {
        assert!(!shader_data(""));
        assert!(shader_data("C:\\Users\\u\\AppData\\Local\\NVIDIA\\DXCache"));
        assert!(shader_data("C:\\x\\GPUCache\\data_0"));
        assert!(shader_data("C:\\x\\Y\\shader-cache"));
        assert!(shader_data("C:\\x\\game.dxvk-cache"));
        assert!(shader_data("C:\\x\\GAME.DXVK-CACHE"));
        assert!(!shader_data("C:\\x\\GPUCache2"));
        assert!(!shader_data("C:\\x\\cache"));

        assert!(is_private_data(
            "C:\\Users\\u\\Documents\\xwechat_files\\wxid\\msg"
        ));
        assert!(is_private_data("D:\\QQ"));
        assert!(is_private_data("C:\\Users\\u\\.dsh\\profiles"));
        assert!(is_private_data(
            "C:\\Users\\u\\AppData\\Local\\Google\\Chrome\\User Data\\x"
        ));
        assert!(is_private_data("C:\\x\\Login Data"));
        // 着色器缓存也算只读保护
        assert!(is_private_data("C:\\x\\DXCache\\a.bin"));
        assert!(!is_private_data("C:\\Users\\u\\Documents\\report.pdf"));
        assert!(!is_private_data("C:\\x\\QQMusicCache\\a.cache"));
        assert!(!is_private_data(""));
    }

    #[test]
    fn companion_app_index_tables_match_old() {
        // 标准伴随应用名称表（数量与关键项）
        assert_eq!(COMPANION_FINDS.len(), 16);
        assert!(COMPANION_FINDS.iter().any(|(id, names)| *id == "微信"
            && names.contains(&"WeChat")
            && names.contains(&"Weixin")));
        assert!(COMPANION_FINDS
            .iter()
            .any(|(id, names)| *id == "DeepSeek Harness" && names.contains(&"DeepSeek Harness")));
        assert!(
            COMPANION_FINDS
                .iter()
                .any(|(id, names)| *id == "QQ" && names.contains(&"腾讯 QQ"))
        );
        assert!(COMPANION_FINDS.iter().any(|(id, _)| *id == "WeGame"));
        assert_eq!(COMPANION_VERSIONED.len(), 4);
        assert_eq!(COMPANION_VERSIONED[0], ("NVIDIA App", "NVIDIA App "));
        assert_eq!(COMPANION_VERSIONED[1].0, "NVIDIA 图形驱动程序");
        assert_eq!(COMPANION_VERSIONED[2], ("PyCharm", "PyCharm "));
        assert_eq!(COMPANION_VERSIONED[3], ("WPS Office", "WPS Office ("));
        assert_eq!(SHADER_FOLDERS.len(), 19);
    }
}
