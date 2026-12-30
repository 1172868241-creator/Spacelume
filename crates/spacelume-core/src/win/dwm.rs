//! Win11 桌面窗口管理器（DWM）圆角请求。
//!
//! `DwmSetWindowAttribute` 的 `DWMWA_WINDOW_CORNER_PREFERENCE` 属性从 Windows 11 Build 22000
//! 开始支持；更早的 Windows（如 Win10）调用会返回失败 HRESULT。这里把调用封装成安全函数，
//! 失败以 `Err(DwmError::Rejected(hr))` 返回，由调用方决定是否忽略（`src-tauri` 只记 warn，
//! 不阻塞启动、不 panic）。
//!
//! `unsafe` 仅出现在本文件，且每处都带 `// Safety:` 说明。

use core::ffi::c_void;
use core::mem::size_of;

use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};

/// `DWMWA_WINDOW_CORNER_PREFERENCE` 的取值类型（`DWM_WINDOW_CORNER_PREFERENCE`）。
type CornerPreference = i32;

/// 请求 DWM 给窗口加圆角失败的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DwmError {
    /// 传入的窗口句柄为空（不调用 DWM，避免未定义行为）。
    #[error("窗口句柄为空")]
    NullHandle,
    /// `DwmSetWindowAttribute` 返回失败 HRESULT（旧版 Windows 不支持该属性时也是这一类）。
    #[error("DwmSetWindowAttribute 失败（HRESULT 0x{0:08X}）")]
    Rejected(i32),
}

/// 请求窗口管理器使用系统圆角（`DWMWCP_ROUND`）。
///
/// `hwnd` 是原生窗口句柄的地址值（Win32 `HWND` 的数值，调用方传 `window.hwnd()?.0.addr()`）；
/// 调用方需保证它指向一个仍然存活的本进程窗口。用地址值（而不是裸指针参数）是为了让本函数
/// 保持**安全函数**签名：`unsafe` 只收在本函数内部这一处 FFI 调用里。
///
/// - 成功（`HRESULT >= 0`）返回 `Ok(())`；Win11 上外观更新为系统圆角。
/// - 空句柄返回 `Err(DwmError::NullHandle)`，不调用 Win32。
/// - 旧版 Windows 不支持该属性时返回 `Err(DwmError::Rejected(hr))`，不影响窗口其余行为。
pub fn set_rounded_corners(hwnd: usize) -> Result<(), DwmError> {
    if hwnd == 0 {
        return Err(DwmError::NullHandle);
    }
    // `HWND` 是外部（Windows）拥有的句柄，不是 Rust 分配出来的指针；按地址值还原为裸指针。
    let hwnd = std::ptr::without_provenance_mut::<c_void>(hwnd);
    let preference: CornerPreference = DWMWCP_ROUND;
    let preference_ptr = std::ptr::from_ref(&preference).cast::<c_void>();
    let preference_bytes = u32::try_from(size_of::<CornerPreference>()).map_err(|_| {
        // 4 字节的 i32 在 32/64 位 Windows 上必然能转成 u32；保留显式错误分支而不是断言。
        DwmError::Rejected(E_INVALIDARG)
    })?;
    // Safety: `hwnd` 已由上面的 `== 0` 检查排除空句柄，调用方保证它是存活的本进程窗口句柄；
    // `preference` 是栈上的 `i32`，在调用期间保持存活，`preference_ptr` 指向它且长度为
    // `size_of::<i32>()` 字节，与 `DWMWA_WINDOW_CORNER_PREFERENCE` 要求的值类型一致。
    let hr = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            preference_ptr,
            preference_bytes,
        )
    };
    if hr >= 0 {
        Ok(())
    } else {
        Err(DwmError::Rejected(hr))
    }
}

/// `DwmSetWindowAttribute` 在参数不合法时返回的 `E_INVALIDARG`（`0x80070057`）。
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_handle_is_rejected_before_calling_dwm() {
        assert_eq!(set_rounded_corners(0), Err(DwmError::NullHandle));
    }

    #[test]
    fn window_corner_constants_match_win11_sdk_contract() {
        // Win11 SDK：DWMWA_WINDOW_CORNER_PREFERENCE = 33，DWMWCP_ROUND = 2。
        assert_eq!(DWMWA_WINDOW_CORNER_PREFERENCE, 33);
        assert_eq!(DWMWCP_ROUND, 2);
    }

    #[test]
    fn rejected_error_displays_hresult_code() {
        let error = DwmError::Rejected(0x8007_0057_u32 as i32);
        assert!(error.to_string().contains("0x80070057"), "{error}");
        assert!(!error.to_string().is_empty());
    }
}
