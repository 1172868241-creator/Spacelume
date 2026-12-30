//! 只读可执行文件版本资源：`ProductName` 与 `FileDescription`。
//!
//! 实现只调用只读版本资源 API：`GetFileVersionInfoSizeW` → `GetFileVersionInfoW` →
//! `VerQueryValueW`（先查 `\VarFileInfo\Translation` 取第一组语言/代码页，再查
//! `\StringFileInfo\<lang><codepage>\ProductName` / `FileDescription`；子块名用小写
//! `x4x4` 十六进制）。
//!
//! 约束：不写任何文件、不启动进程、不打印/不记录路径；无版本资源、损坏文件、无翻译表、
//! 语言/代码页子块缺失、字符串为空、UTF-16 畸形、资源大小超过 [`MAX_VERSION_BYTES`] 时一律
//! 返回空 [`FileVersionInfo`]（不 panic）。
//!
//! 健壮性：
//! - 版本资源缓冲上限 8 MiB（正常 exe 版本资源远小于此）；
//! - `VerQueryValueW` 返回的指针会核对是否落在已读入缓冲区内（防御损坏资源造成越界读取）；
//! - 字符串长度按 `VerQueryValueW` 报告值与该指针到缓冲区末尾的可用字节数取较小值，
//!   不会越界；不依赖缓冲区对齐（按字节读取 UTF-16LE）。

use super::util::{decode_utf16le_until_nul, wide};

use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};

/// 版本资源缓冲区上限（字节）：超过视为异常资源并跳过读取。
const MAX_VERSION_BYTES: u32 = 8 * 1024 * 1024;
/// 版本翻译表子块。
const TRANSLATION_BLOCK: &str = r"\VarFileInfo\Translation";

/// 从可执行文件版本资源读取的两个字段。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileVersionInfo {
    /// `ProductName`（缺失/读取失败为空串）。
    pub product_name: String,
    /// `FileDescription`（缺失/读取失败为空串）。
    pub file_description: String,
}

/// 从翻译表的原始字节中取第一组 `(语言, 代码页)`（各 2 字节小端；不足 4 字节 → `None`）。
fn first_translation(bytes: &[u8]) -> Option<(u16, u16)> {
    let lang = u16::from_le_bytes([*bytes.first()?, *bytes.get(1)?]);
    let codepage = u16::from_le_bytes([*bytes.get(2)?, *bytes.get(3)?]);
    Some((lang, codepage))
}

/// 构造 `\StringFileInfo\<lang><codepage>\<field>` 子块路径。
///
/// 子块名用 4 位小写十六进制 `x4x4`（如 `040904b0`）。
fn string_block(lang: u16, codepage: u16, field: &str) -> String {
    format!(r"\StringFileInfo\{lang:04x}{codepage:04x}\{field}")
}

/// 在缓冲区内解码一个以 NUL 结尾的 UTF-16LE 字符串。
///
/// - `offset` 为相对缓冲起点的字节偏移；奇数偏移/越界 → `None`；
/// - `reported_len` 为 `VerQueryValueW` 报告的字符数（含结尾 NUL；0 视为无值）；
///   实际最多读取可用单元数，遇 NUL 停止；
/// - 未配对代理项 → `None`（不从坏资源构造非法 Rust 字符串）。
fn decode_version_text(bytes: &[u8], offset: usize, reported_len: usize) -> Option<String> {
    if offset & 1 != 0 || reported_len == 0 {
        return None;
    }
    let slice = bytes.get(offset..)?;
    let max_units = slice.len() / 2;
    decode_utf16le_until_nul(slice, reported_len.min(max_units)).filter(|text| !text.is_empty())
}

/// 调用 `VerQueryValueW` 查询一个子块，返回相对版本缓冲起点的 `(字节偏移, 报告长度)`。
///
/// `raw` 是按 8 字节对齐分配的版本资源缓冲（`GetFileVersionInfoW` 已成功填充）；
/// `valid` 是同一缓冲前 `size` 字节的有效视图。指针为空、`VerQueryValueW` 失败、
/// 或返回指针不在 `valid` 范围内（损坏资源）→ `None`。
fn query_buffer(raw: &[u64], valid: &[u8], subblock: &str) -> Option<(usize, usize)> {
    let capacity = raw.len().checked_mul(std::mem::size_of::<u64>())?;
    if raw.is_empty() || valid.is_empty() || valid.len() > capacity {
        return None;
    }
    let sub_w = wide(subblock);
    let mut ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut len: u32 = 0;
    let base = valid.as_ptr() as usize;
    // Safety: raw 是 GetFileVersionInfoW 成功写入的版本资源缓冲区（长度 raw.len()*8 ≥ valid.len()，
    // 按 u64 分配天然满足对齐）；sub_w 以 NUL 结尾且在本调用期间存活；ptr/len 是可写输出；
    // VerQueryValueW 只读该缓冲与版本资源内容，不写文件/注册表、不执行代码。
    let ok: i32 = unsafe {
        VerQueryValueW(
            raw.as_ptr().cast::<core::ffi::c_void>(),
            sub_w.as_ptr(),
            &mut ptr,
            &mut len,
        )
    };
    if ok == 0 || ptr.is_null() || len == 0 {
        return None;
    }
    let p = ptr as usize;
    let end = base.checked_add(valid.len())?;
    if p < base || p >= end {
        // 防御损坏的版本资源：VerQueryValueW 返回的指针必须落在已读入的有效数据内。
        return None;
    }
    let Ok(len_usize) = usize::try_from(len) else {
        return None;
    };
    Some((p - base, len_usize))
}

/// 读取 `\VarFileInfo\Translation` 的第一组语言/代码页。
///
/// `VerQueryValueW` 对二进制结构（`Var` 数组）返回的长度以字节计；至少需要 4 字节。
fn translation_pair(raw: &[u64], valid: &[u8]) -> Option<(u16, u16)> {
    let (offset, reported) = query_buffer(raw, valid, TRANSLATION_BLOCK)?;
    if reported < 4 {
        return None;
    }
    let end = offset.checked_add(4)?;
    let slice = valid.get(offset..end)?;
    first_translation(slice)
}

/// 查询一个字符串字段（`\StringFileInfo\<lang><codepage>\<field>`）。
///
/// `VerQueryValueW` 对字符串返回的长度以字符计（含结尾 NUL）；解码时再与缓冲区可用长度取小。
fn query_string(
    raw: &[u64],
    valid: &[u8],
    lang: u16,
    codepage: u16,
    field: &str,
) -> Option<String> {
    let block = string_block(lang, codepage, field);
    let (offset, reported) = query_buffer(raw, valid, &block)?;
    decode_version_text(valid, offset, reported)
}

/// 只读读取一个可执行文件的 `ProductName` 与 `FileDescription`。
///
/// 失败、无版本资源、无翻译表、损坏资源、超限一律返回默认空结构；不 panic、不记录路径。
/// 真实环境由 `DiscoveryEnv` 在未注入版本表时调用；测试用注入表不调用本函数。
pub fn read(path: &str) -> FileVersionInfo {
    let empty = FileVersionInfo::default;
    if path.is_empty() {
        return empty();
    }
    let path_w = wide(path);
    let mut ignored_handle: u32 = 0;
    // Safety: path_w 以 NUL 结尾且在本调用期间存活；ignored_handle 是可写输出（文档允许传
    // 有效指针；内容不使用）；GetFileVersionInfoSizeW 只读查询版本资源大小，不写文件。
    let size = unsafe { GetFileVersionInfoSizeW(path_w.as_ptr(), &mut ignored_handle) };
    if size == 0 || size > MAX_VERSION_BYTES {
        return empty();
    }
    let Ok(size_usize) = usize::try_from(size) else {
        return empty();
    };
    // 按 u64 分配：保证 8 字节对齐（VerQueryValueW 返回的字符串指针按 WORD 对齐），容量 ≥ size。
    let words = size_usize.div_ceil(std::mem::size_of::<u64>());
    let mut raw: Vec<u64> = vec![0u64; words];
    if raw.len().saturating_mul(std::mem::size_of::<u64>()) < size_usize {
        return empty();
    }
    // Safety: raw 可写 raw.len()*8 ≥ size 字节且 8 字节对齐；path_w 以 NUL 结尾且存活；
    // dwHandle 固定 0（文档说明忽略该参数）；GetFileVersionInfoW 只读文件版本资源，不写文件。
    let ok: i32 = unsafe {
        GetFileVersionInfoW(
            path_w.as_ptr(),
            0,
            size,
            raw.as_mut_ptr().cast::<core::ffi::c_void>(),
        )
    };
    if ok == 0 {
        return empty();
    }
    // Safety: raw 中前 size 字节已由 GetFileVersionInfoW 填充（size ≤ raw 容量）；只读视图
    // 生命周期受 raw 约束，后续访问均限制在 size 字节内。
    let valid: &[u8] = unsafe { std::slice::from_raw_parts(raw.as_ptr().cast::<u8>(), size_usize) };
    let Some((lang, codepage)) = translation_pair(&raw, valid) else {
        return empty();
    };
    let product_name = query_string(&raw, valid, lang, codepage, "ProductName").unwrap_or_default();
    let file_description =
        query_string(&raw, valid, lang, codepage, "FileDescription").unwrap_or_default();
    FileVersionInfo {
        product_name,
        file_description,
    }
}

#[cfg(test)]
mod tests;
