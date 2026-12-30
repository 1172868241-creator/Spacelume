//! `crates/spacelume-core/src/classify/product_artwork.rs` 的单元测试。

use super::*;

#[test]
fn ignore_filters_auxiliary_executables() {
    for yes in [
        "unins000.exe",
        "Uninstall.exe",
        "uninstall_helper.exe",
        "setup.exe",
        "C:\\Games\\Setup Game.exe",
        "UnityCrashHandler64.exe",
        "MyUpdater.exe",
        "GameOverlayUI.exe",
        "steamwebhelper.exe",
        "dllhost.exe",
        "ApplicationFrameHost.exe",
        "uninst.exe",
        "ErrorReporter.exe",
        "vcredist_x64.exe",
        "MyHelper.exe",
        "SomeService.exe",
        "some_installer.exe",
        "repair.exe",
        "diagnostic_tool.exe",
        "AntiCheat.exe",
        "bootstrapper.exe",
        "webview2.exe",
        "Squirrel.exe",
        "cefsubprocess.exe",
        "update.exe",
        "cmd.exe",
        "powershell.exe",
        "rundll32.exe",
        "msiexec.exe",
    ] {
        assert!(ignore(yes), "应忽略: {yes}");
    }
    for no in [
        "Game.exe",
        "Endfield.exe",
        "C:\\Games\\Demo\\game.exe",
        "cloudmusic.exe",
        "Launcher.exe",
        "ServiceHub.exe", // 不是以 service 结尾
        "",
    ] {
        assert!(!ignore(no), "不应忽略: {no}");
    }
    // 前缀匹配是 starts_with：setupx 也算
    assert!(ignore("setupx.exe"));
}

#[test]
fn ignore_uses_filename_only_not_directories() {
    // 目录名含 setup 但文件名是 game.exe → 不忽略
    assert!(!ignore("C:\\setup\\game.exe"));
    // 文件本身以 unins 开头 → 忽略
    assert!(ignore("C:\\Games\\unins000.exe"));
    // 仅取最后一段文件名（斜杠/盘符）
    assert!(ignore("C:/Games/unins000.exe"));
    assert!(!ignore("C:\\installer\\game.exe"));
}
