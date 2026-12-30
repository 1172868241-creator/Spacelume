//! Win32 句柄 RAII 包装。
//!
//! 只被 `win/` 内部模块使用；调用方不直接接触裸 `HANDLE`。

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};

/// 拥有所有权的 Win32 内核句柄（文件/目录/卷/事件）。Drop 时 `CloseHandle`。
///
/// 忽略 `CloseHandle` 的返回值（关闭失败无法补救）。
/// `Send`：内核句柄是进程级对象、内部线程安全，所有权在同一时刻只有一个所有者；
/// 这里手动允许把句柄随工作线程移动。
pub(crate) struct OwnedHandle {
    raw: HANDLE,
}

// Safety: HANDLE 是内核对象的不透明句柄；独占所有权保证同一句柄只被 CloseHandle 一次，
// 跨线程移动不会产生数据竞争（Win32 句柄本身可在线程间使用）。
unsafe impl Send for OwnedHandle {}
// Safety: 对 OwnedHandle 的共享只用只读的 raw() 取句柄值，不修改包装本身；内核句柄可被多线程
// 同时用于各自的 Win32 调用（如监听线程读取事件、主线程 SetEvent 停止信号）。
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    /// 从成功调用返回的句柄构造；`INVALID_HANDLE_VALUE` / 空指针返回 `None`。
    pub(crate) fn from_raw(raw: HANDLE) -> Option<Self> {
        if raw == INVALID_HANDLE_VALUE || raw.is_null() {
            None
        } else {
            Some(Self { raw })
        }
    }

    /// 取裸句柄（仅借用到下一次 Win32 调用；不得保存超过 `self` 的生命周期）。
    pub(crate) fn raw(&self) -> HANDLE {
        self.raw
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // Safety: raw 来自成功的 CreateFileW/CreateEventW 且由本对象独占；
        // CloseHandle 只接收有效句柄，失败也不影响内存安全。
        unsafe {
            CloseHandle(self.raw);
        }
    }
}

/// `FindFirstFileExW` / `FindFirstStreamW` 的 RAII 查找句柄（必须用 `FindClose` 关闭）。
pub(crate) struct FindHandle {
    raw: HANDLE,
}

impl FindHandle {
    pub(crate) fn from_raw(raw: HANDLE) -> Option<Self> {
        if raw == INVALID_HANDLE_VALUE || raw.is_null() {
            None
        } else {
            Some(Self { raw })
        }
    }

    pub(crate) fn raw(&self) -> HANDLE {
        self.raw
    }
}

impl Drop for FindHandle {
    fn drop(&mut self) {
        // Safety: 查找句柄来自 FindFirst* 且由本对象独占；FindClose 是唯一正确的释放方式。
        unsafe {
            windows_sys::Win32::Storage::FileSystem::FindClose(self.raw);
        }
    }
}
