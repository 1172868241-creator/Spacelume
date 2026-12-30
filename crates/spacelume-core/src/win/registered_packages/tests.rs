//! `crates/spacelume-core/src/win/registered_packages.rs` 的单元测试。

use super::*;
use crate::win::cancel::is_cancelled_error;
use windows::core::HRESULT;

fn pkg(location: &str, family: &str, full_name: &str, role: &str) -> RegisteredPackage {
    RegisteredPackage {
        location: location.to_owned(),
        family: family.to_owned(),
        full_name: full_name.to_owned(),
        title: "测试".to_owned(),
        role: role.to_owned(),
    }
}

#[test]
fn belongs_to_checks_scope_family_names_and_windows_apps_parent() {
    let good = pkg(
        "C:\\Program Files\\WindowsApps\\Contoso.App_1.0.0.0_x64__abc123",
        "Contoso.App_abc123",
        "Contoso.App_1.0.0.0_x64__abc123",
        "应用包",
    );
    assert!(good.belongs_to("C:\\"));
    assert!(good.belongs_to("c:\\program files\\"));
    assert!(!good.belongs_to("D:\\"));
    // scope 是"位置严格在其之下"的祖先前缀（不包含相等）；WindowsApps 目录是其祖先 → true。
    assert!(good.belongs_to("C:\\Program Files\\WindowsApps"));
    // 位置自身作为 scope → Under 不含相等 → false。
    assert!(!good.belongs_to("C:\\Program Files\\WindowsApps\\Contoso.App_1.0.0.0_x64__abc123"));

    // 目录名不等于全名 → false。
    let mut wrong_name = good.clone();
    wrong_name.full_name = "Other_1.0.0.0_x64__abc123".into();
    assert!(!wrong_name.belongs_to("C:\\"));

    // 父目录不是 WindowsApps → false。
    let wrong_parent = pkg(
        "D:\\Games\\Pkg_1.0_x64__abc",
        "Pkg_abc",
        "Pkg_1.0_x64__abc",
        "应用包",
    );
    assert!(!wrong_parent.belongs_to("D:\\"));

    // 家族/全名为空 → false。
    let mut no_family = good.clone();
    no_family.family = "   ".into();
    assert!(!no_family.belongs_to("C:\\"));
    let mut no_full = good.clone();
    no_full.full_name.clear();
    assert!(!no_full.belongs_to("C:\\"));
}

#[test]
fn role_helpers_and_default() {
    let d = RegisteredPackage::default();
    assert_eq!(d.role, "应用包");
    assert!(!d.is_framework());
    assert!(pkg("C:\\WindowsApps\\x", "f", "x", "应用框架").is_framework());
    assert!(!pkg("C:\\WindowsApps\\x", "f", "x", "应用资源包").is_framework());
}

#[test]
fn optional_field_is_negative_hresult() {
    let missing = WinError::from_hresult(HRESULT(0x8007_0002u32 as i32)); // HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)
    assert!(optional_field(&missing));
    let access = WinError::from_hresult(HRESULT(0x8007_0005u32 as i32));
    assert!(optional_field(&access));
}

#[test]
fn inspect_rejects_untrusted_or_unnormalized_locations_without_opening_them() {
    let volume = VolumeInfo {
        id: "\\\\?\\Volume{test}-00000000".into(),
        root: "C:\\".into(),
        label: String::new(),
        format: "NTFS".into(),
        online: true,
        removable: false,
        total: 0,
        free: 0,
        available: 0,
        cluster: 0,
        last_seen: 0,
        capacity: None,
        journal: 0,
        cursor: 0,
        generation: 0,
    };
    let unnormalized = pkg(
        "c:\\Program Files\\WindowsApps\\Contoso.App_1.0.0.0_x64__abc123",
        "Contoso.App_abc123",
        "Contoso.App_1.0.0.0_x64__abc123",
        "应用包",
    );
    // belongs_to 忽略大小写为 true，但 Location 未规范化（盘符未大写）→
    // inspect 在打开任何句柄之前就拒绝（不访问磁盘）。
    assert!(unnormalized.belongs_to("C:\\"));
    let err = unnormalized
        .inspect(&volume, "C:\\")
        .expect_err("未规范化路径必须被拒绝");
    assert!(err.to_string().contains("登记位置所在卷、路径或属性不符"));

    // 不在 WindowsApps 下 → belongs_to false → Inspect 直接拒绝（不会触碰合成/真实路径）。
    let outside = pkg(
        "C:\\Program Files\\Other\\Contoso.App_1.0.0.0_x64__abc123",
        "Contoso.App_abc123",
        "Contoso.App_1.0.0.0_x64__abc123",
        "应用包",
    );
    let err = outside
        .inspect(&volume, "C:\\")
        .expect_err("非 WindowsApps 位置必须被拒绝");
    assert!(err.to_string().contains("登记位置所在卷、路径或属性不符"));
}

#[test]
fn catalog_default_is_complete_and_empty() {
    let c = PackageCatalog::default();
    assert!(c.complete);
    assert!(c.entries.is_empty());
    assert_eq!(c.unavailable, 0);
}

#[test]
fn current_enumerates_registered_packages_read_only() {
    let token = CancelToken::new();
    let catalog = PackageCatalog::current(&token, None).expect("未取消时不应失败");
    eprintln!(
        "[win-test] PackageCatalog::current complete={} entries={} unavailable={}",
        catalog.complete,
        catalog.entries.len(),
        catalog.unavailable
    );
    // 真实机器上通常有若干注册包；没有任何包（精简系统）也合法。
    // 无论 WinRT 枚举是否被环境禁用，结果结构必须自洽。
    if !catalog.complete {
        assert!(catalog.unavailable > 0 || catalog.entries.is_empty());
    }
    for entry in &catalog.entries {
        assert!(
            entry.belongs_to(&ntfs::root(&entry.location)),
            "条目必须归属所在卷根"
        );
        assert!(!entry.role.is_empty());
        assert!(!entry.title.is_empty());
        assert!(!entry.is_framework() || entry.role == "应用框架");
    }
}

#[test]
fn family_filter_only_returns_that_family() {
    // 取一个真实存在的包族做过滤；环境不可用（枚举失败/为空）时跳过。
    let token = CancelToken::new();
    let all = match PackageCatalog::current(&token, None) {
        Ok(c) => c,
        Err(_) => return,
    };
    let Some(first) = all.entries.first() else {
        return;
    };
    let filtered = match PackageCatalog::current(&token, Some(&first.family)) {
        Ok(c) => c,
        Err(_) => return,
    };
    assert!(
        filtered
            .entries
            .iter()
            .all(|e| ci_eq(&e.family, &first.family))
    );
    assert!(filtered.entries.iter().any(|e| e.family == first.family));
}

#[test]
fn cancelled_token_is_propagated_or_reported_as_incomplete() {
    let token = CancelToken::new();
    token.cancel();
    match PackageCatalog::current(&token, None) {
        Err(err) => assert!(is_cancelled_error(&err)),
        Ok(cat) => {
            // WinRT 环境本身不可用（PackageManager 构造/枚举失败）时也返回不完整目录。
            assert!(!cat.complete || cat.entries.is_empty());
        }
    }
}
