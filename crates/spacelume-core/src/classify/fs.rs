//! 分类/Steam 解析用到的安全只读文件系统访问：本机盘判断、路径安全校验、目录枚举与文本读取。
//!
//! 约束：本模块是 classify 内的安全 Rust（无 `unsafe`）。[`RealFs::local_drive`] 委托
//! `win::ntfs::local_drive`（仅可移动盘与固定盘计入），
//! 网络映射盘等不计入本机盘。
//!
//! 行为要点：
//! - 重解析点/占位检查：用 `std::fs::symlink_metadata` 的 Windows `file_attributes()` 检查
//!   `Reparse|Offline|Recall*` 位。
//! - 文件读取：`read_text` 读取到 8 MiB+1 上限并严格按 BOM/UTF-8 解码，校验路径安全、
//!   类型、大小与间接属性。
//! - 测试用内存实现（`tests` 里的 `MemoryFs`）注入，不写真实盘、不访问真实用户目录。

use std::fs;
use std::io::Read;

use crate::error::SpacelumeError;
use crate::model::paths;

/// 间接项属性位：重解析点、离线、按需/打开回调与额外间接位。
const ATTR_REPARSE: u32 = 0x400;
const ATTR_OFFLINE: u32 = 0x1000;
const ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
const ATTR_RECALL_ON_OPEN: u32 = 0x0004_0000;
const ATTR_INDIRECT_EXTRA: u32 = 0x0010_0000;
const INDIRECT_MASK: u32 = ATTR_REPARSE
    | ATTR_OFFLINE
    | ATTR_RECALL_ON_DATA_ACCESS
    | ATTR_RECALL_ON_OPEN
    | ATTR_INDIRECT_EXTRA;

/// 目录枚举得到的单个条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsEntry {
    /// 完整路径（保留原大小写）。
    pub path: String,
    /// 是否目录。
    pub is_dir: bool,
    /// 是否为间接项：联接/符号链接/占位/离线等，扫描与清单读取都跳过。
    pub indirect: bool,
}

/// Steam 清单读取所需的文件系统能力（默认真实实现 [`RealFs`]；测试注入内存实现）。
pub trait FileSystem {
    /// 路径安全校验：仅本机盘符绝对路径；父级不得是重解析点/占位；
    /// 父级必须是目录；名称不能为空、以 `.`/空格 结尾或含 `:`。
    fn safe_parents(&self, path: &str) -> Result<(), String>;
    /// 是否为本机盘路径。
    fn local_drive(&self, path: &str) -> bool;
    /// 路径是否为已存在目录（调用方已做路径安全校验）。
    fn is_dir(&self, path: &str) -> bool;
    /// 枚举目录直接子项（跳过 `.`/`..`；不跟随重解析点，但会标 `indirect`）。
    fn enumerate(&self, directory: &str) -> Result<Vec<FsEntry>, SpacelumeError>;
    /// 读取小文本文件（≤ `max_bytes`），严格解码 UTF-8/UTF-16/UTF-32（支持 BOM）。
    fn read_text(&self, file: &str, max_bytes: u64) -> Result<String, SpacelumeError>;
}

/// 真实文件系统实现（只读；只用安全 `std`）。
#[derive(Clone, Copy, Debug, Default)]
pub struct RealFs;

/// 为路径加上 `\\?\` 扩展长度前缀。
pub(crate) fn extended(path: &str) -> String {
    format!("\\\\?\\{path}")
}

/// 元数据是否为间接项：符号链接、重解析点、离线或回调位。
#[cfg(windows)]
pub(crate) fn metadata_indirect(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    if meta.file_type().is_symlink() {
        return true;
    }
    meta.file_attributes() & INDIRECT_MASK != 0
}

#[cfg(not(windows))]
pub(crate) fn metadata_indirect(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

fn io_reason(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::NotFound => "找不到该文件".to_owned(),
        std::io::ErrorKind::PermissionDenied => "没有访问权限".to_owned(),
        _ => err.to_string(),
    }
}

impl RealFs {
    /// 是否为本机盘路径：委托 [`crate::win::ntfs::local_drive`] 的 `GetDriveTypeW` 判定。
    fn local_drive_real(path: &str) -> bool {
        crate::win::ntfs::local_drive(path)
    }

    fn safe_parents_real(file: &str) -> Result<(), String> {
        if !paths::is_drive_path(file) || !Self::local_drive_real(file) {
            return Err("仅支持已连接的本机卷".to_owned());
        }
        if file.chars().count() <= 3 {
            return Ok(());
        }
        let mut start = 3usize;
        while start < file.len() {
            let end = match file[start..].find('\\') {
                Some(rel) => start + rel,
                None => file.len(),
            };
            let part = &file[start..end];
            if part.is_empty() || part.ends_with('.') || part.ends_with(' ') || part.contains(':') {
                return Err("路径包含不支持的名称".to_owned());
            }
            let prefix = &file[..end];
            let meta = fs::symlink_metadata(extended(prefix)).map_err(|e| io_reason(&e))?;
            if metadata_indirect(&meta) {
                return Err("跳过联接、链接或占位文件".to_owned());
            }
            if end != file.len() && !meta.is_dir() {
                return Err("父级不是目录".to_owned());
            }
            // 末尾正好是分隔符（目录路径）时结束，不把空段当名称
            start = end + 1;
        }
        Ok(())
    }
}

impl FileSystem for RealFs {
    fn safe_parents(&self, path: &str) -> Result<(), String> {
        Self::safe_parents_real(path)
    }

    fn local_drive(&self, path: &str) -> bool {
        Self::local_drive_real(path)
    }

    fn is_dir(&self, path: &str) -> bool {
        fs::metadata(extended(path))
            .map(|m| m.is_dir())
            .unwrap_or(false)
    }

    fn enumerate(&self, directory: &str) -> Result<Vec<FsEntry>, SpacelumeError> {
        if !paths::is_drive_path(directory) {
            return Err(SpacelumeError::InvalidData("路径无效".to_owned()));
        }
        let reader = match fs::read_dir(extended(directory)) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(SpacelumeError::Io(e)),
        };
        let mut out = Vec::new();
        for entry in reader {
            let entry = entry.map_err(SpacelumeError::Io)?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == "." || name == ".." {
                continue;
            }
            let meta = entry.metadata().map_err(SpacelumeError::Io)?;
            let indirect = metadata_indirect(&meta);
            out.push(FsEntry {
                path: paths::combine(directory, &name),
                is_dir: meta.is_dir(),
                indirect,
            });
        }
        Ok(out)
    }

    fn read_text(&self, file: &str, max_bytes: u64) -> Result<String, SpacelumeError> {
        Self::safe_parents_real(file)
            .map_err(|reason| SpacelumeError::Io(std::io::Error::other(reason)))?;
        let ext = extended(file);
        let meta = fs::symlink_metadata(&ext).map_err(SpacelumeError::Io)?;
        if meta.is_dir() || meta.len() > max_bytes || metadata_indirect(&meta) {
            return Err(SpacelumeError::InvalidData(
                "清单身份、类型或大小不受支持".to_owned(),
            ));
        }
        let handle = fs::File::open(&ext).map_err(SpacelumeError::Io)?;
        let mut buf = Vec::new();
        handle
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut buf)
            .map_err(SpacelumeError::Io)?;
        decode_text(&buf)
    }
}

/// 严格解码文本：支持 UTF-8（默认/带 BOM）、UTF-16 LE/BE（BOM）、UTF-32 LE/BE（BOM）。
pub fn decode_text(bytes: &[u8]) -> Result<String, SpacelumeError> {
    const INVALID: &str = "清单文本编码无效";
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE, 0x00, 0x00]) {
        return decode_utf32(rest, false)
            .ok_or_else(|| SpacelumeError::InvalidData(INVALID.to_owned()));
    }
    if let Some(rest) = bytes.strip_prefix(&[0x00, 0x00, 0xFE, 0xFF]) {
        return decode_utf32(rest, true)
            .ok_or_else(|| SpacelumeError::InvalidData(INVALID.to_owned()));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16(rest, false)
            .ok_or_else(|| SpacelumeError::InvalidData(INVALID.to_owned()));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16(rest, true)
            .ok_or_else(|| SpacelumeError::InvalidData(INVALID.to_owned()));
    }
    let rest = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8(rest.to_vec()).map_err(|_| SpacelumeError::InvalidData(INVALID.to_owned()))
}

fn decode_utf16(bytes: &[u8], big_endian: bool) -> Option<String> {
    if bytes.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| {
            if big_endian {
                u16::from_be_bytes([c[0], c[1]])
            } else {
                u16::from_le_bytes([c[0], c[1]])
            }
        })
        .collect();
    let mut out = String::new();
    for item in char::decode_utf16(units) {
        out.push(item.ok()?);
    }
    Some(out)
}

fn decode_utf32(bytes: &[u8], big_endian: bool) -> Option<String> {
    if bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = String::new();
    for c in bytes.as_chunks::<4>().0 {
        let value = if big_endian {
            u32::from_be_bytes([c[0], c[1], c[2], c[3]])
        } else {
            u32::from_le_bytes([c[0], c[1], c[2], c[3]])
        };
        out.push(char::from_u32(value)?);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_text_handles_bom_and_invalid_bytes() {
        assert_eq!(decode_text(b"abc").unwrap(), "abc");
        assert_eq!(decode_text(b"\xEF\xBB\xBFabc").unwrap(), "abc");
        assert_eq!(decode_text(b"\xFF\xFEa\x00b\x00").unwrap(), "ab");
        assert_eq!(decode_text(b"\xFE\xFF\x00a\x00b").unwrap(), "ab");
        assert_eq!(decode_text(b"\xFF\xFE\x00\x00a\x00\x00\x00").unwrap(), "a");
        assert_eq!(decode_text(b"\x00\x00\xFE\xFF\x00\x00\x00a").unwrap(), "a");
        // 非 BMP（代理对）
        let emoji: Vec<u8> = "\u{1F331}"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        let mut with_bom = vec![0xFF, 0xFE];
        with_bom.extend_from_slice(&emoji);
        assert_eq!(decode_text(&with_bom).unwrap(), "\u{1F331}");
        // 非法 UTF-8 / 截断
        assert!(decode_text(&[0xFF, 0x41]).is_err());
        assert!(decode_text(b"\xFF\xFEa").is_err());
        assert!(decode_text(b"\xEF\xBB\xBF\xFF").is_err());
        // 无 BOM 的字节按 UTF-8 解码：NUL 在 UTF-8 里合法，交给解析器拒绝
        assert_eq!(decode_text(b"a\x00b\x00").unwrap(), "a\0b\0");
        assert!(decode_text(&[0x80]).is_err());
    }

    #[test]
    fn decode_empty_is_empty() {
        assert_eq!(decode_text(b"").unwrap(), "");
        assert_eq!(decode_text(b"\xEF\xBB\xBF").unwrap(), "");
    }
}
