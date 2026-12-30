//! 视频缩略图：后台 STA 线程内调用 Windows Shell 缩略图接口并转成 PNG。
//!
//! 流程：
//! 1. 复用 [`super::thumbnail_io::open_verified`] 做完整路径/句柄校验并持有只读句柄；
//! 2. 在独立命名线程上调用 `CoInitializeEx(COINIT_APARTMENTTHREADED)`（失败直接返回 `None`），
//!    RAII 守卫仅在本线程初始化成功时配对 `CoUninitialize`；
//! 3. `SHCreateItemFromParsingName` 取 `IShellItemImageFactory`，只调用
//!    `GetImage(SIZE{target,target}, SIIGBF_THUMBNAILONLY)`：只生成缩略图，不用图标回退或文档预览；
//! 4. 用 `win/icon.rs` 的 GDI 读取把 `HBITMAP` 转为 RGBA（位图句柄由 RAII 释放），
//!    等比缩到最长边不超过 `max_pixels`（上限 160）并编码 PNG。
//!
//! 不打开/执行目标文件、不联网、不写缓存、不记录路径。`GetImage` 的耗时由系统 codec 决定，
//! 本函数在命名线程上同步等待结果（不设超时），不遗留后台线程或 COM 引用；调用方需在异步
//! 工作线程上调用并限制并发。

use image::RgbaImage;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, IBindCtx,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY,
};
use windows::core::PCWSTR;
use windows_sys::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};

use super::icon;
use super::thumbnail_io;
use super::util::wide;

/// 缩略图输出最长边上限（像素）。
const MAX_THUMBNAIL_PIXELS: u32 = 160;
/// Shell 返回位图允许的最大单边像素；超过视为异常结果并拒绝，防止异常 handler 导致大内存分配。
const MAX_SHELL_BITMAP_DIMENSION: i32 = 4096;

/// 拥有所有权的 Shell 位图句柄：离开作用域时用 `DeleteObject` 释放。
struct OwnedShellBitmap(HBITMAP);

impl Drop for OwnedShellBitmap {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // Safety: HBITMAP 来自成功的 IShellItemImageFactory::GetImage 且所有权已移交给本结构，
            // 未选入任何 DC；DeleteObject 只释放这一个 GDI 位图对象。
            unsafe {
                DeleteObject(self.0.0 as HGDIOBJ);
            }
        }
    }
}

/// 本线程 COM 初始化的 RAII 守卫：仅初始化成功后才构造，析构时配对调用 `CoUninitialize`。
struct ComApartment;

impl Drop for ComApartment {
    fn drop(&mut self) {
        // Safety: 本线程已成功调用 CoInitializeEx(COINIT_APARTMENTTHREADED) 且同一线程上只配对
        // 调用一次 CoUninitialize；未跨线程移动（守卫不实现 Send）。
        unsafe {
            CoUninitialize();
        }
    }
}

/// 生成视频文件的 Shell 缩略图并返回 PNG 字节。
///
/// - `path` 必须是本机盘符绝对路径；内部经 [`thumbnail_io::open_verified`] 复核路径/句柄并保持只读
///   句柄打开直到 Shell 调用结束。非本机/非法路径、目录、重解析点、空文件、无缩略图均返回 `None`。
/// - `max_pixels` 会被限制在 `1..=160`；0 直接返回 `None`。输出 PNG 等比缩放，最长边不超过该值。
/// - 每次调用在当前线程外新起命名 STA 线程并 `join` 取回结果；调用线程无需预先初始化 COM。
/// - 不 panic；所有 COM 接口/位图/GDI 对象由 RAII 或作用域借用释放。
pub(crate) fn video_thumbnail_png(path: &str, max_pixels: u32) -> Option<Vec<u8>> {
    if path.is_empty() || max_pixels == 0 {
        return None;
    }
    let target = max_pixels.min(MAX_THUMBNAIL_PIXELS);
    let owned_path = path.to_owned();
    std::thread::Builder::new()
        .name("spacelume-video-thumb".to_owned())
        .spawn(move || video_thumbnail_on_sta(&owned_path, target))
        .ok()?
        .join()
        .ok()?
}

/// 在后台线程（STA 套间）内执行校验、Shell 调用与 PNG 编码。
fn video_thumbnail_on_sta(path: &str, target: u32) -> Option<Vec<u8>> {
    // 保持只读句柄存活到 Shell 调用结束；同时拿到与最终路径一致的规范路径。
    let file = thumbnail_io::open_verified(path)?;
    let _com = initialize_com()?;
    let path_w = wide(file.normalized());
    // Safety: path_w 以 NUL 结尾且在整个调用期间存活；第二个参数传 None 表示不使用绑定上下文；
    // 返回成功时得到 AddRef 过的 IShellItemImageFactory，由 `factory` 持有并在离开作用域时释放。
    let factory: IShellItemImageFactory = unsafe {
        SHCreateItemFromParsingName::<PCWSTR, Option<&IBindCtx>, IShellItemImageFactory>(
            PCWSTR(path_w.as_ptr()),
            None,
        )
    }
    .ok()?;
    let side = i32::try_from(target).ok()?;
    // Safety: factory 是有效的 COM 接口引用；GetImage 只请求只读缩略图位图，不打开/执行文件；
    // 标志仅 SIIGBF_THUMBNAILONLY。成功后返回的 HBITMAP 所有权归调用方，立即交由守卫释放。
    let raw =
        unsafe { factory.GetImage(SIZE { cx: side, cy: side }, SIIGBF_THUMBNAILONLY) }.ok()?;
    let bitmap = OwnedShellBitmap(raw);
    if bitmap.0.0.is_null() {
        return None;
    }
    let rgba: RgbaImage = icon::hbitmap_to_rgba(bitmap.0.0, MAX_SHELL_BITMAP_DIMENSION)?;
    // encode_png 已校验 PNG 签名；resize_to_png 按最长边不超过 target 等比输出。
    icon::resize_to_png(&rgba, target)
}

/// 在当前线程初始化单线程套间；失败返回 `None`，成功时返回负责配对的守卫。
fn initialize_com() -> Option<ComApartment> {
    // Safety: 无前置条件；pvReserved 传 None（空指针）；在当前线程请求 STA 初始化。
    // 返回 S_OK 或 S_FALSE 都表示成功且需要配对 CoUninitialize；失败时不构造守卫。
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    hr.is_ok().then_some(ComApartment)
}
