//! 只读图标/图片转 PNG：`extract_file_icon_png`（可执行文件图标）与 `image_file_png`（图片/ICO 文件）。
//!
//! 约束：
//! - 只调用只读 Win32 图形/外壳 API（`PrivateExtractIconsW`、`SHGetFileInfoW`、`GetIconInfo`、
//!   `GetObjectW`、`GetDIBits`、`CreateCompatibleDC`/`DeleteDC`）；不写文件、不启动进程、不联网、
//!   不记录路径。
//! - 所有 `HICON`/`HBITMAP`/`HDC` 都通过 RAII 守卫释放，早退路径不泄漏。
//! - 不 panic：空路径、失败句柄、超出 512×512 的图标、超限或损坏的图片一律返回 `None`。
//! - 输出统一为 PNG 字节；`image_file_png` 读取文件上限 8 MiB，超过 `max_pixels` 时等比缩小
//!   （高质量重采样）。

use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::mem::size_of;
use std::ptr;

use image::{ImageFormat, RgbaImage};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, HDC, HGDIOBJ,
};
use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGetFileInfoW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
};

/// 图标位图宽高上限（像素）：超过视为异常资源并拒绝。
const MAX_ICON_DIMENSION: i32 = 512;
/// 单张图片文件读取上限（8 MiB）。
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
/// `extract_file_icon_png` 请求尺寸的上限（像素）。
const MAX_REQUEST_PIXELS: u32 = 256;
/// `extract_file_icon_png` 请求尺寸的下限（像素）。
const MIN_REQUEST_PIXELS: u32 = 1;
/// PNG 文件签名（8 字节）。
pub(crate) const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// 拥有所有权的图标句柄：离开作用域时释放。
struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // Safety: 句柄由 PrivateExtractIconsW 或 SHGetFileInfoW 返回，所有权已移交给本结构，
            // 且此前未被销毁；DestroyIcon 只释放该图标句柄。
            unsafe {
                DestroyIcon(self.0);
            }
        }
    }
}

/// 拥有所有权的位图句柄：离开作用域时释放。
struct OwnedBitmap(HBITMAP);

impl OwnedBitmap {
    /// 包装非空位图句柄；空句柄返回 `None`。
    fn new(handle: HBITMAP) -> Option<Self> {
        if handle.is_null() {
            return None;
        }
        Some(Self(handle))
    }
}

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // Safety: 句柄来自 GetIconInfo 的副本位图（或已由本结构接管），未选入任何 DC；
            // DeleteObject 只释放这一个 GDI 对象。
            unsafe {
                DeleteObject(self.0 as HGDIOBJ);
            }
        }
    }
}

/// 拥有所有权的内存设备上下文：离开作用域时用 `DeleteDC` 释放（与 `CreateCompatibleDC` 配对）。
struct OwnedDc(HDC);

impl Drop for OwnedDc {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // Safety: 句柄由 CreateCompatibleDC 创建且未在本结构外释放；DeleteDC 只释放该内存 DC。
            unsafe {
                DeleteDC(self.0);
            }
        }
    }
}

/// 只读提取文件图标并编码为 PNG 字节。
///
/// 优先用 `PrivateExtractIconsW` 请求 `pixels`（限制在 1..=256）大小的图标；失败时回退
/// `SHGetFileInfoW` 的大图标（`SHGFI_ICON | SHGFI_LARGEICON`）。随后经 `GetIconInfo` 取彩色位图，
/// 用 `GetDIBits` 读取自上而下的 32bpp BGRA 像素并转 PNG。
///
/// 任何失败（空路径、无图标、尺寸异常、读位图失败、编码失败）返回 `None`；所有句柄都会释放。
pub(crate) fn extract_file_icon_png(path: &str, pixels: u32) -> Option<Vec<u8>> {
    if path.is_empty() || path.contains('\0') {
        return None;
    }
    let size = pixels.clamp(MIN_REQUEST_PIXELS, MAX_REQUEST_PIXELS) as i32;
    let path_w = super::util::wide(path);
    let hicon = extract_private_icon(&path_w, size).or_else(|| extract_shell_icon(&path_w))?;
    let icon = OwnedIcon(hicon);
    icon_to_png(icon.0)
}

/// `PrivateExtractIconsW` 提取第一个图标；返回的句柄所有权归调用方。
fn extract_private_icon(path_w: &[u16], size: i32) -> Option<HICON> {
    let mut hicon: HICON = ptr::null_mut();
    let mut icon_id: u32 = 0;
    // Safety: path_w 以 NUL 结尾且在本调用期间存活；hicon/icon_id 是可写输出；nIcons = 1 时
    // 最多写回一个句柄；flags = 0 为默认（非 LR_LOADFROMFILE 等）。PrivateExtractIconsW 只读
    // 指定文件资源，不写文件、不执行代码。
    let count = unsafe {
        PrivateExtractIconsW(
            path_w.as_ptr(),
            0,
            size,
            size,
            &mut hicon,
            &mut icon_id,
            1,
            0,
        )
    };
    if count == 0 || hicon.is_null() {
        // 失败时若意外写回了句柄，也立即释放，避免泄漏。
        if !hicon.is_null() {
            let owned = OwnedIcon(hicon);
            drop(owned);
        }
        return None;
    }
    Some(hicon)
}

/// `SHGetFileInfoW` 回退：取大图标；返回的句柄所有权归调用方。
fn extract_shell_icon(path_w: &[u16]) -> Option<HICON> {
    let mut info: SHFILEINFOW = zeroed();
    let flags = SHGFI_ICON | SHGFI_LARGEICON;
    // Safety: path_w 以 NUL 结尾且在本调用期间存活；info 是大小正确的可写输出结构；
    // SHGetFileInfoW 只读该路径的文件属性/图标，不写文件、不启动进程。
    let ok = unsafe {
        SHGetFileInfoW(
            path_w.as_ptr(),
            0,
            &mut info,
            size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    if ok == 0 || info.hIcon.is_null() {
        if !info.hIcon.is_null() {
            let owned = OwnedIcon(info.hIcon);
            drop(owned);
        }
        return None;
    }
    Some(info.hIcon)
}

/// 零初始化一个 Win32 输出结构（均为纯旧数据字段）。
fn zeroed<T>() -> T {
    // Safety: 仅用于由整型/指针/数组组成的 Win32 结构，全零位模式是有效默认值。
    unsafe { std::mem::zeroed() }
}

/// 把 `HICON` 的像素读出并编码为 PNG；不接管也不销毁传入的图标句柄。
fn icon_to_png(hicon: HICON) -> Option<Vec<u8>> {
    let mut info: ICONINFO = zeroed();
    // Safety: hicon 是有效的图标句柄（由调用方持有且尚未销毁）；info 是可写输出结构。
    let ok = unsafe { GetIconInfo(hicon, &mut info) };
    if ok == 0 {
        return None;
    }
    // 位图副本由 GetIconInfo 创建、归调用方所有；守卫在函数任意返回路径上释放。
    let _mask_guard = OwnedBitmap::new(info.hbmMask);
    let color = OwnedBitmap::new(info.hbmColor)?;

    let (width, height) = bitmap_size(color.0)?;
    if width <= 0 || height <= 0 || width > MAX_ICON_DIMENSION || height > MAX_ICON_DIMENSION {
        return None;
    }
    let width_u = width as u32;
    let height_u = height as u32;
    let bgra = bitmap_pixels(color.0, width, height)?;
    // 尽力读取 1bpp 掩码（自顶向下），用于无 alpha 通道的老式图标的透明像素。
    let mask_bits = read_mask_bits(info.hbmMask, width, height);

    let rgba = bgra_to_rgba(&bgra, width_u, height_u, mask_bits.as_deref())?;
    let image = RgbaImage::from_raw(width_u, height_u, rgba)?;
    encode_png(&image)
}

/// 读取位图的宽高（像素）；不接管也不修改位图句柄。
fn bitmap_size(bitmap: HBITMAP) -> Option<(i32, i32)> {
    let mut info: BITMAP = zeroed();
    // Safety: bitmap 是调用方持有的有效 HBITMAP；info 是可写输出结构且大小与 GetObjectW 请求一致。
    let got = unsafe {
        GetObjectW(
            bitmap as HGDIOBJ,
            size_of::<BITMAP>() as i32,
            (&mut info as *mut BITMAP).cast::<c_void>(),
        )
    };
    if got <= 0 {
        return None;
    }
    Some((info.bmWidth, info.bmHeight))
}

/// 只读读取位图的自顶向下 32bpp BGRA 像素；不接管也不修改位图句柄。
fn bitmap_pixels(bitmap: HBITMAP, width: i32, height: i32) -> Option<Vec<u8>> {
    let width_u = u32::try_from(width).ok()?;
    let height_u = u32::try_from(height).ok()?;
    if width_u == 0 || height_u == 0 {
        return None;
    }
    let pixel_bytes = (width_u as usize)
        .checked_mul(height_u as usize)?
        .checked_mul(4)?;
    // Safety: CreateCompatibleDC(NULL) 创建与屏幕兼容的内存 DC，返回空指针表示失败。
    let hdc = unsafe { CreateCompatibleDC(ptr::null_mut()) };
    if hdc.is_null() {
        return None;
    }
    let dc = OwnedDc(hdc);
    let mut bgra = vec![0u8; pixel_bytes];
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = width;
    // 负高度请求自上而下的扫描行，避免手动翻转。
    bmi.bmiHeader.biHeight = -height;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    bmi.bmiHeader.biSizeImage = u32::try_from(pixel_bytes).ok()?;
    // Safety: dc 是有效的内存 DC；bitmap 是调用方持有的有效位图且未选入任何 DC；
    // bgra 缓冲区长度恰为 width*height*4；bmi 已按 32bpp、自顶向下、BI_RGB 初始化。
    let lines = unsafe {
        GetDIBits(
            dc.0,
            bitmap,
            0,
            height_u,
            bgra.as_mut_ptr().cast::<c_void>(),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    if lines != height {
        return None;
    }
    Some(bgra)
}

/// 只读读取 `HBITMAP` 的 RGBA 像素；不接管也不释放 `bitmap`（调用方负责释放位图句柄）。
///
/// 位图按自顶向下 32bpp BGRA 读取并转换为 RGBA；alpha 全为 0 时视为不透明（alpha = 255）。
/// `max_dimension` 为允许的最大单边像素，位图为空、宽高非正或超过该值返回 `None`。
pub(crate) fn hbitmap_to_rgba(bitmap: HBITMAP, max_dimension: i32) -> Option<RgbaImage> {
    if bitmap.is_null() || max_dimension <= 0 {
        return None;
    }
    let (width, height) = bitmap_size(bitmap)?;
    if width <= 0 || height <= 0 || width > max_dimension || height > max_dimension {
        return None;
    }
    let (width_u, height_u) = (width as u32, height as u32);
    let bgra = bitmap_pixels(bitmap, width, height)?;
    let rgba = bgra_to_rgba(&bgra, width_u, height_u, None)?;
    RgbaImage::from_raw(width_u, height_u, rgba)
}

/// 读取图标掩码（1bpp DIB，自顶向下）：成功返回按 4 字节对齐行宽排列的位数据。
fn read_mask_bits(mask: HBITMAP, width: i32, height: i32) -> Option<Vec<u8>> {
    if mask.is_null() || width <= 0 || height <= 0 {
        return None;
    }
    let width_u = width as u32;
    let height_u = height as u32;
    let stride = ((width_u as usize).checked_add(31)? / 32).checked_mul(4)?;
    let total = stride.checked_mul(height_u as usize)?;
    let mut bits = vec![0u8; total];
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = width;
    bmi.bmiHeader.biHeight = -height;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 1;
    bmi.bmiHeader.biCompression = BI_RGB;
    // Safety: CreateCompatibleDC(NULL) 创建与屏幕兼容的内存 DC，返回空指针表示失败。
    let hdc = unsafe { CreateCompatibleDC(ptr::null_mut()) };
    if hdc.is_null() {
        return None;
    }
    let dc = OwnedDc(hdc);
    // Safety: dc 有效；mask 是 GetIconInfo 返回的有效单色位图且未选入 DC；bits 长度按
    // ((width+31)/32)*4*height 计算；bmi 已按 1bpp 自顶向下初始化。
    let lines = unsafe {
        GetDIBits(
            dc.0,
            mask,
            0,
            height_u,
            bits.as_mut_ptr().cast::<c_void>(),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    (lines == height).then_some(bits)
}

/// 把自顶向下的 32bpp BGRA 像素转换成 RGBA。
///
/// - 常规情况：交换 B/R 通道，alpha 原样保留。
/// - alpha 全为 0（老式无 alpha 图标）：改为不透明（alpha = 255）；若提供了尺寸匹配的
///   1bpp 掩码，则掩码位为 1 的像素视为透明（alpha = 0）。
fn bgra_to_rgba(bgra: &[u8], width: u32, height: u32, mask_bits: Option<&[u8]>) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }
    let pixels = (width as usize).checked_mul(height as usize)?;
    if bgra.len() != pixels.checked_mul(4)? {
        return None;
    }
    let mut rgba = vec![0u8; pixels.checked_mul(4)?];
    let mut any_alpha = false;
    let (source, _) = bgra.as_chunks::<4>();
    let (target, _) = rgba.as_chunks_mut::<4>();
    for (dst, px) in target.iter_mut().zip(source) {
        let [b, g, r, a] = *px;
        *dst = [r, g, b, a];
        any_alpha |= a != 0;
    }
    if !any_alpha {
        let stride = ((width as usize).checked_add(31)? / 32).checked_mul(4)?;
        let expected_mask = stride.checked_mul(height as usize)?;
        let mask = mask_bits.filter(|bits| bits.len() == expected_mask);
        for y in 0..height as usize {
            for x in 0..width as usize {
                let opaque = match mask {
                    Some(bits) => {
                        let byte = bits.get(y * stride + x / 8).copied().unwrap_or(0);
                        byte & (0x80u8 >> (x % 8)) == 0
                    }
                    None => true,
                };
                rgba[(y * width as usize + x) * 4 + 3] = if opaque { 255 } else { 0 };
            }
        }
    }
    Some(rgba)
}

/// 计算等比缩放后的尺寸：两边都不超过 `max`，保持宽高比且至少 1 像素。
///
/// 任一边为 0 或 `max == 0` → `None`；已在范围内则原样返回。
pub(crate) fn fit_size(width: u32, height: u32, max: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 || max == 0 {
        return None;
    }
    if width <= max && height <= max {
        return Some((width, height));
    }
    let (w, h, m) = (width as u64, height as u64, max as u64);
    let (tw, th) = if w >= h {
        let scaled = (h.saturating_mul(m) / w).max(1).min(m);
        (m, scaled)
    } else {
        let scaled = (w.saturating_mul(m) / h).max(1).min(m);
        (scaled, m)
    };
    Some((tw as u32, th as u32))
}

/// 把 RGBA 图像编码为 PNG 字节。
pub(crate) fn encode_png(image: &RgbaImage) -> Option<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, ImageFormat::Png).ok()?;
    let bytes = out.into_inner();
    // 校验编码结果带有完整 PNG 签名，保证调用方拿到的二进制确是 PNG。
    bytes.starts_with(&PNG_SIGNATURE).then_some(bytes)
}

/// 把 RGBA 图像等比缩到最长边不超过 `max_pixels` 后编码为 PNG 字节。
///
/// 已在范围内时不重采样直接编码；`max_pixels == 0`、尺寸为 0 或编码失败返回 `None`。
pub(crate) fn resize_to_png(image: &RgbaImage, max_pixels: u32) -> Option<Vec<u8>> {
    let (width, height) = image.dimensions();
    let (target_w, target_h) = fit_size(width, height, max_pixels)?;
    if target_w == width && target_h == height {
        return encode_png(image);
    }
    let resized = image::imageops::resize(
        image,
        target_w,
        target_h,
        image::imageops::FilterType::Lanczos3,
    );
    encode_png(&resized)
}

/// 只读解码图片/ICO 文件并转成 PNG 字节。
///
/// - 仅接受普通文件：大小 1..=8 MiB（先看元数据，再用 `take` 限制实际读取量）；
/// - 解码后转 RGBA；宽或高超过 `max_pixels` 时按比例缩到 `max_pixels` 以内（Lanczos3）；
/// - 输出始终是 PNG；空/损坏/超限/`max_pixels == 0` → `None`。
pub(crate) fn image_file_png(path: &str, max_pixels: u32) -> Option<Vec<u8>> {
    if path.is_empty() || max_pixels == 0 {
        return None;
    }
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let file = File::open(path).ok()?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_IMAGE_BYTES {
        return None;
    }
    let decoded = image::load_from_memory(&bytes).ok()?;
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    resize_to_png(&rgba, max_pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView as _;

    fn decode_dims(png: &[u8]) -> (u32, u32) {
        match image::load_from_memory_with_format(png, ImageFormat::Png) {
            Ok(img) => {
                // 确认输出确实是 PNG 格式签名。
                assert!(png.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
                img.dimensions()
            }
            Err(err) => panic!("PNG 解码失败：{err}"),
        }
    }

    #[test]
    fn fit_size_keeps_aspect_ratio_within_max() {
        assert_eq!(fit_size(192, 96, 96), Some((96, 48)));
        assert_eq!(fit_size(96, 192, 96), Some((48, 96)));
        assert_eq!(fit_size(300, 300, 96), Some((96, 96)));
        assert_eq!(fit_size(40, 30, 96), Some((40, 30)));
        assert_eq!(fit_size(1000, 1, 96), Some((96, 1)));
        assert_eq!(fit_size(0, 10, 96), None);
        assert_eq!(fit_size(10, 0, 96), None);
        assert_eq!(fit_size(10, 10, 0), None);
    }

    #[test]
    fn bgra_to_rgba_swaps_channels_and_handles_missing_alpha() {
        // 2×1：像素 0 = BGRA(10,20,30,255)，像素 1 = BGRA(40,50,60,128)。
        let bgra = [10u8, 20, 30, 255, 40, 50, 60, 128];
        let rgba = bgra_to_rgba(&bgra, 2, 1, None);
        assert_eq!(
            rgba.as_deref(),
            Some(&[30u8, 20, 10, 255, 60, 50, 40, 128][..])
        );

        // alpha 全 0 且无掩码 → 全部置 255。
        let opaque = [1u8, 2, 3, 0, 4, 5, 6, 0];
        assert_eq!(
            bgra_to_rgba(&opaque, 2, 1, None).as_deref(),
            Some(&[3u8, 2, 1, 255, 6, 5, 4, 255][..])
        );

        // alpha 全 0 + 1bpp 掩码：一行 4 字节（10 像素 → 步长 4）；位 1 表示透明。
        // 像素 0（最高位）与像素 9（最低位）置 1，其余为 0。
        let width = 10u32;
        let mut bgra = vec![0u8; width as usize * 4];
        for (i, px) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *px = [i as u8, 0, 0, 0];
        }
        // 像素 0 → 字节 0 的 bit 7；像素 9 → 字节 1 的 bit 6。
        let mask = [0x80u8, 0x40, 0, 0];
        let rgba = bgra_to_rgba(&bgra, width, 1, Some(&mask));
        let Some(rgba) = rgba else {
            panic!("应当返回 RGBA 像素");
        };
        assert_eq!(rgba[3], 0, "掩码位 1 → 透明");
        assert_eq!(rgba[7], 255, "掩码位 0 → 不透明");
        assert_eq!(rgba[4 * 9 + 3], 0, "第 10 像素掩码位 1 → 透明");
        // 尺寸不匹配的掩码被忽略，退回全部不透明。
        let rgba = bgra_to_rgba(&bgra, width, 1, Some(&[0xFF]));
        assert_eq!(rgba.as_ref().map(|v| v[3]), Some(255));

        // 形状非法 → None。
        assert!(bgra_to_rgba(&[0u8; 3], 1, 1, None).is_none());
        assert!(bgra_to_rgba(&[], 0, 1, None).is_none());
        assert!(bgra_to_rgba(&[0u8; 4], 2, 1, None).is_none());
    }

    #[test]
    fn encode_png_roundtrip_keeps_pixels() {
        let image = RgbaImage::from_pixel(3, 2, image::Rgba([1, 2, 3, 128]));
        let Some(png) = encode_png(&image) else {
            panic!("PNG 编码应当成功");
        };
        assert_eq!(decode_dims(&png), (3, 2));
    }
}
