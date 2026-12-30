//! `win/registry.rs` 单元测试（合成数据 + 既有只读 Steam 注册表 smoke）。

use super::*;
use windows_sys::Win32::System::Registry::{REG_BINARY, REG_MULTI_SZ};

/// `text` 的 UTF-16LE 原始字节（不加 NUL）。
fn utf16le(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect()
}

#[test]
fn decodes_sz_with_and_without_nul_terminator() {
    let mut with_nul = utf16le(r"C:\Program Files (x86)\Steam");
    with_nul.extend_from_slice(&[0, 0]);
    assert_eq!(
        decode_registry_string(&with_nul).as_deref(),
        Some(r"C:\Program Files (x86)\Steam")
    );
    // 无 NUL 结尾也能解码
    assert_eq!(
        decode_registry_string(&utf16le(r"D:\Games\Steam")).as_deref(),
        Some(r"D:\Games\Steam")
    );
    // 第一个 NUL 之后的内容忽略（含多个尾随 NUL 与垃圾字节）
    let mut trailing = utf16le(r"E:\Steam");
    trailing.extend_from_slice(&[0, 0, 0, 0]);
    trailing.extend_from_slice(&utf16le("garbage"));
    assert_eq!(
        decode_registry_string(&trailing).as_deref(),
        Some(r"E:\Steam")
    );
    // 原始值：不 trim、不把 / 换 \、不去尾随斜杠、不展开环境变量
    let mut raw = utf16le("  C:/Steam/%ProgramFiles(x86)%/  ");
    raw.extend_from_slice(&[0, 0]);
    assert_eq!(
        decode_registry_string(&raw).as_deref(),
        Some("  C:/Steam/%ProgramFiles(x86)%/  ")
    );
}

#[test]
fn decodes_empty_unicode_and_rejects_malformed_utf16() {
    // 空字节与只有 NUL → 空串（由 read_string_value 过滤）
    assert_eq!(decode_registry_string(&[]).as_deref(), Some(""));
    assert_eq!(decode_registry_string(&[0, 0]).as_deref(), Some(""));
    // 中文（含增补平面字符，代理对）
    let mut cjk = utf16le("D:\\游戏\\Steam 中文😀");
    cjk.extend_from_slice(&[0, 0]);
    assert_eq!(
        decode_registry_string(&cjk).as_deref(),
        Some("D:\\游戏\\Steam 中文😀")
    );
    // 奇数长度 → None（即便前缀已有 NUL，也视为损坏值）
    assert!(decode_registry_string(&[b'C', 0, 0]).is_none());
    assert!(decode_registry_string(&[0, 0, 0]).is_none());
    assert!(decode_registry_string(&utf16le("C:\\Steam")[..5]).is_none());
    // 未配对代理项 → None，不 panic、不替换
    assert!(decode_registry_string(&0xD800u16.to_le_bytes()).is_none());
    assert!(decode_registry_string(&0xDC00u16.to_le_bytes()).is_none());
}

#[test]
fn accepts_only_sz_and_expand_sz_value_types() {
    assert!(is_string_value_type(REG_SZ));
    assert!(is_string_value_type(REG_EXPAND_SZ));
    for other in [REG_DWORD, REG_BINARY, REG_MULTI_SZ, REG_QWORD, 0, 3] {
        assert!(!is_string_value_type(other), "type {other} 不应被接受");
    }
}

#[test]
fn candidates_are_deduplicated_case_insensitively_in_order() {
    let mut out = Vec::new();
    push_candidate(&mut out, r"C:\Steam".to_owned());
    push_candidate(&mut out, r"c:\STEAM".to_owned()); // CI 重复 → 丢弃
    push_candidate(&mut out, r"C:\Steam\Library".to_owned());
    push_candidate(&mut out, String::new()); // 空串 → 丢弃
    // 原始串不同但规范化后才相同的候选，registry 层保留，由 install_roots 规范化后再去重
    push_candidate(&mut out, "C:/Steam/".to_owned());
    push_candidate(&mut out, r"D:\游戏\Steam".to_owned());
    assert_eq!(
        out,
        vec![
            r"C:\Steam".to_owned(),
            r"C:\Steam\Library".to_owned(),
            "C:/Steam/".to_owned(),
            r"D:\游戏\Steam".to_owned(),
        ]
    );
}

#[test]
fn real_registry_smoke_is_read_only_and_never_panics() {
    // 只读遍历本机真实注册表：不要求机器装有 Steam（结果可为空），不写注册表、不打印具体值。
    let candidates = steam_registry_candidates();
    for candidate in &candidates {
        assert!(!candidate.is_empty());
        assert!(
            candidates
                .iter()
                .filter(|other| ci_eq(other, candidate))
                .count()
                == 1,
            "候选应大小写不敏感去重"
        );
    }
}

#[test]
fn convert_to_string_matches_dotnet_for_supported_value_types() {
    let mut sz = utf16le("123");
    sz.extend_from_slice(&[0, 0]);
    assert_eq!(convert_value_to_string(REG_SZ, &sz).as_deref(), Some("123"));
    assert_eq!(
        convert_value_to_string(REG_EXPAND_SZ, &utf16le("%X%")).as_deref(),
        Some("%X%")
    );
    // REG_DWORD 按有符号 32 位整数解码
    assert_eq!(
        convert_value_to_string(REG_DWORD, &1u32.to_le_bytes()).as_deref(),
        Some("1")
    );
    assert_eq!(
        convert_value_to_string(REG_DWORD, &u32::MAX.to_le_bytes()).as_deref(),
        Some("-1")
    );
    assert_eq!(
        convert_value_to_string(REG_DWORD, &0u32.to_le_bytes()).as_deref(),
        Some("0")
    );
    // REG_QWORD 按有符号 64 位整数解码
    assert_eq!(
        convert_value_to_string(REG_QWORD, &4096u64.to_le_bytes()).as_deref(),
        Some("4096")
    );
    assert_eq!(
        convert_value_to_string(REG_QWORD, &u64::MAX.to_le_bytes()).as_deref(),
        Some("-1")
    );
    // 其它类型 / 长度不足 / 畸形字节 → 缺失（None）
    assert_eq!(convert_value_to_string(REG_BINARY, &[1, 2, 3, 4]), None);
    assert_eq!(convert_value_to_string(REG_MULTI_SZ, &utf16le("a")), None);
    assert_eq!(convert_value_to_string(REG_DWORD, &[1, 2, 3]), None);
    assert_eq!(convert_value_to_string(REG_QWORD, &[0; 4]), None);
    assert_eq!(convert_value_to_string(REG_SZ, &[b'a', 0, 0]), None);
}

#[test]
fn product_code_guid_accepts_only_braced_b_format_and_uppercases() {
    let lower = "{01234567-89ab-cdef-0123-456789abcdef}";
    assert_eq!(
        product_code_guid(lower).as_deref(),
        Some("{01234567-89AB-CDEF-0123-456789ABCDEF}")
    );
    let upper = "{01234567-89AB-CDEF-0123-456789ABCDEF}";
    assert_eq!(product_code_guid(upper).as_deref(), Some(upper));
    // 错误形态：无花括号（D/N 格式）、无连字符、长度不符、非十六进制、带空白
    assert_eq!(
        product_code_guid("01234567-89ab-cdef-0123-456789abcdef"),
        None
    );
    assert_eq!(product_code_guid("0123456789abcdef0123456789abcdef"), None);
    assert_eq!(
        product_code_guid("{0123456789abcdef0123456789abcdef}"),
        None
    );
    assert_eq!(
        product_code_guid("{01234567-89ab-cdef-0123-456789abcdeg}"),
        None
    );
    assert_eq!(
        product_code_guid(" {01234567-89ab-cdef-0123-456789abcdef}"),
        None
    );
    assert_eq!(
        product_code_guid("{01234567-89ab-cdef-0123-456789abcdef"),
        None
    );
    assert_eq!(product_code_guid(""), None);
    // 连字符位置错 → None
    assert_eq!(
        product_code_guid("{012345678-9ab-cdef-0123-456789abcdef}"),
        None
    );
}

#[test]
fn enum_name_buffer_only_grows_within_limit() {
    // ERROR_MORE_DATA 报告的大小更大且在上限内 → 放大重试
    assert_eq!(grow_key_name_buffer(256, 300, 1024), Some(300));
    // 报告值不大于当前缓冲 → 返回 None（防死循环）
    assert_eq!(grow_key_name_buffer(256, 256, 1024), None);
    assert_eq!(grow_key_name_buffer(256, 100, 1024), None);
    // 超过上限 → None（防异常分配）
    assert_eq!(grow_key_name_buffer(256, 1025, 1024), None);
    // 边界：等于上限允许
    assert_eq!(grow_key_name_buffer(256, 1024, 1024), Some(1024));
}

#[test]
fn missing_key_codes_are_distinguished_from_other_errors() {
    assert!(is_missing_key(ERROR_FILE_NOT_FOUND));
    assert!(is_missing_key(ERROR_PATH_NOT_FOUND));
    assert!(!is_missing_key(ERROR_SUCCESS));
    assert!(!is_missing_key(ERROR_MORE_DATA));
    assert!(!is_missing_key(5));
}

#[test]
fn registry_types_report_old_hive_view_names_and_labels() {
    assert_eq!(RegistryHive::CurrentUser.name(), "CurrentUser");
    assert_eq!(RegistryHive::LocalMachine.name(), "LocalMachine");
    assert_eq!(RegistryHive::CurrentUser.label(), "当前用户");
    assert_eq!(RegistryHive::LocalMachine.label(), "本机");
    assert_eq!(RegistryView::Registry64.label(), "64 位");
    assert_eq!(RegistryView::Registry32.label(), "32 位");
    // 默认快照为空、无注入 MSI 数据；合成类型不触碰真实注册表
    let snapshot = RegistrySnapshot::default();
    assert!(snapshot.uninstall.is_empty());
    assert!(snapshot.app_paths.is_empty());
    assert_eq!(snapshot.uninstall_skipped, 0);
    assert_eq!(snapshot.uninstall_inaccessible, 0);
    assert_eq!(snapshot.app_paths_inaccessible, 0);
    assert!(snapshot.msi_locations.is_empty());
}
