//! 缩略图/内嵌封面的只读文件访问。
//!
//! 对单个本机文件先做严格路径校验，再用只读内核句柄限量读取：
//! - 只接受规范盘符绝对路径：无控制字符/NUL、无正斜杠、无空段/相对段/ADS/尾部点或空格；
//! - [`super::ntfs::safe_parents`] 逐级检查父目录与文件自身：非重解析点、非脱机/云占位；
//! - 以 `GENERIC_READ` + 全共享（读/写/删除）打开，带不跟随重解析点、不触发云召回标志；
//! - 核对句柄最终路径与纯字符串规范路径一致，并用 `fact_handle` 确认普通文件/非目录、大小 > 0；
//! - 读取后按调用方给定上限截断，若不足预期长度（文件被并发修改/截断/读取错误）返回 `None`。
//!
//! 不写文件、不创建缓存、不调用 shell、不联网、不记录路径。

use std::ptr;

use windows_sys::Win32::Foundation::ERROR_HANDLE_EOF;
use windows_sys::Win32::Storage::FileSystem::ReadFile;

use super::handle::OwnedHandle;
use super::ntfs;

/// Windows 单个路径最多 32767 个 UTF-16 码元（含 NUL 为 32768）；超过不可能是本机有效路径。
const MAX_PATH_UTF16_UNITS: usize = 32_767;

/// 已通过路径/句柄校验的普通只读文件；持有打开的句柄直到离开作用域，避免校验后被替换。
pub(crate) struct VerifiedFile {
    handle: OwnedHandle,
    normalized: String,
    size: u64,
}

impl VerifiedFile {
    /// 校验时的逻辑大小（字节），恒大于 0。
    pub(crate) fn size(&self) -> u64 {
        self.size
    }

    /// 与句柄最终路径一致的规范盘符路径（盘符大写、无尾随反斜杠、无相对段）。
    pub(crate) fn normalized(&self) -> &str {
        &self.normalized
    }

    /// 将整个文件读入内存：仅当文件大小在 `1..=limit` 字节时成功。
    ///
    /// 实际最多请求 `size + 1` 字节；若读回的字节数不等于校验时的 `size`
    /// （读取期间被并发改写、截断或读取出错）返回 `None`。
    pub(crate) fn read_all(&self, limit: u64) -> Option<Vec<u8>> {
        if self.size == 0 || self.size > limit {
            return None;
        }
        let want = self.size.checked_add(1)?;
        let want = usize::try_from(want).ok()?;
        let data = read_at_most(&self.handle, want)?;
        if data.len() as u64 != self.size {
            return None;
        }
        Some(data)
    }

    /// 从文件头读取最多 `min(size, limit)` 字节的前缀；不因文件本身大于 `limit` 而失败。
    ///
    /// 读取错误返回 `None`；读取期间文件被截断时返回实际读到的较短前缀（由解析器判断是否截断）。
    pub(crate) fn read_prefix(&self, limit: u64) -> Option<Vec<u8>> {
        if limit == 0 || self.size == 0 {
            return None;
        }
        let want = limit.min(self.size);
        let want = usize::try_from(want).ok()?;
        read_at_most(&self.handle, want)
    }
}

/// 校验路径和文件并打开只读句柄。
///
/// 任意一步失败（非法路径、相对段、ADS、重解析点/云占位、目录、空文件、无权限、最终路径不一致）
/// 返回 `None`；不 panic、不记录日志。
pub(crate) fn open_verified(path: &str) -> Option<VerifiedFile> {
    if path.is_empty()
        || path.len() > MAX_PATH_UTF16_UNITS * 3
        || path.chars().any(char::is_control)
        || path.contains('/')
    {
        return None;
    }
    if path.encode_utf16().count() > MAX_PATH_UTF16_UNITS || !ntfs::is_drive_path(path) {
        return None;
    }
    // 原始路径逐段核对（不先 normalize：`..`/`.`/ADS 等必须在原始形态下就被拒绝）。
    ntfs::safe_parents(path, true).ok()?;
    let normalized = ntfs::normalize(path);
    if normalized.is_empty() {
        return None;
    }
    let sharing = ntfs::SHARE_READ | ntfs::SHARE_WRITE | ntfs::SHARE_DELETE;
    let handle = ntfs::open_with(path, ntfs::READ_DATA, sharing).ok()?;
    // 句柄指向的最终路径必须与规范化后的输入一致（忽略大小写），避免别名/链接/不同对象。
    let final_name = ntfs::final_name(&handle).ok()?;
    if !ntfs::same(&final_name, &normalized) {
        return None;
    }
    let fact = ntfs::fact_handle(&handle, &normalized).ok()?;
    if fact.folder() || fact.size <= 0 {
        return None;
    }
    let size = u64::try_from(fact.size).ok()?;
    Some(VerifiedFile {
        handle,
        normalized,
        size,
    })
}

/// 从当前句柄偏移读取最多 `want` 字节；返回实际读到的字节（可能因 EOF 更短）。
///
/// 非 EOF 的读取错误返回 `None`。
fn read_at_most(handle: &OwnedHandle, want: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; want];
    let mut filled = 0usize;
    while filled < want {
        let remaining = want - filled;
        let chunk = u32::try_from(remaining).ok()?;
        let mut got: u32 = 0;
        // Safety: handle 是有效且存活的只读文件句柄；缓冲区从 filled 起至少有 chunk 字节可写；
        // got 是有效输出指针；同步读取时 OVERLAPPED 传空指针是合法用法。
        let ok = unsafe {
            ReadFile(
                handle.raw(),
                buf[filled..].as_mut_ptr(),
                chunk,
                &mut got,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            // 同步文件读到末尾时 Win32 可能返回失败并置 ERROR_HANDLE_EOF；其它错误直接失败。
            if super::util::last_error() == ERROR_HANDLE_EOF {
                break;
            }
            return None;
        }
        if got == 0 {
            break;
        }
        let got = got as usize;
        if got > remaining {
            return None;
        }
        filled = filled.checked_add(got)?;
    }
    buf.truncate(filled);
    Some(buf)
}
