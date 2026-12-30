//! discovery 既有（非注册表）测试：Steam、WinRT Packages、`known_folders`、合并、便携偏好等。
//! 数据全部合成（注入环境/临时目录）；不读取真实盘或真实注册表（Steam 注册表 smoke 在 win/registry.rs）。

use super::*;

pub(super) fn test_env(root: &str) -> DiscoveryEnv {
    DiscoveryEnv {
        local: paths::combine(root, "Local"),
        roaming: paths::combine(root, "Roaming"),
        profile: paths::combine(root, "User"),
        windows: paths::combine(root, "Windows"),
        program_files: paths::combine(root, "Program Files"),
        program_files_x86: paths::combine(root, "Program Files (x86)"),
        common: paths::combine(root, "ProgramData"),
        programs: paths::combine(&paths::combine(root, "Local"), "Programs"),
        downloads: paths::combine(&paths::combine(root, "User"), "Downloads"),
        system_directory: paths::combine(&paths::combine(root, "Windows"), "System32"),
        general: Vec::new(),
        temp: paths::combine(root, "Temp"),
        registry: Some(RegistrySnapshot::default()),
        file_version: Some(CiMap::new()),
        env_vars: Some(CiMap::new()),
        steam_registry_candidates: Vec::new(),
        steam_roots: Some(Vec::new()),
        packages: Some(PackageCatalog::default()),
        drives: Some(Vec::new()),
    }
}

// 共享临时目录夹具；re-export 让 sibling `registry_tests` 仍可 `use super::tests::TempDir`。
pub(super) use crate::test_support::TempDir;

#[test]
fn reasonable_root_rejects_generic_and_protected() {
    let temp = TempDir::new("root");
    let env = test_env(&temp.norm);
    assert!(!reasonable_root(&env, &paths::root_of(&temp.norm)));
    let app_dir = temp.child("MySpecialApp");
    std::fs::create_dir_all(&app_dir).expect("建目录");
    assert!(reasonable_root(&env, &app_dir));
    let generic = temp.child("tools");
    std::fs::create_dir_all(&generic).expect("建目录");
    assert!(!reasonable_root(&env, &generic));
    let inside_windows = paths::combine(&env.windows, "Foo");
    assert!(!reasonable_root(&env, &inside_windows));
    let relative = "relative\\path";
    assert!(!reasonable_root(&env, relative));
}

#[test]
fn known_folders_adds_browser_cache_and_app_data() {
    let temp = TempDir::new("known");
    let env = test_env(&temp.norm);
    let chrome = env.local.clone() + "\\Google\\Chrome\\User Data";
    std::fs::create_dir_all(paths::combine(&chrome, "Default\\Cache\\Cache_Data")).expect("建缓存");
    std::fs::create_dir_all(paths::combine(&chrome, "Profile 12\\GPUCache")).expect("建缓存2");
    std::fs::create_dir_all(paths::combine(&chrome, "Guest Profile\\GPUCache"))
        .expect("建无关目录");
    let mut app = Installed {
        id: "chrome".into(),
        name: "Google Chrome".into(),
        exe: temp.child("Chrome\\chrome.exe"),
        ..Installed::default()
    };
    known_folders(&mut app, &env);
    let paths_added: Vec<&str> = app.roots.iter().map(|r| r.path.as_str()).collect();
    assert!(
        paths_added
            .iter()
            .any(|p| p.ends_with("User Data\\Default\\Cache\\Cache_Data"))
    );
    assert!(
        paths_added
            .iter()
            .any(|p| p.ends_with("User Data\\Profile 12\\GPUCache"))
    );
    assert!(!paths_added.iter().any(|p| p.contains("Guest Profile")));
    assert!(paths_added.iter().any(|p| paths::same(p, &chrome)));

    let code_dir = paths::combine(&env.roaming, "Code");
    std::fs::create_dir_all(paths::combine(&code_dir, "CachedData")).expect("建目录");
    let mut code = Installed {
        id: "vscode".into(),
        name: "Visual Studio Code".into(),
        exe: temp.child("Microsoft VS Code\\Code.exe"),
        ..Installed::default()
    };
    known_folders(&mut code, &env);
    assert!(
        code.roots
            .iter()
            .any(|r| paths::same(&r.path, &code_dir) && r.role == "应用数据")
    );
    assert!(
        code.roots
            .iter()
            .any(|r| r.role == "缓存（只读）" && r.path.ends_with("CachedData"))
    );
}

#[test]
fn discover_manual_only_keeps_portable_preferences_and_sorts_by_name() {
    let temp = TempDir::new("prefs");
    let mut env = test_env(&temp.norm);
    let drive = ntfs::volume_at(&temp.norm).expect("读卷信息");
    let vol = volume_from_info(&drive);
    env.drives = Some(vec![vol]);
    let mut prefs = CiMap::new();
    prefs.insert(
        "portable:b",
        Preference {
            id: "portable:b".into(),
            portable: true,
            manual_name: "便携乙".into(),
            ..Preference::default()
        },
    );
    prefs.insert(
        "portable:a",
        Preference {
            id: "portable:a".into(),
            portable: true,
            manual_name: "便携甲".into(),
            ..Preference::default()
        },
    );
    let token = CancelToken::new();
    let result =
        discover(&Snapshot::default(), &prefs, &env, &token, None, true).expect("发现成功");
    assert!(result.discovery_only);
    assert_eq!(result.apps.len(), 2);
    assert!(
        result
            .apps
            .iter()
            .all(|a| a.only_manual && a.kind == "便携应用")
    );
    assert!(result.volumes.iter().any(|v| v.id == drive.id && v.online));
    // 稳定按名称 CI 排序：便携甲(甲 U+7532) 在 便携乙(乙 U+4E59) 之前？甲=7532 > 乙=4E59 → 乙先。
    let names: Vec<&str> = result.apps.iter().map(|a| a.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_by(|a, b| ci_cmp(a, b));
    assert_eq!(names, sorted);
}

#[test]
fn add_or_merge_keeps_first_id_and_merges_roots() {
    let mut map = AppMap::new();
    let a = Installed {
        id: "app:1".into(),
        name: "工具".into(),
        source: "来源甲".into(),
        roots: vec![RootInfo {
            path: "C:\\A".into(),
            ..RootInfo::default()
        }],
        keys: vec!["app:1".into()],
        ..Installed::default()
    };
    let b = Installed {
        id: "app:1".into(),
        name: "工具".into(),
        source: "来源乙".into(),
        roots: vec![
            RootInfo {
                path: "C:\\A".into(),
                ..RootInfo::default()
            },
            RootInfo {
                path: "C:\\B".into(),
                ..RootInfo::default()
            },
        ],
        keys: vec!["app:1".into(), "alias".into()],
        ..Installed::default()
    };
    add_or_merge(&mut map, a);
    add_or_merge(&mut map, b);
    assert_eq!(map.items.len(), 1);
    let t = &map.items[0];
    assert_eq!(t.roots.len(), 2);
    assert_eq!(t.source, "来源甲 / 来源乙");
    assert!(t.keys.contains(&"alias".to_owned()));
}

#[test]
fn steam_roots_passes_registry_candidates_to_install_roots() {
    // 不注入 steam_roots：候选从 env.steam_registry_candidates 交给 Steam::install_roots
    // 规范化/过滤/去重；该路径不读真实注册表（只有 from_environment 才调 win helper）。
    // 用合成临时目录所在卷的路径（不指向真实 Steam 安装目录）。
    let temp = TempDir::new("steamroots");
    let mut env = test_env(&temp.norm);
    env.steam_roots = None;
    let root = temp.child("Synthetic Steam");
    let second = temp.child("Second Steam");
    // 原始值含大小写差异、正斜杠、末尾斜杠、两端引号：规范化后交给 install_roots 去重。
    env.steam_registry_candidates = vec![
        format!("{root}/"),
        root.replace('\\', "/").to_lowercase(),
        format!("\"{second}\""),
    ];
    let roots = steam_roots(&env);
    // 只含本机盘且规范化后长度 > 3 的候选才保留；两个合成根都应出现。
    assert!(
        roots.iter().any(|r| paths::same(r, &root)),
        "应包含规范化后的第一个候选"
    );
    assert!(
        roots.iter().any(|r| paths::same(r, &second)),
        "应包含去掉两端引号后规范化的第二个候选"
    );
    assert_eq!(
        roots.iter().filter(|r| paths::same(r, &root)).count(),
        1,
        "规范化后的大小写/斜杠变体应去重为一条"
    );
}

#[test]
fn steam_roots_injected_override_skips_registry_candidates() {
    let temp = TempDir::new("steamoverride");
    let mut env = test_env(&temp.norm);
    // 即便 env 里给了候选，steam_roots: Some(...) 也完全替代（不调用 install_roots/注册表）。
    env.steam_registry_candidates = vec![temp.norm.clone()];
    let injected = vec!["Z:\\Injected Steam".to_owned()];
    env.steam_roots = Some(injected.clone());
    let roots = steam_roots(&env);
    assert_eq!(roots, injected);
    assert!(!roots.iter().any(|r| paths::same(r, &temp.norm)));
}

#[test]
fn user_packages_from_catalog_builds_msix_entries() {
    let temp = TempDir::new("pkgs");
    let mut env = test_env(&temp.norm);
    let install = env.program_files.clone() + "\\WindowsApps\\Contoso.Paint_1.0.0.0_x64__abc";
    std::fs::create_dir_all(&install).expect("建安装目录");
    let data_dir = paths::combine(&paths::combine(&env.local, "Packages"), "Contoso.Paint_abc");
    std::fs::create_dir_all(&data_dir).expect("建数据目录");
    env.packages = Some(PackageCatalog {
        entries: vec![
            crate::win::RegisteredPackage {
                location: install,
                family: "Contoso.Paint_abc".into(),
                full_name: "Contoso.Paint_1.0.0.0_x64__abc".into(),
                title: "画图".into(),
                role: "应用包".into(),
            },
            crate::win::RegisteredPackage {
                location: temp.child("WindowsApps\\Framework_1").to_string(),
                family: "Framework_1".into(),
                full_name: "Framework_1".into(),
                title: "框架".into(),
                role: "应用框架".into(),
            },
        ],
        unavailable: 0,
        complete: true,
    });
    let token = CancelToken::new();
    let mut warnings = Vec::new();
    let items = user_packages(&env, &token, &mut warnings).expect("包枚举");
    assert_eq!(items.len(), 1);
    let app = &items[0];
    assert_eq!(app.id, "msix:Contoso.Paint_abc");
    assert_eq!(app.name, "画图");
    assert_eq!(app.kind, "商店应用");
    assert_eq!(app.roots.len(), 2);
    assert!(app.roots.iter().any(|r| r.role == "应用数据"));
    assert!(warnings.is_empty());
}
