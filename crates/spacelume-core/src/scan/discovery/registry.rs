//! 注册表卸载项识别的行为逻辑（卸载项 / App Paths / MSI / 文件版本信息匹配）。
//!
//! 本模块只做纯逻辑与文件系统只读检查（`executable`/`candidate_directory`/`registered_paths`），
//! 不直接调用 Win32；注册表/版本资源的只读读取经父模块注入或 `win/` 辅助完成。
//! 全部输入（注册表快照、版本表、环境变量、路径）由 `DiscoveryEnv` 注入，测试不读取真实注册表。

use super::{DiscoveryEnv, background, generic_name, reasonable_root};
use crate::classify::steam::Steam;
use crate::error::Result;
use crate::model::ci::{CiMap, CiSet, ci_eq, contains_ci, ends_with_ci, starts_with_ci};
use crate::model::models::{Info, Installed, RootInfo};
use crate::model::paths;
use crate::win::ntfs;
use crate::win::{CancelToken, FileVersionInfo, RegistrySnapshot};

/// 只保留字母数字并转小写：按 Unicode 标量 `is_alphanumeric`/`to_lowercase` 处理
/// （常见软件名与路径一致）。
pub(super) fn simplify(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| c.is_alphanumeric()) {
        for lower in c.to_lowercase() {
            out.push(lower);
        }
    }
    out
}

/// 简化后名称匹配：双方简化名长度都 ≥2；相等即匹配；否则短 ASCII 名（<4）不匹配，
/// 长名允许 `b` 包含 `a`。
pub(super) fn name_matches(a: &str, b: &str) -> bool {
    let aa = simplify(a);
    let bb = simplify(b);
    let len_aa = aa.chars().count();
    let len_bb = bb.chars().count();
    if len_aa < 2 || len_bb < 2 {
        return false;
    }
    if aa == bb {
        return true;
    }
    if len_aa < 4 && aa.is_ascii() {
        return false;
    }
    bb.contains(aa.as_str())
}

/// `candidate_directory` 跳过版本号目录的判定：2–4 段由 `.` 分隔的非负十进制整数
/// （每段允许首尾空白/前导 `+`）。
pub(super) fn is_version_component(leaf: &str) -> bool {
    let parts: Vec<&str> = leaf.split('.').collect();
    if parts.len() < 2 || parts.len() > 4 {
        return false;
    }
    parts.iter().all(|part| {
        let trimmed = part.trim();
        !trimmed.is_empty() && matches!(trimmed.parse::<i32>(), Ok(value) if value >= 0)
    })
}

/// `%NAME%` 环境变量展开：大小写不敏感；未定义的变量保留原文；未闭合的 `%`、`%%` 原样保留
/// （与 Windows 的 `ExpandEnvironmentStrings` 行为一致）。
pub(super) fn expand_environment_variables(env: &DiscoveryEnv, input: &str) -> String {
    if !input.contains('%') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(len) = after.find('%') else {
            out.push_str(&rest[start..]);
            return out;
        };
        let name = &after[..len];
        let consumed = start + 1 + len + 1;
        if name.is_empty() {
            out.push_str("%%");
        } else if let Some(value) = env_var(env, name) {
            out.push_str(&value);
        } else {
            out.push_str(&rest[start..consumed]);
        }
        rest = &rest[consumed..];
    }
    out.push_str(rest);
    out
}

/// 查询环境变量：注入表（大小写不敏感）优先，否则真实进程环境。
pub(super) fn env_var(env: &DiscoveryEnv, name: &str) -> Option<String> {
    match &env.env_vars {
        Some(vars) => vars.get(name).cloned(),
        None => std::env::var(name).ok(),
    }
}

/// 读取 exe 的文件版本信息：注入表（大小写不敏感）优先；未注入时只读读取
/// 真实版本资源；注入表查不到返回空（不读真实文件/版本资源）。
pub(super) fn file_version(env: &DiscoveryEnv, exe: &str) -> FileVersionInfo {
    match &env.file_version {
        Some(table) => table.get(exe).cloned().unwrap_or_default(),
        None => crate::win::file_version::read(exe),
    }
}

/// 可执行文件是否与应用名匹配：主名禁止 install/setup/remove/unins/update/launcher/redist/helper；
/// 再比可执行文件主名、版本资源的 `ProductName`/`FileDescription`。
pub(super) fn matches_exe(env: &DiscoveryEnv, name: &str, exe: &str) -> bool {
    if exe.is_empty() || !ends_with_ci(exe, ".exe") {
        return false;
    }
    let stem = paths::file_name_without_extension(exe);
    let small = stem.to_lowercase();
    if [
        "install", "setup", "remove", "unins", "update", "launcher", "redist", "helper",
    ]
    .iter()
    .any(|s| small.contains(*s))
    {
        return false;
    }
    if name_matches(stem, name) {
        return true;
    }
    let meta = file_version(env, exe);
    name_matches(&meta.product_name, name)
        || name_matches(name, &meta.product_name)
        || name_matches(&meta.file_description, name)
}

/// ASCII 子串大小写不敏感查找（返回字节偏移；只用于 `.exe` 这类 ASCII 模式）。
pub(super) fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

/// 从 DisplayIcon / UninstallString / App Paths 默认值中提取已确认存在的本机 exe 路径。
///
/// 步骤：trim → 展开环境变量 → 取**第一个** `.exe` → 其后只能是结尾或空白/逗号/引号 →
/// `normalize` → 长度 ≥ 5、本机盘、不在 Windows 下、`safe_parents`（含文件自身存在且
/// 非联接/占位）、确实存在且为普通文件。
pub(super) fn executable(env: &DiscoveryEnv, value: &str) -> String {
    if value.trim().is_empty() {
        return String::new();
    }
    let raw = expand_environment_variables(env, value.trim());
    let Some(index) = find_ascii_ci(&raw, ".exe") else {
        return String::new();
    };
    let end = index + ".exe".len();
    if let Some(rest) = raw.get(end..)
        && !rest.is_empty()
    {
        match rest.chars().next() {
            Some(' ') | Some(',') | Some('"') => {}
            _ => return String::new(),
        }
    }
    let Some(candidate) = raw.get(..end) else {
        return String::new();
    };
    let path = ntfs::normalize(candidate);
    if path.chars().count() < 5
        || !ntfs::local_drive(&path)
        || ntfs::inside(&path, &env.windows)
        || ntfs::safe_parents(&path, true).is_err()
        || !std::fs::metadata(&path).is_ok_and(|meta| meta.is_file())
    {
        return String::new();
    }
    path
}

/// 向上推断应用目录时跳过的目录名表（如 bin/x64/win32/uninstall 等）。
pub(super) fn is_upward_dir_name(name: &str) -> bool {
    [
        "bin",
        "bin64",
        "bin32",
        "x64",
        "x86",
        "win64",
        "win32",
        "Application",
        "app",
        "current",
        "uninstall",
        "uninstaller",
        "installer",
        "binaries",
        "amd64",
        "release",
        "client",
    ]
    .iter()
    .any(|dir| ci_eq(dir, name))
}

/// 从 exe 所在目录上溯（跳过固定目录名与版本号目录，最多 3 次），推断可靠的应用目录。
pub(super) fn candidate_directory(
    env: &DiscoveryEnv,
    name: &str,
    exe: &str,
    from_icon: bool,
) -> String {
    if exe.is_empty()
        || ntfs::inside(exe, &env.temp)
        || ntfs::inside(exe, &env.common)
        || ntfs::inside(exe, &paths::combine(&env.program_files, "Common Files"))
        || ntfs::inside(exe, &paths::combine(&env.program_files_x86, "Common Files"))
    {
        return String::new();
    }
    let Some(mut parent) = paths::directory_name(exe).map(str::to_owned) else {
        return String::new();
    };
    // `program` 只按初始 parent 计算，循环里上溯后保持不变。
    let program = ntfs::under(&parent, &env.program_files)
        || ntfs::under(&parent, &env.program_files_x86)
        || ntfs::under(&parent, &env.programs);
    let mut depth = 0usize;
    while depth < 3 && parent.chars().count() > 3 {
        let leaf = paths::file_name(&parent).to_owned();
        if is_upward_dir_name(&leaf) || is_version_component(&leaf) {
            let Some(up) = paths::directory_name(&parent) else {
                break;
            };
            parent = up.to_owned();
            depth += 1;
            continue;
        }
        if !reasonable_root(env, &parent) || generic_name(&leaf) {
            return String::new();
        }
        let labeled = name_matches(&leaf, name);
        if labeled
            || (program && from_icon && matches_exe(env, name, exe))
            || (program && !from_icon && depth == 0)
        {
            return parent;
        }
        if from_icon
            && depth == 0
            && parent.split('\\').count() >= 3
            && matches_exe(env, name, exe)
            && name_matches(&leaf, paths::file_name_without_extension(exe))
        {
            return parent;
        }
        break;
    }
    String::new()
}

/// 登记 App Paths 索引项：`simplify(text)` 长度 < 3 忽略；同键不同值置空（歧义），
/// 否则写入该 exe 路径。
pub(super) fn add_registered(paths: &mut CiMap<String>, text: &str, value: &str) {
    let key = simplify(text);
    if key.chars().count() < 3 {
        return;
    }
    if let Some(first) = paths.get(&key) {
        if !ci_eq(first, value) {
            paths.insert(&key, String::new());
        }
    } else {
        paths.insert(&key, value.to_owned());
    }
}

/// 从 App Paths 快照构建索引：App Paths 只作为补充证据；按 `simplify` 后的 exe 主名、
/// `ProductName`、`FileDescription` 建索引（大小写不敏感），同一键不同路径记为歧义空值。
///
/// `token` 取消检查在每个 App Paths 子键前；取消错误向上返回。
/// `snapshot.app_paths_inaccessible` 次组级不可访问追加固定 warning（不去重）。
pub(super) fn registered_paths(
    env: &DiscoveryEnv,
    snapshot: &RegistrySnapshot,
    warnings: &mut Vec<String>,
    token: &CancelToken,
) -> Result<CiMap<String>> {
    let mut paths: CiMap<String> = CiMap::new();
    let mut seen: CiSet = CiSet::new();
    for _ in 0..snapshot.app_paths_inaccessible {
        warnings.push("部分应用登记项不可访问".to_owned());
    }
    for entry in &snapshot.app_paths {
        token.check()?;
        if !ends_with_ci(&entry.key_name, ".exe") {
            continue;
        }
        let file = executable(env, entry.default_value.as_deref().unwrap_or(""));
        if file.is_empty() || !ci_eq(paths::file_name(&file), &entry.key_name) {
            continue;
        }
        let stem = paths::file_name_without_extension(&entry.key_name).to_owned();
        if contains_ci(&stem, "uninst") || contains_ci(&stem, "setup") {
            continue;
        }
        // 先过滤 uninst/setup 主名，再记 seen。前面已校验 key 文件名等于 exe 文件名，
        // 因此该顺序对结果无可见差异，仅更直观。
        if !seen.insert(&file) {
            continue;
        }
        add_registered(&mut paths, &stem, &file);
        let info = file_version(env, &file);
        add_registered(&mut paths, &info.product_name, &file);
        add_registered(&mut paths, &info.file_description, &file);
    }
    Ok(paths)
}

/// 查询 MSI 产品登记 `InstallLocation`：注入快照的 `msi_locations`（大小写不敏感匹配 GUID）
/// 优先；未注入时调用只读 `MsiGetProductInfoW`。测试注入快照时绝不触碰真实 MSI。
pub(super) fn msi_location(env: &DiscoveryEnv, guid: &str) -> Option<String> {
    match &env.registry {
        Some(snapshot) => snapshot
            .msi_locations
            .iter()
            .find(|(key, _)| ci_eq(key, guid))
            .map(|(_, value)| value.clone()),
        None => crate::win::msi_install_location(guid),
    }
}

/// 仅 `product` 通过产品码校验时只读查询 MSI `InstallLocation` 并 `normalize`，否则空串。
pub(super) fn installer_root(env: &DiscoveryEnv, product: &str) -> String {
    let Some(guid) = crate::win::product_code_guid(product) else {
        return String::new();
    };
    let Some(raw) = msi_location(env, &guid) else {
        return String::new();
    };
    ntfs::normalize(&raw)
}

/// 解析 Windows Installer 的 `EstimatedSize`（KB）：允许首尾空白与前导正负号，
/// 只接受 `0 < kb <= i64::MAX / 1024`。
pub(super) fn parse_estimated_kb(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let kb = trimmed.parse::<i64>().ok()?;
    (kb > 0 && kb <= i64::MAX / 1024).then_some(kb)
}

/// 从注册表卸载项生成桌面应用/Steam 游戏候选（只读；绝不执行 `UninstallString`、不调用
/// `Win32_Product`、不写注册表/文件、不触发 MSI 修复）。
///
/// - `env.registry` 为 `Some` 时全部输入（Uninstall/App Paths/不可访问与跳过计数/MSI 表）
///   来自注入快照，绝不读取真实注册表或调用真实 MSI；
/// - 为 `None` 时调用 `crate::win::read_registry_snapshot(token)` 只读获取真实快照；
/// - 取消错误向上返回（不吞）；`warnings` 文案固定，不含键名/路径/用户名；重复提示不去重。
pub(super) fn registry_apps(
    env: &DiscoveryEnv,
    warnings: &mut Vec<String>,
    token: &CancelToken,
) -> Result<Vec<Installed>> {
    token.check()?;
    let snapshot = match &env.registry {
        Some(snapshot) => snapshot.clone(),
        None => crate::win::read_registry_snapshot(token)?,
    };
    let registered = registered_paths(env, &snapshot, warnings, token)?;
    // 不可访问的 Uninstall 组各追加一条固定 warning（不去重；App Paths 的已先追加）。
    for _ in 0..snapshot.uninstall_inaccessible {
        warnings.push("部分应用登记项不可访问".to_owned());
    }
    let mut apps: Vec<Installed> = Vec::new();
    for entry in &snapshot.uninstall {
        token.check()?;
        let name = Info::clean(entry.display_name.as_deref().unwrap_or(""), 256);
        if name.is_empty()
            || entry.system_component.as_deref() == Some("1")
            || entry
                .parent_key_name
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
        {
            continue;
        }
        let publisher = Info::clean(entry.publisher.as_deref().unwrap_or(""), 256);
        let version = Info::clean(entry.display_version.as_deref().unwrap_or(""), 100);
        let mut install = ntfs::normalize(&expand_environment_variables(
            env,
            entry.install_location.as_deref().unwrap_or(""),
        ));
        let display_icon = entry.display_icon.as_deref().unwrap_or("");
        let mut icon = executable(env, display_icon);
        // 图标展示字段（`IconPath`/`IconNumber`）不在范围内，不读取；
        // `Exe` 取这里的 `icon` 或 App Paths 补全值。
        let reg = format!("reg:{}:{}", entry.hive.name(), entry.subkey);
        let mut sid = if starts_with_ci(&entry.subkey, "Steam App ") {
            entry
                .subkey
                .get("Steam App ".len()..)
                .unwrap_or("")
                .trim()
                .to_owned()
        } else {
            String::new()
        };
        if !Steam::number(&sid) {
            sid.clear();
        }
        if !reasonable_root(env, &install) {
            install.clear();
        }
        let mut src = format!("{}登记 · {}", entry.hive.label(), entry.view.label());
        let mut evidence = "安装位置登记";
        if install.is_empty() && sid.is_empty() && entry.windows_installer.as_deref() == Some("1") {
            let path = installer_root(env, &entry.subkey);
            if reasonable_root(env, &path) {
                install = path;
                evidence = "Windows Installer 产品登记";
            }
        }
        if sid.is_empty()
            && icon.is_empty()
            && let Some(found) = registered.get(&simplify(&name))
            && !found.is_empty()
        {
            icon = found.clone();
            src.push_str(" / App Paths");
        }
        if install.is_empty() && sid.is_empty() {
            let mut exe = icon.clone();
            if exe.is_empty() {
                exe = executable(env, entry.uninstall_string.as_deref().unwrap_or(""));
            }
            if !exe.is_empty() && !background(&name) {
                install = candidate_directory(env, &name, &exe, !icon.is_empty());
            }
            if !install.is_empty() {
                evidence = if icon.is_empty() {
                    "独立卸载程序目录（推断）"
                } else {
                    "应用图标与目录匹配（推断）"
                };
            }
        }
        if !sid.is_empty()
            && !install.is_empty()
            && !contains_ci(&install.replace('/', "\\"), r"\steamapps\common\")
        {
            install.clear();
        }
        let key = if sid.is_empty() {
            format!("app:{}", Info::id(&format!("{reg}|{publisher}")))
        } else {
            format!("steam:{sid}")
        };
        let is_background = background(&name);
        let mut app = Installed {
            id: key.clone(),
            name: name.clone(),
            publisher: publisher.clone(),
            version: version.clone(),
            kind: if sid.is_empty() {
                "桌面应用"
            } else {
                "Steam 游戏"
            }
            .to_owned(),
            source: src,
            exe: icon.clone(),
            steam_id: sid.clone(),
            background: is_background,
            keys: vec![key.clone()],
            ..Installed::default()
        };
        if !install.is_empty() {
            app.roots.push(RootInfo {
                path: install.clone(),
                role: if sid.is_empty() {
                    "应用本体"
                } else {
                    "游戏本体"
                }
                .to_owned(),
                source: evidence.to_owned(),
                ..RootInfo::default()
            });
        }
        if install.is_empty() {
            app.note = "没有可靠的安装目录，可手动关联".to_owned();
            if sid.is_empty() && !is_background && matches_exe(env, &name, &icon) {
                app.roots.push(RootInfo {
                    path: icon.clone(),
                    role: "已知主程序".to_owned(),
                    source: "仅确认程序文件，非完整安装量".to_owned(),
                    ..RootInfo::default()
                });
                app.note = "当前只计入已识别的可执行文件".to_owned();
            }
        }
        if let Some(kb) = parse_estimated_kb(entry.estimated_size.as_deref().unwrap_or("")) {
            app.estimate = Some(kb * 1024);
        }
        apps.push(app);
    }
    if snapshot.uninstall_skipped > 0 {
        warnings.push(format!(
            "有 {} 条应用记录无法读取",
            snapshot.uninstall_skipped
        ));
    }
    Ok(apps)
}
