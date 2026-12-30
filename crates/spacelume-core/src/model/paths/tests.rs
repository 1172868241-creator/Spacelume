//! `crates/spacelume-core/src/model/paths.rs` 的单元测试。

use super::*;

#[test]
fn drive_paths_and_roots() {
    assert!(is_drive_path("C:\\"));
    assert!(is_drive_path("c:\\dir"));
    assert!(!is_drive_path("C:"));
    assert!(!is_drive_path("\\\\server\\share"));
    assert!(!is_drive_path(""));
    assert_eq!(root_of("c:\\dir"), "C:\\");
    assert_eq!(root_of("dir"), "");
}

#[test]
fn same_under_inside() {
    assert!(same("C:\\Games\\App\\", "c:\\games\\app"));
    assert!(!same("", ""));
    assert!(!same("C:\\Games\\App", "C:\\Games\\App2"));
    assert!(under("C:\\Games\\App\\x", "C:\\Games\\App"));
    assert!(under("C:\\Games\\App\\x", "C:\\Games\\App\\"));
    assert!(!under("C:\\Games\\App", "C:\\Games\\App"));
    assert!(!under("C:\\Games\\App2", "C:\\Games\\App"));
    assert!(!under("C:\\x", ""));
    assert!(inside("C:\\Games\\App", "c:\\games\\app\\"));
    assert!(inside("C:\\Games\\App\\x", "C:\\Games\\App"));
}

#[test]
fn combine_matches_dotnet_for_relative_names() {
    assert_eq!(combine("C:\\dir", "name"), "C:\\dir\\name");
    assert_eq!(combine("C:\\dir\\", "name"), "C:\\dir\\name");
    assert_eq!(combine("C:\\dir", ""), "C:\\dir");
    assert_eq!(combine("C:\\dir", "C:\\abs"), "C:\\abs");
}

#[test]
fn filename_and_extension_match_dotnet_edges() {
    assert_eq!(file_name("C:\\dir\\file.txt"), "file.txt");
    assert_eq!(file_name("C:\\dir\\"), "");
    assert_eq!(file_name("C:"), "");
    assert_eq!(file_name("file"), "file");

    assert_eq!(extension(".git"), ".git");
    assert_eq!(extension("foo."), "");
    assert_eq!(extension("a.b.c"), ".c");
    assert_eq!(extension("C:\\x.y\\file"), "");
    assert_eq!(extension("C:\\x.y\\file.txt"), ".txt");
    assert_eq!(extension("file"), "");

    assert_eq!(file_name_without_extension(".git"), "");
    assert_eq!(file_name_without_extension(".."), ".");
    assert_eq!(file_name_without_extension("foo."), "foo");
    assert_eq!(file_name_without_extension("a.b.c"), "a.b");
    assert_eq!(file_name_without_extension("C:\\x.y\\file.txt"), "file");
    assert_eq!(file_name_without_extension("file"), "file");

    assert_eq!(change_extension("x.idx", ".val"), "x.val");
    assert_eq!(change_extension("C:\\a\\toc.v1", ".val"), "C:\\a\\toc.val");
    assert_eq!(change_extension("noext", ".val"), "noext.val");
    assert_eq!(change_extension(".git", ".val"), ".val");
    assert_eq!(change_extension("a.", ".val"), "a.val");
}

#[test]
fn directory_name_matches_dotnet_core() {
    assert_eq!(directory_name("C:\\"), None);
    assert_eq!(directory_name(""), None);
    assert_eq!(directory_name("C:\\MyDir"), Some("C:\\"));
    assert_eq!(directory_name("C:\\MyDir\\"), Some("C:\\MyDir"));
    assert_eq!(directory_name("C:\\MyDir\\Sub"), Some("C:\\MyDir"));
    assert_eq!(directory_name("C:\\MyDir\\Sub\\"), Some("C:\\MyDir\\Sub"));
    assert_eq!(directory_name("MyDir"), Some(""));
    assert_eq!(directory_name("MyDir\\Sub"), Some("MyDir"));
}

#[test]
fn normalize_resolves_dots_and_quotes() {
    assert_eq!(normalize(" c:/Steam\\steamapps "), "C:\\Steam\\steamapps");
    assert_eq!(normalize("\"C:\\Steam\\\""), "C:\\Steam");
    assert_eq!(normalize("C:\\a\\..\\b"), "C:\\b");
    assert_eq!(normalize("C:\\a\\..\\.."), "C:\\");
    assert_eq!(normalize("C:\\a\\.\\b\\\\c"), "C:\\a\\b\\c");
    assert_eq!(normalize("relative\\path"), "");
    assert_eq!(normalize(""), "");
    assert_eq!(normalize("C:\\a:b"), "");
    assert_eq!(normalize("C:\\a*b"), "");
    // 逃逸尝试：规范化后落在 common 之外
    let common = "C:\\Steam\\steamapps\\common";
    let p = normalize(&combine(common, "..\\..\\escape"));
    assert!(!under(&p, common));
    assert_eq!(p, "C:\\Steam\\escape");
}

#[test]
fn invalid_chars_and_hex() {
    assert!(is_valid_file_name_chars("Sample"));
    assert!(!is_valid_file_name_chars("a/b"));
    assert!(!is_valid_file_name_chars("a|b"));
    assert!(!is_valid_file_name_chars("a\u{1}b"));
    assert!(is_hex_digit('a') && is_hex_digit('F') && is_hex_digit('0'));
    assert!(!is_hex_digit('g'));
}
