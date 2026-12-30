//! `crates/spacelume-core/src/win/local_program.rs` 的单元测试。

use super::*;

#[test]
fn real_program_names_are_main_executables() {
    assert!(is_main_executable(
        "C:\\Program Files\\Valve\\Steam\\steam.exe"
    ));
    assert!(is_main_executable("D:/Games/Game/game.exe"));
    assert!(is_main_executable("game.exe"));
    assert!(!is_main_executable(""));
    assert!(!is_main_executable("C:\\Apps\\"));
    assert!(!is_main_executable("C:\\"));
}

#[test]
fn hosts_and_sidecars_are_excluded_case_insensitively() {
    for host in [
        "rundll32.exe",
        "SVCHOST.EXE",
        "ApplicationFrameHost.exe",
        "conhost.exe",
        "SearchUI.exe",
    ] {
        assert!(
            !is_main_executable(&format!("C:\\Windows\\System32\\{host}")),
            "{host}"
        );
    }
    for side in [
        "crashpad_handler.exe",
        "Updater.exe",
        "steamwebhelper.exe",
        "Squirrel.exe",
        "setup.exe",
        "crashreportclient.exe",
    ] {
        assert!(!is_main_executable(&format!("C:\\Apps\\{side}")), "{side}");
    }
    // 仅按完整文件名比较，不做子串匹配。
    assert!(is_main_executable("C:\\Apps\\my-updater.exe"));
    assert!(is_main_executable("C:\\Apps\\setup-tool.exe"));
    assert!(is_main_executable("C:\\Apps\\svchost.exe.bak"));
}

#[test]
fn uninstallers_prefixed_with_unins_are_excluded() {
    assert!(!is_main_executable("C:\\Apps\\unins000.exe"));
    assert!(!is_main_executable("C:\\Apps\\UNINSTALL.EXE"));
    assert!(!is_main_executable("unins.exe"));
    assert!(!is_main_executable("C:\\Apps\\uninstaller.exe")); // sidecar 列表也含 uninstaller.exe
    assert!(!is_main_executable("C:\\Apps\\uninspired.exe")); // unins 前缀
    assert!(is_main_executable("C:\\Apps\\unin.exe")); // 不足 unins 前缀
}

#[test]
fn tick_count_is_monotonic_milliseconds() {
    let a = get_tick_count_64();
    // 机器开机后 tick 必然 > 0；两次读数不回退。
    assert!(a >= 0);
    let b = get_tick_count_64();
    assert!(b >= a);
}
