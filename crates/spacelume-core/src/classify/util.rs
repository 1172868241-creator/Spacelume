//! 分类/归属里用到的格式与命名判定：版本号、GUID N 格式以及若干文件名/目录名规则的
//! 手写展开（不引入 regex 依赖）。

use crate::model::ci::{ends_with_ci, starts_with_ci};

/// 版本号格式：2–4 段以 `.` 分隔的非负十进制整数（每段 ≤ `i32::MAX`），
/// 允许首尾空白；返回段数。
pub fn version_parts(s: &str) -> Option<usize> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let parts: Vec<&str> = t.split('.').collect();
    if parts.len() < 2 || parts.len() > 4 {
        return None;
    }
    for p in &parts {
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let value = p.parse::<u64>().ok()?;
        if value > i32::MAX as u64 {
            return None;
        }
    }
    Some(parts.len())
}

/// 字符串是否为合法版本号。
pub fn version_try_parse(s: &str) -> bool {
    version_parts(s).is_some()
}

/// 字符串是否为带 Revision 的 4 段版本号。
pub fn version_has_revision(s: &str) -> bool {
    version_parts(s) == Some(4)
}

/// 是否为 GUID 的 N 格式：恰好 32 个十六进制字符（无连字符）。
pub fn is_guid_n(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `[\w-]+` 的近似：Unicode 字母/数字、下划线或连字符（目录名都是 ASCII，差异可忽略）。
fn is_word_or_dash(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

fn all_word_or_dash(s: &str) -> bool {
    !s.is_empty() && s.chars().all(is_word_or_dash)
}

/// `iconcache_<名称>.db`（大小写不敏感，名称由字母/数字/下划线/连字符组成）。
pub fn is_iconcache_db(name: &str) -> bool {
    match strip_affixes(name, "iconcache_", ".db") {
        Some(mid) => all_word_or_dash(mid),
        None => false,
    }
}

/// `thumbcache_<名称>.db`（大小写不敏感，名称由字母/数字/下划线/连字符组成）。
pub fn is_thumbcache_db(name: &str) -> bool {
    match strip_affixes(name, "thumbcache_", ".db") {
        Some(mid) => all_word_or_dash(mid),
        None => false,
    }
}

fn strip_affixes<'a>(value: &'a str, prefix: &str, suffix: &str) -> Option<&'a str> {
    if value.len() < prefix.len() + suffix.len() {
        return None;
    }
    if !starts_with_ci(value, prefix) || !ends_with_ci(value, suffix) {
        return None;
    }
    value.get(prefix.len()..value.len() - suffix.len())
}

/// NVIDIA 安装器组件目录，如 `Display.Driver.{GUID}`，大小写敏感；
/// GUID 含连字符共 36 个十六进制字符。
pub fn is_nvidia_driver_dir(name: &str) -> bool {
    for prefix in ["Display.Driver.{", "HDAudio.Driver.{"] {
        if let Some(rest) = name.strip_prefix(prefix)
            && let Some(body) = rest.strip_suffix('}')
        {
            return body.len() == 36 && body.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
        }
    }
    false
}

/// PyCharm 版本目录：`PyCharm` + 4 位数字 + `.数字` + 可选 `.数字` +
/// 可选 `_old_caches_<名称>`（大小写不敏感）。
pub fn is_pycharm_version_dir(name: &str) -> bool {
    let Some(rest) = strip_prefix_ci(name, "PyCharm") else {
        return false;
    };
    let bytes = rest.as_bytes();
    let mut pos = 0usize;
    // \d{4}
    if bytes.len() < 4 || !bytes[..4].iter().all(u8::is_ascii_digit) {
        return false;
    }
    pos += 4;
    // \.\d+
    if !consume_dot_digits(bytes, &mut pos) {
        return false;
    }
    // (?:\.\d+)?
    if bytes.get(pos) == Some(&b'.') && !consume_dot_digits(bytes, &mut pos) {
        return false;
    }
    // (?:_old_caches_[\w-]+)?$
    if pos == bytes.len() {
        return true;
    }
    let tail = &rest[pos..];
    let Some(suffix) = strip_prefix_ci(tail, "_old_caches_") else {
        return false;
    };
    all_word_or_dash(suffix)
}

fn consume_dot_digits(bytes: &[u8], pos: &mut usize) -> bool {
    if bytes.get(*pos) != Some(&b'.') {
        return false;
    }
    let start = *pos + 1;
    let mut end = start;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end == start {
        return false;
    }
    *pos = end;
    true
}

fn strip_prefix_ci<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    if starts_with_ci(value, prefix) {
        value.get(prefix.len()..)
    } else {
        None
    }
}

fn four_digit_groups(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Puppeteer 的 `win32-1.2.3.4` / `win64-1.2.3.4` 平台目录（大小写不敏感）。
pub fn is_puppeteer_platform_dir(name: &str) -> bool {
    let Some(rest) = strip_prefix_ci(name, "win32-").or_else(|| strip_prefix_ci(name, "win64-"))
    else {
        return false;
    };
    four_digit_groups(rest)
}

/// Chrome/headless shell 的 Windows 平台目录（大小写不敏感）。
pub fn is_chrome_win_dir(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "chrome-win32"
            | "chrome-win64"
            | "chrome-headless-shell-win32"
            | "chrome-headless-shell-win64"
    )
}

/// Antigravity 名称或带版本号的形式（大小写不敏感）：
/// `Antigravity` / `Google Antigravity` / `Google Antigravity 1.2` / `Antigravity 2.0.1.3`。
pub fn is_antigravity_name(name: &str) -> bool {
    let rest = strip_prefix_ci(name, "Google ").unwrap_or(name);
    let Some(rest) = strip_prefix_ci(rest, "Antigravity") else {
        return false;
    };
    if rest.is_empty() {
        return true;
    }
    // 版本：` ` + 数字 + (`.` 数字){1,3}
    let Some(digits_rest) = rest.strip_prefix(' ') else {
        return false;
    };
    let parts: Vec<&str> = digits_rest.split('.').collect();
    if parts.len() < 2 || parts.len() > 4 {
        return false;
    }
    parts
        .iter()
        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// 本应用自身数据目录的数据库文件名判定（大小写不敏感）：
/// `space.db`、`index.db` 或 `index-<32 位十六进制>.db`（这些 `.db` 文件均可带
/// `-shm`/`-wal`/`-journal` 后缀），以及 `before-v<数字>-<数字>-<6 或 32 位十六进制>.db`。
pub fn is_manager_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("before-v") {
        // before-v<digits>-<digits>-<hex6|hex32>.db
        let Some(dash) = rest.find('-') else {
            return false;
        };
        let (v, rest) = rest.split_at(dash);
        if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let rest = &rest[1..];
        let Some(dash2) = rest.find('-') else {
            return false;
        };
        let (n, rest) = rest.split_at(dash2);
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let rest = &rest[1..];
        let Some(body) = rest.strip_suffix(".db") else {
            return false;
        };
        return (body.len() == 6 || body.len() == 32)
            && body.bytes().all(|b| b.is_ascii_hexdigit());
    }
    let body = if let Some(rest) = lower.strip_prefix("space.db") {
        rest
    } else if let Some(rest) = lower.strip_prefix("index-") {
        // index-<32hex>.db(?:-suffix)? —— 注意 pattern 的后缀在 ".db" 之后
        if rest.len() < 32 + 3 {
            return false;
        }
        let (hex, tail) = rest.split_at(32);
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        let Some(tail) = tail.strip_prefix(".db") else {
            return false;
        };
        return matches!(tail, "" | "-shm" | "-wal" | "-journal");
    } else if let Some(rest) = lower.strip_prefix("index.db") {
        rest
    } else {
        return false;
    };
    matches!(body, "" | "-shm" | "-wal" | "-journal")
}

/// 非空且全部为 ASCII 十进制数字（`QQ Files` 账户目录名判定用）。
pub fn is_decimal_digits(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())
}

/// 是否含 Windows 文件/文件夹名不能使用的字符（Steam `installdir` 校验用）。
pub fn has_invalid_file_name_char(s: &str) -> bool {
    s.chars()
        .any(crate::model::paths::is_invalid_file_name_char)
}

#[cfg(test)]
mod tests;
