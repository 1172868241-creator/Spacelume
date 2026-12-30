//! 本地程序名判定与单调时钟。
//!
//! 提供 CPU/宿主进程名判断与 [`get_tick_count_64`]（`ChangeFeed` 默认时钟用）；
//! 不做窗口监听与输入采集。

use super::util::{ci_eq, file_name};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;

const HOSTS: &[&str] = &[
    "rundll32.exe",
    "svchost.exe",
    "dllhost.exe",
    "ApplicationFrameHost.exe",
    "RuntimeBroker.exe",
    "conhost.exe",
    "msiexec.exe",
    "msedgewebview2.exe",
    "sihost.exe",
    "SearchUI.exe",
    "SearchApp.exe",
    "consent.exe",
];

const SIDECARS: &[&str] = &[
    "crashpad_handler.exe",
    "updater.exe",
    "update.exe",
    "msedgeupdate.exe",
    "googleupdate.exe",
    "steamwebhelper.exe",
    "squirrel.exe",
    "reporter.exe",
    "installer.exe",
    "uninstaller.exe",
    "setup.exe",
    "crashreportclient.exe",
];

/// 系统启动以来的毫秒数（单调，不回绕）。
pub fn get_tick_count_64() -> i64 {
    // Safety: GetTickCount64 无参数、无指针；返回值为 ULONGLONG，毫秒计数远小于 i64 上限。
    unsafe { GetTickCount64() as i64 }
}

/// 排除宿主进程、更新/报告 sidecar 与 `unins*` 后的文件名是否为主程序可执行文件。
///
/// 空路径或取不到文件名时返回 false。
pub fn is_main_executable(path: &str) -> bool {
    let name = file_name(path);
    if name.is_empty() {
        return false;
    }
    let uninstaller = name
        .as_bytes()
        .get(..5)
        .is_some_and(|head| head.eq_ignore_ascii_case(b"unins"));
    !uninstaller
        && !HOSTS.iter().any(|h| ci_eq(name, h))
        && !SIDECARS.iter().any(|s| ci_eq(name, s))
}

#[cfg(test)]
mod tests;
