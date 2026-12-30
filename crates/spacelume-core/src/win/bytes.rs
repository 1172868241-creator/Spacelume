//! `win/` 内部小端字节读取工具（`change_feed`、`mft_branches`、`ntfs_batch` 共用）。
//!
//! 调用方先按结构布局校验缓冲区长度，再按固定偏移读取；这些函数不额外做边界检查，
//! 越界会 panic，不静默返回 0。

/// 小端 `u16`；要求 `off + 2 <= b.len()`。
pub(super) fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

/// 小端 `u32`；要求 `off + 4 <= b.len()`。
pub(super) fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// 小端 `i32`；要求 `off + 4 <= b.len()`。
pub(super) fn read_i32(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// 小端 `u64`；要求 `off + 8 <= b.len()`。
pub(super) fn read_u64(b: &[u8], off: usize) -> u64 {
    let mut raw = [0u8; 8];
    raw.copy_from_slice(&b[off..off + 8]);
    u64::from_le_bytes(raw)
}

/// 小端 `i64`；要求 `off + 8 <= b.len()`。
pub(super) fn read_i64(b: &[u8], off: usize) -> i64 {
    let mut raw = [0u8; 8];
    raw.copy_from_slice(&b[off..off + 8]);
    i64::from_le_bytes(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_little_endian_integers_at_offsets() {
        let b = [
            0x00, 0xAA, 0x34, 0x12, 0x78, 0x56, 0x01, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xEF, 0xCD,
            0xAB, 0x89, 0x67, 0x45, 0x23, 0x01, 0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ];
        assert_eq!(read_u16(&b, 2), 0x1234);
        assert_eq!(read_u32(&b, 3), 0x0156_7812);
        assert_eq!(read_i32(&b, 8), -1);
        assert_eq!(read_u64(&b, 12), 0x0123_4567_89AB_CDEF);
        assert_eq!(read_i64(&b, 20), -2);
        assert_eq!(read_i32(&b, 0), 0x1234_AA00);
    }
}
