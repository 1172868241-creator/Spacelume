//! 卷容量证据：`GetDiskSpaceInformationW` 扩展读数与回退说明。
//!
//! [`DiskReading::refresh`] 把扩展读数写入 [`super::ntfs::VolumeInfo`] 的
//! `Total/Free/Available/Cluster/Capacity` 字段；失败时只保留账户口径并写明原因。
//! `DiskCapacity` 数据类归 [`crate::model::DiskCapacity`]（单一真源，`win` 复用它并在此重导出）。

use super::ntfs::VolumeInfo;
use super::util::wide;
use std::mem::size_of;

use windows_sys::Win32::Foundation::{FARPROC, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

// `DiskCapacity` 的唯一真源是 `model::DiskCapacity`；这里重导出以保持
// `win::DiskCapacity` 路径可用。
pub use crate::model::DiskCapacity;

/// 扩展读数结构（与 Win32 `DISK_SPACE_INFORMATION` 相同布局）。
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct DiskSpaceInformation {
    pub total: u64,
    pub free: u64,
    pub pool_unavailable: u64,
    pub caller_total: u64,
    pub available: u64,
    pub caller_pool_unavailable: u64,
    pub used: u64,
    pub reserved: u64,
    pub storage_reserve: u64,
    pub available_committed: u64,
    pub pool_available: u64,
    pub sectors_per_unit: u32,
    pub bytes_per_sector: u32,
}

type GetDiskSpaceInformationWFn =
    unsafe extern "system" fn(root_path: *const u16, info: *mut DiskSpaceInformation) -> i32;

/// 动态解析 `GetDiskSpaceInformationW`（kernel32）。
///
/// 若直接静态导入，缺少该导出的系统会在进程加载期失败；这里改用
/// `GetProcAddress`，缺少接口时返回 `None` 并走回退。
/// 为什么不用 windows-sys 的 `GetDiskSpaceInformationW`：同上，避免加载期绑定新系统导出。
fn resolve_get_disk_space_information() -> Option<GetDiskSpaceInformationWFn> {
    let module_name = wide("kernel32.dll");
    // Safety: 模块名以 NUL 结尾；GetModuleHandleW 不增加引用计数也不保留指针。
    let module: HMODULE = unsafe { GetModuleHandleW(module_name.as_ptr()) };
    if module.is_null() {
        return None;
    }
    let proc_name = b"GetDiskSpaceInformationW\0";
    // Safety: 模块句柄有效；过程名为静态 NUL 结尾 ANSI 字符串。
    let proc: FARPROC = unsafe { GetProcAddress(module, proc_name.as_ptr()) };
    let proc = proc?;
    // Safety: 按 Win32 文档，kernel32!GetDiskSpaceInformationW 的签名就是
    // HRESULT (PCWSTR, DISK_SPACE_INFORMATION*)，与 GetDiskSpaceInformationWFn 完全一致。
    Some(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, GetDiskSpaceInformationWFn>(
            proc,
        )
    })
}

/// 卷容量扩展读数入口。
pub struct DiskReading;

impl DiskReading {
    /// 尝试扩展读数并写入卷容量证据；任何失败都回退到"仅账户口径"。
    ///
    /// 失败不影响 `v.total/free/available` 原值（仍为 `GetDiskFreeSpaceExW` 的读数）。
    pub fn refresh(v: &mut VolumeInfo) {
        let root = wide(&v.root);
        let Some(api) = resolve_get_disk_space_information() else {
            Self::fallback(v, "系统未提供扩展接口");
            return;
        };
        let mut units = DiskSpaceInformation::default();
        // Safety: root 以 NUL 结尾且在本调用期间存活；units 是足够大的输出结构。
        let hr = unsafe { api(root.as_ptr(), &mut units) };
        if hr == 0 {
            if Self::apply(v, &units) {
                return;
            }
            Self::fallback(v, "扩展读数无效");
        } else {
            Self::fallback(v, &format!("扩展读数不可用（0x{:08X}）", hr as u32));
        }
    }

    /// 只保留账户口径总量，明确标注未核实整卷。
    fn fallback(v: &mut VolumeInfo, reason: &str) {
        v.capacity = Some(DiskCapacity {
            caller_total: v.total,
            caller_only: true,
            note: format!("{reason}。总量仅反映当前账户，整卷已用量及保留量未核实。"),
            ..DiskCapacity::default()
        });
    }

    /// 校验扩展读数自洽性，成功才写回 `v` 并返回 true。
    ///
    /// 任何算术溢出视为读数失败，失败时不改 `v`。
    fn apply(v: &mut VolumeInfo, s: &DiskSpaceInformation) -> bool {
        match Self::try_apply(v, s) {
            Some(()) => true,
            None => false,
        }
    }

    fn try_apply(v: &mut VolumeInfo, s: &DiskSpaceInformation) -> Option<()> {
        let cluster = (s.sectors_per_unit as i64).checked_mul(s.bytes_per_sector as i64)?;
        if !(512..=2_097_152).contains(&cluster)
            || (cluster & (cluster - 1)) != 0
            || s.total == 0
            || s.free > s.total
            || s.available > s.caller_total
            || s.caller_total > s.total
            || s.available > s.free
        {
            return None;
        }
        let total = bytes(s.total, cluster)?;
        let free = bytes(s.free, cluster)?;
        let available = bytes(s.available, cluster)?;
        let caller_total = bytes(s.caller_total, cluster)?;
        let mut evidence = DiskCapacity {
            native: true,
            caller_total,
            ..DiskCapacity::default()
        };
        // 先保证 Total - Free 不借位（上面已校验 Free <= Total）。
        let diff = s.total - s.free;
        if s.reserved <= diff
            && s.used == diff - s.reserved
            && s.storage_reserve <= s.reserved
            && s.pool_unavailable == 0
        {
            evidence.reserved = Some(bytes(s.reserved, cluster)?);
            evidence.storage_reserve = Some(bytes(s.storage_reserve, cluster)?);
            evidence.file_system_used = Some(bytes(s.used, cluster)?);
        } else {
            evidence.note = "系统分项与卷总量未能互相核验，暂不扣减保留量。".into();
        }
        v.total = total;
        v.free = free;
        v.available = available;
        v.cluster = cluster;
        v.capacity = Some(evidence);
        Some(())
    }
}

/// 字节数换算：`count * cluster`，溢出或超出 i64 范围返回 `None`。
fn bytes(count: u64, cluster: i64) -> Option<i64> {
    i64::try_from(count).ok()?.checked_mul(cluster)
}

// 引用 size_of 仅用于编译期断言结构大小与 Win32 `DISK_SPACE_INFORMATION` 一致。
const _: () = {
    // 布局核对：11 个 u64（88 字节）+ 2 个 u32（8 字节）= 96 字节。
    if size_of::<DiskSpaceInformation>() != 96 {
        panic!("DiskSpaceInformation 布局必须与旧 Units / Win32 结构一致");
    }
};

#[cfg(test)]
mod tests;
