//! 多层"新目录"父链核实（USN `FSCTL_ENUM_USN_DATA` 读 MFT 记录）。
//!
//! 提供 `confirm_new_branches` / `decode_parents` / `linked_to_known` 三个方法，
//! 由 [`super::change_feed::ChangeJournal::replay`] 调用。
//!
//! 铁律：从不把卷级枚举得到的名字或计量直接写入索引；只用 MFT 核实父链，
//! 实际可见性和硬链接仍由扫描层逐目录核对。

use super::bytes::{read_i32, read_i64, read_u16, read_u32, read_u64};
use super::cancel::CancelToken;
use super::handle::OwnedHandle;
use super::ntfs;
use crate::error::Result;
use std::collections::{HashMap, HashSet};
use std::ptr::null_mut;
use windows_sys::Win32::System::IO::DeviceIoControl;

/// `FSCTL_ENUM_USN_DATA` 控制码。
pub(crate) const FSCTL_ENUM_USN_DATA: u32 = 0x0009_00B3;

/// MFT 父链核实/解码的逻辑容器。
pub struct MftBranches;

impl MftBranches {
    /// 从 MFT 核实缺失目录的父链都连到已知目录。
    ///
    /// 返回 `Ok(false)` 表示无法确认（调用方回退全量/目录剪枝）；设备读取失败/页数上限/父链断裂
    /// 都返回 `Ok(false)`；取消返回 `Err`。
    pub(crate) fn confirm_new_branches(
        volume: &OwnedHandle,
        missing: &HashSet<u64>,
        known: &HashSet<u64>,
        start: i64,
        end: i64,
        stop: &CancelToken,
    ) -> Result<bool> {
        if known.is_empty() || start >= end {
            return Ok(false);
        }
        let mut input = [0u8; 24];
        input[8..16].copy_from_slice(&start.to_le_bytes());
        input[16..24].copy_from_slice(&(end - 1).to_le_bytes());
        let mut buffer = vec![0u8; 128 * 1024];
        let mut links: HashMap<u64, u64> = HashMap::new();
        let mut next: u64 = 0;
        for _page in 0..256 {
            stop.check()?;
            input[0..8].copy_from_slice(&next.to_le_bytes());
            let mut size: u32 = 0;
            // Safety: volume 为有效卷句柄；input/buffer 在调用期间有效且可写；
            // DeviceIoControl 同步调用（lpOverlapped 为 null）。
            let ok = unsafe {
                DeviceIoControl(
                    volume.raw(),
                    FSCTL_ENUM_USN_DATA,
                    input.as_ptr().cast(),
                    input.len() as u32,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut size,
                    null_mut(),
                )
            };
            if ok == 0 {
                return Ok(false);
            }
            let size = size as usize;
            if !Self::decode_parents(&buffer, size, missing, &mut links, start, end, stop)? {
                return Ok(false);
            }
            // decode_parents 已保证 size >= 8（否则返回 false）；首 8 字节是下一页起始 FRN。
            let cursor = read_u64(&buffer, 0);
            if cursor <= next {
                return Ok(false);
            }
            next = cursor;
            if links.len() == missing.len() {
                return Ok(Self::linked_to_known(&links, known));
            }
        }
        Ok(false)
    }

    /// 解析一页 `USN_RECORD_V2`，收集 wanted 目录的直接父目录。
    ///
    /// `bytes[0..8]` 是下一页游标（不解析）；记录从偏移 8 开始，每条至少 60 字节、8 字节对齐。
    /// 对 `wanted` 里的记录要求：是目录、非间接属性、USN 在 `[start, end)`、父非自身非 0、不重复出现。
    /// 任一记录格式/条件不满足返回 `Ok(false)`（保守回退）；取消返回 `Err`。
    /// 纯函数：不依赖文件系统/管理员权限，测试用合成 buffer 覆盖。
    pub fn decode_parents(
        bytes: &[u8],
        length: usize,
        wanted: &HashSet<u64>,
        links: &mut HashMap<u64, u64>,
        start: i64,
        end: i64,
        stop: &CancelToken,
    ) -> Result<bool> {
        if length < 8 || length > bytes.len() {
            return Ok(false);
        }
        let mut at = 8usize;
        while at < length {
            stop.check()?;
            if length - at < 60 {
                return Ok(false);
            }
            // USN_RECORD_V2 的 MajorVersion 在偏移 4（u16），必须为 2。
            if read_u16(bytes, at + 4) != 2 {
                return Ok(false);
            }
            let count = read_i32(bytes, at);
            if count < 60 || (count & 7) != 0 || count as usize > length - at {
                return Ok(false);
            }
            let file = read_u64(bytes, at + 8);
            if wanted.contains(&file) {
                // USN_RECORD_V2：FileAttributes@52、Usn@24、ParentFileReferenceNumber@16。
                let flags = read_u32(bytes, at + 52);
                let usn = read_i64(bytes, at + 24);
                let parent = read_u64(bytes, at + 16);
                if (flags & ntfs::DIRECTORY_FLAG) == 0
                    || ntfs::indirect(flags)
                    || usn < start
                    || usn >= end
                    || parent == file
                    || parent == 0
                    || links.contains_key(&file)
                {
                    return Ok(false);
                }
                links.insert(file, parent);
            }
            at += count as usize;
        }
        Ok(true)
    }

    /// 每条待核实目录沿父链走，必须在 256 层内到达已知目录。
    ///
    /// 父链成环或走满 256 层仍未到达已知目录时返回 false。
    pub fn linked_to_known(links: &HashMap<u64, u64>, known: &HashSet<u64>) -> bool {
        for &folder in links.keys() {
            let mut current = folder;
            let mut depth = 0usize;
            while !known.contains(&current) {
                if depth >= 256 {
                    return false;
                }
                match links.get(&current) {
                    Some(&parent) => current = parent,
                    None => return false,
                }
                depth += 1;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests;
