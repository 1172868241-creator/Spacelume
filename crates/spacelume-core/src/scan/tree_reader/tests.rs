//! `crates/spacelume-core/src/scan/tree_reader.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;

#[test]
fn staging_part_name_shape_matches_guid_n() {
    assert!(is_staging_part(
        ".WSM-0123456789abcdef0123456789abcdef.part"
    ));
    assert!(is_staging_part(
        ".wsm-0123456789ABCDEF0123456789abcdef.PART"
    ));
    assert!(!is_staging_part(
        ".WSM-0123456789abcdef0123456789abcdeg.part"
    ));
    assert!(!is_staging_part(
        ".WSM-0123456789abcdef0123456789abcdef.tmp"
    ));
    assert!(!is_staging_part(
        "x.WSM-0123456789abcdef0123456789abcdef.part"
    ));
}

#[test]
fn json_depth_counts_nesting() {
    let value: Value = serde_json::from_str("{\"a\":[{\"b\":1}]}").expect("解析 JSON");
    assert_eq!(json_depth(&value), 3);
    assert_eq!(json_depth(&Value::from(1)), 0);
}

#[test]
fn reason_maps_error_codes_to_old_text() {
    assert_eq!(
        reason(&SpacelumeError::Win32 {
            code: 5,
            api: "CreateFileW"
        }),
        "没有访问权限"
    );
    assert_eq!(
        reason(&SpacelumeError::Win32 {
            code: 32,
            api: "CreateFileW"
        }),
        "文件正被占用"
    );
    assert_eq!(
        reason(&SpacelumeError::Win32 {
            code: 33,
            api: "CreateFileW"
        }),
        "文件已锁定"
    );
    assert_eq!(
        reason(&SpacelumeError::Win32 {
            code: 2,
            api: "CreateFileW"
        }),
        "无法读取或正在变化"
    );
    assert_eq!(reason(&io_other("x")), "无法读取或正在变化");
    assert!(!is_expected_error(&crate::win::cancelled_error()));
}
