//! 只读注册表辅助：
//!
//! 1. Steam 安装位置的只读注册表候选来源：
//!    HKCU / HKLM × Registry32 / Registry64 的 `SOFTWARE\Valve\Steam` 下读取 `SteamPath`、`InstallPath`。
//!    这里只返回**原始候选字符串**（不规范化、不判断盘符）；[`crate::classify::steam::Steam::install_roots`]
//!    负责 `Normalize`、本机盘过滤、去重并补 `Program Files (x86)\Steam` 默认路径。
//! 2. 注册表卸载项识别（v1.1 恢复）的只读快照：[`read_registry_snapshot`] 一次性只读枚举
//!    HKCU/HKLM × Registry64/Registry32 的 `SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall`
//!    与 `SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths`，以及 [`msi_install_location`] 只读查询
//!    MSI 已登记产品的 `InstallLocation`。业务过滤/规范化/身份生成全部在
//!    `scan/discovery.rs::registry_apps`，本模块只负责安全、无 panic 的只读取值。
//!
//! 只读（`KEY_READ` + WOW64 视图标志，不写注册表、不提权、不执行卸载字符串、不调用
//! `Win32_Product`）；键/值不存在、拒绝访问、非字符串类型、空串、损坏数据一律不向调用方返回
//! 错误（组级不可访问、条目级读取失败只计数，由发现层汇总为固定 warnings，不记录具体键名/路径），
//! 不记录具体路径/键名/值。
//!
//! 遍历与取值约定：
//! - Steam 遍历顺序：HKCU 32 位视图 → HKCU 64 位视图 → HKLM 32 位视图 → HKLM 64 位视图；
//!   每个视图内先读 `SteamPath` 再读 `InstallPath`；只接受 `REG_SZ`、`REG_EXPAND_SZ`，返回**原始字符串**
//!   （`REG_EXPAND_SZ` **不展开**环境变量；含 `%VAR%` 的路径在 `install_roots` 的盘符规范化中会被丢弃）；
//!   候选按大小写不敏感去重、保留首次出现；枚举顺序固定为上述遍历顺序。
//! - Uninstall 遍历顺序：HKCU 64 → HKCU 32 → HKLM 64 → HKLM 32；
//!   App Paths 遍历顺序：HKCU 32 → HKCU 64 → HKLM 32 → HKLM 64。
//! - 卸载项的字符串字段（DisplayName/Publisher/DisplayVersion/InstallLocation/DisplayIcon/
//!   UninstallString/ParentKeyName）只接受 `REG_SZ`/`REG_EXPAND_SZ` 原始值且不展开，
//!   非字符串类型视为缺失。
//! - `SystemComponent`/`WindowsInstaller`/`EstimatedSize` 转换为字符串：
//!   `REG_SZ`/`REG_EXPAND_SZ` 解码为字符串；`REG_DWORD` 按有符号 32 位整数十进制
//!   （如 `1` → `"1"`、`0xFFFFFFFF` → `"-1"`）；`REG_QWORD` 按有符号 64 位整数十进制；
//!   其它类型/畸形数据视为缺失（`None`）。
//! - `MsiGetProductInfoW` 仅由 `msi_install_location` 调用；产品代码先经 [`product_code_guid`]
//!   校验并转大写；缓冲区 2048 字符，返回值非 0 一律按失败处理。
//!
//! 健壮性约束：
//! - 单个值最多读取 `MAX_VALUE_BYTES`（64 KiB，含 NUL）：第一次查询声明的数据大小或二次读取
//!   实际大小超过上限即视为缺失/跳过，防止异常大的注册表值；
//! - 数据长度为奇数（残缺 UTF-16 码元）或含未配对代理项（`String::from_utf16` 失败）时跳过；
//! - 非字符串类型的转换字段直接视为缺失（见上）；
//! - `REG_EXPAND_SZ` 类型的 `SystemComponent`/`WindowsInstaller`/`EstimatedSize` 不展开环境变量
//!   （这些字段实际都是 DWORD/REG_SZ）；
//! - 枚举子键名使用 `RegEnumKeyExW`：名字缓冲遇到 `ERROR_MORE_DATA` 按报告长度（上限
//!   `MAX_KEY_NAME_CHARS`）重试，不截断、不 panic；无法解码的畸形键名跳过；
//! - 打开子键/读值时区分「键/值不存在」（跳过且不计数）与其它错误（计入不可访问/跳过计数）；
//! - 取消：真实快照读取在每个组与每个子键前检查 [`CancelToken`]，取消错误向上返回（不吞）。

use super::cancel::{CancelToken, is_cancelled_error};
use super::util::{ci_eq, decode_utf16le_until_nul, wide};
use crate::error::{Result, SpacelumeError};
use crate::model::ci::ends_with_ci;

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_INVALID_DATA, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS,
    ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR,
};
use windows_sys::Win32::System::ApplicationInstallationAndServicing::MsiGetProductInfoW;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    REG_DWORD, REG_EXPAND_SZ, REG_QWORD, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
    RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
};

/// Steam 子键（只读打开，不创建）。
const STEAM_SUBKEY: &str = r"SOFTWARE\Valve\Steam";
/// Steam 值名（按此顺序读取）。
const STEAM_VALUE_NAMES: [&str; 2] = ["SteamPath", "InstallPath"];
/// Uninstall 子键。
const UNINSTALL_SUBKEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
/// App Paths 子键。
const APP_PATHS_SUBKEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
/// 单个注册表字符串/数值值允许的最大字节数（含 NUL）；超出视为异常值并跳过。
const MAX_VALUE_BYTES: usize = 64 * 1024;
/// 子键名缓冲上限（UTF-16 码元；Windows 键名上限 255 字符，这里留足余量防异常报告值）。
const MAX_KEY_NAME_CHARS: usize = 16 * 1024;
/// `RegQueryValueExW`/`RegEnumKeyExW` 在数据/名字长度变化时的最大重试次数。
const MAX_REG_READ_RETRIES: usize = 8;
/// MSI 读取缓冲大小（UTF-16 码元）。
const MSI_LOCATION_CHARS: usize = 2048;
/// 初始子键名缓冲长度（UTF-16 码元）。
const KEY_NAME_INITIAL_CHARS: usize = 256;

/// 注册表根键。`name()` 返回 `"CurrentUser"` / `"LocalMachine"`，用于 `reg:<hive>:<subkey>` 身份口径。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RegistryHive {
    /// `HKEY_CURRENT_USER`。
    #[default]
    CurrentUser,
    /// `HKEY_LOCAL_MACHINE`。
    LocalMachine,
}

impl RegistryHive {
    /// 根键的稳定名称（`"CurrentUser"` / `"LocalMachine"`）。
    pub fn name(self) -> &'static str {
        match self {
            Self::CurrentUser => "CurrentUser",
            Self::LocalMachine => "LocalMachine",
        }
    }

    /// 中文标签：当前用户 / 本机。
    pub fn label(self) -> &'static str {
        match self {
            Self::CurrentUser => "当前用户",
            Self::LocalMachine => "本机",
        }
    }

    fn raw(self) -> HKEY {
        match self {
            Self::CurrentUser => HKEY_CURRENT_USER,
            Self::LocalMachine => HKEY_LOCAL_MACHINE,
        }
    }
}

/// 注册表视图（64 位 / 32 位）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RegistryView {
    /// 64 位视图（`KEY_WOW64_64KEY`）。
    #[default]
    Registry64,
    /// 32 位视图（`KEY_WOW64_32KEY`）。
    Registry32,
}

impl RegistryView {
    /// 中文标签：64 位 / 32 位。
    pub fn label(self) -> &'static str {
        match self {
            Self::Registry64 => "64 位",
            Self::Registry32 => "32 位",
        }
    }

    fn flag(self) -> REG_SAM_FLAGS {
        match self {
            Self::Registry64 => KEY_WOW64_64KEY,
            Self::Registry32 => KEY_WOW64_32KEY,
        }
    }
}

/// 一个 Uninstall 子键的原始字段。
///
/// 字符串字段保留原始值（未清理、未展开环境变量）；`system_component`/
/// `windows_installer`/`estimated_size` 已转换为字符串（缺失 `None`）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UninstallEntry {
    /// 根键（决定 `source` 与 `reg:<hive>:<subkey>`）。
    pub hive: RegistryHive,
    /// 视图（决定 `source` 的 `64 位`/`32 位`）。
    pub view: RegistryView,
    /// Uninstall 下的子键名（`sub`）。
    pub subkey: String,
    /// `DisplayName` 原始字符串。
    pub display_name: Option<String>,
    /// `Publisher` 原始字符串。
    pub publisher: Option<String>,
    /// `DisplayVersion` 原始字符串。
    pub display_version: Option<String>,
    /// `InstallLocation` 原始字符串（未展开环境变量、未规范化）。
    pub install_location: Option<String>,
    /// `DisplayIcon` 原始字符串。
    pub display_icon: Option<String>,
    /// `UninstallString` 原始字符串（只解析出可执行文件路径，绝不执行）。
    pub uninstall_string: Option<String>,
    /// `ParentKeyName` 原始字符串。
    pub parent_key_name: Option<String>,
    /// 系统组件标记转换后的字符串（`REG_DWORD` 按有符号 32 位十进制，缺失 `None`）。
    pub system_component: Option<String>,
    /// 安装器标记转换后的字符串（`REG_DWORD` 按有符号 32 位十进制，缺失 `None`）。
    pub windows_installer: Option<String>,
    /// 估算大小转换后的十进制字符串（KB，缺失 `None`）。
    pub estimated_size: Option<String>,
}

/// 一个 App Paths 子键的原始字段。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppPathEntry {
    /// App Paths 下的子键名（通常为 `xxx.exe`）。
    pub key_name: String,
    /// 子键默认值（未展开环境变量、未规范化）。
    pub default_value: Option<String>,
}

/// 一次只读注册表快照（真实环境由 [`read_registry_snapshot`] 生成；测试可注入合成数据）。
///
/// `uninstall`/`app_paths` 的顺序固定为：`uninstall` 为 HKCU 64 → HKCU 32 → HKLM 64 → HKLM 32，
/// `app_paths` 为 HKCU 32 → HKCU 64 → HKLM 32 → HKLM 64。
/// 注入 `Some(snapshot)` 时发现层不会读取真实注册表；`msi_locations` 代替真实
/// `MsiGetProductInfoW`（键为产品代码 GUID，大小写不敏感；值为原始 `InstallLocation`）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegistrySnapshot {
    /// Uninstall 条目（按遍历顺序）。
    pub uninstall: Vec<UninstallEntry>,
    /// App Paths 条目（按遍历顺序）。
    pub app_paths: Vec<AppPathEntry>,
    /// 无法读取的 Uninstall 记录数（条目级打开/读值失败）。
    pub uninstall_skipped: usize,
    /// Uninstall 组级不可访问次数（每组失败汇总为「部分应用登记项不可访问」）。
    pub uninstall_inaccessible: usize,
    /// App Paths 组级不可访问次数。
    pub app_paths_inaccessible: usize,
    /// 注入用 MSI 产品登记：`(产品代码 GUID, InstallLocation 原始字符串)`。
    pub msi_locations: Vec<(String, String)>,
}

/// 只接受 `REG_SZ` / `REG_EXPAND_SZ`；`REG_DWORD` 等其它类型跳过。
fn is_string_value_type(value_type: REG_VALUE_TYPE) -> bool {
    value_type == REG_SZ || value_type == REG_EXPAND_SZ
}

/// 把字符串类型的注册表值（UTF-16LE 原始字节）解码成 Rust `String`。
///
/// - 长度为奇数（残缺 UTF-16 码元）→ `None`；
/// - 在第一个 NUL 码元处截断（NUL 之后的内容忽略）；没有 NUL 结尾也能解码；
/// - 空字节或只有 NUL → `Some("")`（由调用方过滤空串）；
/// - 未配对的代理码元 → `None`（不 panic、不做有损替换）；
/// - 不做环境变量展开、不 trim、不规范化。
fn decode_registry_string(bytes: &[u8]) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    decode_utf16le_until_nul(bytes, usize::MAX)
}

/// 大小写不敏感去重并保序；空串丢弃（纯函数便于测试）。
fn push_candidate(out: &mut Vec<String>, value: String) {
    if value.is_empty() || out.iter().any(|existing| ci_eq(existing, &value)) {
        return;
    }
    out.push(value);
}

/// 已打开的注册表键的 RAII 守卫：离开作用域（含 panic 展开）自动 `RegCloseKey`，失败也不 panic。
struct RegKey(HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        // Safety: self.0 是 RegOpenKeyExW 成功后写入的有效句柄，只在这里关闭一次；
        // RegCloseKey 只要求传入打开的 HKEY，返回错误码不会 panic。
        let status = unsafe { RegCloseKey(self.0) };
        // Drop 无法向上返回错误：关闭失败只记错误码（不记录路径/值），不 panic；
        // 无效句柄随本进程退出由系统回收。
        if status != ERROR_SUCCESS {
            tracing::debug!(code = status, "关闭注册表句柄失败");
        }
    }
}

/// 对一个已打开的 `SOFTWARE\Valve\Steam` 键读取两个字符串值，能读到的原始字符串交给 `out`。
fn collect_from_key(key: HKEY, out: &mut Vec<String>) {
    for name in STEAM_VALUE_NAMES {
        if let Some(value) = read_string_value(key, name) {
            push_candidate(out, value);
        }
    }
}

/// 在指定根键与视图下只读打开 `SOFTWARE\Valve\Steam` 并收集候选；任何失败静默跳过。
fn collect_from_view(hive: RegistryHive, view: RegistryView, out: &mut Vec<String>) {
    let Ok(guard) = open_subkey(hive.raw(), STEAM_SUBKEY, view) else {
        return;
    };
    collect_from_key(guard.0, out);
}

/// 读取单个字符串值（只接受 `REG_SZ` / `REG_EXPAND_SZ`，原始不展开）；失败/其它类型/空串 → `None`。
fn read_string_value(key: HKEY, name: &str) -> Option<String> {
    read_string_raw(key, name)
        .ok()
        .flatten()
        .filter(|value| !value.is_empty())
}

/// 读取单个字符串值（`REG_SZ` / `REG_EXPAND_SZ`，原始不展开）。
///
/// `Ok(None)`：值不存在、非字符串类型、超限或畸形（视为缺失）；
/// `Err(code)`：`RegQueryValueExW` 返回的非「不存在」错误。
fn read_string_raw(key: HKEY, name: &str) -> std::result::Result<Option<String>, u32> {
    let Some((value_type, bytes)) = query_value(key, name)? else {
        return Ok(None);
    };
    if !is_string_value_type(value_type) {
        return Ok(None);
    }
    Ok(decode_registry_string(&bytes))
}

/// 把注册表值转换为字符串。
///
/// 支持 `REG_SZ`/`REG_EXPAND_SZ`（解码字符串，不展开）、`REG_DWORD`（有符号 32 位整数）与
/// `REG_QWORD`（有符号 64 位整数）；其它类型/长度不足视为缺失（`None`）。
fn convert_value_to_string(value_type: REG_VALUE_TYPE, bytes: &[u8]) -> Option<String> {
    match value_type {
        REG_SZ | REG_EXPAND_SZ => decode_registry_string(bytes),
        REG_DWORD => {
            let raw: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
            Some(i32::from_le_bytes(raw).to_string())
        }
        REG_QWORD => {
            let raw: [u8; 8] = bytes.get(..8)?.try_into().ok()?;
            Some(i64::from_le_bytes(raw).to_string())
        }
        _ => None,
    }
}

/// 读取单个值并按 [`convert_value_to_string`] 的规则转换。
fn read_converted_string(key: HKEY, name: &str) -> std::result::Result<Option<String>, u32> {
    let Some((value_type, bytes)) = query_value(key, name)? else {
        return Ok(None);
    };
    Ok(convert_value_to_string(value_type, &bytes))
}

/// 读取单个值的原始类型与字节：`Ok(None)` 表示值不存在/超限（按缺失跳过）；
/// `Err(code)` 表示读取失败（非「不存在」错误、重试耗尽或数据异常）。
///
/// 使用 `RegQueryValueExW` 两次调用（先取类型/大小再取数据）；若两次之间数据变大
/// （`ERROR_MORE_DATA`）则重新查询，最多 `MAX_REG_READ_RETRIES` 次。
fn query_value(
    key: HKEY,
    name: &str,
) -> std::result::Result<Option<(REG_VALUE_TYPE, Vec<u8>)>, u32> {
    let name_w = wide(name);
    for _ in 0..MAX_REG_READ_RETRIES {
        let mut value_type: REG_VALUE_TYPE = 0;
        let mut size: u32 = 0;
        // Safety: key 是调用方持有的有效已打开键句柄；name_w 以 NUL 结尾且在本调用期间存活；
        // 第一次查询按 Win32 文档传 lpData = NULL 只获取类型与数据大小，不写任何数据区。
        let status: WIN32_ERROR = unsafe {
            RegQueryValueExW(
                key,
                name_w.as_ptr(),
                std::ptr::null(),
                &mut value_type,
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(status);
        }
        let Ok(size_usize) = usize::try_from(size) else {
            return Ok(None);
        };
        if size_usize > MAX_VALUE_BYTES {
            // 异常大的值跳过。
            return Ok(None);
        }
        if size_usize == 0 {
            return Ok(Some((value_type, Vec::new())));
        }
        let mut buffer = vec![0u8; size_usize];
        let mut actual: u32 = size;
        let mut actual_type: REG_VALUE_TYPE = 0;
        // Safety: key/name_w 同上；buffer 至少有 size 字节可写（≤ MAX_VALUE_BYTES）；
        // actual 初值为 buffer 的字节数，actual_type 是可写输出；RegQueryValueExW 只读查询该值。
        let status: WIN32_ERROR = unsafe {
            RegQueryValueExW(
                key,
                name_w.as_ptr(),
                std::ptr::null(),
                &mut actual_type,
                buffer.as_mut_ptr(),
                &mut actual,
            )
        };
        if status == ERROR_SUCCESS {
            let Ok(actual_usize) = usize::try_from(actual) else {
                return Ok(None);
            };
            if actual_usize > buffer.len() {
                continue;
            }
            buffer.truncate(actual_usize);
            return Ok(Some((actual_type, buffer)));
        }
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if status == ERROR_MORE_DATA {
            // 值在两次调用之间变大：重新查询大小后重试。
            continue;
        }
        return Err(status);
    }
    Err(ERROR_MORE_DATA)
}

/// 「键/值不存在」错误码。
fn is_missing_key(code: u32) -> bool {
    code == ERROR_FILE_NOT_FOUND || code == ERROR_PATH_NOT_FOUND
}

/// 判断 `RegEnumKeyExW` 返回 `ERROR_MORE_DATA` 时是否需要/能够放大名字缓冲。
///
/// 返回 `Some(new_len)` 表示按报告所需长度（UTF-16 码元）重试；报告值不大于当前缓冲或
/// 超过 `max` 时返回 `None`（调用方中止枚举，防死循环/异常分配）。
fn grow_key_name_buffer(current: usize, reported: usize, max: usize) -> Option<usize> {
    if reported <= current || reported > max {
        None
    } else {
        Some(reported)
    }
}

/// 只读打开 `parent` 下的子键（`KEY_READ | KEY_WOW64_*`，不创建、不写）。
fn open_subkey(parent: HKEY, subkey: &str, view: RegistryView) -> std::result::Result<RegKey, u32> {
    let sub_w = wide(subkey);
    let mut key: HKEY = std::ptr::null_mut();
    let access: REG_SAM_FLAGS = KEY_READ | view.flag();
    // Safety: parent 是预定义根键常量或调用方持有的有效已打开键句柄；sub_w 以 NUL 结尾且在本调用期间存活；key 是可写输出；
    // samdesired 只有 KEY_READ 与 WOW64 视图标志，RegOpenKeyExW 不创建、不写注册表。
    // 失败时 key 未定义，直接返回错误。
    let status: WIN32_ERROR = unsafe { RegOpenKeyExW(parent, sub_w.as_ptr(), 0, access, &mut key) };
    if status != ERROR_SUCCESS {
        return Err(status);
    }
    Ok(RegKey(key))
}

/// 只读枚举一个已打开键的直接子键名（按注册表索引顺序）。
///
/// 名字缓冲从 `KEY_NAME_INITIAL_CHARS` 起，遇到 `ERROR_MORE_DATA` 按报告长度重试（上限
/// `MAX_KEY_NAME_CHARS`）；`ERROR_NO_MORE_ITEMS` 正常结束；取消错误原样返回；其它 Win32
/// 错误返回 `Win32 { api: "RegEnumKeyExW" }` 由调用方计为组不可访问（不记录键名）。
fn enum_subkey_names(key: HKEY, token: &CancelToken) -> Result<Vec<String>> {
    let mut names: Vec<String> = Vec::new();
    let mut index: u32 = 0;
    loop {
        token.check()?;
        let mut buf: Vec<u16> = vec![0u16; KEY_NAME_INITIAL_CHARS];
        let mut grows: usize = 0;
        let name: Option<String> = loop {
            let mut len: u32 = u32::try_from(buf.len()).map_err(|_| SpacelumeError::Win32 {
                code: ERROR_INVALID_DATA,
                api: "RegEnumKeyExW",
            })?;
            // Safety: key 是调用方持有的有效已打开键句柄；buf 长度 = len（u16 码元）且可写；
            // lpcchName 指向 len；lpreserved/lpclass/lpcchClass/lpftLastWriteTime 按文档可传
            // NULL（不需要 class 与最后写入时间）；RegEnumKeyExW 只读枚举，不写注册表。
            let status: WIN32_ERROR = unsafe {
                RegEnumKeyExW(
                    key,
                    index,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            match status {
                ERROR_SUCCESS => {
                    let Ok(len_usize) = usize::try_from(len) else {
                        return Err(SpacelumeError::Win32 {
                            code: ERROR_INVALID_DATA,
                            api: "RegEnumKeyExW",
                        });
                    };
                    if len_usize > buf.len() {
                        return Err(SpacelumeError::Win32 {
                            code: ERROR_INVALID_DATA,
                            api: "RegEnumKeyExW",
                        });
                    }
                    // 畸形 UTF-16 键名跳过。
                    break String::from_utf16(&buf[..len_usize]).ok();
                }
                ERROR_MORE_DATA => {
                    let Ok(reported) = usize::try_from(len) else {
                        return Err(SpacelumeError::Win32 {
                            code: ERROR_MORE_DATA,
                            api: "RegEnumKeyExW",
                        });
                    };
                    let Some(next) = grow_key_name_buffer(buf.len(), reported, MAX_KEY_NAME_CHARS)
                    else {
                        return Err(SpacelumeError::Win32 {
                            code: ERROR_MORE_DATA,
                            api: "RegEnumKeyExW",
                        });
                    };
                    grows += 1;
                    if grows > MAX_REG_READ_RETRIES {
                        return Err(SpacelumeError::Win32 {
                            code: ERROR_MORE_DATA,
                            api: "RegEnumKeyExW",
                        });
                    }
                    buf.resize(next, 0);
                }
                ERROR_NO_MORE_ITEMS => return Ok(names),
                other => {
                    return Err(SpacelumeError::Win32 {
                        code: other,
                        api: "RegEnumKeyExW",
                    });
                }
            }
        };
        index = index.saturating_add(1);
        if let Some(name) = name {
            names.push(name);
        }
    }
}

/// 读取一个已打开的 Uninstall 子键的所需值；任一读取失败返回 `Err(code)`（计入 `skipped`）。
fn read_uninstall_entry(
    hive: RegistryHive,
    view: RegistryView,
    subkey: String,
    key: HKEY,
) -> std::result::Result<UninstallEntry, u32> {
    Ok(UninstallEntry {
        hive,
        view,
        subkey,
        display_name: read_string_raw(key, "DisplayName")?,
        publisher: read_string_raw(key, "Publisher")?,
        display_version: read_string_raw(key, "DisplayVersion")?,
        install_location: read_string_raw(key, "InstallLocation")?,
        display_icon: read_string_raw(key, "DisplayIcon")?,
        uninstall_string: read_string_raw(key, "UninstallString")?,
        parent_key_name: read_string_raw(key, "ParentKeyName")?,
        system_component: read_converted_string(key, "SystemComponent")?,
        windows_installer: read_converted_string(key, "WindowsInstaller")?,
        estimated_size: read_converted_string(key, "EstimatedSize")?,
    })
}

/// 只读读取注册表快照（Uninstall + App Paths），供发现层使用。
///
/// - 遍历顺序：Uninstall 为 HKCU 64 → HKCU 32 → HKLM 64 → HKLM 32；App Paths 为
///   HKCU 32 → HKCU 64 → HKLM 32 → HKLM 64；
/// - 组打开失败（键不存在除外）或枚举失败 → 对应 `*_inaccessible += 1`；
/// - Uninstall 子键打开失败（非「不存在」）或读值失败 → `uninstall_skipped += 1`
///   （最终汇总为「有 N 条应用记录无法读取」）；
/// - App Paths 子键只处理 `.exe` 结尾者，读默认值；内层打开/读取失败静默跳过（不计数）；
///   只收录能打开并成功读出默认值的条目；
/// - 取消：在每组与每个子键前检查 `token`，返回取消错误（不吞）。
pub fn read_registry_snapshot(token: &CancelToken) -> Result<RegistrySnapshot> {
    let mut snapshot = RegistrySnapshot::default();
    collect_uninstall(&mut snapshot, token)?;
    collect_app_paths(&mut snapshot, token)?;
    Ok(snapshot)
}

/// Uninstall 部分（顺序 HKCU 64 → HKCU 32 → HKLM 64 → HKLM 32）。
fn collect_uninstall(snapshot: &mut RegistrySnapshot, token: &CancelToken) -> Result<()> {
    for hive in [RegistryHive::CurrentUser, RegistryHive::LocalMachine] {
        for view in [RegistryView::Registry64, RegistryView::Registry32] {
            token.check()?;
            let group = match open_subkey(hive.raw(), UNINSTALL_SUBKEY, view) {
                Ok(group) => group,
                Err(code) if is_missing_key(code) => continue,
                Err(_) => {
                    snapshot.uninstall_inaccessible += 1;
                    continue;
                }
            };
            let names = match enum_subkey_names(group.0, token) {
                Ok(names) => names,
                Err(err) if is_cancelled_error(&err) => return Err(err),
                Err(_) => {
                    snapshot.uninstall_inaccessible += 1;
                    continue;
                }
            };
            for subkey in names {
                token.check()?;
                let child = match open_subkey(group.0, &subkey, view) {
                    Ok(child) => child,
                    Err(code) if is_missing_key(code) => continue,
                    Err(_) => {
                        snapshot.uninstall_skipped += 1;
                        continue;
                    }
                };
                match read_uninstall_entry(hive, view, subkey, child.0) {
                    Ok(entry) => snapshot.uninstall.push(entry),
                    Err(_) => snapshot.uninstall_skipped += 1,
                }
            }
        }
    }
    Ok(())
}

/// App Paths 部分（顺序 HKCU 32 → HKCU 64 → HKLM 32 → HKLM 64）。
fn collect_app_paths(snapshot: &mut RegistrySnapshot, token: &CancelToken) -> Result<()> {
    for hive in [RegistryHive::CurrentUser, RegistryHive::LocalMachine] {
        for view in [RegistryView::Registry32, RegistryView::Registry64] {
            token.check()?;
            let group = match open_subkey(hive.raw(), APP_PATHS_SUBKEY, view) {
                Ok(group) => group,
                Err(code) if is_missing_key(code) => continue,
                Err(_) => {
                    snapshot.app_paths_inaccessible += 1;
                    continue;
                }
            };
            let names = match enum_subkey_names(group.0, token) {
                Ok(names) => names,
                Err(err) if is_cancelled_error(&err) => return Err(err),
                Err(_) => {
                    snapshot.app_paths_inaccessible += 1;
                    continue;
                }
            };
            for name in names {
                token.check()?;
                if !ends_with_ci(&name, ".exe") {
                    continue;
                }
                let Ok(child) = open_subkey(group.0, &name, view) else {
                    // 打开失败静默跳过，不计数。
                    continue;
                };
                match read_string_raw(child.0, "") {
                    Ok(default_value) => snapshot.app_paths.push(AppPathEntry {
                        key_name: name,
                        default_value,
                    }),
                    Err(_) => continue,
                }
            }
        }
    }
    Ok(())
}

/// 校验 MSI 产品代码形式 `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`（十六进制大小写不敏感），
/// 返回大写规范形式。
///
/// 只接受带花括号与连字符的 `"B"` 格式；`"D"`/`"N"`/带空白/长度不符/非十六进制 → `None`。
pub fn product_code_guid(product: &str) -> Option<String> {
    let bytes = product.as_bytes();
    if bytes.len() != 38 || bytes[0] != b'{' || bytes[37] != b'}' {
        return None;
    }
    for (pos, &b) in bytes[1..37].iter().enumerate() {
        if matches!(pos, 8 | 13 | 18 | 23) {
            if b != b'-' {
                return None;
            }
        } else if !b.is_ascii_hexdigit() {
            return None;
        }
    }
    Some(product.to_ascii_uppercase())
}

/// 只读查询已登记 MSI 产品的 `InstallLocation`（原始字符串，未规范化）。
///
/// 仅调用 `MsiGetProductInfoW(product, L"InstallLocation", buffer, &count)`（`buffer` 2048
/// 字符）；不调用 `Win32_Product`、不执行卸载/修复、不改 MSI 状态。
/// 返回值非 0、返回长度越界或 UTF-16 非法 → `None`。`product` 应为经 [`product_code_guid`]
/// 规范化后的 `{GUID}`（调用方负责校验；本函数不做格式判断）。
pub fn msi_install_location(product: &str) -> Option<String> {
    let product_w = wide(product);
    let prop_w = wide("InstallLocation");
    let mut buffer: Vec<u16> = vec![0u16; MSI_LOCATION_CHARS];
    let mut count: u32 = match u32::try_from(MSI_LOCATION_CHARS) {
        Ok(value) => value,
        Err(_) => return None,
    };
    // Safety: product_w/prop_w 以 NUL 结尾且在本调用期间存活；buffer 可写 MSI_LOCATION_CHARS 个
    // u16；count 初值为缓冲容量（字符数）。MsiGetProductInfoW 只读查询已登记产品的 InstallLocation
    // 属性，不修改 MSI 状态、不触发修复/安装、不写注册表。
    let status: u32 = unsafe {
        MsiGetProductInfoW(
            product_w.as_ptr(),
            prop_w.as_ptr(),
            buffer.as_mut_ptr(),
            &mut count,
        )
    };
    if status != 0 {
        return None;
    }
    let len = usize::try_from(count).ok()?;
    if len > buffer.len() {
        return None;
    }
    String::from_utf16(&buffer[..len]).ok()
}

/// 读取 Steam 安装位置候选：HKCU/HKLM × 32/64 视图 `SOFTWARE\Valve\Steam` 的
/// `SteamPath`、`InstallPath` 原始字符串（去重、保序、大小写不敏感）。
///
/// 只读：`RegOpenKeyExW` 使用 `KEY_READ | KEY_WOW64_32KEY` / `KEY_READ | KEY_WOW64_64KEY`；
/// 键/值缺失、拒绝访问、非字符串类型、损坏值均静默跳过，不返回错误、不记录日志。
/// 真实环境由 `DiscoveryEnv::from_environment` 调用；测试注入 `steam_roots` 时不调用本函数。
pub fn steam_registry_candidates() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for hive in [RegistryHive::CurrentUser, RegistryHive::LocalMachine] {
        for view in [RegistryView::Registry32, RegistryView::Registry64] {
            collect_from_view(hive, view, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests;
