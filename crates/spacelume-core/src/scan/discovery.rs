//! 应用发现：识别来源合并（Steam 本地清单、注册表卸载项、当前用户 AppData `Packages`
//! 商店应用、应用已知目录（`known_folders`）、手动偏好位置）。
//!
//! # 范围与边界（`docs/scope.md` §4.5）
//! - **不做 `.lnk`/开始菜单快捷方式**。
//! - `Installed.IconPath`/`IconNumber`（图标/缩略图）在 M2 模型已裁掉；本模块不读取图标展示
//!   字段（`Exe` 取 `executable(DisplayIcon)` 或 App Paths 补全值）。
//! - `user_packages` 不读取 Logo / Publisher / Version（见下）。
//! - 不记录历史趋势（`SpaceHistory` 不在范围内）。
//!
//! # 实现说明
//! - 环境路径（`LOCALAPPDATA`/`APPDATA`/`USERPROFILE`/`WINDIR`/`ProgramFiles`/`ProgramData` 等）
//!   由 [`DiscoveryEnv`] 注入，真实环境由 [`DiscoveryEnv::from_environment`] 读环境变量拼出；
//!   用环境变量近似 KnownFolder API 的已重定向路径（通常相同）。`downloads` 取
//!   `%USERPROFILE%\Downloads`（`win/` 暂无 `SHGetKnownFolderPath(FOLDERID_Downloads)` 的安全
//!   封装，使用此回退）。
//! - 临时目录由 [`DiscoveryEnv::temp`] 承载：真实环境 `std::env::temp_dir()`（等价
//!   `%TEMP%`/`%TMP%`），测试注入合成路径。
//! - 环境变量展开（用于 `InstallLocation`、`DisplayIcon`、`UninstallString`、App Paths 默认值）：
//!   由 [`DiscoveryEnv::env_vars`] 注入环境表（测试）或读真实进程环境（`env_vars: None`）；
//!   对 `%NAME%` 大小写不敏感，未定义变量保留原文。
//! - 注册表：Uninstall 与 App Paths 读取由 `win/registry.rs` 的只读快照 [`RegistrySnapshot`]
//!   承担（真实环境未注入时由 [`crate::win::read_registry_snapshot`] 只读枚举 HKCU/HKLM × 64/32
//!   的 Uninstall 与 App Paths 并读取所需值）；[`DiscoveryEnv::registry`] 为 `Some` 时完全不读
//!   真实注册表/MSI，改用注入的条目、不可访问/跳过计数与 MSI `InstallLocation` 表。读取健壮性
//!   （64 KiB 值上限、畸形/超限值跳过、枚举名字缓冲处理 `ERROR_MORE_DATA`、`REG_EXPAND_SZ`
//!   值不展开环境变量）见 `win/registry.rs` 模块头。
//! - 文件版本信息（用于 `matches_exe` 与 App Paths 索引）：由 [`DiscoveryEnv::file_version`]
//!   注入（路径 → `ProductName`/`FileDescription`，大小写不敏感查表）；真实环境（`None`）调用
//!   `win/file_version.rs` 的只读版本资源读取。注入时绝不读真实版本资源。
//! - App Paths 索引读取文件版本失败时返回空版本信息、不抛异常（空字符串会被 `simplify` 长度
//!   规则过滤，不产生额外索引项），已写入的 exe 主名索引不受影响。
//! - 图标展示字段不在范围内：图标/资源索引只服务已裁掉的 `IconPath`/`IconNumber`，不影响
//!   `Exe`/目录/身份；合并应用时也不迁移 `IconPath`/`IconNumber`。其余过滤、身份、证据、
//!   估算大小规则见 `registry.rs`。
//! - Steam 安装路径候选：读取 HKCU/HKLM × 32/64 的 `SOFTWARE\Valve\Steam`
//!   `SteamPath`/`InstallPath`；由 [`crate::win::steam_registry_candidates`] 只读读取原始候选
//!   （`REG_SZ`/`REG_EXPAND_SZ` 均不展开环境变量，错误/非字符串/空值静默跳过），真实环境
//!   [`DiscoveryEnv::from_environment`] 填入 `steam_registry_candidates`，[`steam_roots`] 再交给
//!   `Steam::install_roots` 做规范化、本机盘过滤、去重与默认路径补充。注入
//!   `steam_roots: Some(...)` 时直接用注入值，完全不读注册表、不走 `install_roots`。
//!   候选顺序固定为 HKCU 32 → HKCU 64 → HKLM 32 → HKLM 64（不依赖无序集合的枚举顺序）。
//! - `user_packages` 使用 M1 `PackageCatalog::current`（WinRT `PackageManager` 的安全封装）：
//!   只返回安装位置父目录为 `WindowsApps` 的 Main/Framework/Resource 包，因此安装位置在
//!   `WindowsApps` 之外的商店包不进入发现结果；`Installed.publisher`/`version` 留空
//!   （`RegisteredPackage` 不提供这两项）。
//! - 应用集合用**保序**的 `AppMap` 索引（保持插入顺序，便于结果确定）；最终 `apps` 仍按名称
//!   大小写不敏感稳定排序。`Steam::read` 使用只读实现。
//! - 重复 Id 保留首个（`previous` 快照按 Id 取首个，`online_by_root` 同根保留首个）。
//! - `simplify` 按 Unicode 标量 `is_alphanumeric` 过滤再 `to_lowercase`（对增补平面/极少数
//!   扩展大小写字符与 UTF-16 单元处理略有差异；常见软件名、路径、版本信息一致）。
//! - `is_version_component`（`candidate_directory` 跳过版本号目录）按 2–4 段非负整数语义
//!   （`1.2`/`1.2.3`/`1.2.3.4` 为版本目录；`1`/`v1.2`/`1.2.3.4.5` 不是）。
//! - 取消：`win/registry.rs` 在每个注册表组/子键前检查 [`CancelToken`]，[`registry_apps`] 入口也检查
//!   一次；取消错误一律向上返回，不吞。
//! - warnings 逐组追加 `部分应用登记项不可访问`（不去重；App Paths 的在外层 `registered_paths`
//!   期间先追加，Uninstall 的随后），最后追加一次 `有 N 条应用记录无法读取`（仅 `N > 0`）；不写
//!   具体键名/路径/用户名。

use std::sync::LazyLock;

use crate::classify::steam::Steam;
use crate::error::Result;
use crate::model::cancel::OperationCancelled;
use crate::model::ci::{CiMap, CiSet, ci_cmp, ci_eq, starts_with_ci};
use crate::model::models::{Info, Installed, Preference, ProgressInfo, RootInfo, Snapshot, Volume};
use crate::model::paths;
use crate::win::ntfs;
use crate::win::{
    CancelToken, FileVersionInfo, PackageCatalog, RegistrySnapshot, is_cancelled_error,
};

use super::tree_reader::volume_from_info;

/// 可注入的发现环境（真实环境用 [`DiscoveryEnv::from_environment`]；测试注入合成目录）。
#[derive(Clone, Debug)]
pub struct DiscoveryEnv {
    /// 当前用户本地应用数据目录（`%LOCALAPPDATA%`）。
    pub local: String,
    /// 当前用户漫游应用数据目录（`%APPDATA%`）。
    pub roaming: String,
    /// 当前用户主目录（`%USERPROFILE%`）。
    pub profile: String,
    /// Windows 目录（`%WINDIR%`，缺省取 `%SystemRoot%`）。
    pub windows: String,
    /// 64 位程序目录（`%ProgramFiles%`）。
    pub program_files: String,
    /// 32 位程序目录（`%ProgramFiles(x86)%`）。
    pub program_files_x86: String,
    /// 公共程序数据目录（`%ProgramData%`）。
    pub common: String,
    /// 当前用户程序目录（`Local\\Programs`）。
    pub programs: String,
    /// 下载目录（`Profile\\Downloads`）。
    pub downloads: String,
    /// 系统目录（`Windows\\System32`）。
    pub system_directory: String,
    /// 受保护/通用目录（`reasonable_root` 排除）。
    pub general: Vec<String>,
    /// 临时目录（`candidate_directory` 排除推断时使用）。
    /// 真实环境由 `std::env::temp_dir()` 取得；测试注入合成路径。
    pub temp: String,
    /// 注册表快照（Uninstall 条目 + App Paths 条目 + 不可访问/跳过计数 + 注入用 MSI `InstallLocation` 表）。
    /// `Some` 时完全不读真实注册表/MSI（测试注入）；`None` 时真实只读读取（`from_environment`）。
    pub registry: Option<RegistrySnapshot>,
    /// 可执行文件版本信息表（路径 → `ProductName`/`FileDescription`，大小写不敏感查表）。
    /// `Some` 时完全不读真实版本资源（测试注入）；`None` 时真实只读读取（`from_environment`）。
    pub file_version: Option<CiMap<FileVersionInfo>>,
    /// 环境变量表（`%NAME%` 展开用，大小写不敏感）。`Some` 时用注入表（测试）；
    /// `None` 时读真实进程环境（`from_environment`）。
    pub env_vars: Option<CiMap<String>>,
    /// Steam 注册表候选原始值（`SteamPath`/`InstallPath`，HKCU/HKLM × 32/64 视图）。
    /// 真实环境由 [`Self::from_environment`] 调 `win::steam_registry_candidates` 只读读取；
    /// 测试可注入合成值。
    pub steam_registry_candidates: Vec<String>,
    /// `Some` 时直接作为 Steam 基线路径（跳过 `Steam::install_roots` 与默认路径；测试注入用）。
    pub steam_roots: Option<Vec<String>>,
    /// `Some` 时用注入的包目录代替 WinRT `PackageCatalog::current`（测试用）。
    pub packages: Option<PackageCatalog>,
    /// `Some` 时用注入的卷列表代替 `win::ntfs::drives()`（测试用）。
    pub drives: Option<Vec<Volume>>,
}

impl DiscoveryEnv {
    /// 真实环境路径全部取自环境变量并由本结构承载（不访问真实用户文件）；
    /// `steam_registry_candidates` 由 `win::steam_registry_candidates` 只读读取（HKCU/HKLM × 32/64 视图）。
    pub fn from_environment() -> Self {
        let var = |key: &str| std::env::var(key).unwrap_or_default();
        let local = var("LOCALAPPDATA");
        let roaming = var("APPDATA");
        let profile = var("USERPROFILE");
        let windows = {
            let windir = var("WINDIR");
            if windir.is_empty() {
                var("SystemRoot")
            } else {
                windir
            }
        };
        let program_files = var("ProgramFiles");
        let program_files_x86 = var("ProgramFiles(x86)");
        let common = var("ProgramData");
        let programs = paths::combine(&local, "Programs");
        let downloads = paths::combine(&profile, "Downloads");
        let system_directory = paths::combine(&windows, "System32");
        let temp = std::env::temp_dir().to_string_lossy().into_owned();
        let general = vec![
            local.clone(),
            roaming.clone(),
            profile.clone(),
            windows.clone(),
            program_files.clone(),
            program_files_x86.clone(),
            common.clone(),
            programs.clone(),
            paths::directory_name(&local).unwrap_or("").to_owned(),
            paths::directory_name(&profile).unwrap_or("").to_owned(),
            system_directory.clone(),
            paths::combine(&profile, "Documents"),
            paths::combine(&profile, "Desktop"),
            paths::combine(&profile, "Pictures"),
            paths::combine(&profile, "Downloads"),
            downloads.clone(),
            paths::combine(&program_files, "Common Files"),
            paths::combine(&program_files_x86, "Common Files"),
            paths::combine(&program_files, "WindowsApps"),
        ];
        Self {
            local,
            roaming,
            profile,
            windows,
            program_files,
            program_files_x86,
            common,
            programs,
            downloads,
            system_directory,
            general,
            temp,
            registry: None,
            file_version: None,
            env_vars: None,
            steam_registry_candidates: crate::win::steam_registry_candidates(),
            steam_roots: None,
            packages: None,
            drives: None,
        }
    }

    /// 当前卷列表（真实环境 `win::ntfs::drives()`；测试注入用 `drives`）。
    pub fn drives(&self) -> Vec<Volume> {
        match &self.drives {
            Some(list) => list.clone(),
            None => ntfs::drives().iter().map(volume_from_info).collect(),
        }
    }

    /// `Windows\SystemApps`。
    fn system_apps(&self) -> String {
        paths::combine(&self.windows, "SystemApps")
    }

    /// `Local\Packages\<family>`。
    fn package_folder(&self, family: &str) -> String {
        paths::combine(&paths::combine(&self.local, "Packages"), family)
    }
}

/// 通用目录名（`reasonable_root` 拒绝）。
fn generic_folders() -> &'static CiSet {
    static SET: LazyLock<CiSet> = LazyLock::new(|| {
        CiSet::from_slice(&[
            "Windows",
            "Program Files",
            "Program Files (x86)",
            "ProgramData",
            "Users",
            "AppData",
            "Local",
            "Roaming",
            "Common Files",
            "WindowsApps",
            "Packages",
            "System32",
            "SysWOW64",
            "$Recycle.Bin",
            "System Volume Information",
            "Temp",
            "TMP",
            "Programs",
            "apps",
            "app",
            "application",
            "applications",
            "tools",
            "games",
            "data",
            "download",
            "downloads",
            "movies",
            "pictures",
            "documents",
            "music",
            "desktop",
            "public",
            "软件",
            "工具",
            "游戏",
            "应用",
            "程序",
            "下载",
            "下载目录",
            "文档",
            "桌面",
            "工作",
            "资料",
            "电脑软件",
            "常用软件",
            "电脑游戏",
            "我的游戏",
            "软件安装",
            "工作目录",
            "Program",
            "Software",
            "SteamLibrary",
            "steamapps",
            "common",
            "Libraries",
        ])
    });
    &SET
}

pub(super) fn generic_name(name: &str) -> bool {
    !name.is_empty() && generic_folders().contains(name)
}

/// 可作为应用根的路径。
pub(super) fn reasonable_root(env: &DiscoveryEnv, path: &str) -> bool {
    if !paths::is_drive_path(path)
        || path.chars().count() <= 3
        || !ntfs::local_drive(path)
        || env.general.iter().any(|s| paths::same(path, s))
        || paths::inside(path, &env.windows)
    {
        return false;
    }
    if generic_name(paths::file_name(path)) {
        return false;
    }
    let root = paths::root_of(path);
    !paths::inside(path, &paths::combine(&root, "$Recycle.Bin"))
        && !paths::inside(path, &paths::combine(&root, "System Volume Information"))
}

/// 路径是否存在且为目录（调用方通常已做 `safe_parents`）。
fn dir_exists(path: &str) -> bool {
    std::fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
}

/// Steam 安装根候选的选择。
///
/// - `env.steam_roots` 为 `Some` 时直接用注入值（测试注入，不读注册表、不走 `install_roots`）。
/// - 否则把 `env.steam_registry_candidates`（真实环境由 [`DiscoveryEnv::from_environment`] 经
///   `win::steam_registry_candidates` 只读读取 HKCU/HKLM × 32/64 视图的 `SteamPath`/`InstallPath`）
///   交给 `Steam::install_roots` 规范化、过滤本机盘、去重并补默认路径。
pub fn steam_roots(env: &DiscoveryEnv) -> Vec<String> {
    if let Some(roots) = &env.steam_roots {
        return roots.clone();
    }
    Steam::install_roots(&env.steam_registry_candidates)
}

/// 背景类组件判定：名称命中运行库/驱动/更新/语言包等关键词时返回 `true`。
pub(super) fn background(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "redistributable",
        "runtime",
        "driver",
        "service pack",
        "webview2",
        "shared framework",
        "targeting pack",
        "sdk ",
        "hosting bundle",
        "update for",
        "update health",
        "visual c++",
        "hotfix",
        "helper",
        "elevation service",
        "synchronization",
        "onedrive",
        "sync client",
        "驱动",
        "运行库",
        "语言包",
        "更新程序",
        "同步助手",
        "服务组件",
    ]
    .iter()
    .any(|s| n.contains(s))
}

mod registry;

use registry::registry_apps;

/// 当前用户的商店应用（AppData `Packages`）：使用 M1 `PackageCatalog`
/// （缺 publisher/version/logo；只含 `WindowsApps` 下的包）。
fn user_packages(
    env: &DiscoveryEnv,
    token: &CancelToken,
    warnings: &mut Vec<String>,
) -> Result<Vec<Installed>> {
    let catalog = match &env.packages {
        Some(catalog) => catalog.clone(),
        None => PackageCatalog::current(token, None)?,
    };
    let mut result: Vec<Installed> = Vec::new();
    let system_apps = env.system_apps();
    for p in &catalog.entries {
        token.check()?;
        // 只处理应用包；框架/资源/捆绑包角色跳过。
        if p.role != "应用包" {
            continue;
        }
        let family = p.family.as_str();
        if family.trim().is_empty() {
            continue;
        }
        let location = ntfs::normalize(&p.location);
        if ntfs::inside(&location, &system_apps) {
            continue;
        }
        let mut name = p.title.clone();
        if name.is_empty() || starts_with_ci(&name, "ms-resource:") {
            name = if p.full_name.is_empty() {
                family.to_owned()
            } else {
                p.full_name.clone()
            };
        }
        let id = format!("msix:{family}");
        let mut item = Installed {
            id: id.clone(),
            name: name.clone(),
            kind: "商店应用".to_owned(),
            source: "当前用户应用包".to_owned(),
            package_family: family.to_owned(),
            keys: vec![id],
            background: background(&name),
            ..Installed::default()
        };
        if reasonable_root(env, &location) {
            item.roots.push(RootInfo {
                path: location,
                source: "系统包安装目录".to_owned(),
                ..RootInfo::default()
            });
        }
        let folder = env.package_folder(family);
        if ntfs::safe_parents(&folder, false).is_ok() && dir_exists(&folder) {
            item.roots.push(RootInfo {
                path: folder,
                role: "应用数据".to_owned(),
                source: "当前用户包族标识".to_owned(),
                ..RootInfo::default()
            });
        }
        if item.roots.is_empty() {
            item.note = "系统包未提供可访问位置".to_owned();
        }
        result.push(item);
    }
    if catalog.unavailable != 0 {
        warnings.push(format!("有 {} 个应用包未能完整读取", catalog.unavailable));
    }
    Ok(result)
}

fn guess_root(app: &mut Installed, env: &DiscoveryEnv, location: &str, role: &str) {
    if reasonable_root(env, location)
        && ntfs::safe_parents(location, false).is_ok()
        && dir_exists(location)
        && !app.roots.iter().any(|x| paths::same(&x.path, location))
    {
        app.roots.push(RootInfo {
            path: location.to_owned(),
            role: role.to_owned(),
            source: "本机目录与应用身份匹配（推断）".to_owned(),
            ..RootInfo::default()
        });
    }
}

fn cache_at(app: &mut Installed, location: &str) {
    if ntfs::safe_parents(location, false).is_ok()
        && dir_exists(location)
        && !app.roots.iter().any(|r| paths::same(location, &r.path))
    {
        app.roots.push(RootInfo {
            path: location.to_owned(),
            role: "缓存（只读）".to_owned(),
            source: "已识别的应用缓存目录，仅计量，不直接回收".to_owned(),
            ..RootInfo::default()
        });
    }
}

fn browser_data(app: &mut Installed, env: &DiscoveryEnv, location: &str) {
    guess_root(app, env, location, "浏览器数据");
    if ntfs::safe_parents(location, false).is_err() {
        return;
    }
    let Ok(items) = ntfs::enumerate(location) else {
        return;
    };
    for folder in items {
        if !folder.directory() || folder.indirect() {
            continue;
        }
        let profile = paths::file_name(&folder.path).to_owned();
        let is_profile = ci_eq(&profile, "Default")
            || (starts_with_ci(&profile, "Profile ")
                && profile
                    .get(8..)
                    .is_some_and(|rest| rest.parse::<i32>().is_ok()));
        if !is_profile {
            continue;
        }
        for sub in ["Cache\\Cache_Data", "Code Cache", "GPUCache"] {
            cache_at(app, &paths::combine(&folder.path, sub));
        }
    }
}

/// 按应用身份推断已知数据/缓存目录（Chrome/Edge/VSCode/Firefox/Steam）。
fn known_folders(app: &mut Installed, env: &DiscoveryEnv) {
    let file = paths::file_name(&app.exe).to_lowercase();
    let name = app.name.to_lowercase();
    if file == "chrome.exe"
        && name.contains("chrome")
        && !name.contains("beta")
        && !name.contains("canary")
        && !name.contains("dev")
    {
        browser_data(
            app,
            env,
            &paths::combine(&env.local, "Google\\Chrome\\User Data"),
        );
    }
    if file == "msedge.exe" && name == "microsoft edge" {
        browser_data(
            app,
            env,
            &paths::combine(&env.local, "Microsoft\\Edge\\User Data"),
        );
    }
    if file == "code.exe" && name.contains("visual studio code") {
        let code = paths::combine(&env.roaming, "Code");
        guess_root(app, env, &code, "应用数据");
        for sub in ["CachedData", "Code Cache", "GPUCache", "Cache\\Cache_Data"] {
            cache_at(app, &paths::combine(&code, sub));
        }
    }
    if file == "firefox.exe" && name.contains("firefox") {
        guess_root(
            app,
            env,
            &paths::combine(&env.local, "Mozilla\\Firefox"),
            "应用数据",
        );
        guess_root(
            app,
            env,
            &paths::combine(&env.roaming, "Mozilla\\Firefox"),
            "应用数据",
        );
    }
    if file == "steam.exe" && name == "steam" {
        let base_dir = paths::directory_name(&app.exe).unwrap_or("").to_owned();
        cache_at(app, &paths::combine(&base_dir, "appcache\\httpcache"));
        for root in &mut app.roots {
            if paths::same(&root.path, &base_dir) {
                root.source = "Steam 客户端，游戏库单列".to_owned();
            }
        }
    }
}

/// 保序、大小写不敏感索引的 `Installed` 集合（保持插入顺序，便于结果确定）。
struct AppMap {
    items: Vec<Installed>,
    index: CiMap<usize>,
}

impl AppMap {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            index: CiMap::new(),
        }
    }

    fn contains(&self, id: &str) -> bool {
        self.index.contains_key(id)
    }

    fn insert(&mut self, app: Installed) {
        let idx = self.items.len();
        self.items.push(app);
        if let Some(item) = self.items.last() {
            let id = item.id.clone();
            self.index.insert(&id, idx);
        }
    }
}

/// 把识别到的应用并入集合：按 Id 命中或满足同名/同根等条件时合并字段与根，否则插入。
fn add_or_merge(by_key: &mut AppMap, mut app: Installed) {
    let target_idx = if let Some(&idx) = by_key.index.get(&app.id) {
        idx
    } else {
        let found = by_key.items.iter().position(|t| {
            app.steam_id.is_empty()
                && t.steam_id.is_empty()
                && !t.only_manual
                && !app.only_manual
                && ci_eq(&t.name, &app.name)
                && !t.roots.is_empty()
                && !app.roots.is_empty()
                && paths::same(&t.roots[0].path, &app.roots[0].path)
                && (t.publisher.is_empty()
                    || app.publisher.is_empty()
                    || ci_eq(&t.publisher, &app.publisher))
        });
        match found {
            None => {
                by_key.insert(app);
                return;
            }
            Some(idx) => idx,
        }
    };
    let same_source_root = {
        let target = &by_key.items[target_idx];
        app.steam_id.is_empty()
            && target.steam_id.is_empty()
            && !ci_eq(&app.name, &target.name)
            && !target
                .roots
                .iter()
                .any(|t| app.roots.iter().any(|r| paths::same(&t.path, &r.path)))
    };
    if same_source_root {
        app.id = format!("{}:{}", app.id, Info::id(&app.name));
        if !by_key.contains(&app.id) {
            by_key.insert(app);
        }
        return;
    }
    let target = &mut by_key.items[target_idx];
    for root in app.roots {
        if !target
            .roots
            .iter()
            .any(|t| paths::same(&t.path, &root.path))
        {
            target.roots.push(root);
        }
    }
    if !target.source.contains(&app.source) {
        target.source = format!("{} / {}", target.source, app.source);
    }
    if target.exe.is_empty() {
        target.exe = app.exe;
    }
    if target.version.is_empty() {
        target.version = app.version;
    }
    if target.publisher.is_empty() || target.publisher == "Steam" {
        target.publisher = app.publisher;
    }
    if !target.roots.is_empty() {
        target.note.clear();
    }
    if target.estimate.is_none() {
        target.estimate = app.estimate;
    }
    for key in app.keys {
        if !target.keys.iter().any(|k| ci_eq(k, &key)) {
            target.keys.push(key);
        }
    }
}

/// 发现入口：合并 Steam 本地清单、注册表卸载项、当前用户商店应用与手动偏好
/// （Steam → 注册表卸载项 → 商店应用，见 `docs/architecture.md` §4.1）。
///
/// 商店应用走 M1 `PackageCatalog`；Steam 应用走 M2 `Steam::read`；无 `.lnk`；不读取图标展示字段。
pub fn discover(
    last: &Snapshot,
    preferences: &CiMap<Preference>,
    env: &DiscoveryEnv,
    token: &CancelToken,
    progress: Option<&dyn Fn(ProgressInfo)>,
    manual_only: bool,
) -> Result<Snapshot> {
    let report = |title: &str| {
        if let Some(emit) = progress {
            emit(ProgressInfo {
                stage: "发现本机应用".to_owned(),
                detail: title.to_owned(),
                ..ProgressInfo::default()
            });
        }
    };
    let mut volumes = env.drives();
    for v in &last.volumes {
        if let Some(pos) = volumes.iter().position(|cur| ci_eq(&cur.id, &v.id)) {
            let mut backup = v.copy();
            // 不记录历史趋势（SpaceHistory 不在范围内）。
            backup.adopt_space(&volumes[pos]);
            volumes[pos] = backup;
        } else {
            let mut offline = v.copy();
            offline.online = false;
            volumes.push(offline);
        }
    }
    let mut warnings: Vec<String> = Vec::new();
    let mut map = AppMap::new();
    if !manual_only {
        report("读取 Steam 本地清单");
        let base_paths = steam_roots(env);
        match Steam::read(&base_paths, &mut warnings, || token.is_cancelled()) {
            Ok(apps) => {
                for app in apps {
                    add_or_merge(&mut map, app);
                }
            }
            Err(OperationCancelled) => return Err(crate::win::cancelled_error()),
        }
        // 检查当前用户与本机应用登记，收集注册表识别结果。
        report("检查当前用户与本机应用登记");
        for app in registry_apps(env, &mut warnings, token)? {
            add_or_merge(&mut map, app);
        }
        report("核对当前用户的商店应用");
        match user_packages(env, token, &mut warnings) {
            Ok(items) => {
                for app in items {
                    add_or_merge(&mut map, app);
                }
            }
            Err(err) if is_cancelled_error(&err) => return Err(err),
            Err(err) => warnings.push(format!(
                "当前用户的商店应用未能全部读取。{}",
                Info::short_error(&err)
            )),
        }
    }
    for m in preferences.values().filter(|p| p.portable) {
        token.check()?;
        if map.contains(&m.id) {
            continue;
        }
        map.insert(Installed {
            id: m.id.clone(),
            name: Info::clean(&m.manual_name, 256),
            only_manual: true,
            kind: "便携应用".to_owned(),
            source: "手动添加".to_owned(),
            keys: vec![m.id.clone()],
            ..Installed::default()
        });
    }
    let mut previous: CiMap<Installed> = CiMap::new();
    for app in &last.apps {
        if !previous.contains_key(&app.id) {
            previous.insert(&app.id, app.clone());
        }
    }
    let mut online_by_root: CiMap<Volume> = CiMap::new();
    for v in volumes.iter().filter(|v| v.online) {
        if !online_by_root.contains_key(&v.root) {
            online_by_root.insert(&v.root, v.clone());
        }
    }
    let now = ntfs::now_ticks();
    let mut result_volumes = volumes;
    for app in &mut map.items {
        token.check()?;
        if !app.only_manual {
            known_folders(app, env);
        }
        let old: Option<Installed> = previous.get(&app.id).cloned();
        app.discovered = match &old {
            Some(old) if old.discovered > 0 => old.discovered,
            _ => now,
        };
        if let Some(pref) = preferences.get(&app.id) {
            for path in &pref.folders {
                let anchor = pref.anchors.iter().find(|x| paths::same(&x.path, path));
                let mapped = anchor.and_then(|x| x.mapped(&result_volumes));
                let normalized = ntfs::normalize(mapped.as_deref().unwrap_or(path.as_str()));
                if normalized.chars().count() <= 3
                    || app.roots.iter().any(|r| paths::same(&r.path, &normalized))
                {
                    continue;
                }
                let manual_dir = paths::directory_name(&pref.manual_exe);
                let main = app.only_manual
                    && (paths::same(path, &pref.manual_exe)
                        || manual_dir.is_some_and(|d| paths::same(path, d)));
                let rejected = anchor.is_some_and(|anchor| {
                    mapped.is_none()
                        || ntfs::safe_parents(&normalized, false).is_err()
                        || ntfs::try_tag(&normalized) != anchor.entity
                });
                if main && !rejected && paths::is_drive_path(&pref.manual_exe) {
                    let tail = &pref.manual_exe[3..];
                    app.exe = format!("{}{}", paths::root_of(&normalized), tail);
                }
                let role = if main {
                    if paths::same(path, &pref.manual_exe) {
                        "已知主程序"
                    } else {
                        "便携目录"
                    }
                } else {
                    "关联资料"
                };
                let status = if rejected {
                    if mapped.is_none() {
                        "已关联的磁盘未连接"
                    } else {
                        "原位置不可用或身份已变化，请重新确认"
                    }
                } else {
                    "待扫描"
                };
                app.roots.push(RootInfo {
                    path: normalized,
                    source_path: path.clone(),
                    role: role.to_owned(),
                    source: "手动确认".to_owned(),
                    manual: true,
                    vol_id: anchor.map(|x| x.volume.clone()).unwrap_or_default(),
                    confirmed_identity: anchor.map(|x| x.entity.clone()).unwrap_or_default(),
                    requires_review: rejected,
                    historical: rejected,
                    status: status.to_owned(),
                    ..RootInfo::default()
                });
            }
        }
        for ri in 0..app.roots.len() {
            let root_path = app.roots[ri].path.clone();
            let root_manual = app.roots[ri].manual;
            let confirmed = app.roots[ri].confirmed_identity.clone();
            let requires_review = app.roots[ri].requires_review;
            let volume = online_by_root.get(&paths::root_of(&root_path)).cloned();
            let last_root = old.as_ref().and_then(|o| {
                o.roots.iter().find(|t| {
                    t.manual == root_manual
                        && (paths::same(&t.path, &root_path)
                            || (root_manual
                                && !confirmed.is_empty()
                                && confirmed == t.confirmed_identity))
                })
            });
            if requires_review {
                if let Some(last) = last_root {
                    let r = &mut app.roots[ri];
                    r.bytes = last.bytes;
                    r.count = last.count;
                    r.logical = last.logical;
                    r.scanned = last.scanned;
                }
                continue;
            }
            if let Some(last) = last_root
                && !last.vol_id.is_empty()
                && (volume.is_none() || volume.as_ref().map(|v| &v.id) != Some(&last.vol_id))
                && result_volumes
                    .iter()
                    .find(|d| ci_eq(&d.id, &last.vol_id))
                    .map(|d| d.online)
                    != Some(true)
            {
                let mut hist = last.copy();
                hist.historical = true;
                hist.status = "磁盘离线或盘符已更换".to_owned();
                app.roots[ri] = hist;
                continue;
            }
            app.roots[ri].vol_id = volume.as_ref().map(|v| v.id.clone()).unwrap_or_default();
            if let Some(last) = last_root
                && volume.as_ref().map(|v| v.id.clone()) == Some(last.vol_id.clone())
                && last.scanned > 0
            {
                let r = &mut app.roots[ri];
                r.bytes = last.bytes;
                r.count = last.count;
                r.skip = last.skip;
                r.logical = last.logical;
                r.status = last.status.clone();
                r.scanned = last.scanned;
                r.link_count = last.link_count;
            }
            let r = &mut app.roots[ri];
            match &volume {
                None => {
                    r.status = "位置暂不可用".to_owned();
                    r.historical = true;
                }
                Some(v) if !v.supported() => {
                    r.status = "仅核算 NTFS 卷".to_owned();
                }
                Some(_) => {}
            }
        }
        if let Some(old) = &old {
            let extras: Vec<RootInfo> = old
                .roots
                .iter()
                .filter(|x| {
                    !x.manual
                        && result_volumes
                            .iter()
                            .find(|d| ci_eq(&d.id, &x.vol_id))
                            .map(|d| d.online)
                            == Some(false)
                })
                .filter(|r| {
                    !app.roots
                        .iter()
                        .any(|t| t.vol_id == r.vol_id && paths::same(&t.path, &r.path))
                })
                .map(|r| {
                    let mut history = r.copy();
                    history.historical = true;
                    history
                })
                .collect();
            app.roots.extend(extras);
        }
        if app.roots.iter().any(|r| r.role != "已知主程序") {
            app.note.clear();
        }
        if app.only_manual && !app.roots.is_empty() && app.roots.iter().all(|r| r.historical) {
            app.offline = true;
        }
    }
    for old in last.apps.iter().filter(|a| !a.only_manual) {
        if map.contains(&old.id) || old.roots.is_empty() {
            continue;
        }
        let all_offline = old.roots.iter().all(|r| {
            result_volumes
                .iter()
                .find(|d| ci_eq(&d.id, &r.vol_id))
                .map(|d| d.online)
                == Some(false)
        });
        if !all_offline {
            continue;
        }
        let mut history = old.copy();
        history.offline = true;
        for r in &mut history.roots {
            r.historical = true;
        }
        map.insert(history);
    }
    let mut apps = map.items;
    apps.sort_by(|a, b| ci_cmp(&a.name, &b.name));
    Ok(Snapshot {
        volumes: std::mem::take(&mut result_volumes),
        apps,
        saved: last.saved,
        duration_ms: 0,
        warnings,
        whole: false,
        discovery_only: true,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod registry_tests;
