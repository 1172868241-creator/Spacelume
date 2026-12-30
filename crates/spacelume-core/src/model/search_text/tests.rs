//! `crates/spacelume-core/src/model/search_text.rs` 的单元测试。

use super::*;

#[test]
fn key_normalizes_nfc_and_uppercases() {
    assert_eq!(SearchText::key(""), "");
    assert_eq!(SearchText::key("écran"), "ÉCRAN");
    // 组合字符 e + ◌́ 与预组合字符 é 折叠为同一键
    assert_eq!(SearchText::key("e\u{301}cran"), SearchText::key("écran"));
    assert_eq!(SearchText::key("e\u{301}"), "É");
    assert_eq!(SearchText::key("αθήνα"), "ΑΘΉΝΑ");
    assert_eq!(SearchText::key("\t文A"), "\t文A");
    assert_eq!(SearchText::key("普通-YeAR_100%.txt"), "普通-YEAR_100%.TXT");
}

#[test]
fn contains_basic_and_non_basic_names() {
    assert!(SearchText::contains("", ""));
    assert!(!SearchText::contains("", "A"));
    assert!(SearchText::contains(
        "普通-YeAR_100%.txt",
        &SearchText::key("year")
    ));
    assert!(SearchText::contains(
        "普通-YeAR_100%.txt",
        &SearchText::key("%")
    ));
    assert!(SearchText::contains(
        "普通-YeAR_100%.txt",
        &SearchText::key("_")
    ));
    assert!(!SearchText::contains(
        "普通-YeAR_100%.txt",
        &SearchText::key("100X")
    ));
    assert!(SearchText::contains("汉字_foo", &SearchText::key("FOO")));
    assert!(SearchText::contains(
        "临界一\u{9fff}",
        &SearchText::key("\u{9fff}")
    ));
    // 非基本名（含组合字符/非 ASCII 大小写）走 NFC 折叠
    assert!(SearchText::contains("é", &SearchText::key("e\u{301}")));
    assert!(SearchText::contains("e\u{301}", &SearchText::key("é")));
    assert!(SearchText::contains(
        "档案—ÉCRAN-ΑΘΉΝΑ.txt",
        &SearchText::key("αθήνα")
    ));
    assert!(SearchText::contains(
        "目录_άβατο%.txt",
        &SearchText::key("άβατο")
    ));
    assert!(SearchText::contains(
        "🌱中文_ë.txt",
        &SearchText::key("🌱中")
    ));
    assert!(SearchText::contains(
        "🌱中文_ë.txt",
        &SearchText::key("中文")
    ));
    assert!(SearchText::contains("`%;--`", &SearchText::key("%;--")));
    // key 为空串时任何非空值都包含
    assert!(SearchText::contains("x", ""));
}

#[test]
fn alias_only_when_folding_changes_something_beyond_ascii_lowercase() {
    // ASCII 基本名 → 空别名
    assert_eq!(SearchText::alias(""), "");
    assert_eq!(SearchText::alias("普通-YeAR_100%.txt"), "");
    assert_eq!(SearchText::alias("汉字_foo"), "");
    // 非 ASCII 大写变化 → 别名
    assert_eq!(SearchText::alias("écran"), "ÉCRAN");
    assert_eq!(SearchText::alias("αθήνα"), "ΑΘΉΝΑ");
    // 组合字符 → key 更短
    assert_eq!(SearchText::alias("e\u{301}"), "É");
    // 扩展大写长度
    assert_eq!(SearchText::alias("ß"), "SS");
    // 已经是全大写的非基本名：逐位与 key 相同 → 不需要别名
    assert_eq!(SearchText::alias("ÉCRAN"), "");
}

#[test]
fn pattern_escapes_like_old_replace_chain() {
    assert_eq!(SearchText::pattern(""), "%%");
    assert_eq!(SearchText::pattern("abc"), "%abc%");
    assert_eq!(SearchText::pattern("100%_d"), "%100\\%\\_d%");
    assert_eq!(SearchText::pattern("a\\b"), "%a\\\\b%");
    assert_eq!(SearchText::pattern("a\\%_"), "%a\\\\\\%\\_%");
    assert_eq!(SearchText::pattern("';--"), "%';--%");
}
