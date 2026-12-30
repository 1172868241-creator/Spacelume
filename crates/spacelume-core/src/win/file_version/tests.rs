//! `crates/spacelume-core/src/win/file_version.rs` 的单元测试。

use super::*;

fn utf16le(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect()
}

#[test]
fn translation_pair_reads_language_and_codepage() {
    assert_eq!(
        first_translation(&[0x09, 0x04, 0xb0, 0x04]),
        Some((0x0409, 0x04b0))
    );
    // 多组翻译只取第一组
    assert_eq!(
        first_translation(&[0x09, 0x04, 0xb0, 0x04, 0x11, 0x04, 0xe4, 0x04]),
        Some((0x0409, 0x04b0))
    );
    assert_eq!(
        first_translation(&[0x12, 0x04, 0xb0, 0x04]),
        Some((0x0412, 0x04b0))
    );
    assert_eq!(first_translation(&[]), None);
    assert_eq!(first_translation(&[0x09, 0x04, 0xb0]), None);
}

#[test]
fn string_block_uses_lowercase_four_digit_hex_like_dotnet() {
    assert_eq!(
        string_block(0x0409, 0x04b0, "ProductName"),
        r"\StringFileInfo\040904b0\ProductName"
    );
    assert_eq!(
        string_block(0x0412, 0x04e4, "FileDescription"),
        r"\StringFileInfo\041204e4\FileDescription"
    );
    assert_eq!(
        string_block(0x0000, 0x0001, "ProductName"),
        r"\StringFileInfo\00000001\ProductName"
    );
}

#[test]
fn decodes_utf16_text_from_buffer_with_bounds_and_nul_stop() {
    let text = "计算器 Pro";
    let mut raw = utf16le(text);
    raw.extend_from_slice(&[0, 0]);
    // reported_len 含结尾 NUL
    let units = text.encode_utf16().count();
    assert_eq!(
        decode_version_text(&raw, 0, units + 1).as_deref(),
        Some("计算器 Pro")
    );
    // NUL 之后的内容忽略（reported_len 给得更大也只读到 NUL）
    let mut trailing = raw.clone();
    trailing.extend_from_slice(&utf16le("tail"));
    assert_eq!(
        decode_version_text(&trailing, 0, 1000).as_deref(),
        Some("计算器 Pro")
    );
    // 非零偏移从下一个 UTF-16 码元开始
    let shifted = utf16le("XCalc");
    assert_eq!(
        decode_version_text(&shifted, 2, 100).as_deref(),
        Some("Calc")
    );
    // 奇数偏移 / 越界偏移 / 空缓冲 / 0 长度 → None
    assert_eq!(decode_version_text(&shifted, 1, 10), None);
    assert_eq!(decode_version_text(&shifted, shifted.len(), 10), None);
    assert_eq!(decode_version_text(&[], 0, 10), None);
    assert_eq!(decode_version_text(&shifted, 2, 0), None);
    // reported_len 大于可用单元 → 只读可用部分（不会越界）
    assert_eq!(
        decode_version_text(&utf16le("abc"), 0, 9999).as_deref(),
        Some("abc")
    );
    // 首个码元为 NUL 的空串 / 未配对代理项 → None（上层回退为空串）
    assert_eq!(decode_version_text(&[0, 0, b'a', 0], 0, 4), None);
    assert_eq!(decode_version_text(&0xD800u16.to_le_bytes(), 0, 2), None);
    // reported_len 截断（含 NUL 语义下取前几个字符）
    assert_eq!(
        decode_version_text(&utf16le("abcdef"), 0, 3).as_deref(),
        Some("abc")
    );
}

#[test]
fn invalid_arguments_and_bad_resources_return_default_without_panicking() {
    // 空路径 / 不存在的合成路径：GetFileVersionInfoSizeW 返回 0 → 默认空，不 panic。
    assert_eq!(read(""), FileVersionInfo::default());
    let unique = format!("spacelume-no-such-version-file-{}.exe", std::process::id());
    let missing = std::env::temp_dir().join(unique);
    assert_eq!(read(&missing.to_string_lossy()), FileVersionInfo::default());
    // query_buffer 入口参数防御：空缓冲/不一致长度 → None，不 panic。
    let raw = vec![0u64; 2];
    let valid = [0u8; 4];
    assert_eq!(query_buffer(&[], &valid, TRANSLATION_BLOCK), None);
    assert_eq!(query_buffer(&raw, &[], TRANSLATION_BLOCK), None);
    assert_eq!(query_buffer(&raw, &[0u8; 32], TRANSLATION_BLOCK), None);
}

#[test]
fn empty_synthetic_file_returns_empty_version_info() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "spacelume-fileversion-test-{}-{seq}",
        std::process::id()
    ));
    if let Err(err) = std::fs::create_dir_all(&dir) {
        eprintln!("创建临时合成目录失败：{err}");
        return;
    }
    let file = dir.join("not-a-pe.exe");
    if let Err(err) = std::fs::write(&file, b"not a PE image") {
        eprintln!("写临时合成文件失败：{err}");
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let info = read(&file.to_string_lossy());
    assert_eq!(info, FileVersionInfo::default());
    if let Err(err) = std::fs::remove_dir_all(&dir) {
        eprintln!("清理临时合成目录失败：{err}");
    }
}
