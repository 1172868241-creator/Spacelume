//! 注册表卸载项识别（`registry_apps` / MSI / App Paths / 文件版本信息）合成测试。
//! 全部使用注入的注册表快照、版本表、环境表与 %TEMP% 合成目录/假 exe；
//! 不读取真实注册表、真实 MSI、真实版本资源或真实用户盘。

use super::registry::*;
use super::tests::{TempDir, test_env};
use super::*;
use crate::model::ci::CiMap;
use crate::model::models::Installed;
use crate::win::{
    AppPathEntry, CancelToken, FileVersionInfo, RegistryHive, RegistrySnapshot, RegistryView,
    UninstallEntry,
};

// ---------------------------------------------------------------------
// 注册表卸载项识别（`registry_apps`）合成测试：全部使用注入快照 + 合成临时目录/假 exe，
// 绝不读取真实注册表/MSI/版本资源/用户盘。
// ---------------------------------------------------------------------

fn uninstall(hive: RegistryHive, view: RegistryView, subkey: &str, name: &str) -> UninstallEntry {
    UninstallEntry {
        hive,
        view,
        subkey: subkey.to_owned(),
        display_name: Some(name.to_owned()),
        ..UninstallEntry::default()
    }
}

fn app_path(key_name: &str, default_value: &str) -> AppPathEntry {
    AppPathEntry {
        key_name: key_name.to_owned(),
        default_value: Some(default_value.to_owned()),
    }
}

fn registry_env(temp: &TempDir, snapshot: RegistrySnapshot) -> DiscoveryEnv {
    let mut env = test_env(&temp.norm);
    env.registry = Some(snapshot);
    env
}

/// 在合成临时目录中写一个占位假 exe（不要求有效 PE；测试注入版本表，不读真实版本资源）。
fn touch(temp: &TempDir, rel: &str) -> String {
    let file = temp.raw.join(rel);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).expect("创建合成父目录");
    }
    std::fs::write(&file, b"synthetic placeholder").expect("写合成假 exe");
    paths::combine(&temp.norm, rel)
}

fn make_dir(temp: &TempDir, rel: &str) -> String {
    let dir = temp.raw.join(rel);
    std::fs::create_dir_all(&dir).expect("创建合成目录");
    paths::combine(&temp.norm, rel)
}

fn versions(rows: &[(&str, &str, &str)]) -> CiMap<FileVersionInfo> {
    let mut table = CiMap::new();
    for (path, product, description) in rows {
        table.insert(
            path,
            FileVersionInfo {
                product_name: (*product).to_owned(),
                file_description: (*description).to_owned(),
            },
        );
    }
    table
}

fn registry_apps_ok(env: &DiscoveryEnv) -> (Vec<Installed>, Vec<String>) {
    let token = CancelToken::new();
    let mut warnings = Vec::new();
    let apps = registry_apps(env, &mut warnings, &token).expect("registry_apps 不应失败");
    (apps, warnings)
}

fn app_named<'a>(apps: &'a [Installed], name: &str) -> &'a Installed {
    apps.iter()
        .find(|app| app.name == name)
        .unwrap_or_else(|| panic!("应包含应用 {name}"))
}

#[test]
fn registry_normal_entry_builds_desktop_app_with_evidence_estimate_and_identity() {
    let temp = TempDir::new("reg-normal");
    let foo_dir = make_dir(&temp, "Apps\\Vendor\\FooApp");
    let bar_dir = make_dir(&temp, "Apps\\BarApp");
    let mut foo = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "FooApp-Key",
        "  Foo App  ",
    );
    foo.publisher = Some("  Vendor Co  ".to_owned());
    foo.display_version = Some("v".repeat(120));
    foo.install_location = Some(foo_dir.clone());
    foo.estimated_size = Some(" 2048 ".to_owned());
    foo.system_component = Some("0".to_owned());
    let mut bar = uninstall(
        RegistryHive::LocalMachine,
        RegistryView::Registry32,
        "BarKey",
        "Bar App",
    );
    bar.install_location = Some(bar_dir.clone());
    bar.estimated_size = Some("0".to_owned());
    let snapshot = RegistrySnapshot {
        uninstall: vec![foo, bar],
        ..RegistrySnapshot::default()
    };
    let env = registry_env(&temp, snapshot);
    let (apps, warnings) = registry_apps_ok(&env);
    assert!(warnings.is_empty(), "warnings={warnings:?}");
    assert_eq!(apps.len(), 2);

    let a = app_named(&apps, "Foo App");
    let expected_id = format!("app:{}", Info::id("reg:CurrentUser:FooApp-Key|Vendor Co"));
    assert_eq!(a.id, expected_id);
    assert_eq!(a.publisher, "Vendor Co");
    assert_eq!(a.version, "v".repeat(100));
    assert_eq!(a.kind, "桌面应用");
    assert_eq!(a.source, "当前用户登记 · 64 位");
    assert_eq!(a.exe, "");
    assert!(!a.background);
    assert_eq!(a.keys, vec![expected_id]);
    assert_eq!(a.estimate, Some(2048 * 1024));
    assert_eq!(a.note, "");
    assert_eq!(a.roots.len(), 1);
    assert_eq!(a.roots[0].path, foo_dir);
    assert_eq!(a.roots[0].role, "应用本体");
    assert_eq!(a.roots[0].source, "安装位置登记");

    let b = app_named(&apps, "Bar App");
    assert_eq!(
        b.id,
        format!("app:{}", Info::id("reg:LocalMachine:BarKey|"))
    );
    assert_eq!(b.source, "本机登记 · 32 位");
    assert_eq!(b.estimate, None);
    assert_eq!(b.roots.len(), 1);
    assert_eq!(b.roots[0].path, bar_dir);
    assert_eq!(b.roots[0].source, "安装位置登记");
}

#[test]
fn registry_filters_empty_name_system_component_parent_and_cleans_text() {
    let temp = TempDir::new("reg-filter");
    let mut no_name = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "NoName",
        "placeholder",
    );
    no_name.display_name = Some("  \t ".to_owned());
    let mut missing_name = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "MissingName",
        "placeholder",
    );
    missing_name.display_name = None;
    let mut system = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "SystemComp",
        "Hidden Component",
    );
    system.system_component = Some("1".to_owned());
    let mut child = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "ChildApp",
        "Child Entry",
    );
    child.parent_key_name = Some("ParentKey".to_owned());
    let mut comp0 = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "Comp0",
        "Visible Component",
    );
    comp0.system_component = Some("0".to_owned());
    let mut comp2 = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "Comp2",
        "Visible Other",
    );
    comp2.system_component = Some("2".to_owned());
    let mut blank_parent = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "BlankParent",
        "Visible Blank Parent",
    );
    blank_parent.parent_key_name = Some("   ".to_owned());
    let cleaned = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "Cleaned",
        "  Na\u{202e}me\u{1}  ",
    );
    let snapshot = RegistrySnapshot {
        uninstall: vec![
            no_name,
            missing_name,
            system,
            child,
            comp0,
            comp2,
            blank_parent,
            cleaned,
        ],
        ..RegistrySnapshot::default()
    };
    let env = registry_env(&temp, snapshot);
    let (apps, warnings) = registry_apps_ok(&env);
    assert!(warnings.is_empty(), "warnings={warnings:?}");
    let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "Visible Component",
            "Visible Other",
            "Visible Blank Parent",
            "Name"
        ]
    );
}

#[test]
fn registry_rejects_unreasonable_install_locations_and_notes_missing_root() {
    let temp = TempDir::new("reg-root");
    let generic = make_dir(&temp, "tools");
    let protected = make_dir(&temp, "ProtectedData");
    let mut env = test_env(&temp.norm);
    let windows = env.windows.clone();
    env.general = vec![protected.clone()];
    let mut in_windows = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "InWindows",
        "In Windows",
    );
    in_windows.install_location = Some(paths::combine(&windows, "Sub"));
    let mut generic_tools = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "GenericTools",
        "Generic Tools",
    );
    generic_tools.install_location = Some(generic);
    let mut protected_app = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "ProtectedApp",
        "Protected App",
    );
    protected_app.install_location = Some(protected);
    let mut root_only = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "RootOnly",
        "Root Drive App",
    );
    root_only.install_location = Some("C:\\".to_owned());
    let mut relative = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "Relative",
        "Relative App",
    );
    relative.install_location = Some("relative\\path".to_owned());
    env.registry = Some(RegistrySnapshot {
        uninstall: vec![
            in_windows,
            generic_tools,
            protected_app,
            root_only,
            relative,
        ],
        ..RegistrySnapshot::default()
    });
    let (apps, warnings) = registry_apps_ok(&env);
    assert!(warnings.is_empty(), "warnings={warnings:?}");
    assert_eq!(apps.len(), 5);
    for app in &apps {
        assert!(
            app.roots.is_empty(),
            "{} 不应有可靠根：{:?}",
            app.name,
            app.roots
        );
        assert_eq!(app.note, "没有可靠的安装目录，可手动关联");
        assert_eq!(app.source, "当前用户登记 · 64 位");
        assert_eq!(app.exe, "");
    }
}

#[test]
fn registry_msi_installer_root_only_for_windows_installer_one_and_braced_guid_key() {
    let temp = TempDir::new("reg-msi");
    let msi_dir = make_dir(&temp, "Apps\\MsiApp");
    let msi_dir2 = make_dir(&temp, "Apps\\MsiLower");
    let generic = make_dir(&temp, "tools");
    let guid = "{01234567-89AB-CDEF-0123-456789ABCDEF}".to_owned();
    let guid2 = "{11111111-2222-3333-4444-555555555555}".to_owned();
    let guid2_lower = guid2.to_ascii_lowercase();
    let guid_generic = "{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}".to_owned();
    let mut msi_app = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        &guid,
        "MSI App",
    );
    msi_app.windows_installer = Some("1".to_owned());
    let mut msi_lower = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        &guid2_lower,
        "MSI Lower",
    );
    msi_lower.windows_installer = Some("1".to_owned());
    let mut no_flag = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        &guid,
        "No Flag",
    );
    no_flag.publisher = Some("P1".to_owned());
    let mut flag_zero = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        &guid,
        "Flag Zero",
    );
    flag_zero.windows_installer = Some("0".to_owned());
    let mut flag_spaced = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        &guid,
        "Flag Spaced",
    );
    flag_spaced.windows_installer = Some(" 1".to_owned());
    let mut bad_key = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "Not-A-Guid-Key",
        "Bad Key",
    );
    bad_key.windows_installer = Some("1".to_owned());
    let mut generic_msi = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        &guid_generic,
        "Generic MSI",
    );
    generic_msi.windows_installer = Some("1".to_owned());
    let env = registry_env(
        &temp,
        RegistrySnapshot {
            uninstall: vec![
                msi_app,
                msi_lower,
                no_flag,
                flag_zero,
                flag_spaced,
                bad_key,
                generic_msi,
            ],
            msi_locations: vec![
                (guid.clone(), msi_dir.clone()),
                (guid2.clone(), msi_dir2.clone()),
                ("Not-A-Guid-Key".to_owned(), msi_dir.clone()),
                (guid_generic, generic),
            ],
            ..RegistrySnapshot::default()
        },
    );
    let (apps, warnings) = registry_apps_ok(&env);
    assert!(warnings.is_empty(), "warnings={warnings:?}");

    let a = app_named(&apps, "MSI App");
    assert_eq!(a.roots.len(), 1);
    assert_eq!(a.roots[0].path, msi_dir);
    assert_eq!(a.roots[0].role, "应用本体");
    assert_eq!(a.roots[0].source, "Windows Installer 产品登记");
    assert_eq!(a.note, "");

    // 小写 GUID 子键（仍合法 B 格式）；注入表键大写，按大小写不敏感匹配到 msi_dir2
    let b = app_named(&apps, "MSI Lower");
    assert_eq!(b.roots.len(), 1);
    assert_eq!(b.roots[0].path, msi_dir2);
    assert_eq!(b.roots[0].source, "Windows Installer 产品登记");

    for name in [
        "No Flag",
        "Flag Zero",
        "Flag Spaced",
        "Bad Key",
        "Generic MSI",
    ] {
        let app = app_named(&apps, name);
        assert!(
            app.roots.is_empty(),
            "{name} 不应走 MSI 根：{:?}",
            app.roots
        );
        assert_eq!(app.note, "没有可靠的安装目录，可手动关联");
    }
    // 未被 MSI 采用的条目不会得到 MSI 证据
    assert_eq!(app_named(&apps, "No Flag").roots.len(), 0);
}

#[test]
fn app_paths_complete_exe_via_stem_product_and_description_with_env_expansion() {
    let temp = TempDir::new("app-paths");
    let base = make_dir(&temp, "Apps");
    let foo_exe = touch(&temp, "Apps\\FooApp\\FooApp.exe");
    let zf_exe = touch(&temp, "Apps\\FooApp\\zf.exe");
    let foo_uninstall_exe = touch(&temp, "Apps\\Other\\FooUninstall.exe");
    let setup_exe = touch(&temp, "Apps\\Other\\SetupTool.exe");
    let missing_exe = temp.child("Apps\\Missing\\Missing.exe");
    let mut env = test_env(&temp.norm);
    let mut vars = CiMap::new();
    vars.insert("APPBASE", base);
    env.env_vars = Some(vars);
    env.file_version = Some(versions(&[
        (&zf_exe, "Zed Fancy", "Zed Utility"),
        (&foo_uninstall_exe, "Foo Uninstall", ""),
        (&setup_exe, "Setuptool", ""),
    ]));
    let app_paths = vec![
        app_path("FooApp.exe", "%appbase%\\FooApp\\FooApp.exe"),
        app_path("zf.exe", &zf_exe),
        app_path("WrongName.exe", &foo_exe),
        app_path("readme.txt", &foo_exe),
        app_path("FooUninstall.exe", &foo_uninstall_exe),
        app_path("SetupTool.exe", &setup_exe),
        app_path("Missing.exe", &missing_exe),
    ];
    let snapshot = RegistrySnapshot {
        uninstall: vec![
            uninstall(
                RegistryHive::CurrentUser,
                RegistryView::Registry64,
                "FooKey",
                "Foo App",
            ),
            uninstall(
                RegistryHive::CurrentUser,
                RegistryView::Registry64,
                "ZedProductKey",
                "Zed Fancy",
            ),
            uninstall(
                RegistryHive::CurrentUser,
                RegistryView::Registry64,
                "ZedDescKey",
                "Zed Utility",
            ),
            uninstall(
                RegistryHive::CurrentUser,
                RegistryView::Registry64,
                "WrongKey",
                "Wrong Name",
            ),
            uninstall(
                RegistryHive::CurrentUser,
                RegistryView::Registry64,
                "UninstKey",
                "Foo Uninstall",
            ),
            uninstall(
                RegistryHive::CurrentUser,
                RegistryView::Registry64,
                "SetupKey",
                "Setup Tool",
            ),
            uninstall(
                RegistryHive::CurrentUser,
                RegistryView::Registry64,
                "MissingKey",
                "Missing",
            ),
        ],
        app_paths: app_paths.clone(),
        ..RegistrySnapshot::default()
    };
    env.registry = Some(snapshot.clone());
    // 先直接验证索引：exe 主名、ProductName、FileDescription 建索引；跳过规则生效
    let token = CancelToken::new();
    let mut warnings = Vec::new();
    let index = registered_paths(&env, &snapshot, &mut warnings, &token).expect("构建索引");
    assert!(warnings.is_empty(), "warnings={warnings:?}");
    assert_eq!(
        index.get("fooapp").map(String::as_str),
        Some(foo_exe.as_str())
    );
    assert_eq!(
        index.get("zedfancy").map(String::as_str),
        Some(zf_exe.as_str())
    );
    assert_eq!(
        index.get("zedutility").map(String::as_str),
        Some(zf_exe.as_str())
    );
    for absent in [
        "wrongname",
        "readme",
        "foouninstall",
        "setuptool",
        "missing",
    ] {
        assert_eq!(index.get(absent), None, "{absent} 不应进入索引");
    }

    let (apps, warnings) = registry_apps_ok(&env);
    assert!(warnings.is_empty(), "warnings={warnings:?}");
    assert_eq!(apps.len(), 7);

    let foo = app_named(&apps, "Foo App");
    assert_eq!(foo.exe, foo_exe);
    assert_eq!(foo.source, "当前用户登记 · 64 位 / App Paths");
    assert_eq!(foo.kind, "桌面应用");
    assert_eq!(foo.roots.len(), 1);
    assert_eq!(foo.roots[0].path, temp.child("Apps\\FooApp"));
    assert_eq!(foo.roots[0].role, "应用本体");
    assert_eq!(foo.roots[0].source, "应用图标与目录匹配（推断）");
    assert_eq!(foo.note, "");

    // 通过 ProductName 建索引补全；目录名不匹配时退到“已知主程序”
    let zed = app_named(&apps, "Zed Fancy");
    assert_eq!(zed.exe, zf_exe);
    assert_eq!(zed.source, "当前用户登记 · 64 位 / App Paths");
    assert_eq!(zed.roots.len(), 1);
    assert_eq!(zed.roots[0].path, zf_exe);
    assert_eq!(zed.roots[0].role, "已知主程序");
    assert_eq!(zed.roots[0].source, "仅确认程序文件，非完整安装量");
    assert_eq!(zed.note, "当前只计入已识别的可执行文件");

    // 通过 FileDescription 建索引补全
    let utility = app_named(&apps, "Zed Utility");
    assert_eq!(utility.exe, zf_exe);
    assert_eq!(utility.source, "当前用户登记 · 64 位 / App Paths");
    assert_eq!(utility.note, "当前只计入已识别的可执行文件");

    for name in ["Wrong Name", "Foo Uninstall", "Setup Tool", "Missing"] {
        let app = app_named(&apps, name);
        assert_eq!(app.exe, "", "{name} 不应被补全");
        assert_eq!(app.source, "当前用户登记 · 64 位");
        assert!(app.roots.is_empty(), "{name} 不应有根：{:?}", app.roots);
        assert_eq!(app.note, "没有可靠的安装目录，可手动关联");
    }
}

#[test]
fn app_paths_ambiguity_blocks_completion_and_duplicate_entries_are_deduped() {
    let temp = TempDir::new("app-ambiguity");
    let exe_a = touch(&temp, "Apps\\DupA\\dup.exe");
    let exe_b = touch(&temp, "Apps\\DupB\\DUP.exe");
    let ambiguous = vec![app_path("dup.exe", &exe_a), app_path("DUP.exe", &exe_b)];
    let token = CancelToken::new();
    let mut warnings = Vec::new();

    let env = registry_env(
        &temp,
        RegistrySnapshot {
            app_paths: ambiguous.clone(),
            ..RegistrySnapshot::default()
        },
    );
    let snapshot = env.registry.clone().expect("注入快照");
    let index = registered_paths(&env, &snapshot, &mut warnings, &token).expect("构建索引");
    assert_eq!(index.get("dup").map(String::as_str), Some(""));

    let env = registry_env(
        &temp,
        RegistrySnapshot {
            uninstall: vec![uninstall(
                RegistryHive::CurrentUser,
                RegistryView::Registry64,
                "DupApp",
                "Dup",
            )],
            app_paths: ambiguous,
            ..RegistrySnapshot::default()
        },
    );
    let (apps, app_warnings) = registry_apps_ok(&env);
    assert!(app_warnings.is_empty(), "warnings={app_warnings:?}");
    let app = app_named(&apps, "Dup");
    assert_eq!(app.exe, "");
    assert_eq!(app.source, "当前用户登记 · 64 位");
    assert!(app.roots.is_empty());
    assert_eq!(app.note, "没有可靠的安装目录，可手动关联");

    // 同键同路径重复条目不构成歧义（seen 去重）
    let env = registry_env(
        &temp,
        RegistrySnapshot {
            app_paths: vec![app_path("dup.exe", &exe_a), app_path("dup.exe", &exe_a)],
            ..RegistrySnapshot::default()
        },
    );
    let snapshot = env.registry.clone().expect("注入快照");
    warnings.clear();
    let index = registered_paths(&env, &snapshot, &mut warnings, &token).expect("构建索引");
    assert_eq!(index.get("dup").map(String::as_str), Some(exe_a.as_str()));
}

#[test]
fn display_icon_and_uninstall_string_infer_candidate_directory_with_ascent_rules() {
    let temp = TempDir::new("candidate");
    let bin_exe = touch(&temp, "Apps\\FooApp\\bin\\fooapp.exe");
    let ver_exe = touch(&temp, "Apps\\WizApp\\2.0.1\\wizapp.exe");
    let deep_exe = touch(&temp, "Apps\\DeepApp\\bin\\x64\\win64\\app.exe");
    let uninstaller_exe = touch(&temp, "Apps\\Bar App\\unins000.exe");
    let program_exe = touch(&temp, "Program Files\\CustomVendor\\run.exe");
    let prog_icon_exe = touch(&temp, "Program Files\\SomeVendor\\progtool.exe");
    let env = registry_env(&temp, RegistrySnapshot::default());
    // 直接验证目录上溯与排除规则（不经过注册表条目）
    let ok_exe = touch(&temp, "Apps\\BazApp\\x64\\2.5.1\\bazapp.exe");
    assert_eq!(
        candidate_directory(&env, "Baz App", &ok_exe, true),
        temp.child("Apps\\BazApp")
    );
    let temp_exe = touch(&temp, "Temp\\FooApp\\fooapp.exe");
    assert_eq!(candidate_directory(&env, "Foo App", &temp_exe, true), "");
    let common_exe = touch(&temp, "ProgramData\\FooApp\\fooapp.exe");
    assert_eq!(candidate_directory(&env, "Foo App", &common_exe, true), "");
    let cf_exe = touch(&temp, "Program Files\\Common Files\\FooApp\\fooapp.exe");
    assert_eq!(candidate_directory(&env, "Foo App", &cf_exe, true), "");
    let cf86_exe = touch(
        &temp,
        "Program Files (x86)\\Common Files\\FooApp\\fooapp.exe",
    );
    assert_eq!(candidate_directory(&env, "Foo App", &cf86_exe, true), "");
    let generic_exe = touch(&temp, "tools\\fooapp.exe");
    assert_eq!(candidate_directory(&env, "Foo App", &generic_exe, true), "");

    let mut by_icon = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "FooIcon",
        "Foo App",
    );
    by_icon.display_icon = Some(format!("\"{bin_exe}\",0"));
    let mut by_version_dir = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "WizIcon",
        "Wiz App",
    );
    by_version_dir.display_icon = Some(ver_exe.clone());
    let mut deep = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "DeepIcon",
        "Deep App",
    );
    deep.display_icon = Some(deep_exe.clone());
    let mut by_uninstaller = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "BarUninstall",
        "Bar App",
    );
    by_uninstaller.uninstall_string = Some(format!("\"{uninstaller_exe}\" /S"));
    let mut by_program = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "WidgetUninstall",
        "Widget",
    );
    by_program.uninstall_string = Some(program_exe.clone());
    let mut bg = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "BgRuntime",
        "Foo App Runtime",
    );
    bg.display_icon = Some(bin_exe.clone());
    // Program Files 下、目录名不匹配，但版本信息 ProductName 命中 → (program && from_icon) 规则
    let mut prog_icon = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "ProgIcon",
        "Prog Thing",
    );
    prog_icon.display_icon = Some(prog_icon_exe.clone());
    let mut env = registry_env(
        &temp,
        RegistrySnapshot {
            uninstall: vec![
                by_icon,
                by_version_dir,
                deep,
                by_uninstaller,
                by_program,
                bg,
                prog_icon,
            ],
            ..RegistrySnapshot::default()
        },
    );
    // 只有合成版本表（不读真实版本资源）
    env.file_version = Some(versions(&[(&prog_icon_exe, "Prog Thing", "")]));
    let (apps, warnings) = registry_apps_ok(&env);
    assert!(warnings.is_empty(), "warnings={warnings:?}");

    // DisplayIcon（带引号与图标索引）→ 上溯 bin → 目录名匹配 → 应用图标证据
    let foo = app_named(&apps, "Foo App");
    assert_eq!(foo.exe, bin_exe);
    assert_eq!(foo.source, "当前用户登记 · 64 位");
    assert_eq!(foo.roots.len(), 1);
    assert_eq!(foo.roots[0].path, temp.child("Apps\\FooApp"));
    assert_eq!(foo.roots[0].source, "应用图标与目录匹配（推断）");
    assert_eq!(foo.note, "");

    // 版本号目录上溯 2.0.1 → WizApp 命中
    let wiz = app_named(&apps, "Wiz App");
    assert_eq!(wiz.exe, ver_exe);
    assert_eq!(wiz.roots.len(), 1);
    assert_eq!(wiz.roots[0].path, temp.child("Apps\\WizApp"));
    assert_eq!(wiz.roots[0].source, "应用图标与目录匹配（推断）");

    // 连续 3 层目录名（win64/x64/bin）上溯后已用完 3 次机会，未再检查 DeepApp → 无推断根，
    // 且主名 app.exe 与名称不匹配 → 无已知主程序根 → 通用 note（Exe 仍保留 DisplayIcon）
    let deep_app = app_named(&apps, "Deep App");
    assert_eq!(deep_app.exe, deep_exe);
    assert!(deep_app.roots.is_empty(), "{:?}", deep_app.roots);
    assert_eq!(deep_app.note, "没有可靠的安装目录，可手动关联");

    // UninstallString 推断（无 DisplayIcon）：目录名匹配 Bar App；Exe 仍为空
    let bar = app_named(&apps, "Bar App");
    assert_eq!(bar.exe, "");
    assert_eq!(bar.roots.len(), 1);
    assert_eq!(bar.roots[0].path, temp.child("Apps\\Bar App"));
    assert_eq!(bar.roots[0].source, "独立卸载程序目录（推断）");
    assert_eq!(bar.note, "");

    // from_icon=false 且位于 Program Files 下：首层目录直接采用
    let widget = app_named(&apps, "Widget");
    assert_eq!(widget.exe, "");
    assert_eq!(widget.roots.len(), 1);
    assert_eq!(
        widget.roots[0].path,
        temp.child("Program Files\\CustomVendor")
    );
    assert_eq!(widget.roots[0].source, "独立卸载程序目录（推断）");

    // 背景类名称不推断目录（即使 DisplayIcon 在可匹配的目录里），也不加已知主程序根
    let bg_app = app_named(&apps, "Foo App Runtime");
    assert!(bg_app.background);
    assert_eq!(bg_app.exe, bin_exe);
    assert!(bg_app.roots.is_empty(), "{:?}", bg_app.roots);
    assert_eq!(bg_app.note, "没有可靠的安装目录，可手动关联");

    // Program Files 下、目录名不匹配名称，但版本信息 ProductName 命中 →
    // `(program && from_icon && matches_exe)` 规则采用首层目录，证据为应用图标推断
    let prog = app_named(&apps, "Prog Thing");
    assert_eq!(prog.exe, prog_icon_exe);
    assert_eq!(prog.roots.len(), 1);
    assert_eq!(prog.roots[0].path, temp.child("Program Files\\SomeVendor"));
    assert_eq!(prog.roots[0].source, "应用图标与目录匹配（推断）");
    assert_eq!(prog.note, "");
}

#[test]
fn known_main_exe_requires_matches_exe_and_skips_banned_stems_and_background_names() {
    let temp = TempDir::new("known-main");
    let qn_exe = touch(&temp, "Apps\\Vendor\\qn.exe");
    let banned_exe = touch(&temp, "Apps\\Vendor\\QnUninstall.exe");
    let widget_exe = touch(&temp, "Apps\\Vendor\\widget.exe");
    let bg_exe = touch(&temp, "Apps\\Vendor\\fooapp.exe");
    let fd_exe = touch(&temp, "Apps\\Vendor\\fd.exe");
    let mut env = test_env(&temp.norm);
    env.file_version = Some(versions(&[
        (&qn_exe, "Quantum Notepad", ""),
        (&banned_exe, "Quantum Notepad", ""),
        (&widget_exe, "", ""),
        (&bg_exe, "Foo Runtime", ""),
        (&fd_exe, "", "Fancy Desc"),
    ]));
    let mut qn = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "QN",
        "Quantum Notepad",
    );
    qn.display_icon = Some(qn_exe.clone());
    let mut banned = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "QNBan",
        "Quantum Notepad Tool",
    );
    banned.display_icon = Some(banned_exe.clone());
    let mut widget = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "Widget",
        "Widget",
    );
    widget.display_icon = Some(widget_exe.clone());
    let mut bg = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "FooRuntime",
        "Foo Runtime",
    );
    bg.display_icon = Some(bg_exe.clone());
    let mut fd = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "FancyDesc",
        "Fancy Desc",
    );
    fd.display_icon = Some(fd_exe.clone());
    env.registry = Some(RegistrySnapshot {
        uninstall: vec![qn, banned, widget, bg, fd],
        ..RegistrySnapshot::default()
    });
    let (apps, warnings) = registry_apps_ok(&env);
    assert!(warnings.is_empty(), "warnings={warnings:?}");

    // 仅目录上溯不匹配，但版本 ProductName 命中 → 已知主程序根 + 专用 note
    let q = app_named(&apps, "Quantum Notepad");
    assert_eq!(q.exe, qn_exe);
    assert_eq!(q.roots.len(), 1);
    assert_eq!(q.roots[0].path, qn_exe);
    assert_eq!(q.roots[0].role, "已知主程序");
    assert_eq!(q.roots[0].source, "仅确认程序文件，非完整安装量");
    assert_eq!(q.note, "当前只计入已识别的可执行文件");
    assert_eq!(q.kind, "桌面应用");

    // 主名含 unins → matches_exe 拒绝（即使版本信息命中、目录名不匹配也不加根）
    let tool = app_named(&apps, "Quantum Notepad Tool");
    assert_eq!(tool.exe, banned_exe);
    assert!(tool.roots.is_empty(), "{:?}", tool.roots);
    assert_eq!(tool.note, "没有可靠的安装目录，可手动关联");

    // 版本表为空时仍可由 exe 主名匹配（widget.exe ↔ Widget）
    let w = app_named(&apps, "Widget");
    assert_eq!(w.exe, widget_exe);
    assert_eq!(w.roots.len(), 1);
    assert_eq!(w.roots[0].role, "已知主程序");
    assert_eq!(w.roots[0].path, widget_exe);
    assert_eq!(w.note, "当前只计入已识别的可执行文件");

    // 背景类名称（Runtime）不加已知主程序根
    let b = app_named(&apps, "Foo Runtime");
    assert!(b.background);
    assert_eq!(b.exe, bg_exe);
    assert!(b.roots.is_empty(), "{:?}", b.roots);
    assert_eq!(b.note, "没有可靠的安装目录，可手动关联");

    // 版本 FileDescription 命中名称（主名 fd 与目录 Vendor 均不匹配）→ 已知主程序根
    let f = app_named(&apps, "Fancy Desc");
    assert_eq!(f.exe, fd_exe);
    assert_eq!(f.roots.len(), 1);
    assert_eq!(f.roots[0].path, fd_exe);
    assert_eq!(f.roots[0].role, "已知主程序");
    assert_eq!(f.roots[0].source, "仅确认程序文件，非完整安装量");
    assert_eq!(f.note, "当前只计入已识别的可执行文件");

    // matches_exe 的禁用主名清单（全部 8 个）直接验证：不读文件、不读版本表
    for stem in [
        "install", "setup", "remove", "unins", "update", "launcher", "redist", "helper",
    ] {
        let fake = format!("C:\\Fake\\x{stem}Y.exe");
        assert!(!matches_exe(&env, "Alpha", &fake), "应拒绝主名 {stem}");
    }
}

#[test]
fn icon_resource_paths_never_become_exe_or_roots() {
    let temp = TempDir::new("icon-resource");
    let ico = touch(&temp, "Apps\\FooApp\\foo.ico");
    let mut entry = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "IconResource",
        "Foo App",
    );
    entry.display_icon = Some(ico);
    let env = registry_env(
        &temp,
        RegistrySnapshot {
            uninstall: vec![entry],
            ..RegistrySnapshot::default()
        },
    );
    let (apps, _) = registry_apps_ok(&env);
    let app = app_named(&apps, "Foo App");
    // 非 .exe 的图标资源路径不进入 Exe/根
    assert_eq!(app.exe, "");
    assert!(app.roots.is_empty());
    assert_eq!(app.note, "没有可靠的安装目录，可手动关联");
}

#[test]
fn executable_parsing_expands_env_and_requires_allowed_trailer_and_existing_local_file() {
    let temp = TempDir::new("exec-rules");
    let exe = touch(&temp, "Apps\\Foo\\foo.exe");
    let win_exe = touch(&temp, "Windows\\evil.exe");
    let _ = touch(&temp, "Foo.exe dir\\foo.exe");
    let mut env = test_env(&temp.norm);
    let mut vars = CiMap::new();
    vars.insert("APPROOT", temp.child("Apps"));
    env.env_vars = Some(vars);
    assert_eq!(executable(&env, &exe), exe);
    assert_eq!(executable(&env, &format!("  {exe}  ")), exe);
    assert_eq!(executable(&env, &format!("\"{exe}\"")), exe);
    assert_eq!(executable(&env, &format!("\"{exe}\",0")), exe);
    assert_eq!(executable(&env, &format!("{exe} /S")), exe);
    assert_eq!(executable(&env, r"%approot%\Foo\foo.exe"), exe);
    assert_eq!(executable(&env, "%MISSING%\\Foo\\foo.exe"), "");
    assert_eq!(executable(&env, &format!("{exe}1")), "");
    assert_eq!(executable(&env, &format!("{exe}.bak")), "");
    assert_eq!(executable(&env, &format!("{exe}extra")), "");
    assert_eq!(executable(&env, &win_exe), "");
    assert_eq!(executable(&env, r"relative\foo.exe"), "");
    assert_eq!(executable(&env, "not-an-exe"), "");
    assert_eq!(executable(&env, "   "), "");
    // `.exe` 后下一个字符在空白/逗号/引号集合里即可（引号之后忽略）
    assert_eq!(executable(&env, &format!("{exe}\"garbage")), exe);
    // 取第一个 `.exe`：目录名含 `.exe ` 会被截断成不存在的路径 → 拒绝。
    let dirlike = temp.child("Foo.exe dir\\foo.exe");
    assert_eq!(executable(&env, &dirlike), "");
}

#[test]
fn steam_app_sid_mapping_requires_common_dir_and_merges_with_manifest() {
    let temp = TempDir::new("steam-reg");
    let common = make_dir(&temp, "SteamLibrary\\steamapps\\common\\TF2");
    let common2 = make_dir(&temp, "SteamLibrary\\SteamApps\\Common\\CS");
    let outside = make_dir(&temp, "Other\\Game");
    let mut e440 = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "Steam App 440",
        "Team Fortress 2",
    );
    e440.install_location = Some(common.clone());
    e440.publisher = Some("Valve".to_owned());
    let mut e730 = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "steam app  730",
        "Counter-Strike",
    );
    e730.install_location = Some(common2.clone());
    let mut e0 = uninstall(
        RegistryHive::LocalMachine,
        RegistryView::Registry32,
        "Steam App 0",
        "Zero Game",
    );
    e0.install_location = Some(outside.clone());
    let e004 = uninstall(
        RegistryHive::LocalMachine,
        RegistryView::Registry32,
        "Steam App 004",
        "Leading Zero Game",
    );
    let eabc = uninstall(
        RegistryHive::LocalMachine,
        RegistryView::Registry32,
        "Steam App abc",
        "Alpha Game",
    );
    let mut e441 = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "Steam App 441",
        "Outside Game",
    );
    e441.install_location = Some(outside.clone());
    // Steam 条目不参与 App Paths 补全（条件 `sid == "" && icon == ""`）；这里放一个
    // 能按 ProductName 命中的 App Paths 条目，验证 Steam 条目的 exe/source 不受影响。
    let tf2_exe = touch(&temp, "Apps\\TF2\\TF2.exe");
    let mut env = registry_env(
        &temp,
        RegistrySnapshot {
            uninstall: vec![e440, e730, e0, e004, eabc, e441],
            app_paths: vec![app_path("TF2.exe", &tf2_exe)],
            ..RegistrySnapshot::default()
        },
    );
    env.file_version = Some(versions(&[(&tf2_exe, "Team Fortress 2", "")]));
    let (apps, warnings) = registry_apps_ok(&env);
    assert!(warnings.is_empty(), "warnings={warnings:?}");

    let tf = app_named(&apps, "Team Fortress 2");
    assert_eq!(tf.id, "steam:440");
    assert_eq!(tf.steam_id, "440");
    assert_eq!(tf.kind, "Steam 游戏");
    assert_eq!(tf.publisher, "Valve");
    assert_eq!(tf.exe, "");
    assert_eq!(tf.source, "当前用户登记 · 64 位");
    assert_eq!(tf.keys, vec!["steam:440".to_owned()]);
    assert_eq!(tf.note, "");
    assert_eq!(tf.roots.len(), 1);
    assert_eq!(tf.roots[0].path, common);
    assert_eq!(tf.roots[0].role, "游戏本体");
    assert_eq!(tf.roots[0].source, "安装位置登记");

    // 大小写不敏感前缀 + 多余空格 Trim；`\SteamApps\Common\` 大小写不敏感保留安装目录
    let cs = app_named(&apps, "Counter-Strike");
    assert_eq!(cs.id, "steam:730");
    assert_eq!(cs.steam_id, "730");
    assert_eq!(cs.kind, "Steam 游戏");
    assert_eq!(cs.roots.len(), 1);
    assert_eq!(cs.roots[0].path, common2);

    // 无效 Steam 数字（0 / 前导零 / 非数字）→ sid 失效，按桌面应用处理
    let zero = app_named(&apps, "Zero Game");
    assert_eq!(zero.steam_id, "");
    assert_eq!(zero.kind, "桌面应用");
    assert_eq!(
        zero.id,
        format!("app:{}", Info::id("reg:LocalMachine:Steam App 0|"))
    );
    assert_eq!(zero.roots.len(), 1);
    assert_eq!(zero.roots[0].path, outside);
    for name in ["Leading Zero Game", "Alpha Game"] {
        let app = app_named(&apps, name);
        assert_eq!(app.steam_id, "");
        assert_eq!(app.kind, "桌面应用");
        assert!(app.roots.is_empty(), "{name} 无安装目录：{:?}", app.roots);
        assert_eq!(app.note, "没有可靠的安装目录，可手动关联");
    }

    // 有效 sid 但安装目录不含 `\steamapps\common\` → 丢弃安装目录 → 无可靠目录 note
    let outside_app = app_named(&apps, "Outside Game");
    assert_eq!(outside_app.id, "steam:441");
    assert_eq!(outside_app.steam_id, "441");
    assert_eq!(outside_app.kind, "Steam 游戏");
    assert!(outside_app.roots.is_empty(), "{:?}", outside_app.roots);
    assert_eq!(outside_app.note, "没有可靠的安装目录，可手动关联");

    // 与 Steam 本地清单应用按 `steam:<sid>` 合并（add_or_merge）
    let manifest = Installed {
        id: "steam:440".to_owned(),
        name: "Team Fortress 2".to_owned(),
        publisher: "Steam".to_owned(),
        kind: "Steam 游戏".to_owned(),
        source: "Steam 本地清单".to_owned(),
        steam_id: "440".to_owned(),
        roots: vec![RootInfo {
            path: tf.roots[0].path.clone(),
            role: "游戏本体".to_owned(),
            source: "appmanifest_440.acf".to_owned(),
            ..RootInfo::default()
        }],
        keys: vec!["steam:440".to_owned()],
        ..Installed::default()
    };
    let mut map = AppMap::new();
    add_or_merge(&mut map, manifest);
    add_or_merge(&mut map, tf.clone());
    assert_eq!(map.items.len(), 1);
    let merged = &map.items[0];
    assert_eq!(merged.id, "steam:440");
    assert_eq!(merged.source, "Steam 本地清单 / 当前用户登记 · 64 位");
    assert_eq!(merged.publisher, "Valve");
    assert_eq!(merged.roots.len(), 1);
    assert_eq!(merged.roots[0].source, "appmanifest_440.acf");
    assert_eq!(merged.keys, vec!["steam:440".to_owned()]);
}

#[test]
fn discover_runs_registry_stage_between_steam_and_packages_with_sanitized_warnings() {
    let temp = TempDir::new("discover-reg");
    let install_dir = make_dir(&temp, "Apps\\AlphaSuite");
    let mut alpha = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "Alpha-Key-Secret",
        "Alpha Suite",
    );
    alpha.install_location = Some(install_dir.clone());
    let mut env = registry_env(
        &temp,
        RegistrySnapshot {
            uninstall: vec![alpha],
            app_paths_inaccessible: 1,
            uninstall_inaccessible: 2,
            uninstall_skipped: 3,
            ..RegistrySnapshot::default()
        },
    );
    env.packages = Some(PackageCatalog {
        entries: vec![crate::win::RegisteredPackage {
            location: temp.child("Program Files\\WindowsApps\\Contoso_1.0_x64__abc"),
            family: "Contoso.App_abc".to_owned(),
            full_name: "Contoso.App_1.0_x64__abc".to_owned(),
            title: "商店示例".to_owned(),
            role: "应用包".to_owned(),
        }],
        unavailable: 0,
        complete: true,
    });
    let progress: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let token = CancelToken::new();
    let result = discover(
        &Snapshot::default(),
        &CiMap::new(),
        &env,
        &token,
        Some(&|info| progress.borrow_mut().push(info.detail)),
        false,
    )
    .expect("发现成功");
    let details = progress.borrow().clone();
    let steam_pos = details
        .iter()
        .position(|d| d == "读取 Steam 本地清单")
        .expect("Steam 阶段 progress");
    let reg_pos = details
        .iter()
        .position(|d| d == "检查当前用户与本机应用登记")
        .expect("注册表阶段 progress");
    let pkg_pos = details
        .iter()
        .position(|d| d == "核对当前用户的商店应用")
        .expect("商店应用阶段 progress");
    assert!(
        steam_pos < reg_pos && reg_pos < pkg_pos,
        "details={details:?}"
    );

    let found = app_named(&result.apps, "Alpha Suite");
    assert_eq!(
        found.id,
        format!("app:{}", Info::id("reg:CurrentUser:Alpha-Key-Secret|"))
    );
    assert_eq!(found.kind, "桌面应用");
    assert_eq!(found.source, "当前用户登记 · 64 位");
    assert_eq!(found.roots.len(), 1);
    assert_eq!(found.roots[0].path, install_dir);
    assert_eq!(found.roots[0].role, "应用本体");
    assert_eq!(found.roots[0].source, "安装位置登记");
    assert_eq!(found.note, "");
    assert!(result.apps.iter().any(|a| a.id == "msix:Contoso.App_abc"));

    // 警告按组重复追加（不去重），最后一条汇总“有 N 条应用记录无法读取”
    let inaccessible = result
        .warnings
        .iter()
        .filter(|w| w.as_str() == "部分应用登记项不可访问")
        .count();
    assert_eq!(inaccessible, 3, "warnings={:?}", result.warnings);
    assert_eq!(
        result
            .warnings
            .iter()
            .filter(|w| w.as_str() == "有 3 条应用记录无法读取")
            .count(),
        1,
        "warnings={:?}",
        result.warnings
    );
    for warning in &result.warnings {
        assert!(
            !warning.contains("Alpha")
                && !warning.contains("Secret")
                && !warning.contains("Contoso"),
            "警告不得含键名/路径/用户名：{warning}"
        );
    }

    // manual_only：不执行 Steam/注册表/商店发现（也不产生其警告）
    let token2 = CancelToken::new();
    let manual = discover(
        &Snapshot::default(),
        &CiMap::new(),
        &env,
        &token2,
        None,
        true,
    )
    .expect("手工模式发现成功");
    assert!(manual.apps.is_empty());
    assert!(manual.warnings.is_empty());
}

#[test]
fn registry_cancellation_is_not_swallowed_in_discover() {
    let temp = TempDir::new("discover-cancel");
    let mut entry = uninstall(
        RegistryHive::CurrentUser,
        RegistryView::Registry64,
        "CancelKey",
        "Cancel App",
    );
    entry.install_location = Some(make_dir(&temp, "Apps\\CancelApp"));
    let env = registry_env(
        &temp,
        RegistrySnapshot {
            uninstall: vec![entry],
            ..RegistrySnapshot::default()
        },
    );
    let cancelled = CancelToken::new();
    cancelled.cancel();
    let mut warnings = Vec::new();
    let err = registry_apps(&env, &mut warnings, &cancelled).expect_err("预取消必须失败");
    assert!(is_cancelled_error(&err), "{err}");
    let empty_env = registry_env(&temp, RegistrySnapshot::default());
    let err =
        registry_apps(&empty_env, &mut warnings, &cancelled).expect_err("空快照预取消也必须失败");
    assert!(is_cancelled_error(&err), "{err}");
    assert!(warnings.is_empty(), "取消不应产生 warnings：{warnings:?}");

    // discover：在进入注册表阶段前的 progress 回调中取消 → 取消错误从注册表阶段传播
    let token = CancelToken::new();
    let trigger = token.clone();
    let progress = move |info: ProgressInfo| {
        if info.detail == "检查当前用户与本机应用登记" {
            trigger.cancel();
        }
    };
    let err = discover(
        &Snapshot::default(),
        &CiMap::new(),
        &env,
        &token,
        Some(&progress),
        false,
    )
    .expect_err("取消必须返回错误");
    assert!(is_cancelled_error(&err), "{err}");
}

#[test]
fn simplify_name_match_version_parse_and_environment_helpers_follow_contract() {
    assert_eq!(simplify("Foo App 2.0!"), "fooapp20");
    assert_eq!(simplify("微信 电脑版"), "微信电脑版");
    assert!(name_matches("Foo App", "fooapp"));
    assert!(!name_matches("ab", "xabx"));
    assert!(!name_matches("abc", "xxabcxx"));
    assert!(name_matches("abcd", "xxabcdxx"));
    assert!(name_matches("游戏", "我的游戏盒子"));
    assert!(!name_matches("a", "a"));
    assert!(name_matches("ab", "AB"));
    assert!(!name_matches("", "x"));

    assert!(is_version_component("1.2"));
    assert!(is_version_component("1.2.3"));
    assert!(is_version_component("1.2.3.4"));
    assert!(is_version_component("10.0.19041.0"));
    assert!(is_version_component("01.002"));
    for not_version in [
        "1",
        "1.2.3.4.5",
        "v1.2",
        "1.2-beta",
        "",
        "1.",
        ".2",
        "1.2.3.abc",
        "-1.2",
    ] {
        assert!(!is_version_component(not_version), "{not_version}");
    }

    let temp = TempDir::new("pure-rules");
    let mut env = test_env(&temp.norm);
    let mut vars = CiMap::new();
    vars.insert("APPBASE", r"X:\Apps".to_owned());
    vars.insert("EMPTY", String::new());
    env.env_vars = Some(vars);
    assert_eq!(
        expand_environment_variables(&env, r"%appbase%\Foo"),
        r"X:\Apps\Foo"
    );
    assert_eq!(expand_environment_variables(&env, r"%EMPTY%\Foo"), r"\Foo");
    assert_eq!(
        expand_environment_variables(&env, r"%MISSING%\Foo"),
        r"%MISSING%\Foo"
    );
    assert_eq!(expand_environment_variables(&env, "%%"), "%%");
    assert_eq!(expand_environment_variables(&env, "abc%"), "abc%");
    assert_eq!(
        expand_environment_variables(&env, "%APPBASE%%APPBASE%"),
        r"X:\AppsX:\Apps"
    );
    assert_eq!(expand_environment_variables(&env, "no vars"), "no vars");

    assert!(background("Foo Runtime"));
    assert!(background("中文 运行库"));
    assert!(!background("Normal App"));

    assert_eq!(parse_estimated_kb(" 2048 "), Some(2048));
    assert_eq!(parse_estimated_kb("+7"), Some(7));
    assert_eq!(parse_estimated_kb("0"), None);
    assert_eq!(parse_estimated_kb("-5"), None);
    assert_eq!(parse_estimated_kb("abc"), None);
    assert_eq!(parse_estimated_kb(""), None);
    assert_eq!(parse_estimated_kb("9223372036854775808"), None);
    assert_eq!(
        parse_estimated_kb("9007199254740991"),
        Some(9007199254740991)
    );
    assert_eq!(parse_estimated_kb("9007199254740992"), None);
}
