//! `crates/spacelume-core/src/classify/util.rs` 的单元测试。

use super::*;

#[test]
fn version_parsing_matches_dotnet() {
    assert_eq!(version_parts("1.2"), Some(2));
    assert_eq!(version_parts("1.2.3"), Some(3));
    assert_eq!(version_parts("1.2.3.4"), Some(4));
    assert_eq!(version_parts(" 1.2 "), Some(2));
    assert_eq!(version_parts("01.02"), Some(2));
    assert_eq!(version_parts("1.2.3.4.5"), None);
    assert_eq!(version_parts("1..2"), None);
    assert_eq!(version_parts("1.2."), None);
    assert_eq!(version_parts("1"), None);
    assert_eq!(version_parts("1.-2"), None);
    assert_eq!(version_parts("1.2.a"), None);
    assert_eq!(version_parts("1.2.3.2147483648"), None);
    assert_eq!(version_parts("1.2.3.2147483647"), Some(4));
    assert!(version_has_revision("1.2.3.4"));
    assert!(!version_has_revision("1.2.3"));
    assert!(!version_has_revision("1.2"));
}

#[test]
fn guid_and_word_checks() {
    assert!(is_guid_n("0123456789abcdef0123456789ABCDEF"));
    assert!(!is_guid_n("0123456789abcdef0123456789abcde")); // 31 位
    assert!(!is_guid_n("0123456789abcdef-123456789abcde")); // 含连字符
    assert!(!is_guid_n("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"));
    assert!(is_iconcache_db("iconcache_16.db"));
    assert!(is_iconcache_db("ICONCACHE_abc-1.DB"));
    assert!(!is_iconcache_db("iconcache_.db"));
    assert!(!is_iconcache_db("iconcache_16.db.bak"));
    assert!(is_thumbcache_db("thumbcache_256.db"));
    assert!(!is_thumbcache_db("thumbcache_x/1.db"));
    assert!(is_decimal_digits("123456"));
    assert!(!is_decimal_digits(""));
    assert!(!is_decimal_digits("12a"));
}

#[test]
fn nvidia_driver_dirs() {
    assert!(is_nvidia_driver_dir(
        "Display.Driver.{12345678-1234-1234-1234-123456789012}"
    ));
    assert!(is_nvidia_driver_dir(
        "HDAudio.Driver.{01234567-89ab-cdef-0123-456789abcdef}"
    )); // 36 chars hex/-
    assert!(!is_nvidia_driver_dir(
        "display.driver.{12345678-1234-1234-1234-123456789012}"
    ));
    assert!(!is_nvidia_driver_dir(
        "Display.Driver.{12345678-1234-1234-1234-12345678901}"
    ));
    assert!(!is_nvidia_driver_dir(
        "Other.Driver.{12345678-1234-1234-1234-123456789012}"
    ));
    assert!(!is_nvidia_driver_dir(
        "Display.Driver.{zzzzzzzz-1234-1234-1234-123456789012}"
    ));
}

#[test]
fn pycharm_version_dirs() {
    assert!(is_pycharm_version_dir("PyCharm2024.1"));
    assert!(is_pycharm_version_dir("PyCharm2024.1.2"));
    assert!(is_pycharm_version_dir("pycharm2024.1_old_caches_abc-9"));
    assert!(is_pycharm_version_dir("PyCharm2024.1.2_old_caches_x"));
    // 规则只允许 `\d{4}\.\d+(\.\d+)?`：4 段数字不行
    assert!(!is_pycharm_version_dir("PyCharm2024.1.2.3"));
    assert!(!is_pycharm_version_dir("PyCharm24.1"));
    assert!(!is_pycharm_version_dir("PyCharm2024"));
    assert!(!is_pycharm_version_dir("PyCharm2024."));
    assert!(!is_pycharm_version_dir("PyCharm2024.1.2.3.4"));
    assert!(!is_pycharm_version_dir("PyCharm2024.1_old_caches_"));
    assert!(!is_pycharm_version_dir("PyCharm2024.1x"));
    assert!(!is_pycharm_version_dir("Daemon"));
}

#[test]
fn puppeteer_chrome_and_antigravity_names() {
    assert!(is_puppeteer_platform_dir("win32-116.0.5845.96"));
    assert!(is_puppeteer_platform_dir("WIN64-1.2.3.4"));
    assert!(!is_puppeteer_platform_dir("win64-1.2.3"));
    assert!(!is_puppeteer_platform_dir("linux-1.2.3.4"));
    assert!(is_chrome_win_dir("chrome-win64"));
    assert!(is_chrome_win_dir("Chrome-headless-shell-win32"));
    assert!(!is_chrome_win_dir("chrome-win"));
    assert!(!is_chrome_win_dir("chrome-headless-shell-win"));
    assert!(is_antigravity_name("Antigravity"));
    assert!(is_antigravity_name("Google Antigravity"));
    assert!(is_antigravity_name("Google Antigravity 1.2"));
    assert!(is_antigravity_name("antigravity 2.0.1.3"));
    assert!(is_antigravity_name("Google Antigravity 10.20.30.40"));
    assert!(!is_antigravity_name("Antigravity 1"));
    assert!(!is_antigravity_name("Antigravity 1.2.3.4.5"));
    assert!(!is_antigravity_name("Google AntigravityX"));
    assert!(!is_antigravity_name("Antigravity 1..2"));
    assert!(!is_antigravity_name("Antigravity "));
    assert!(!is_antigravity_name(""));
}

#[test]
fn manager_file_names_follow_old_regex() {
    for ok in [
        "space.db",
        "space.db-shm",
        "space.db-wal",
        "space.db-journal",
        "index.db",
        "index.db-wal",
        "index-0123456789abcdef0123456789abcdef.db",
        "index-0123456789ABCDEF0123456789ABCDEF.db-journal",
        "before-v4-12-abcdef.db",
        "before-v4-12-0123456789abcdef0123456789abcdef.db",
        "SPACE.DB",
        "Index.DB-WAL",
    ] {
        assert!(is_manager_file(ok), "应匹配: {ok}");
    }
    for bad in [
        "space.dbx",
        "space.db-shm2",
        "index-.db",
        "index-0123456789abcdef0123456789abcde.db", // 31 hex
        "index-0123456789abcdef0123456789abcdefg.db",
        "before-v4-12-abcde.db",
        "before-v4-12-0123456789abcdef0123456789abcde.db", // 31 hex
        "before-v-12-abcdef.db",
        "before-v4-x-abcdef.db",
        "before-v4-12-abcdef.db-wal",
        "my-space.db",
        "",
    ] {
        assert!(!is_manager_file(bad), "不应匹配: {bad}");
    }
}
