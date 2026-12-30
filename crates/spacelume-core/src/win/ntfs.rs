//! NTFS / Win32 只读文件事实与卷读取。
//!
//! 提供平台读数 [`VolumeInfo`]，由上层组装/映射到 `model::Volume`。纯路径函数（`is_drive_path`/`normalize`/
//! `root`/`same`/`under`/`inside`）复用 `model::paths`，不在 `win/` 维护第二份。
//!
//! 所有函数只读文件/卷属性：不跟随重解析点、不写文件、不触发云占位下载。

use super::disk_capacity::{DiskCapacity, DiskReading};
use super::handle::{FindHandle, OwnedHandle};
use super::util::{ci_eq, clean_text, io_other, last_error, wide};
use crate::error::{Result, SpacelumeError};

use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::time::UNIX_EPOCH;

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_HANDLE_EOF, ERROR_INVALID_NAME, ERROR_NO_MORE_FILES, FILETIME,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_BASIC_INFO, FILE_ID_INFO, FILE_STANDARD_INFO, FIND_FIRST_EX_LARGE_FETCH,
    FileBasicInfo, FileIdInfo, FileStandardInfo, FindExInfoBasic, FindExSearchNameMatch,
    FindFirstFileExW, FindFirstStreamW, FindNextFileW, FindNextStreamW, FindStreamInfoStandard,
    GetCompressedFileSizeW, GetDiskFreeSpaceExW, GetDiskFreeSpaceW, GetDriveTypeW,
    GetFileAttributesW, GetFileInformationByHandleEx, GetFinalPathNameByHandleW,
    GetLogicalDriveStringsW, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW,
    OPEN_EXISTING, WIN32_FIND_DATAW, WIN32_FIND_STREAM_DATA,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    FORMAT_MESSAGE_FROM_SYSTEM, FORMAT_MESSAGE_IGNORE_INSERTS, FormatMessageW,
};

/// 重解析点（符号链接、目录联接、挂载点等）。
pub const REPARSE: u32 = 0x400;
/// 脱机文件（云占位/不完整）。
pub const OFFLINE: u32 = 0x1000;
/// 稀疏文件。
pub const SPARSE: u32 = 0x200;
/// NTFS 压缩文件。
pub const COMPRESSED: u32 = 0x800;
/// 加密文件。
pub const ENCRYPTED: u32 = 0x4000;
/// 只读属性。
pub const READ_ONLY: u32 = 1;
/// 隐藏属性。
pub const HIDDEN: u32 = 2;
/// 系统属性。
pub const SYSTEM_ATTR: u32 = 4;
/// 目录属性（`FILE_ATTRIBUTE_DIRECTORY`）。
pub const DIRECTORY_FLAG: u32 = 16;
const NO_RECALL: u32 = 0x0010_0000;
const BACK_UP: u32 = 0x0200_0000;
const OPEN_REPARSE: u32 = 0x0020_0000;
/// `FILE_READ_ATTRIBUTES`。
pub const READ_ATTRIBUTES: u32 = 0x80;
/// `GENERIC_READ`。
pub const READ_DATA: u32 = 0x8000_0000;
/// `READ_CONTROL`。
pub const READ_SECURITY: u32 = 0x0002_0000;
/// `FILE_SHARE_READ`。
pub const SHARE_READ: u32 = 1;
/// `FILE_SHARE_WRITE`。
pub const SHARE_WRITE: u32 = 2;
/// `FILE_SHARE_DELETE`。
pub const SHARE_DELETE: u32 = 4;
/// 三种共享全开。
pub const SHARE_ALL: u32 = 7;

/// 0001-01-01 纪元与 Unix 纪元（1970-01-01）之间的 100ns 刻度数。
const UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;

/// 当前 UTC 时间（自 0001-01-01 起的 100ns 刻度）。
pub fn now_ticks() -> i64 {
    match std::time::SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => UNIX_EPOCH_TICKS + (d.as_nanos() / 100) as i64,
        // 系统时钟早于 1970 年：退化为 0（实际不会发生）。
        Err(_) => 0,
    }
}

/// 目录枚举项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskItem {
    /// 完整路径（`Combine(directory, name)`）。
    pub path: String,
    /// 目录项名称（来自 `WIN32_FIND_DATAW.cFileName`）。
    pub name: String,
    /// `WIN32_FIND_DATAW.dwFileAttributes`。
    pub flags: u32,
    /// 逻辑大小（字节）。
    pub length: i64,
    /// 修改时间（Windows FILETIME 的 100ns 刻度）。
    pub modified: i64,
    /// 批读得到且通过快速路径资格检查时的事实（否则 `None`，调用方走完整句柄核对）。
    pub batch_fact: Option<FileFact>,
}

impl DiskItem {
    /// 构造目录枚举项。
    pub fn new(
        path: String,
        flags: u32,
        length: i64,
        modified: i64,
        batch_fact: Option<FileFact>,
        name: Option<String>,
    ) -> Self {
        Self {
            name: name.unwrap_or_default(),
            path,
            flags,
            length,
            modified,
            batch_fact,
        }
    }

    /// 是否为目录（`(Flags & 0x10) != 0`）。
    pub fn directory(&self) -> bool {
        (self.flags & DIRECTORY_FLAG) != 0
    }

    /// 是否为链接、脱机或云占位。
    pub fn indirect(&self) -> bool {
        indirect(self.flags)
    }
}

/// 跨卷唯一的文件身份：卷序列号 + 128 位文件 ID 的低/高 64 位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FileKey {
    /// `FILE_ID_INFO.VolumeSerialNumber`。
    pub volume: u64,
    /// 文件 ID 低 64 位（NTFS 文件引用号）。
    pub low: u64,
    /// 文件 ID 高 64 位。
    pub high: u64,
}

impl std::fmt::Display for FileKey {
    /// 格式化为 `{Volume:X16}-{High:X16}{Low:X16}`。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:016X}-{:016X}{:016X}",
            self.volume, self.high, self.low
        )
    }
}

/// 一次句柄读取得到的文件事实（大小、分配、时间、属性、硬链接数）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFact {
    /// 文件身份。
    pub key: FileKey,
    /// 逻辑大小（`EndOfFile`）。
    pub size: i64,
    /// 占用字节（`AllocationSize`；压缩/稀疏文件按 `GetCompressedFileSizeW`）。
    pub allocated: i64,
    /// 创建时间（FILETIME 100ns）。
    pub created: i64,
    /// 最后写入时间（FILETIME 100ns）。
    pub modified: i64,
    /// 属性/元数据变更时间（FILETIME 100ns）。
    pub changed: i64,
    /// 文件属性位。
    pub flags: u32,
    /// 硬链接数。
    pub links: u32,
}

impl FileFact {
    /// 是否为文件夹。
    pub fn folder(&self) -> bool {
        (self.flags & DIRECTORY_FLAG) != 0
    }

    /// 卷(16)-高(16)低(16)-创建时间(16)，共 66 个十六进制/连字符。
    ///
    /// 用 `format!` 直接生成最终字符串。
    pub fn tag_key(&self) -> String {
        format!(
            "{:016X}-{:016X}{:016X}-{:016X}",
            self.key.volume, self.key.high, self.key.low, self.created as u64
        )
    }
}

/// 平台读到的卷信息（由 `win` 负责填写的字段 + `volume_at` 返回的身份）。
///
/// 另带 USN 增量所需的 `journal` / `cursor` / `generation`，
/// 让 [`super::change_feed::ChangeJournal`] 可以直接接收；`volume_at()` 返回时三者均为 0。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    /// 卷 ID：`\\?\Volume{GUID}` 去尾部反斜杠 + `-` + 序列号 8 位大写十六进制。
    pub id: String,
    /// 根路径，如 `C:\`。
    pub root: String,
    /// 卷标（经 `clean_text` 清理）。
    pub label: String,
    /// 文件系统名（如 `NTFS`）。
    pub format: String,
    /// 是否在线（`VolumeAt` 恒为 true）。
    pub online: bool,
    /// 是否可移动介质（`GetDriveTypeW == DRIVE_REMOVABLE`）。
    pub removable: bool,
    /// 总容量（字节；扩展读数成功时来自 `GetDiskSpaceInformationW`）。
    pub total: i64,
    /// 卷空闲（字节）。
    pub free: i64,
    /// 当前账户可用（配额/保留量之后，字节）。
    pub available: i64,
    /// 簇大小（字节；读不到为 0）。
    pub cluster: i64,
    /// 最近一次读到该卷的时间（100ns 刻度）。
    pub last_seen: i64,
    /// 容量核对证据（见 [`DiskReading`]）。
    pub capacity: Option<DiskCapacity>,
    /// USN 日志 ID（0 表示没有可用日志）。
    pub journal: i64,
    /// 已重放到的 USN 位置。
    pub cursor: i64,
    /// 索引代（0 表示未建立索引）。
    pub generation: i64,
}

impl VolumeInfo {
    /// 在线且文件系统为 NTFS。
    ///
    /// 连接中的卷应传 `online = false`。
    pub fn supported(&self) -> bool {
        self.online && ci_eq(&self.format, "NTFS")
    }

    /// 支持且非可移动介质。
    pub fn can_change(&self) -> bool {
        self.supported() && !self.removable
    }
}

/// 是否为重解析点、脱机、云占位/召回标志。
pub fn indirect(f: u32) -> bool {
    (f & (REPARSE | OFFLINE | 0x0004_0000 | 0x0040_0000 | 0x0010_0000)) != 0
}

/// 是否为 `X:\...` 形式的规范本机盘符路径。
pub fn is_drive_path(s: &str) -> bool {
    crate::model::paths::is_drive_path(s)
}

/// 清洗、取完整路径、盘符大写、去尾部反斜杠。
///
/// 返回空串表示输入不合法。
/// 规范化为完整路径时不访问磁盘，不解析符号链接。
pub fn normalize(input: &str) -> String {
    crate::model::paths::normalize(input)
}

/// 盘符根 `X:\`，非盘符路径返回空串。
pub fn root(path: &str) -> String {
    crate::model::paths::root_of(path)
}

/// 非空且去尾部反斜杠后忽略大小写相等。
pub fn same(a: &str, b: &str) -> bool {
    crate::model::paths::same(a, b)
}

/// `path` 严格位于 `parent` 之下（不包含相等）。
pub fn under(path: &str, parent: &str) -> bool {
    crate::model::paths::under(path, parent)
}

/// `path` 等于 `parent` 或位于其下。
pub fn inside(path: &str, parent: &str) -> bool {
    crate::model::paths::inside(path, parent)
}

/// 加 `\\?\` 前缀绕过 MAX_PATH。
pub fn extended(normalized: &str) -> String {
    format!("\\\\?\\{normalized}")
}

/// 简单拼接目录与名称。
///
/// 与 `model::paths::combine` 的空名/绝对名规则不同：这里只按目录是否以反斜杠结尾
/// 决定是否补分隔符，然后直接拼接名称。
pub fn combine(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') {
        format!("{dir}{name}")
    } else {
        format!("{dir}\\{name}")
    }
}

/// 盘符根是否为固定盘（3）或可移动盘（2）。
pub fn local_drive(p: &str) -> bool {
    let r = root(p);
    if r.is_empty() {
        return false;
    }
    let w = wide(&r);
    // Safety: w 以 NUL 结尾且在该调用期间存活；GetDriveTypeW 不保留指针。
    let kind = unsafe { GetDriveTypeW(w.as_ptr()) };
    kind == 3 || kind == 2
}

/// 校验路径形如本机盘符路径、逐级父目录（`include_file = true` 时含文件自身）的每段名称合法、
/// 不是重解析/脱机/云占位、中间级必须是目录。
///
/// 名称/属性校验错误为 `InvalidData`（中文原因文本）；`GetFileAttributesW` 失败为
/// `Win32 { code, api: "GetFileAttributesW" }`。
pub fn safe_parents(file: &str, include_file: bool) -> Result<()> {
    if !is_drive_path(file) || !local_drive(file) {
        return Err(SpacelumeError::InvalidData("仅支持已连接的本机卷".into()));
    }
    if file.len() <= 3 {
        return Ok(());
    }
    let mut start = 3usize;
    while start < file.len() {
        let rest = &file[start..];
        let end = match rest.find('\\') {
            Some(i) => start + i,
            None => {
                if !include_file {
                    break;
                }
                file.len()
            }
        };
        let part = &file[start..end];
        if part.is_empty() || part.ends_with('.') || part.ends_with(' ') || part.contains(':') {
            return Err(SpacelumeError::InvalidData("路径包含不支持的名称".into()));
        }
        let flags = file_attributes(&file[..end])?;
        if indirect(flags) {
            return Err(SpacelumeError::InvalidData(
                "跳过联接、链接或占位文件".into(),
            ));
        }
        if end != file.len() && (flags & DIRECTORY_FLAG) == 0 {
            return Err(SpacelumeError::InvalidData("父级不是目录".into()));
        }
        start = end + 1;
    }
    Ok(())
}

/// 读取路径属性：成功返回属性位；失败返回 Win32 错误。
///
/// 非盘符路径固定返回 `ERROR_INVALID_NAME`，不调用 API，也不沿用线程残留的 last-error。
pub(crate) fn file_attributes(p: &str) -> Result<u32> {
    if !is_drive_path(p) {
        return Err(SpacelumeError::Win32 {
            code: ERROR_INVALID_NAME,
            api: "GetFileAttributesW",
        });
    }
    let w = wide(&extended(p));
    // Safety: w 以 NUL 结尾且在调用期间存活。
    let flags = unsafe { GetFileAttributesW(w.as_ptr()) };
    if flags == u32::MAX {
        Err(SpacelumeError::Win32 {
            code: last_error(),
            api: "GetFileAttributesW",
        })
    } else {
        Ok(flags)
    }
}

/// 常见错误码的中文消息，其余取系统消息。
pub fn message(error: u32) -> String {
    let fixed = match error {
        2 => Some("文件不存在"),
        3 => Some("路径不存在"),
        5 => Some("访问受限"),
        21 => Some("磁盘未就绪"),
        32 => Some("文件正被使用"),
        33 => Some("文件已锁定"),
        80 => Some("目标已存在"),
        87 => Some("参数不受支持"),
        112 => Some("磁盘空间不足"),
        183 => Some("目标名称已存在"),
        206 => Some("路径过长"),
        995 => Some("操作已取消"),
        _ => None,
    };
    match fixed {
        Some(s) => s.to_owned(),
        None => system_message(error),
    }
}

fn system_message(error: u32) -> String {
    let mut buf = [0u16; 1024];
    // Safety: buf 有效且长度正确；FORMAT_MESSAGE_FROM_SYSTEM 只读系统消息表。
    let n = unsafe {
        FormatMessageW(
            FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS,
            null(),
            error,
            0,
            buf.as_mut_ptr(),
            buf.len() as u32,
            null(),
        )
    };
    if n == 0 {
        return format!("未知错误（错误码 {error}）");
    }
    String::from_utf16_lossy(&buf[..n as usize])
        .trim()
        .to_owned()
}

fn win32(api: &'static str) -> SpacelumeError {
    SpacelumeError::Win32 {
        code: last_error(),
        api,
    }
}

/// 枚举 `GetLogicalDriveStringsW` 返回的固定/可移动盘并读卷信息。
///
/// 单卷失败（离线/权限/拔盘）被跳过。
pub fn drives() -> Vec<VolumeInfo> {
    let mut names = Vec::new();
    // Safety: 容量查询允许空缓冲；返回所需字符数（含结尾 NUL）。
    let needed = unsafe { GetLogicalDriveStringsW(0, null_mut()) };
    if needed == 0 {
        return Vec::new();
    }
    let mut buf = vec![0u16; needed as usize + 1];
    // Safety: buf 足够大且在调用期间存活。
    let got = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) };
    if got == 0 {
        return Vec::new();
    }
    let end = (got as usize).min(buf.len());
    let mut i = 0usize;
    while i < end {
        let Some(rel) = buf[i..end].iter().position(|&c| c == 0) else {
            break;
        };
        if rel == 0 {
            break;
        }
        names.push(String::from_utf16_lossy(&buf[i..i + rel]));
        i += rel + 1;
    }
    let mut items = Vec::new();
    for name in names {
        if local_drive(&name)
            && let Ok(v) = volume_at(&name)
        {
            items.push(v);
        }
    }
    items
}

/// 读盘符根所在的卷身份、卷标、文件系统、容量。
///
/// 非本机盘符路径返回 `Io`（"未找到本机磁盘。"），API 失败为 `Win32`。
pub fn volume_at(path: &str) -> Result<VolumeInfo> {
    let drive_root = root(path);
    if drive_root.is_empty() || !local_drive(&drive_root) {
        return Err(io_other("未找到本机磁盘。"));
    }
    let w = wide(&drive_root);
    let mut label = [0u16; 261];
    let mut fs = [0u16; 80];
    let mut guid = [0u16; 128];
    let mut serial: u32 = 0;
    // Safety: 所有缓冲区在调用期间有效，输出容量为缓冲区 u16 数。
    let ok = unsafe {
        GetVolumeInformationW(
            w.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            &mut serial,
            null_mut(),
            null_mut(),
            fs.as_mut_ptr(),
            fs.len() as u32,
        )
    };
    if ok == 0 {
        return Err(win32("GetVolumeInformationW"));
    }
    // Safety: guid 缓冲区有效；输出为 NUL 结尾字符串。
    let ok = unsafe {
        GetVolumeNameForVolumeMountPointW(w.as_ptr(), guid.as_mut_ptr(), guid.len() as u32)
    };
    if ok == 0 {
        return Err(win32("GetVolumeNameForVolumeMountPointW"));
    }
    let mut available: u64 = 0;
    let mut total: u64 = 0;
    let mut free: u64 = 0;
    // Safety: 三个输出指针有效；root 为 NUL 结尾盘符根。
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut available, &mut total, &mut free) };
    if ok == 0 {
        return Err(win32("GetDiskFreeSpaceExW"));
    }
    let mut sectors: u32 = 0;
    let mut sector_size: u32 = 0;
    // Safety: 两个输出指针有效，后两个不需要的输出传 null。
    let ok = unsafe {
        GetDiskFreeSpaceW(
            w.as_ptr(),
            &mut sectors,
            &mut sector_size,
            null_mut(),
            null_mut(),
        )
    };
    // 保持回绕语义，避免 debug 溢出 panic。
    let cluster = if ok != 0 {
        ((sectors as u64).wrapping_mul(sector_size as u64)) as i64
    } else {
        0
    };
    let guid_text = utf16_to_string(&guid);
    // Safety: w 与上面相同且依旧有效；GetDriveTypeW 无额外前置条件。
    let removable = unsafe { GetDriveTypeW(w.as_ptr()) } == 2;
    let mut volume = VolumeInfo {
        id: format!("{}-{:08X}", guid_text.trim_end_matches('\\'), serial),
        root: drive_root,
        label: clean_text(&utf16_to_string(&label)),
        format: utf16_to_string(&fs),
        online: true,
        removable,
        total: total as i64,
        free: free as i64,
        available: available as i64,
        cluster,
        last_seen: now_ticks(),
        capacity: None,
        journal: 0,
        cursor: 0,
        generation: 0,
    };
    DiskReading::refresh(&mut volume);
    Ok(volume)
}

fn utf16_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn filetime_to_i64(ft: FILETIME) -> i64 {
    (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as i64
}

/// 以只读属性权限、共享全开打开文件。
///
/// 带 `OPEN_REPARSE_POINT | BACKUP_SEMANTICS | OPEN_NO_RECALL`：只读属性、不跟随重解析点、不触发云召回。
pub(crate) fn open(file: &str) -> Result<OwnedHandle> {
    open_with(file, READ_ATTRIBUTES, SHARE_ALL)
}

/// 以显式权限/共享模式打开文件。
pub(crate) fn open_with(file: &str, access: u32, sharing: u32) -> Result<OwnedHandle> {
    if !is_drive_path(file) {
        return Err(io_other("仅接受已规范化的本机路径。"));
    }
    let w = wide(&extended(file));
    // Safety: w 以 NUL 结尾且在调用期间存活；安全属性/模板句柄传 null。
    let raw = unsafe {
        CreateFileW(
            w.as_ptr(),
            access,
            sharing,
            null(),
            OPEN_EXISTING,
            OPEN_REPARSE | BACK_UP | NO_RECALL,
            null_mut(),
        )
    };
    match OwnedHandle::from_raw(raw) {
        Some(h) => Ok(h),
        None => Err(SpacelumeError::Win32 {
            code: last_error(),
            api: "CreateFileW",
        }),
    }
}

/// 句柄的最终路径（去 `\\?\` 前缀）。
pub(crate) fn final_name(handle: &OwnedHandle) -> Result<String> {
    let mut buf = vec![0u16; 512];
    // Safety: buf 有效，长度为 u16 数。
    let mut n =
        unsafe { GetFinalPathNameByHandleW(handle.raw(), buf.as_mut_ptr(), buf.len() as u32, 0) };
    if n as usize >= buf.len() {
        buf.resize(n as usize + 2, 0);
        // Safety: 扩大后的 buf 足够容纳 n 个字符与 NUL。
        n = unsafe {
            GetFinalPathNameByHandleW(handle.raw(), buf.as_mut_ptr(), buf.len() as u32, 0)
        };
    }
    if n == 0 || n as usize >= buf.len() {
        return Err(win32("GetFinalPathNameByHandleW"));
    }
    let path = String::from_utf16_lossy(&buf[..n as usize]);
    Ok(path
        .strip_prefix("\\\\?\\")
        .map_or(path.clone(), str::to_owned))
}

/// 打开文件并读取完整事实。
pub fn fact(normalized: &str) -> Result<FileFact> {
    let h = open(normalized)?;
    fact_handle(&h, normalized)
}

/// 在已打开的句柄上读事实。
///
/// 链接/云占位/待删除返回 `Io`（"链接、云占位或待删除项目"）；
/// 身份或容量不可用返回 `Io`（"文件身份或容量不可用"）。
pub(crate) fn fact_handle(h: &OwnedHandle, normalized: &str) -> Result<FileFact> {
    let mut basic = FILE_BASIC_INFO::default();
    let mut standard = FILE_STANDARD_INFO::default();
    let mut ident = FILE_ID_INFO::default();
    // Safety: 输出结构体大小与接口要求一致（40/24/24 字节）。
    let ok = unsafe {
        GetFileInformationByHandleEx(
            h.raw(),
            FileBasicInfo,
            (&mut basic as *mut FILE_BASIC_INFO).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(win32("GetFileInformationByHandleEx"));
    }
    // Safety: 同上，FileStandardInfo 输出 24 字节结构。
    let ok = unsafe {
        GetFileInformationByHandleEx(
            h.raw(),
            FileStandardInfo,
            (&mut standard as *mut FILE_STANDARD_INFO).cast(),
            size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(win32("GetFileInformationByHandleEx"));
    }
    // Safety: 同上，FileIdInfo 输出 24 字节 FILE_ID_INFO（卷序列号 + 128 位文件 ID）。
    let ok = unsafe {
        GetFileInformationByHandleEx(
            h.raw(),
            FileIdInfo,
            (&mut ident as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(win32("GetFileInformationByHandleEx"));
    }
    if indirect(basic.FileAttributes) || standard.DeletePending != 0 {
        return Err(io_other("链接、云占位或待删除项目"));
    }
    let mut bytes = standard.AllocationSize;
    if (basic.FileAttributes & (COMPRESSED | SPARSE)) != 0
        && (basic.FileAttributes & DIRECTORY_FLAG) == 0
    {
        let w = wide(&extended(normalized));
        let mut high: u32 = 0;
        // Safety: w 以 NUL 结尾，high 指针有效；返回值低 32 位。
        let low = unsafe { GetCompressedFileSizeW(w.as_ptr(), &mut high) };
        // 必须在任何其它 Win32 调用之前读取 last-error。
        let error = last_error();
        if low == u32::MAX && error != 0 {
            return Err(SpacelumeError::Win32 {
                code: error,
                api: "GetCompressedFileSizeW",
            });
        }
        bytes = (((high as u64) << 32) | low as u64) as i64;
    }
    let mut low_bytes = [0u8; 8];
    low_bytes.copy_from_slice(&ident.FileId.Identifier[0..8]);
    let mut high_bytes = [0u8; 8];
    high_bytes.copy_from_slice(&ident.FileId.Identifier[8..16]);
    let key_low = u64::from_le_bytes(low_bytes);
    let key_high = u64::from_le_bytes(high_bytes);
    if bytes < 0 || standard.EndOfFile < 0 || (key_low == 0 && key_high == 0) {
        return Err(io_other("文件身份或容量不可用"));
    }
    Ok(FileFact {
        key: FileKey {
            volume: ident.VolumeSerialNumber,
            low: key_low,
            high: key_high,
        },
        size: standard.EndOfFile,
        allocated: bytes,
        created: basic.CreationTime,
        modified: basic.LastWriteTime,
        changed: basic.ChangeTime,
        flags: basic.FileAttributes,
        links: standard.NumberOfLinks,
    })
}

/// 成功返回 `TagKey`，任何失败返回空串。
pub fn try_tag(file: &str) -> String {
    fact(file).map(|f| f.tag_key()).unwrap_or_default()
}

/// `FindFirstFileExW` 枚举一层（不递归、不跟随重解析点）。
///
/// 一次性返回 `Vec<DiskItem>`（目录不存在返回空表）；调用方按需逐项核对属性。
pub fn enumerate(directory: &str) -> Result<Vec<DiskItem>> {
    if !is_drive_path(directory) {
        return Err(io_other("路径无效"));
    }
    let pattern = wide(&extended(&combine(directory, "*")));
    let mut data = WIN32_FIND_DATAW::default();
    // Safety: pattern 以 NUL 结尾；data 是输出缓冲且有效；FindExSearchNameMatch 不需要搜索过滤指针。
    let raw = unsafe {
        FindFirstFileExW(
            pattern.as_ptr(),
            FindExInfoBasic,
            (&mut data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    let Some(find) = FindHandle::from_raw(raw) else {
        let err = last_error();
        if err == ERROR_FILE_NOT_FOUND {
            return Ok(Vec::new());
        }
        return Err(SpacelumeError::Win32 {
            code: err,
            api: "FindFirstFileExW",
        });
    };
    let mut items = Vec::new();
    loop {
        let name = utf16_to_string(&data.cFileName);
        if name != "." && name != ".." {
            let modified = filetime_to_i64(data.ftLastWriteTime);
            let length = (((data.nFileSizeHigh as u64) << 32) | data.nFileSizeLow as u64) as i64;
            items.push(DiskItem::new(
                combine(directory, &name),
                data.dwFileAttributes,
                length,
                modified,
                None,
                Some(name),
            ));
        }
        // Safety: find 是有效的查找句柄；data 输出缓冲有效。
        let more = unsafe { FindNextFileW(find.raw(), &mut data) };
        if more == 0 {
            let err = last_error();
            if err != ERROR_NO_MORE_FILES {
                return Err(SpacelumeError::Win32 {
                    code: err,
                    api: "FindNextFileW",
                });
            }
            break;
        }
    }
    Ok(items)
}

/// 文件是否有默认 `::$DATA` 之外的备用数据流（ADS）。
///
/// 错误码 38（`ERROR_HANDLE_EOF`，无更多流）与 18（`ERROR_NO_MORE_FILES`）都视为"没有其它流"。
pub fn other_streams(file: &str) -> Result<bool> {
    let w = wide(&extended(file));
    let mut data = WIN32_FIND_STREAM_DATA::default();
    // Safety: w 以 NUL 结尾；data 是输出缓冲且有效；FindStreamInfoStandard 为 0。
    let raw = unsafe {
        FindFirstStreamW(
            w.as_ptr(),
            FindStreamInfoStandard,
            (&mut data as *mut WIN32_FIND_STREAM_DATA).cast(),
            0,
        )
    };
    let Some(find) = FindHandle::from_raw(raw) else {
        let code = last_error();
        if code == ERROR_HANDLE_EOF {
            return Ok(false);
        }
        return Err(SpacelumeError::Win32 {
            code,
            api: "FindFirstStreamW",
        });
    };
    loop {
        let name = utf16_to_string(&data.cStreamName);
        if !ci_eq(&name, "::$DATA") {
            return Ok(true);
        }
        // Safety: find 有效；data 输出缓冲有效。
        let more = unsafe {
            FindNextStreamW(
                find.raw(),
                (&mut data as *mut WIN32_FIND_STREAM_DATA).cast(),
            )
        };
        if more == 0 {
            let code = last_error();
            if code != ERROR_HANDLE_EOF && code != ERROR_NO_MORE_FILES {
                return Err(SpacelumeError::Win32 {
                    code,
                    api: "FindNextStreamW",
                });
            }
            return Ok(false);
        }
    }
}

#[cfg(test)]
mod tests;
