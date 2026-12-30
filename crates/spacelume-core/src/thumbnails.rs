//! 文件缩略图 / 音频内嵌封面核心（只读、无缓存、不联网）。
//!
//! 公开入口 [`file_thumbnail_data_url`]：按扩展名（ASCII 大小写不敏感）分派：
//! - **本机图片**：`png`/`jpg`/`jpeg`/`jfif`/`bmp`/`gif`/`webp`/`ico`。经 `win::thumbnail_io`
//!   的只读句柄限量读入（文件 1..=64 MiB），先用 image reader 读取尺寸并拒绝异常尺寸
//!   （单边 > 16384 或总像素 > 64,000,000），再在受限内存预算内解码为 RGBA，等比缩到最长边
//!   ≤160 像素（Lanczos3）并编码 PNG。透明通道保留；多帧图（GIF/WebP/ICO 等）只取解码器默认帧。
//!   不应用 EXIF 方向标记，按图片存储的像素方向输出。
//! - **音频内嵌封面**：`mp3`（ID3v2.3/2.4 `APIC`）与 `flac`（`PICTURE` 元数据块）。最多读取文件
//!   前缀（MP3 ≤ 10 + 8 MiB；FLAC ≤ 12 MiB），不因音频文件本身很大而整体拒绝；只读取内嵌图，
//!   不访问 URL、不解码音轨；内嵌封面只接受 `image/jpeg`/`image/png`/`image/jpg` MIME。
//! - **视频缩略图**：`mp4`/`mov`/`mkv`/`avi`/`m4v`/`mts`/`m2ts`/`webm`/`wmv`/`mpg`/`mpeg`，
//!   交给 [`crate::win::shell_thumbnail::video_thumbnail_png`]（Windows Shell `THUMBNAILONLY`）。
//! - 其它扩展名（含 Office/PDF）、非法路径、缺失/不可读/损坏/超限均返回 `None`。
//!
//! 成功统一返回 `data:image/png;base64,<...>`：PNG 字节带标准 8 字节签名，最长边 ≤160px。
//! 失败不 panic、不返回错误、不打日志、不写文件或缓存、不记录路径。

mod audio;
#[cfg(test)]
mod tests;

use std::io::Cursor;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::{ImageFormat, ImageReader, Limits, RgbaImage};

use crate::model::paths;
use crate::win::icon;
use crate::win::shell_thumbnail;
use crate::win::thumbnail_io;

/// 返回的 PNG data URL 前缀。
const PNG_DATA_URL_PREFIX: &str = "data:image/png;base64,";
/// 输出缩略图最长边上限（像素）。
const THUMBNAIL_MAX_PIXELS: u32 = 160;
/// 图片文件读取上限（64 MiB）。
const MAX_IMAGE_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// 图片单边像素上限（比参考阈值更严格，控制解码内存与耗时）。
const MAX_IMAGE_EDGE: u32 = 16_384;
/// 图片总像素上限（6400 万；RGBA 约 244 MiB，作为解码内存上界）。
const MAX_IMAGE_PIXELS: u64 = 64_000_000;
/// 解码器内存分配预算（512 MiB）：超过由 `image` 返回错误，统一转为 `None`。
const MAX_DECODE_ALLOC_BYTES: u64 = 512 * 1024 * 1024;

/// 按路径返回单个本机文件的缩略图/内嵌封面 PNG data URL。
///
/// 输入是单个本机文件绝对路径（规范盘符路径）。函数只读：先经 [`thumbnail_io::open_verified`]
/// 校验盘符路径、父路径安全（拒绝 ADS/相对段/空段/重解析点/离线占位）并核对句柄最终路径一致；
/// 成功返回 `data:image/png;base64,<...>`（PNG，最长边 ≤160px，等比缩放、保留透明），
/// 不支持/失败/超限/超时一律返回 `None`，绝不 panic、不返回 `Err`、不打日志、不联网、
/// 不写文件或缓存、不记录路径。
pub fn file_thumbnail_data_url(path: &str) -> Option<String> {
    let ext = paths::extension(path);
    if ext.is_empty() {
        return None;
    }
    let lower = ext.to_ascii_lowercase();
    match lower.as_str() {
        ".png" | ".jpg" | ".jpeg" | ".jfif" | ".bmp" | ".gif" | ".webp" | ".ico" => {
            image_file_data_url(path)
        }
        ".mp3" => mp3_file_data_url(path),
        ".flac" => flac_file_data_url(path),
        ".mp4" | ".mov" | ".mkv" | ".avi" | ".m4v" | ".mts" | ".m2ts" | ".webm" | ".wmv"
        | ".mpg" | ".mpeg" => video_file_data_url(path),
        _ => None,
    }
}

/// 本机图片：安全只读整文件（≤64 MiB）后解码、缩放、编码。
fn image_file_data_url(path: &str) -> Option<String> {
    let file = thumbnail_io::open_verified(path)?;
    let bytes = file.read_all(MAX_IMAGE_FILE_BYTES)?;
    image_bytes_to_data_url(&bytes)
}

/// MP3：安全只读前缀（≤ 10 + 8 MiB），解析 ID3v2.3/2.4 的 `APIC` 封面。
fn mp3_file_data_url(path: &str) -> Option<String> {
    let file = thumbnail_io::open_verified(path)?;
    let prefix = file.read_prefix(audio::MP3_PREFIX_BYTES)?;
    let cover = audio::mp3_cover(&prefix)?;
    cover_to_data_url(cover)
}

/// FLAC：安全只读前缀（≤12 MiB），解析 `PICTURE` 元数据块中的封面。
fn flac_file_data_url(path: &str) -> Option<String> {
    let file = thumbnail_io::open_verified(path)?;
    let prefix = file.read_prefix(audio::FLAC_PREFIX_BYTES)?;
    let cover = audio::flac_cover(&prefix, file.size())?;
    cover_to_data_url(cover)
}

/// 视频：委托 Windows Shell 缩略图（内部再次校验并持有只读句柄）。
fn video_file_data_url(path: &str) -> Option<String> {
    let png = shell_thumbnail::video_thumbnail_png(path, THUMBNAIL_MAX_PIXELS)?;
    png_bytes_to_data_url(png)
}

/// 校验内嵌封面字节大小后解码为 PNG data URL。
fn cover_to_data_url(image: &[u8]) -> Option<String> {
    if image.is_empty() || image.len() > audio::MAX_COVER_BYTES {
        return None;
    }
    image_bytes_to_data_url(image)
}

/// 判断图片尺寸是否允许解码：宽高非零且分别不超过单边上限，总像素不超过上限。
fn image_pixels_allowed(width: u32, height: u32) -> bool {
    if width == 0 || height == 0 || width > MAX_IMAGE_EDGE || height > MAX_IMAGE_EDGE {
        return false;
    }
    match u64::from(width).checked_mul(u64::from(height)) {
        Some(pixels) => pixels <= MAX_IMAGE_PIXELS,
        None => false,
    }
}

/// 解码器使用的限制：单边上限、总分配预算。
fn decode_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_EDGE);
    limits.max_image_height = Some(MAX_IMAGE_EDGE);
    limits.max_alloc = Some(MAX_DECODE_ALLOC_BYTES);
    limits
}

/// 只接受这 6 种图片格式（与 `image` crate 启用的 feature 一致）。
fn is_supported_image_format(format: ImageFormat) -> bool {
    matches!(
        format,
        ImageFormat::Png
            | ImageFormat::Jpeg
            | ImageFormat::WebP
            | ImageFormat::Bmp
            | ImageFormat::Gif
            | ImageFormat::Ico
    )
}

/// 把内存中的图片字节解码为 RGBA、等比缩到最长边 ≤160px 并编码为 PNG data URL。
///
/// 解码前先用图头读取尺寸（不分配像素缓冲）并检查阈值，再以受限 reader 解码；
/// 解码后再核对实际 RGBA 尺寸非零且与图头一致。
fn image_bytes_to_data_url(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let mut probe = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    if !is_supported_image_format(probe.format()?) {
        return None;
    }
    probe.limits(decode_limits());
    let (width, height) = probe.into_dimensions().ok()?;
    if !image_pixels_allowed(width, height) {
        return None;
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    reader.limits(decode_limits());
    let decoded = reader.decode().ok()?;
    let rgba: RgbaImage = decoded.to_rgba8();
    let (actual_w, actual_h) = rgba.dimensions();
    if actual_w != width || actual_h != height || !image_pixels_allowed(actual_w, actual_h) {
        return None;
    }
    let png = icon::resize_to_png(&rgba, THUMBNAIL_MAX_PIXELS)?;
    png_bytes_to_data_url(png)
}

/// 校验 PNG 签名并编码为 data URL。
fn png_bytes_to_data_url(png: Vec<u8>) -> Option<String> {
    if !png.starts_with(&icon::PNG_SIGNATURE) {
        return None;
    }
    let encoded = STANDARD.encode(&png);
    let mut url = String::with_capacity(PNG_DATA_URL_PREFIX.len() + encoded.len());
    url.push_str(PNG_DATA_URL_PREFIX);
    url.push_str(&encoded);
    Some(url)
}
