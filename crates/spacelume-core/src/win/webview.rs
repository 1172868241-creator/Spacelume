//! WebView2 运行时用户数据目录定位。
//!
//! WebView2 在未指定用户数据目录时默认写到 `%LOCALAPPDATA%\<应用标识>\EBWebView`，
//! 会离开产品自己的数据目录（项目根下 `date\`）。启动时在创建窗口前把进程环境变量
//! `WEBVIEW2_USER_DATA_FOLDER` 指向 `<数据目录>\WebView2`，让运行时缓存
//! 也落回产品自己的数据目录；不创建用户文件、不修改持久化系统环境。若外部已经设置该
//! 环境变量（开发/调试显式覆盖），保持外部值不变。

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::System::Environment::SetEnvironmentVariableW;

/// WebView2 读取的用户数据目录环境变量名。
pub const USER_DATA_FOLDER_ENV: &str = "WEBVIEW2_USER_DATA_FOLDER";

/// 产品自己的 WebView2 数据目录：`<数据目录>\WebView2`（数据目录默认是项目根下的 `date\`）；
/// 不访问文件系统。
pub fn user_data_folder(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("WebView2")
}

/// 若进程环境里尚未设置 `WEBVIEW2_USER_DATA_FOLDER`，将其设为 `path`。
///
/// - `Ok(true)`：本次成功设置（仅影响当前进程及其子进程，不写系统环境）；
/// - `Ok(false)`：外部已设置该变量（保持外部覆盖，不覆盖调试/便携场景）；
/// - `Err`：变量名或值含 NUL 等导致 Win32 拒绝。
pub fn set_default_user_data_folder(path: &Path) -> std::io::Result<bool> {
    if std::env::var_os(USER_DATA_FOLDER_ENV).is_some_and(|value| !value.is_empty()) {
        return Ok(false);
    }
    let name = wide(OsStr::new(USER_DATA_FOLDER_ENV));
    let value = wide(path.as_os_str());
    // Safety: `name` 与 `value` 都是以 0 结尾的 UTF-16 缓冲区，在调用期间保持存活且不被修改；
    // `SetEnvironmentVariableW` 只读取这两个指针，不同步持有它们。
    let ok = unsafe { SetEnvironmentVariableW(name.as_ptr(), value.as_ptr()) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(true)
}

/// 转为 NUL 结尾的 UTF-16（Win32 环境变量 API 需要）。
fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_folder_lives_under_data_directory() {
        assert_eq!(
            user_data_folder(Path::new("E:\\Spacelume\\date")),
            Path::new("E:\\Spacelume\\date\\WebView2")
        );
    }

    #[test]
    fn wide_encoding_is_nul_terminated_utf16() {
        let encoded = wide(OsStr::new("Spacelume"));
        assert_eq!(
            encoded,
            vec![
                b'S' as u16,
                b'p' as u16,
                b'a' as u16,
                b'c' as u16,
                b'e' as u16,
                b'l' as u16,
                b'u' as u16,
                b'm' as u16,
                b'e' as u16,
                0
            ]
        );
        assert_eq!(encoded.last().copied(), Some(0));
    }
}
