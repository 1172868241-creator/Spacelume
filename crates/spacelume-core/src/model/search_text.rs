//! 名称查找的 Unicode 折叠键 / 包含判定 / SQLite 别名与模式。
//!
//! 仅用于名称查找；路径、卷、实体和归属身份仍以原始记录为准。
//! `key` 使用 `unicode-normalization` 做 NFC；
//! `&str` 不可能含孤立代理项，无需为孤立代理做额外回退分支。

use unicode_normalization::UnicodeNormalization;

/// 名称查找的静态工具。
pub struct SearchText;

impl SearchText {
    /// 折叠键：`NFC → 大写 → NFC`；空串 → 空串。
    pub fn key(value: &str) -> String {
        if value.is_empty() {
            return String::new();
        }
        let nfc: String = value.nfc().collect();
        nfc.to_uppercase().nfc().collect()
    }

    /// 包含判定：查询词 `key` 应已由 [`SearchText::key`] 归一化。
    ///
    /// `value` 为空 → `key` 为空才命中；基本名（ASCII + CJK 基本区 U+4E00..U+9FFF）走
    /// 大小写不敏感的逐字符子串匹配；其余先 [`SearchText::key`] 再按序数包含。
    pub fn contains(value: &str, key: &str) -> bool {
        if value.is_empty() {
            return key.is_empty();
        }
        if Self::is_basic_name(value) {
            ordinal_ignore_case_contains(value, key)
        } else {
            Self::key(value).contains(key)
        }
    }

    /// 是否为基本名：仅 ASCII 与 CJK 基本区（U+4E00..U+9FFF）返回 true，其余返回 false。
    fn is_basic_name(value: &str) -> bool {
        value.chars().all(|c| {
            let u = c as u32;
            u < 128 || (0x4e00..=0x9fff).contains(&u)
        })
    }

    /// 生成别名：基本名/空 → `""`；
    /// 折叠键与原名在长度或逐字符（仅 ASCII 小写转大写后）不同 → 返回 `key`；否则 `""`。
    ///
    /// 按 Unicode 标量逐位比较；扩展长度的大写映射（ß→SS）走长度不等分支返回 `key`。
    pub fn alias(value: &str) -> String {
        if value.is_empty() || Self::is_basic_name(value) {
            return String::new();
        }
        let key = Self::key(value);
        let mut original_chars = value.chars();
        let mut key_chars = key.chars();
        loop {
            match (original_chars.next(), key_chars.next()) {
                (None, None) => return String::new(),
                (Some(original), Some(k)) => {
                    let upper_original = if original.is_ascii_lowercase() {
                        original.to_ascii_uppercase()
                    } else {
                        original
                    };
                    if upper_original != k {
                        return key;
                    }
                }
                _ => return key,
            }
        }
    }

    /// SQLite `LIKE` 模式 `%key%`：转义 `\`、`%`、`_`。
    pub fn pattern(key: &str) -> String {
        let mut out = String::with_capacity(key.len() + 4);
        out.push('%');
        for c in key.chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '%' => out.push_str("\\%"),
                '_' => out.push_str("\\_"),
                other => out.push(other),
            }
        }
        out.push('%');
        out
    }
}

fn ci_char_eq(a: char, b: char) -> bool {
    if a == b {
        return true;
    }
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(&b)
    } else {
        a.to_uppercase().eq(b.to_uppercase())
    }
}

/// 大小写不敏感的逐字符子串包含判定。
fn ordinal_ignore_case_contains(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle.as_bytes();
        if n.len() > h.len() {
            return false;
        }
        return h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    let h: Vec<char> = haystack.chars().collect();
    let n: Vec<char> = needle.chars().collect();
    if n.len() > h.len() {
        return false;
    }
    (0..=h.len() - n.len()).any(|start| {
        n.iter()
            .enumerate()
            .all(|(j, &nb)| ci_char_eq(h[start + j], nb))
    })
}

#[cfg(test)]
mod tests;
