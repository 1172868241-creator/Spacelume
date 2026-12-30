//! `win/` 内部小工具：宽字符转换、UTF-16LE 解码、错误构造。
//!
//! 大小写比较/键、文本清理与文件名提取统一复用 `model` 的纯字符串实现
//! （[`crate::model::ci`]、[`crate::model::models::Info::clean`]、
//! [`crate::model::paths::file_name`]），不在 `win/` 再维护第二份。

use crate::error::SpacelumeError;
use windows_sys::Win32::Foundation::GetLastError;

pub(crate) use crate::model::ci::{ci_eq, ci_key};

/// UTF-16（带结尾 NUL）编码，供 Win32 `*W` API 使用。
///
/// 每次调用分配一次 `Vec<u16>`，在末尾附带 NUL 码元。
pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 解码 UTF-16LE 字节序列，最多扫描 `max_units` 个码元，在第一个 NUL 码元处停止；
/// 空输入或只有 NUL → `Some("")`；含未配对代理项 → `None`（不 panic、不做有损替换）。
///
/// 奇数尾部字节被忽略（调用方决定是否要求偶数字节）；`max_units` 大于可用码元数时按可用数截断。
pub(crate) fn decode_utf16le_until_nul(bytes: &[u8], max_units: usize) -> Option<String> {
    let limit = (bytes.len() / 2).min(max_units);
    let (pairs, _) = bytes[..limit * 2].as_chunks::<2>();
    let mut units = Vec::with_capacity(limit);
    for &pair in pairs {
        let unit = u16::from_le_bytes(pair);
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    String::from_utf16(&units).ok()
}

/// 读 `GetLastError()`；仅紧跟在失败的 Win32 调用之后使用。
///
/// # Safety
///
/// `GetLastError` 无参数、无指针；调用方必须理解它只反映当前线程最近一次 Win32 调用的错误。
pub(crate) fn last_error() -> u32 {
    // Safety: GetLastError 无前置条件，返回当前线程的最后错误码。
    unsafe { GetLastError() }
}

/// 文本清理（上限 256 字符）：直接复用 [`crate::model::models::Info::clean`]。
pub(crate) fn clean_text(s: &str) -> String {
    crate::model::models::Info::clean(s, 256)
}

/// 构造普通 I/O 错误（`SpacelumeError::Io`，保留消息文本）。
pub(crate) fn io_other(message: &str) -> SpacelumeError {
    SpacelumeError::Io(std::io::Error::other(message))
}

/// 判断错误是否为指定 Win32 错误码。
pub(crate) fn is_win32_code(err: &SpacelumeError, code: u32) -> bool {
    matches!(err, SpacelumeError::Win32 { code: c, .. } if *c == code)
}

/// 按 Windows 规则取路径中的文件名：复用 [`crate::model::paths::file_name`]。
pub(crate) fn file_name(path: &str) -> &str {
    crate::model::paths::file_name(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_appends_nul() {
        let w = wide("C:\\测试");
        assert_eq!(w.last(), Some(&0));
        assert_eq!(w.len(), "C:\\测试".encode_utf16().count() + 1);
        assert!(wide("").len() == 1);
    }

    #[test]
    fn decode_utf16le_until_nul_stops_at_nul_and_respects_limit() {
        let mut bytes: Vec<u8> = "AB中文".encode_utf16().flat_map(u16::to_le_bytes).collect();
        bytes.extend_from_slice(&[0, 0, b'X', 0]);
        assert_eq!(
            decode_utf16le_until_nul(&bytes, usize::MAX).as_deref(),
            Some("AB中文")
        );
        assert_eq!(decode_utf16le_until_nul(&bytes, 3).as_deref(), Some("AB中"));
        assert_eq!(decode_utf16le_until_nul(&bytes, 0).as_deref(), Some(""));
        assert_eq!(decode_utf16le_until_nul(&[], 10).as_deref(), Some(""));
        // 未配对代理项 → None；奇数尾部字节忽略。
        assert!(decode_utf16le_until_nul(&0xD800u16.to_le_bytes(), 1).is_none());
        assert_eq!(
            decode_utf16le_until_nul(&[b'A', 0, b'B'], 10).as_deref(),
            Some("A")
        );
    }

    #[test]
    fn ci_eq_and_key_ignore_ascii_case() {
        assert!(ci_eq("WindowsApps", "windowsapps"));
        assert!(!ci_eq("C:\\A\\B", "c:/a/b")); // 分隔符不归一化：反斜杠与正斜杠不等价
        assert!(!ci_eq("a", "b"));
        assert!(!ci_eq("", "a"));
        // 键复用 model::ci::ci_key（统一大写；仅作为内部哈希键使用）。
        assert_eq!(ci_key("C:\\Foo\\BAR"), "C:\\FOO\\BAR");
        assert!(ci_eq("路径", "路径"));
    }

    #[test]
    fn clean_text_matches_old_rules() {
        assert_eq!(clean_text("  正常名称  "), "正常名称");
        assert_eq!(clean_text("   "), "");
        assert_eq!(clean_text("a\u{0}b\u{202e}c"), "abc");
        let long = "字".repeat(300);
        assert_eq!(clean_text(&long).chars().count(), 256);
    }

    #[test]
    fn file_name_windows_rules() {
        assert_eq!(file_name("C:\\Apps\\Steam.exe"), "Steam.exe");
        assert_eq!(file_name("C:/Apps/Steam.exe"), "Steam.exe");
        assert_eq!(file_name("Steam.exe"), "Steam.exe");
        assert_eq!(file_name("C:\\Apps\\"), "");
        assert_eq!(file_name("C:\\"), "");
        assert_eq!(file_name("C:"), "");
        assert_eq!(file_name(""), "");
    }
}
