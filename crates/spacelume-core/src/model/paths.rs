//! 纯字符串的 Windows 路径工具（安全 Rust，不触碰文件系统）。
//!
//! 覆盖盘符路径判定/归一化/根路径/包含关系、路径拼接，以及文件名、扩展名与目录名的纯字符串
//! 处理。分类/归属与 Steam 解析只依赖这些纯逻辑，故放 model 供 model/classify 共用；
//! `win::ntfs` 可复用或保持各自实现。
//!
//! 边界约定：
//! - `extension(".git") == ".git"`，`extension("foo.") == ""`；
//! - `file_name_without_extension("..") == "."`，`file_name_without_extension(".git") == ""`；
//! - `directory_name("C:\\MyDir\\") == Some("C:\\MyDir")`，`directory_name("C:\\MyDir") == Some("C:\\")`，
//!   `directory_name("C:\\") == None`（相对单名 `"MyDir"` 返回 `Some("")`）。

use super::ci::{ci_eq, starts_with_ci};

/// 是否为盘符绝对路径（如 `C:\foo`）。
pub fn is_drive_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

/// 盘符根路径：`C:\foo` → `C:\`；非盘符绝对路径 → `""`。
pub fn root_of(path: &str) -> String {
    if is_drive_path(path) {
        let first = path.as_bytes()[0].to_ascii_uppercase() as char;
        format!("{first}:\\")
    } else {
        String::new()
    }
}

/// 非空、去尾随 `\`、大小写不敏感相等；空串与空串**不**相等。
pub fn same(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && ci_eq(a.trim_end_matches('\\'), b.trim_end_matches('\\'))
}

/// `path` 在 `parent` 之下（不含相等）。
pub fn under(path: &str, parent: &str) -> bool {
    if parent.is_empty() || path.is_empty() {
        return false;
    }
    let prefix = format!("{}\\", parent.trim_end_matches('\\'));
    path.len() >= prefix.len() && starts_with_ci(path, &prefix)
}

/// 同路径或在其下。
pub fn inside(path: &str, parent: &str) -> bool {
    same(path, parent) || under(path, parent)
}

/// 拼接目录与名称：`name` 为空时返回 `dir`；`name` 是盘符路径或以分隔符开头时原样返回；
/// `dir` 为空时返回 `name`。
///
/// 主要配合相对名称使用（无根路径）。
pub fn combine(dir: &str, name: &str) -> String {
    if name.is_empty() {
        return dir.to_string();
    }
    if is_drive_path(name) || name.starts_with('\\') || name.starts_with('/') {
        return name.to_string();
    }
    if dir.is_empty() {
        return name.to_string();
    }
    if dir.ends_with('\\') || dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}\\{name}")
    }
}

/// 取文件名：最后一个 `\`、`/` 或 `:` 之后的部分；`"C:"`、末尾带分隔符 → `""`。
pub fn file_name(path: &str) -> &str {
    let b = path.as_bytes();
    let mut i = b.len();
    while i > 0 {
        i -= 1;
        let c = b[i];
        if c == b'\\' || c == b'/' || c == b':' {
            return &path[i + 1..];
        }
    }
    path
}

/// 取扩展名：文件名最后一个 `.` 起的后缀；末尾为 `.` 或没有后缀 → `""`。
/// 注意 `".git"` 的扩展名是 `".git"`（分类规则依赖此行为）。
pub fn extension(path: &str) -> &str {
    let name = file_name(path);
    match name.rfind('.') {
        Some(i) if i != name.len() - 1 => &name[i..],
        _ => "",
    }
}

/// 取无扩展名的文件名：文件名最后一个 `.` 之前的部分。
pub fn file_name_without_extension(path: &str) -> &str {
    let name = file_name(path);
    match name.rfind('.') {
        Some(i) => &name[..i],
        None => name,
    }
}

/// 取目录名：
/// - 末尾有分隔符：去掉尾随分隔符后原样返回（`C:\MyDir\` → `C:\MyDir`）；
/// - 否则取最后一个分隔符之前；盘符根目录本身返回 `None`；相对单名返回 `Some("")`。
pub fn directory_name(path: &str) -> Option<&str> {
    if path.is_empty() {
        return None;
    }
    let root_len = if is_drive_path(path) { 3 } else { 0 };
    if path.len() <= root_len {
        return None;
    }
    let b = path.as_bytes();
    let last = b[path.len() - 1];
    if last == b'\\' || last == b'/' {
        let mut end = path.len();
        while end > root_len && (b[end - 1] == b'\\' || b[end - 1] == b'/') {
            end -= 1;
        }
        if end <= root_len {
            return None;
        }
        return Some(&path[..end]);
    }
    let mut idx = None;
    let mut i = path.len();
    while i > 0 {
        i -= 1;
        if b[i] == b'\\' || b[i] == b'/' {
            idx = Some(i);
            break;
        }
    }
    match idx {
        None => Some(""),
        Some(i) if i < root_len => Some(&path[..root_len]),
        Some(i) => Some(&path[..i]),
    }
}

/// 替换扩展名（`new_ext` 含前导点，如 `".val"`）。
pub fn change_extension(path: &str, new_ext: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    let name = file_name(path);
    let prefix = &path[..path.len() - name.len()];
    match name.rfind('.') {
        Some(i) => format!("{}{}{}", prefix, &name[..i], new_ext),
        None => format!("{path}{new_ext}"),
    }
}

/// 规范化盘符绝对路径（纯字符串）：解析 `.`/`..`、统一分隔符、盘符字母转大写、去尾随 `\`；
/// 只接受本机盘符绝对路径，不访问当前目录与文件系统。
///
/// 非法输入 / 规范化失败 → `""`。
pub fn normalize(input: &str) -> String {
    if input.trim().is_empty() {
        return String::new();
    }
    let trimmed = input.trim().trim_matches('"');
    let p = trimmed.replace('/', "\\");
    if !is_drive_path(&p)
        || p.as_bytes()[2..].contains(&b':')
        || p.chars()
            .any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*' | '\0'))
    {
        return String::new();
    }
    let mut stack: Vec<&str> = Vec::new();
    for seg in p[3..].split('\\') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }
    let drive = (p.as_bytes()[0].to_ascii_uppercase() as char).to_string();
    if stack.is_empty() {
        format!("{drive}:\\")
    } else {
        format!("{drive}:\\{}", stack.join("\\"))
    }
}

/// 是否为文件名非法字符（`" < > | : * ? \ /` 与控制字符）。
pub fn is_invalid_file_name_char(c: char) -> bool {
    matches!(c, '"' | '<' | '>' | '|' | ':' | '*' | '?' | '\\' | '/') || (c as u32) <= 0x1f
}

/// 文件名是否全部由合法字符组成。
pub fn is_valid_file_name_chars(name: &str) -> bool {
    !name.chars().any(is_invalid_file_name_char)
}

/// 是否为 ASCII 十六进制数字（32/16 位十六进制键校验用）。
pub fn is_hex_digit(c: char) -> bool {
    c.is_ascii_hexdigit()
}

#[cfg(test)]
mod tests;
