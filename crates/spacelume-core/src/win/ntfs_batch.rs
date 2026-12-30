//! 目录批量元数据预读：`GetFileInformationByHandleEx`（`FileIdExtdDirectoryInfo`）与
//! `NtQueryInformationByName`（`FileStatInformation`）快速核对。
//!
//! 预读有上限，大目录及不支持批读的系统尽早回到流式 `Ntfs::Enumerate` + 逐项 `Fact`。
//! 用 `OwnedHandle` + `dispose()` 管理父目录句柄（drop 也会释放）。

use super::bytes::{read_i32, read_i64, read_u32, read_u64};
use super::cancel::CancelToken;
use super::handle::OwnedHandle;
use super::ntfs::{self, DiskItem, FileFact, FileKey};
use super::util::last_error;
use crate::error::Result;

use std::mem::size_of;
use std::ptr::null;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::ERROR_NO_MORE_FILES;
use windows_sys::Win32::Storage::FileSystem::GetFileInformationByHandleEx;

const DIRECTORY_INFO: i32 = 19;
const RESTART_INFO: i32 = 20;
const NAME_OFFSET: usize = 88;
/// 单次批读最多返回目录项数。
pub const MAX_ITEMS: usize = 4096;
/// 增量刷新（`refresh=true`）时单次批读上限。
pub const REFRESH_LIMIT: usize = 8192;
const BUFFER_LEN: usize = 65_536;
const STAT_INFO: i32 = 68;
const STAT_SIZE: usize = 72;
const CASE_INSENSITIVE: u32 = 0x40;
const DONT_REPARSE: u32 = 0x1000;
const LIST_DIRECTORY: u32 = 1;

/// `FileStatInformation`（类 68）输出，72 字节。
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Stat {
    id: u64,
    created: i64,
    accessed: i64,
    modified: i64,
    changed: i64,
    allocated: i64,
    length: i64,
    flags: u32,
    reparse_tag: u32,
    links: u32,
    effective_access: u32,
}

#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root_directory: *mut core::ffi::c_void,
    object_name: *const UnicodeString,
    attributes: u32,
    security_descriptor: *const core::ffi::c_void,
    security_quality_of_service: *const core::ffi::c_void,
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

/// `IO_STATUS_BLOCK`：`Status` 是 4 字节 `NTSTATUS`（与 `Pointer` 共用 8 字节联合），`Information` 8 字节。
///
/// 内核只写 `Status` 的低 4 字节；这里按 4 字节 `i32` + 4 字节保留位声明并清零，
/// 避免高位残留。
#[repr(C)]
struct IoStatusBlock {
    status: i32,
    reserved: u32,
    information: usize,
}

// Safety: ntdll!NtQueryInformationByName 为 NT 原生系统调用包装：输入为有效的
// OBJECT_ATTRIBUTES 与 IO_STATUS_BLOCK 指针、输出 72 字节 FileStatInformation；
// 使用 x64 Win64 调用约定。
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationByName(
        object_attributes: *mut ObjectAttributes,
        io_status_block: *mut IoStatusBlock,
        file_information: *mut core::ffi::c_void,
        length: u32,
        file_information_class: i32,
    ) -> i32;
}

const _: () = {
    assert!(size_of::<Stat>() == STAT_SIZE);
    assert!(size_of::<ObjectAttributes>() == 48);
    assert!(size_of::<UnicodeString>() == 16);
    assert!(size_of::<IoStatusBlock>() == 16);
};

/// 目录批量预读器。
pub struct NtfsBatch {
    /// 增量刷新时为 true（批读上限放宽到 `REFRESH_LIMIT`）。
    pub refresh: bool,
    buffer: Box<[u8]>,
    entries: Vec<DiskItem>,
    disabled: AtomicBool,
    parent: Option<OwnedHandle>,
}

impl Default for NtfsBatch {
    fn default() -> Self {
        Self::new()
    }
}

impl NtfsBatch {
    /// 新建批读器。
    pub fn new() -> Self {
        Self {
            refresh: false,
            buffer: vec![0u8; BUFFER_LEN].into_boxed_slice(),
            entries: Vec::with_capacity(256),
            disabled: AtomicBool::new(false),
            parent: None,
        }
    }

    /// 释放父目录句柄（返回的批量条目仅在父句柄存活期间可用于 `confirm`）。
    pub fn dispose(&mut self) {
        self.parent = None;
    }

    /// 用保留下来的父目录句柄复核目录身份是否仍为 `key`；没有保留句柄时返回 `None`。
    pub fn parent_matches_key(&self, key: &str) -> Option<bool> {
        let parent = self.parent.as_ref()?;
        Some(
            ntfs::fact_handle(parent, "")
                .map(|fact| fact.folder() && fact.tag_key() == key)
                .unwrap_or(false),
        )
    }

    /// 批量读取一个目录的项，并保留父目录句柄以支持后续 `confirm`。
    ///
    /// 返回 `Ok(Some(items))` 表示可走批读快速路径；`Ok(None)` 表示不适用/失败，调用方回退流式枚举；
    /// 取消返回 `Err`（`ErrorKind::Interrupted`）。
    /// 返回 `Vec<DiskItem>` 交出所有权；调用方在下次 `try_read` / `dispose` 之前应使用 `confirm`。
    pub fn try_read(
        &mut self,
        path: &str,
        key: &str,
        stop: &CancelToken,
    ) -> Result<Option<Vec<DiskItem>>> {
        self.dispose();
        self.entries.clear();
        if self.disabled.load(Ordering::SeqCst) || usize::BITS != 64 {
            return Ok(None);
        }
        stop.check()?;
        let handle = match ntfs::open_with(
            path,
            ntfs::READ_ATTRIBUTES | LIST_DIRECTORY,
            ntfs::SHARE_ALL,
        ) {
            Ok(h) => h,
            // 打开失败一律回退流式枚举。
            Err(_) => return Ok(None),
        };
        let folder = match ntfs::fact_handle(&handle, path) {
            Ok(f) => f,
            Err(_) => return Ok(None),
        };
        if !folder.folder() || folder.tag_key() != key || folder.key.high != 0 {
            return Ok(None);
        }
        let mut kind = RESTART_INFO;
        loop {
            stop.check()?;
            // Safety: handle 有效；buffer 长度 64 KiB 且可写；类 19/20 只写入该缓冲。
            let ok = unsafe {
                GetFileInformationByHandleEx(
                    handle.raw(),
                    kind,
                    self.buffer.as_mut_ptr().cast(),
                    self.buffer.len() as u32,
                )
            };
            if ok == 0 {
                let error = last_error();
                if error == 1 || error == 50 || error == 87 {
                    self.disabled.store(true, Ordering::SeqCst);
                }
                if error != ERROR_NO_MORE_FILES || kind == RESTART_INFO {
                    return Ok(None);
                }
                self.parent = Some(handle);
                return Ok(Some(std::mem::take(&mut self.entries)));
            }
            let limit = if self.refresh {
                REFRESH_LIMIT
            } else {
                MAX_ITEMS
            };
            if !Self::decode(
                &self.buffer,
                path,
                folder.key.volume,
                &mut self.entries,
                stop,
                limit,
            )? {
                return Ok(None);
            }
            kind = DIRECTORY_INFO;
        }
    }

    /// 解析一块 `FILE_ID_EXTD_DIR_INFO` 记录链表。
    ///
    /// 纯函数（除取消令牌外不访问系统）；任一名字/链表结构非法 → `Ok(false)`，取消 → `Err`。
    pub fn decode(
        block: &[u8],
        path: &str,
        volume: u64,
        rows: &mut Vec<DiskItem>,
        stop: &CancelToken,
        limit: usize,
    ) -> Result<bool> {
        let mut p = 0usize;
        loop {
            stop.check()?;
            let rest = block.len().saturating_sub(p);
            if rest < NAME_OFFSET {
                return Ok(false);
            }
            let next = read_i32(block, p);
            let size = read_i32(block, p + 60);
            // 文件名长度 2..510、偶数、不越过本块；next 为 8 对齐的块内偏移。
            if !(2..=510).contains(&size)
                || (size & 1) != 0
                || size as usize > rest - NAME_OFFSET
                || (next != 0
                    && ((next & 7) != 0
                        || next < (NAME_OFFSET as i32 + size)
                        || next > (rest - NAME_OFFSET) as i32))
            {
                return Ok(false);
            }
            // UTF-16LE 文件名；非法字符/替换符即拒绝整块。
            let size = size as usize;
            let raw = &block[p + NAME_OFFSET..p + NAME_OFFSET + size];
            let mut units = Vec::with_capacity(size / 2);
            let (pairs, _) = raw.as_chunks::<2>();
            for pair in pairs {
                units.push(u16::from_le_bytes(*pair));
            }
            let name = String::from_utf16_lossy(&units);
            if name.contains('\0')
                || name.contains('\\')
                || name.contains('/')
                || name.contains(':')
                || name.contains('\u{FFFD}')
            {
                return Ok(false);
            }
            if name != "." && name != ".." {
                if rows.len() >= limit {
                    return Ok(false);
                }
                let flags = read_u32(block, p + 56);
                let length = read_i64(block, p + 40);
                let modified = read_i64(block, p + 24);
                let fact = FileFact {
                    key: FileKey {
                        volume,
                        low: read_u64(block, p + 72),
                        high: read_u64(block, p + 80),
                    },
                    size: length,
                    allocated: read_i64(block, p + 48),
                    created: read_i64(block, p + 8),
                    modified,
                    changed: read_i64(block, p + 32),
                    flags,
                    links: 1,
                };
                let eligible = Self::eligible(&fact)
                    && read_u32(block, p + 68) == 0
                    && !name.ends_with('.')
                    && !name.ends_with(' ');
                rows.push(DiskItem::new(
                    ntfs::combine(path, &name),
                    flags,
                    length,
                    modified,
                    if eligible { Some(fact) } else { None },
                    Some(name),
                ));
            }
            if next == 0 {
                return Ok(true);
            }
            p += next as usize;
        }
    }

    /// 批读条目可走快速路径的资格（单一 64 位文件 ID、常规属性、单链接）。
    fn eligible(f: &FileFact) -> bool {
        const ALLOWED: u32 = ntfs::READ_ONLY | ntfs::HIDDEN | 0x20 | 0x80 | 0x2000;
        f.key.low != 0
            && f.key.high == 0
            && f.key.volume != 0
            && f.size >= 0
            && f.allocated >= 0
            && f.created > 0
            && f.changed > 0
            && f.modified > 0
            && f.links == 1
            && (f.flags & !ALLOWED) == 0
    }

    /// `NtQueryInformationByName` 读到的 `FileStatInformation` 是否与批读事实一致。
    fn matches(f: &FileFact, s: &Stat) -> bool {
        Self::eligible(f)
            && s.reparse_tag == 0
            && s.links == 1
            && (s.effective_access & ntfs::READ_ATTRIBUTES) != 0
            && s.id == f.key.low
            && s.flags == f.flags
            && s.created == f.created
            && s.modified == f.modified
            && s.changed == f.changed
            && s.length == f.size
            && s.allocated == f.allocated
    }

    /// 相对已保留的父目录句柄、用 `NtQueryInformationByName(FileStatInformation)`
    /// 核对该目录项事实（禁止跟随重解析点）。
    ///
    /// 返回 true 才可使用批读事实；false 时调用方应对该项走完整句柄读取。
    /// 结构布局用 `#[repr(C)]` 栈结构与编译期断言核对（16/48 字节）；借用 `&self`
    /// 保证父句柄持有到调用结束。
    pub fn confirm(&self, name: &str, candidate: &FileFact) -> bool {
        if self.disabled.load(Ordering::SeqCst) || name.is_empty() {
            return false;
        }
        let name_units = name.encode_utf16().count();
        if name_units > 255 {
            return false;
        }
        let Some(parent) = self.parent.as_ref() else {
            return false;
        };
        let byte_len = name_units * 2;
        let mut text: Vec<u16> = name.encode_utf16().collect();
        text.push(0);
        let descriptor = UnicodeString {
            // Length 与 MaximumLength 都不含结尾 NUL（name 的 UTF-16 码元数 * 2）；缓冲区实际带 NUL。
            length: byte_len as u16,
            maximum_length: byte_len as u16,
            buffer: text.as_ptr(),
        };
        let obj = ObjectAttributes {
            length: 48,
            root_directory: parent.raw(),
            object_name: &descriptor,
            attributes: CASE_INSENSITIVE | DONT_REPARSE,
            security_descriptor: null(),
            security_quality_of_service: null(),
        };
        let mut io = IoStatusBlock {
            status: 0,
            reserved: 0,
            information: 0,
        };
        let mut stat = std::mem::MaybeUninit::<Stat>::zeroed();
        // Safety: obj 指向有效的 OBJECT_ATTRIBUTES（其中 RootDirectory 为有效父目录句柄、
        // ObjectName 指向有效的 UNICODE_STRING 与 NUL 结尾 UTF-16 缓冲）；io/stat 为有效输出存储；
        // STAT_SIZE = 72 与 FileStatInformation 结构大小一致。
        let rc = unsafe {
            NtQueryInformationByName(
                &obj as *const ObjectAttributes as *mut ObjectAttributes,
                &mut io,
                stat.as_mut_ptr().cast(),
                STAT_SIZE as u32,
                STAT_INFO,
            )
        };
        // 保持 text/descriptor/obj 存活到调用结束。
        let _keep_alive = (&text, &descriptor);
        if rc == 0 && io.status == 0 && io.information == STAT_SIZE {
            // Safety: 仅当调用成功且 information == 72 时读取；NtQueryInformationByName 已写入整个结构。
            let stat = unsafe { stat.assume_init() };
            if Self::matches(candidate, &stat) {
                return true;
            }
        }
        let rc = rc as u32;
        // 系统缺少该类查询 → 禁用后续快速核对（逐项完整句柄读取）。
        if rc == 0xC000_0003 || rc == 0xC000_0002 || rc == 0xC000_00BB {
            self.disabled.store(true, Ordering::SeqCst);
        }
        false
    }
}

#[cfg(test)]
mod tests;
