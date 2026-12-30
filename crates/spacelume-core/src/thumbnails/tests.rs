//! 文件缩略图 / 音频内嵌封面的合成数据测试。
//!
//! 全部离线：图片/音频用内存合成的字节写入 [`TempDir`]；不读取真实用户文件或真实磁盘目录，
//! 不调用真实 Shell 视频解码（只验证失败路径不会进入 Shell）。

use std::fs::OpenOptions;
use std::io::{Cursor, Write as _};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::{ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

use super::*;
use crate::test_support::TempDir;
use crate::win::shell_thumbnail;
use crate::win::thumbnail_io;

// ---------------------------------------------------------------------------
// 合成数据与断言辅助
// ---------------------------------------------------------------------------

/// 编码一张合成 RGBA 图片为指定格式的字节。
fn encode_rgba(img: &RgbaImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut out, format)
        .expect("合成 RGBA 图片应能用指定格式编码");
    out.into_inner()
}

/// 编码一张合成 RGB 图片为指定格式的字节。
fn encode_rgb(img: &RgbImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img.clone())
        .write_to(&mut out, format)
        .expect("合成 RGB 图片应能用指定格式编码");
    out.into_inner()
}

/// 生成不透明渐变 RGBA 图。
fn rgba_gradient(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        Rgba([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8, 255])
    })
}

/// 生成不透明渐变 RGB 图。
fn rgb_gradient(width: u32, height: u32) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| {
        Rgb([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8])
    })
}

/// 合成的小尺寸 PNG 封面字节。
fn sample_png(width: u32, height: u32) -> Vec<u8> {
    encode_rgba(&rgba_gradient(width, height), ImageFormat::Png)
}

/// 合成的小尺寸 JPEG 封面字节。
fn sample_jpeg(width: u32, height: u32) -> Vec<u8> {
    encode_rgb(&rgb_gradient(width, height), ImageFormat::Jpeg)
}

/// 写入合成测试文件并返回规范路径。
fn write_bytes(temp: &TempDir, name: &str, bytes: &[u8]) -> String {
    let path = temp.child(name);
    std::fs::write(&path, bytes).expect("写入合成测试文件");
    path
}

/// 写入合成文件并把文件长度扩展到 `total_len`（超过写入内容的部分为零字节）。
fn write_extended(temp: &TempDir, name: &str, bytes: &[u8], total_len: u64) -> String {
    assert!(total_len >= bytes.len() as u64, "扩展长度不能小于写入内容");
    let path = temp.child(name);
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
        .expect("创建扩展合成测试文件");
    file.write_all(bytes).expect("写入合成测试文件内容");
    file.set_len(total_len).expect("扩展合成测试文件长度");
    path
}

/// 解析返回的 PNG data URL 并验证前缀、base64、PNG 签名，返回 RGBA 图像。
fn decode_png_data_url(url: &str) -> RgbaImage {
    assert!(
        url.starts_with(PNG_DATA_URL_PREFIX),
        "应返回 PNG data URL 前缀"
    );
    let payload = url
        .strip_prefix(PNG_DATA_URL_PREFIX)
        .expect("应包含 PNG data URL 前缀");
    let bytes = STANDARD.decode(payload).expect("data URL 应为有效 base64");
    assert!(
        bytes.starts_with(&crate::win::icon::PNG_SIGNATURE),
        "PNG 签名应完整"
    );
    image::load_from_memory(&bytes)
        .expect("输出应为可解码 PNG")
        .to_rgba8()
}

/// 断言路径返回成功的缩略图 data URL 且解码尺寸等于预期。
fn assert_thumbnail_dims(path: &str, want_w: u32, want_h: u32) {
    let url = file_thumbnail_data_url(path).expect("应生成缩略图 data URL");
    let image = decode_png_data_url(&url);
    assert_eq!((image.width(), image.height()), (want_w, want_h));
    assert!(image.width() <= 160 && image.height() <= 160);
    assert!(image.width() > 0 && image.height() > 0);
}

// ---------------------------------------------------------------------------
// 图片
// ---------------------------------------------------------------------------

#[test]
fn png_thumbnail_scales_keeps_aspect_ratio_and_transparency() {
    let temp = TempDir::new("thumb-png");
    // 320×160：左半不透明红，右半完全透明；缩到 160×80。
    let mut img = RgbaImage::from_pixel(320, 160, Rgba([255, 0, 0, 255]));
    for y in 0..160 {
        for x in 160..320 {
            img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
        }
    }
    let path = write_bytes(&temp, "alpha.png", &encode_rgba(&img, ImageFormat::Png));
    let url = file_thumbnail_data_url(&path).expect("PNG 应生成缩略图");
    let decoded = decode_png_data_url(&url);
    assert_eq!(decoded.dimensions(), (160, 80));
    // 远离透明边界的两侧像素：左半保持不透明，右半保持全透明。
    assert_eq!(decoded.get_pixel(10, 40)[3], 255, "左半应保持不透明");
    assert_eq!(decoded.get_pixel(150, 40)[3], 0, "右半应保持透明");
    assert!(decoded.get_pixel(10, 40)[0] > 200, "左半应保持红色");
}

#[test]
fn jpeg_and_jfif_uppercase_extensions_scale_with_ratio() {
    let temp = TempDir::new("thumb-jpeg");
    let bytes = encode_rgb(&rgb_gradient(300, 100), ImageFormat::Jpeg);
    let path = write_bytes(&temp, "Photo.JPG", &bytes);
    assert_thumbnail_dims(&path, 160, 53);
    let path_jfif = write_bytes(&temp, "photo.JFIF", &bytes);
    assert_thumbnail_dims(&path_jfif, 160, 53);
}

#[test]
fn other_supported_image_extensions_return_png() {
    let temp = TempDir::new("thumb-formats");
    let rgba_small = rgba_gradient(40, 20);
    let rgb_small = rgb_gradient(40, 20);
    let cases: [(&str, Vec<u8>, u32, u32); 4] = [
        (
            "image.bmp",
            encode_rgb(&rgb_small, ImageFormat::Bmp),
            40,
            20,
        ),
        (
            "image.gif",
            encode_rgba(&rgba_small, ImageFormat::Gif),
            40,
            20,
        ),
        (
            "image.webp",
            encode_rgba(&rgba_small, ImageFormat::WebP),
            40,
            20,
        ),
        (
            "image.ico",
            encode_rgba(&rgba_gradient(64, 32), ImageFormat::Ico),
            64,
            32,
        ),
    ];
    for (name, bytes, want_w, want_h) in cases {
        let path = write_bytes(&temp, name, &bytes);
        assert_thumbnail_dims(&path, want_w, want_h);
    }
}

#[test]
fn image_smaller_than_limit_keeps_original_size_and_is_png() {
    let temp = TempDir::new("thumb-small");
    let path = write_bytes(&temp, "small.png", &sample_png(100, 50));
    let url = file_thumbnail_data_url(&path).expect("小图应生成缩略图");
    let decoded = decode_png_data_url(&url);
    assert_eq!(decoded.dimensions(), (100, 50));
}

#[test]
fn image_rejects_corrupt_empty_oversized_and_unsupported() {
    let temp = TempDir::new("thumb-bad");
    // 损坏字节与截断 PNG。
    let garbage = write_bytes(&temp, "garbage.png", b"not an image at all");
    assert!(file_thumbnail_data_url(&garbage).is_none());
    let valid_png = sample_png(32, 32);
    let truncated = write_bytes(&temp, "truncated.png", &valid_png[..valid_png.len() / 2]);
    assert!(file_thumbnail_data_url(&truncated).is_none());
    // 空文件。
    let empty = write_bytes(&temp, "empty.png", b"");
    assert!(file_thumbnail_data_url(&empty).is_none());
    // 超过 64 MiB 的文件（稀疏扩展，不实际占用磁盘）。
    let oversized = write_extended(&temp, "oversized.png", &valid_png, MAX_IMAGE_FILE_BYTES + 1);
    assert!(file_thumbnail_data_url(&oversized).is_none());
    // 不支持的扩展名（含 Office/PDF）即使内容是合法 PNG 也返回 None。
    for name in ["document.pdf", "sheet.docx", "slides.pptx", "note.txt"] {
        let path = write_bytes(&temp, name, &valid_png);
        assert!(file_thumbnail_data_url(&path).is_none(), "{name} 不应支持");
    }
    // JPEG 扩展名但内容是损坏的 JPEG 字节。
    let bad_jpg = write_bytes(&temp, "bad.jpg", b"\xFF\xD8\xFF\xE0garbage");
    assert!(file_thumbnail_data_url(&bad_jpg).is_none());
}

#[test]
fn image_rejects_relative_ads_and_missing_paths() {
    let temp = TempDir::new("thumb-path");
    let real = write_bytes(&temp, "real.png", &sample_png(48, 48));
    assert!(file_thumbnail_data_url("relative.png").is_none());
    assert!(file_thumbnail_data_url("").is_none());
    assert!(file_thumbnail_data_url(&temp.child("missing.png")).is_none());
    // ADS：扩展名仍命中图片分派，但路径校验必须拒绝冒号流名。
    let ads = format!("{real}:Zone.Identifier.png");
    assert!(file_thumbnail_data_url(&ads).is_none());
    // 相对段 `..` 与目录路径必须拒绝。
    let dotdot = format!("{}\\..\\real.png", temp.norm);
    assert!(file_thumbnail_data_url(&dotdot).is_none());
    assert!(file_thumbnail_data_url(&temp.norm).is_none());
    // 正常路径仍成功，确认前述失败不是因整体环境问题。
    assert_thumbnail_dims(&real, 48, 48);
}

#[test]
fn image_pixels_allowed_boundaries() {
    assert!(image_pixels_allowed(1, 1));
    assert!(image_pixels_allowed(16_384, 3_906));
    assert!(image_pixels_allowed(16_000, 4_000)); // 恰好 64,000,000 像素
    assert!(!image_pixels_allowed(16_000, 4_001));
    assert!(!image_pixels_allowed(16_385, 1));
    assert!(!image_pixels_allowed(1, 16_385));
    assert!(!image_pixels_allowed(24_576, 1)); // 超过当前更严格的单边上限
    assert!(!image_pixels_allowed(0, 10));
    assert!(!image_pixels_allowed(10, 0));
    assert!(!image_pixels_allowed(0, 0));
    assert!(!image_pixels_allowed(u32::MAX, 2));
}

// ---------------------------------------------------------------------------
// MP3（ID3v2.3 / v2.4 APIC）
// ---------------------------------------------------------------------------

/// 对不超过 28 位的整数编码 ID3 同步安全整数（4 字节）。
fn syncsafe(n: u32) -> [u8; 4] {
    assert!(n < (1 << 28), "同步安全整数超出 28 位范围");
    [
        ((n >> 21) & 0x7F) as u8,
        ((n >> 14) & 0x7F) as u8,
        ((n >> 7) & 0x7F) as u8,
        (n & 0x7F) as u8,
    ]
}

/// 构造一个普通 ID3v2 帧（状态/格式标志均为 0）。
fn id3_frame(version: u8, id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(10 + payload.len());
    frame.extend_from_slice(id);
    if version == 3 {
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    } else {
        frame.extend_from_slice(&syncsafe(payload.len() as u32));
    }
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(payload);
    frame
}

/// 组装完整 ID3v2 标签（10 字节头 + 帧体）。
fn id3_tag(version: u8, frames: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = frames.iter().flatten().copied().collect();
    let mut tag = Vec::with_capacity(10 + body.len());
    tag.extend_from_slice(b"ID3");
    tag.push(version);
    tag.push(0);
    tag.push(0);
    tag.extend_from_slice(&syncsafe(body.len() as u32));
    tag.extend_from_slice(&body);
    tag
}

/// 构造 APIC 帧负载：encoding + Latin1 MIME + NUL + picture type + 描述 + 终止符 + 图片字节。
fn apic_payload(
    encoding: u8,
    mime: &[u8],
    picture_type: u8,
    description: &[u8],
    image_bytes: &[u8],
) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.push(encoding);
    payload.extend_from_slice(mime);
    payload.push(0);
    payload.push(picture_type);
    payload.extend_from_slice(description);
    if encoding == 1 || encoding == 2 {
        payload.extend_from_slice(&[0, 0]);
    } else {
        payload.push(0);
    }
    payload.extend_from_slice(image_bytes);
    payload
}

/// 标签后附带假音轨垃圾字节的合成 MP3 文件字节。
fn mp3_with_frames(version: u8, frames: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = id3_tag(version, frames);
    // 假音轨垃圾：绝不能被当作音频解码（若误把后缀当封面会失败）。
    bytes.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x64, 0, 0, 0, 0, 0xAA, 0x55]);
    bytes
}

/// 单个 APIC 的合成 MP3 字节。
fn mp3_with_apic(
    version: u8,
    encoding: u8,
    mime: &[u8],
    picture_type: u8,
    description: &[u8],
    image_bytes: &[u8],
) -> Vec<u8> {
    let title = id3_frame(version, b"TIT2", b"\x03title");
    let apic = id3_frame(
        version,
        b"APIC",
        &apic_payload(encoding, mime, picture_type, description, image_bytes),
    );
    mp3_with_frames(version, &[title, apic])
}

/// 把字符串编码为带 BOM 的 UTF-16LE 字节（用于 encoding=1 描述）。
fn utf16le_with_bom(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// 把字符串编码为 UTF-16BE 字节（用于 encoding=2 描述）。
fn utf16be(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    bytes
}

#[test]
fn mp3_v23_and_v24_apic_with_all_encodings_decode() {
    struct Mp3Case<'a> {
        name: &'a str,
        version: u8,
        encoding: u8,
        mime: &'a [u8],
        picture_type: u8,
        description: Vec<u8>,
        image_bytes: &'a [u8],
    }
    let temp = TempDir::new("thumb-mp3-ok");
    let png_cover = sample_png(300, 150); // → 160×80
    let jpg_cover = sample_jpeg(200, 100); // → 160×80
    let cases: [Mp3Case<'_>; 5] = [
        Mp3Case {
            name: "v23-enc0-png.mp3",
            version: 3,
            encoding: 0,
            mime: b"image/png",
            picture_type: 3,
            description: b"front cover".to_vec(),
            image_bytes: &png_cover,
        },
        Mp3Case {
            name: "v23-enc1-jpg.mp3",
            version: 3,
            encoding: 1,
            mime: b"image/jpeg",
            picture_type: 0,
            description: utf16le_with_bom("封面"),
            image_bytes: &jpg_cover,
        },
        Mp3Case {
            name: "v24-enc3-png.mp3",
            version: 4,
            encoding: 3,
            mime: b"image/png",
            picture_type: 3,
            description: b"cover \xE5\xB0\x81\xE9\x9D\xA2".to_vec(),
            image_bytes: &png_cover,
        },
        Mp3Case {
            name: "v24-enc2-jpg.mp3",
            version: 4,
            encoding: 2,
            mime: b"image/jpg",
            picture_type: 0,
            description: utf16be("封面"),
            image_bytes: &jpg_cover,
        },
        Mp3Case {
            name: "v24-mime-case.mp3",
            version: 4,
            encoding: 0,
            mime: b"IMAGE/PNG",
            picture_type: 3,
            description: Vec::new(),
            image_bytes: &png_cover,
        },
    ];
    for case in cases {
        let mp3 = mp3_with_apic(
            case.version,
            case.encoding,
            case.mime,
            case.picture_type,
            &case.description,
            case.image_bytes,
        );
        let path = write_bytes(&temp, case.name, &mp3);
        // 标签后是假音轨垃圾；能成功说明只解析了 ID3 标签与 APIC 图片。
        assert_thumbnail_dims(&path, 160, 80);
    }
}

#[test]
fn mp3_v24_utf16_terminator_is_two_byte_aligned() {
    // 描述为 UTF-16BE 的单字符“封”+ NUL 终止；若错误地按单字节找 NUL，会切在字符中间导致图片解码失败。
    let temp = TempDir::new("thumb-mp3-align");
    let cover = sample_png(180, 90);
    let mp3 = mp3_with_apic(4, 2, b"image/png", 3, &utf16be("封"), &cover);
    let path = write_bytes(&temp, "align.mp3", &mp3);
    assert_thumbnail_dims(&path, 160, 80);
}

#[test]
fn mp3_skips_non_cover_invalid_mime_and_bad_apic_until_valid() {
    let temp = TempDir::new("thumb-mp3-skip");
    let icon = sample_png(64, 64);
    let gif_named = sample_png(100, 50);
    let valid = sample_png(400, 100); // → 160×40
    let full_jpeg = sample_jpeg(300, 150); // 若返回这张尺寸会是 160×80
    let frames = vec![
        id3_frame(4, b"TIT2", b"\x03title"),
        // picture type 1（32×32 图标）→ 跳过。
        id3_frame(
            4,
            b"APIC",
            &apic_payload(0, b"image/png", 1, b"icon", &icon),
        ),
        // MIME 非 jpeg/png → 跳过。
        id3_frame(
            4,
            b"APIC",
            &apic_payload(0, b"image/gif", 3, b"gif", &gif_named),
        ),
        // 非法 encoding → 跳过。
        id3_frame(
            4,
            b"APIC",
            &apic_payload(9, b"image/png", 3, b"bad", &full_jpeg),
        ),
        // 合法 type 0 PNG（400×100）→ 应选中。
        id3_frame(
            4,
            b"APIC",
            &apic_payload(3, b"image/png", 0, b"cover", &valid),
        ),
        // 后面的合法 type 3 JPEG（300×150）；首个合法候选已返回，不会被选中。
        id3_frame(
            4,
            b"APIC",
            &apic_payload(0, b"image/jpeg", 3, b"later", &full_jpeg),
        ),
    ];
    let mp3 = mp3_with_frames(4, &frames);
    let path = write_bytes(&temp, "skip.mp3", &mp3);
    assert_thumbnail_dims(&path, 160, 40);
}

#[test]
fn mp3_rejects_url_link_and_unsupported_mime() {
    let temp = TempDir::new("thumb-mp3-mime");
    let cover = sample_png(120, 60);
    // APIC 的 MIME 为 "-->" 表示链接地址，不访问 URL，直接拒绝。
    let url_mp3 = mp3_with_apic(3, 0, b"-->", 3, b"", b"https://example.invalid/cover.png");
    let p = write_bytes(&temp, "url.mp3", &url_mp3);
    assert!(file_thumbnail_data_url(&p).is_none());
    for (name, mime) in [
        ("gif.mp3", b"image/gif".as_slice()),
        ("bmp.mp3", b"image/bmp".as_slice()),
        ("octet.mp3", b"application/octet-stream".as_slice()),
    ] {
        let mp3 = mp3_with_apic(4, 0, mime, 3, b"", &cover);
        let p = write_bytes(&temp, name, &mp3);
        assert!(file_thumbnail_data_url(&p).is_none(), "{name} 不应支持");
    }
}

#[test]
fn mp3_rejects_missing_or_malformed_tags_and_frames() {
    let temp = TempDir::new("thumb-mp3-bad");
    let cover = sample_png(100, 50);
    let valid = mp3_with_apic(4, 3, b"image/png", 3, b"", &cover);
    let valid_tag_len = valid.len() - 10;

    // 无 APIC（仅标题帧）。
    let no_apic = mp3_with_frames(3, &[id3_frame(3, b"TIT2", b"\x03title")]);
    let p = write_bytes(&temp, "no-apic.mp3", &no_apic);
    assert!(file_thumbnail_data_url(&p).is_none());

    // 完全没有 ID3 标签。
    let p = write_bytes(&temp, "raw.mp3", &[0xFF, 0xFB, 0x90, 0x00, 1, 2, 3]);
    assert!(file_thumbnail_data_url(&p).is_none());

    // 错误版本、保留 flags 置位、标签大小高位非法、标签大小超过 8 MiB。
    let base_header = |version: u8, flags: u8, size: [u8; 4]| -> Vec<u8> {
        let mut bytes = b"ID3".to_vec();
        bytes.push(version);
        bytes.push(0);
        bytes.push(flags);
        bytes.extend_from_slice(&size);
        bytes
    };
    let cases: [(&str, Vec<u8>); 7] = [
        ("v2.mp3", base_header(2, 0, syncsafe(0))),
        ("v5.mp3", base_header(5, 0, syncsafe(0))),
        ("reserved-v3.mp3", base_header(3, 0x01, syncsafe(0))),
        ("reserved-v4.mp3", base_header(4, 0x08, syncsafe(0))),
        ("unsync-v3.mp3", base_header(3, 0x80, syncsafe(0))),
        ("footer-v4.mp3", base_header(4, 0x10, syncsafe(0))),
        ("highbit.mp3", base_header(3, 0, [0x80, 0, 0, 0])),
    ];
    for (name, bytes) in cases {
        let p = write_bytes(&temp, name, &bytes);
        assert!(file_thumbnail_data_url(&p).is_none(), "{name} 应被拒绝");
    }
    // 标签大小 8 MiB + 1。
    let too_big = base_header(4, 0, syncsafe((8 * 1024 * 1024 + 1) as u32));
    let p = write_bytes(&temp, "tag-too-big.mp3", &too_big);
    assert!(file_thumbnail_data_url(&p).is_none());

    // 截断：从合法文件尾部依次裁掉 1..=12 字节（包含标签体/图片字节被截断）。
    for cut in 1..=12usize {
        let truncated = &valid[..valid_tag_len - cut];
        let name = format!("trunc-{cut}.mp3");
        let p = write_bytes(&temp, &name, truncated);
        assert!(
            file_thumbnail_data_url(&p).is_none(),
            "截断 {cut} 字节应失败"
        );
    }

    // 标签大小字段声称比实际文件更大（截断/错误标签大小）。
    let mut wrong_size = valid.clone();
    let bigger_body = (valid_tag_len - 10) + 64;
    let encoded = syncsafe(bigger_body as u32);
    wrong_size[6..10].copy_from_slice(&encoded);
    let p = write_bytes(&temp, "wrong-size.mp3", &wrong_size);
    assert!(file_thumbnail_data_url(&p).is_none());

    // 帧长度越过标签边界。
    let mut frame = Vec::new();
    frame.extend_from_slice(b"APIC");
    frame.extend_from_slice(&1000u32.to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&apic_payload(0, b"image/png", 3, b"", &cover));
    let mut bad_tag = b"ID3\x04\x00\x00".to_vec();
    bad_tag.extend_from_slice(&syncsafe(
        u32::try_from(frame.len()).expect("帧长度应适合 u32"),
    ));
    bad_tag.extend_from_slice(&frame);
    let p = write_bytes(&temp, "frame-overflow.mp3", &bad_tag);
    assert!(file_thumbnail_data_url(&p).is_none());

    // 非法帧 ID（非 A-Z/0-9）→ 安全失败。
    let mut bad_id = b"ID3\x04\x00\x00".to_vec();
    let junk_frame = b"a\x01\x02\x03\0\0\0\0\0\0".to_vec();
    bad_id.extend_from_slice(&syncsafe(
        u32::try_from(junk_frame.len()).expect("帧长度应适合 u32"),
    ));
    bad_id.extend_from_slice(&junk_frame);
    let p = write_bytes(&temp, "bad-frame-id.mp3", &bad_id);
    assert!(file_thumbnail_data_url(&p).is_none());

    // 描述缺少终止符（UTF-16 描述后直接跟图片字节，检查边界/安全失败）。
    let mut missing_term = vec![1u8];
    missing_term.extend_from_slice(b"image/png\0\x03");
    missing_term.extend_from_slice(&utf16le_with_bom("封"));
    missing_term.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0]);
    let tag = id3_tag(4, &[id3_frame(4, b"APIC", &missing_term)]);
    let p = write_bytes(&temp, "bad-utf16-desc.mp3", &tag);
    assert!(file_thumbnail_data_url(&p).is_none());
}

#[test]
fn mp3_large_audio_tail_is_not_read_and_cover_succeeds() {
    let temp = TempDir::new("thumb-mp3-large");
    let cover = sample_png(120, 60);
    let mp3 = mp3_with_apic(3, 0, b"image/png", 3, b"cover", &cover);
    let total = audio::MP3_PREFIX_BYTES + 2 * 1024 * 1024;
    let path = write_extended(&temp, "large.mp3", &mp3, total);
    let meta = std::fs::metadata(&path).expect("读取合成大文件元数据");
    assert!(meta.len() > audio::MP3_PREFIX_BYTES, "文件应大于读取上限");
    assert_thumbnail_dims(&path, 120, 60);
}

#[test]
fn mp3_parser_never_panics_on_truncated_prefixes_or_garbage() {
    let cover = sample_png(60, 30);
    let valid = mp3_with_apic(4, 3, b"image/png", 3, b"d", &cover);
    let tag_only_len = valid.len() - 10;
    for n in 0..tag_only_len {
        let prefix = &valid[..n];
        assert!(
            audio::mp3_cover(prefix).is_none(),
            "截断到 {n} 字节不应解析出封面"
        );
    }
    assert!(audio::mp3_cover(&valid).is_some(), "完整合成标签应成功");
    // 各种畸形短输入。
    let mut patterns: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"ID3".to_vec(),
        b"ID3\x04\x00\x00".to_vec(),
        b"ID3\x03\x00\x00\x7F\x7F\x7F\x7F".to_vec(),
        b"ID3\x04\x00\x00\x00\x00\x00\x00".to_vec(),
    ];
    let mut wide_header = b"ID3\x03\x00\x00".to_vec();
    wide_header.extend_from_slice(&[0x7F, 0x7F, 0x7F, 0x7F]);
    patterns.push(wide_header);
    for pattern in patterns {
        let _ = audio::mp3_cover(&pattern);
    }
}

// ---------------------------------------------------------------------------
// FLAC（PICTURE 元数据块）
// ---------------------------------------------------------------------------

/// 构造一个 FLAC 元数据块（1 字节最后块标志+类型，3 字节长度，随后负载）。
fn flac_block(block_type: u8, payload: &[u8], last: bool) -> Vec<u8> {
    let len = payload.len();
    assert!(len <= 0xFF_FFFF, "FLAC 块长度必须能放进 24 位");
    let mut out = Vec::with_capacity(4 + len);
    out.push((if last { 0x80 } else { 0 }) | (block_type & 0x7F));
    out.push(((len >> 16) & 0xFF) as u8);
    out.push(((len >> 8) & 0xFF) as u8);
    out.push((len & 0xFF) as u8);
    out.extend_from_slice(payload);
    out
}

/// 构造 `PICTURE` 块的负载（不含 4 字节块头）。
fn flac_picture_payload(
    picture_type: u32,
    mime: &[u8],
    description: &[u8],
    width: u32,
    height: u32,
    image_bytes: &[u8],
) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&picture_type.to_be_bytes());
    payload.extend_from_slice(&(mime.len() as u32).to_be_bytes());
    payload.extend_from_slice(mime);
    payload.extend_from_slice(&(description.len() as u32).to_be_bytes());
    payload.extend_from_slice(description);
    payload.extend_from_slice(&width.to_be_bytes());
    payload.extend_from_slice(&height.to_be_bytes());
    payload.extend_from_slice(&24u32.to_be_bytes());
    payload.extend_from_slice(&0u32.to_be_bytes());
    payload.extend_from_slice(&(image_bytes.len() as u32).to_be_bytes());
    payload.extend_from_slice(image_bytes);
    payload
}

/// 由 `(block_type, payload)` 列表组装完整 FLAC 文件字节（最后一个块自动带最后块标志）。
fn flac_with_blocks(blocks: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"fLaC".to_vec();
    let last_index = blocks.len().saturating_sub(1);
    for (index, (block_type, payload)) in blocks.iter().enumerate() {
        out.extend_from_slice(&flac_block(*block_type, payload, index == last_index));
    }
    out
}

/// FLAC `STREAMINFO` 块负载（34 字节；内容对缩略图无意义，仅占位）。
fn streaminfo_payload() -> Vec<u8> {
    vec![0u8; 34]
}

/// 合成带合法封面的 FLAC 字节。
fn flac_with_cover(picture_type: u32, mime: &[u8], image_bytes: &[u8]) -> Vec<u8> {
    let picture = flac_picture_payload(picture_type, mime, b"desc", 300, 150, image_bytes);
    flac_with_blocks(&[
        (0, streaminfo_payload()),
        (4, b"comment".to_vec()),
        (6, picture),
    ])
}

#[test]
fn flac_streaminfo_and_picture_block_decode_to_png() {
    let temp = TempDir::new("thumb-flac-ok");
    let cover = sample_png(300, 150);
    let bytes = flac_with_cover(3, b"image/png", &cover);
    let path = write_bytes(&temp, "cover.flac", &bytes);
    assert_thumbnail_dims(&path, 160, 80);

    let jpg_cover = sample_jpeg(200, 100);
    let bytes = flac_with_cover(0, b"image/jpeg", &jpg_cover);
    let path = write_bytes(&temp, "cover-other.flac", &bytes);
    assert_thumbnail_dims(&path, 160, 80);
}

#[test]
fn flac_prefers_front_cover_over_other_and_skips_unwanted_types() {
    let temp = TempDir::new("thumb-flac-prio");
    let icon = sample_png(32, 32);
    let other_cover = sample_png(400, 100); // → 160×40
    let front_cover = sample_png(300, 150); // → 160×80

    let blocks = vec![
        (0, streaminfo_payload()),
        // 非封面类型：图标（1）与封底（4）都应跳过。
        (
            6,
            flac_picture_payload(1, b"image/png", b"icon", 32, 32, &icon),
        ),
        (
            6,
            flac_picture_payload(4, b"image/png", b"back", 32, 32, &icon),
        ),
        // 先出现 type 0（其他），再出现 type 3（正面封面）→ 必须选 type 3。
        (
            6,
            flac_picture_payload(0, b"image/png", b"other", 400, 100, &other_cover),
        ),
        (4, b"comment-padding".to_vec()),
        (
            6,
            flac_picture_payload(3, b"image/png", b"front", 300, 150, &front_cover),
        ),
    ];
    let bytes = flac_with_blocks(&blocks);
    let path = write_bytes(&temp, "front-priority.flac", &bytes);
    assert_thumbnail_dims(&path, 160, 80);

    // 没有 type 3 时回退 type 0。
    let only_other = flac_with_blocks(&[
        (0, streaminfo_payload()),
        (
            6,
            flac_picture_payload(1, b"image/png", b"icon", 32, 32, &icon),
        ),
        (
            6,
            flac_picture_payload(0, b"image/png", b"other", 400, 100, &other_cover),
        ),
    ]);
    let path = write_bytes(&temp, "other-only.flac", &only_other);
    assert_thumbnail_dims(&path, 160, 40);

    // 只有非封面类型 → None。
    let only_icon = flac_with_blocks(&[
        (0, streaminfo_payload()),
        (
            6,
            flac_picture_payload(1, b"image/png", b"icon", 32, 32, &icon),
        ),
    ]);
    let path = write_bytes(&temp, "icon-only.flac", &only_icon);
    assert!(file_thumbnail_data_url(&path).is_none());
}

#[test]
fn flac_rejects_truncated_bad_length_oversize_and_unsupported() {
    let temp = TempDir::new("thumb-flac-bad");
    let cover = sample_png(120, 60);

    // 截断文件（裁掉尾部字节）。
    let valid = flac_with_cover(3, b"image/png", &cover);
    for cut in 1..=10usize {
        let truncated = &valid[..valid.len() - cut];
        let p = write_bytes(&temp, &format!("trunc-{cut}.flac"), truncated);
        assert!(
            file_thumbnail_data_url(&p).is_none(),
            "截断 {cut} 字节应失败"
        );
    }

    // 坏 data length：字段比块剩余部分大（+100）或小（-1），均必须失败。
    for (name, delta) in [
        ("len-too-large.flac", 100i64),
        ("len-too-small.flac", -1i64),
    ] {
        let mime = b"image/png";
        let desc = b"d";
        let mut payload = flac_picture_payload(3, mime, desc, 120, 60, &cover);
        let data_len_offset = 8 + mime.len() + 4 + desc.len() + 16;
        let bad_len = i64::try_from(cover.len()).expect("图片长度应适合 i64") + delta;
        let bad_len = u32::try_from(bad_len).expect("坏长度应为非负 u32");
        payload[data_len_offset..data_len_offset + 4].copy_from_slice(&bad_len.to_be_bytes());
        let bytes = flac_with_blocks(&[(0, streaminfo_payload()), (6, payload)]);
        let p = write_bytes(&temp, name, &bytes);
        assert!(file_thumbnail_data_url(&p).is_none(), "{name} 应失败");
    }

    // 块长度越过文件尾（块头声称很长但文件提前结束）。
    let mut bad_block_file = b"fLaC".to_vec();
    bad_block_file.extend_from_slice(&flac_block(0, &streaminfo_payload(), false));
    // 块头声明 PICTURE 长度 500，但只提供 10 字节数据。
    bad_block_file.extend_from_slice(&[0x80 | 6, 0x00, 0x01, 0xF4]);
    bad_block_file.extend_from_slice(&[0u8; 10]);
    let p = write_bytes(&temp, "block-overflow.flac", &bad_block_file);
    assert!(file_thumbnail_data_url(&p).is_none());

    // 非封面 MIME。
    for (name, mime) in [
        ("mime-gif.flac", b"image/gif".as_slice()),
        ("mime-text.flac", b"text/plain".as_slice()),
    ] {
        let bytes = flac_with_cover(3, mime, &cover);
        let p = write_bytes(&temp, name, &bytes);
        assert!(file_thumbnail_data_url(&p).is_none(), "{name} 应失败");
    }

    // PICTURE 块长度 < 32 字节：不处理，返回 None。
    let bytes = flac_with_blocks(&[(0, streaminfo_payload()), (6, vec![0u8; 20])]);
    let p = write_bytes(&temp, "short-picture.flac", &bytes);
    assert!(file_thumbnail_data_url(&p).is_none());

    // PICTURE 块长度超过 8 MiB：不处理，返回 None（文件实际大小在 12 MiB 前缀内）。
    let mut oversize = b"fLaC".to_vec();
    oversize.extend_from_slice(&flac_block(0, &streaminfo_payload(), false));
    let big_payload = vec![0u8; 8 * 1024 * 1024 + 1];
    oversize.extend_from_slice(&flac_block(6, &big_payload, true));
    let p = write_bytes(&temp, "oversize-picture.flac", &oversize);
    assert!(file_thumbnail_data_url(&p).is_none());

    // 没有 PICTURE 块。
    let no_picture = flac_with_blocks(&[(0, streaminfo_payload()), (4, b"x".to_vec())]);
    let p = write_bytes(&temp, "no-picture.flac", &no_picture);
    assert!(file_thumbnail_data_url(&p).is_none());

    // 非 FLAC 魔数 / 垃圾文件。
    let p = write_bytes(&temp, "garbage.flac", b"not a flac file");
    assert!(file_thumbnail_data_url(&p).is_none());
    let p = write_bytes(&temp, "empty.flac", b"");
    assert!(file_thumbnail_data_url(&p).is_none());
}

#[test]
fn flac_cover_still_found_in_large_file_tail_beyond_prefix() {
    let temp = TempDir::new("thumb-flac-large");
    let cover = sample_png(180, 90);
    let small_block = vec![0u8; 8]; // 占位块
    let picture = flac_picture_payload(3, b"image/png", b"front", 180, 90, &cover);
    // PICTURE 不是最后块（后面还有占位块与非音频大尾巴），仍必须命中已在 12 MiB 前缀内的封面。
    let bytes = flac_with_blocks(&[(0, streaminfo_payload()), (6, picture), (1, small_block)]);
    let total = audio::FLAC_PREFIX_BYTES + 2 * 1024 * 1024;
    let path = write_extended(&temp, "large.flac", &bytes, total);
    let meta = std::fs::metadata(&path).expect("读取合成大文件元数据");
    assert!(meta.len() > audio::FLAC_PREFIX_BYTES, "文件应大于读取上限");
    assert_thumbnail_dims(&path, 160, 80);
}

#[test]
fn flac_parser_never_panics_on_truncated_prefixes_or_garbage() {
    let cover = sample_png(80, 40);
    let valid = flac_with_cover(3, b"image/png", &cover);
    // 逐字节截断：在完整文件长度之前（含标签块边界）都不得解析出封面，也不得 panic。
    for n in 0..valid.len() {
        let prefix = &valid[..n];
        assert!(
            audio::flac_cover(prefix, n as u64).is_none(),
            "截断到 {n} 字节不应解析出封面"
        );
    }
    // 前缀截断但 file_size 仍按完整文件声明：也不能读取不存在的字节。
    for n in 0..valid.len() {
        assert!(audio::flac_cover(&valid[..n], valid.len() as u64).is_none());
    }
    assert!(audio::flac_cover(&valid, valid.len() as u64).is_some());
    // 各种畸形短输入。
    for pattern in [
        Vec::new(),
        b"fLaC".to_vec(),
        b"fLaC\x00".to_vec(),
        b"fLaC\x80\x00\x00\x20".to_vec(),
        b"fLaC\x86\xff\xff\xff".to_vec(),
        b"fLaC\x06\x00\x00\x04".to_vec(),
        b"fLaC\x84\xff\xff\xff\x00".to_vec(),
    ] {
        let _ = audio::flac_cover(&pattern, pattern.len() as u64);
        let _ = audio::flac_cover(&pattern, u64::MAX);
    }
}

// ---------------------------------------------------------------------------
// 安全只读访问与视频失败路径
// ---------------------------------------------------------------------------

#[test]
fn safe_read_accepts_temp_file_and_rejects_unsafe_or_missing_paths() {
    let temp = TempDir::new("thumb-io");
    let path = write_bytes(&temp, "plain.bin", b"hello world");

    let file = thumbnail_io::open_verified(&path).expect("临时普通文件应通过校验");
    assert_eq!(file.size(), 11);
    assert_eq!(
        file.read_prefix(5).as_deref(),
        Some(&b"hello"[..]),
        "应按上限读取前缀"
    );

    let file = thumbnail_io::open_verified(&path).expect("临时普通文件应再次通过校验");
    assert_eq!(
        file.read_all(64).as_deref(),
        Some(&b"hello world"[..]),
        "read_all 应返回完整文件"
    );
    let file = thumbnail_io::open_verified(&path).expect("临时普通文件应能通过校验");
    assert!(file.read_all(5).is_none(), "大小超过 read_all 上限应拒绝");
    let file = thumbnail_io::open_verified(&path).expect("临时普通文件应能通过校验");
    assert_eq!(
        file.read_prefix(1024).as_deref(),
        Some(&b"hello world"[..]),
        "read_prefix 上限大于文件时只读实际大小"
    );
    let file = thumbnail_io::open_verified(&path).expect("临时普通文件应能通过校验");
    assert!(file.read_prefix(0).is_none(), "0 上限应返回 None");

    // 非法输入：空/相对/不存在/目录/相对段/ADS/控制字符/正斜杠/扩展前缀。
    assert!(thumbnail_io::open_verified("").is_none());
    assert!(thumbnail_io::open_verified("relative\\plain.bin").is_none());
    assert!(thumbnail_io::open_verified(&temp.child("missing.bin")).is_none());
    assert!(thumbnail_io::open_verified(&temp.norm).is_none());
    let dotdot = format!("{}\\..\\plain.bin", temp.norm);
    assert!(thumbnail_io::open_verified(&dotdot).is_none());
    let ads = format!("{path}:hidden");
    assert!(thumbnail_io::open_verified(&ads).is_none());
    let control = format!("{path}\n");
    assert!(thumbnail_io::open_verified(&control).is_none());
    let nul = format!("{path}\0");
    assert!(thumbnail_io::open_verified(&nul).is_none());
    let slash = path.replace('\\', "/");
    assert!(thumbnail_io::open_verified(&slash).is_none());
    let extended = format!("\\\\?\\{path}");
    assert!(thumbnail_io::open_verified(&extended).is_none());
    let unc = format!("\\\\localhost\\{path}");
    assert!(thumbnail_io::open_verified(&unc).is_none());
}

#[test]
fn empty_file_is_rejected_by_open_verified() {
    let temp = TempDir::new("thumb-empty");
    let path = write_bytes(&temp, "empty.bin", b"");
    assert!(thumbnail_io::open_verified(&path).is_none());
}

#[test]
fn video_thumbnail_failure_paths_return_none_without_real_shell_decode() {
    let temp = TempDir::new("thumb-video");
    let missing = temp.child("missing.mp4");
    // 不存在路径在进入 Shell 之前就被拒绝；线程 spawn/join 安全返回 None。
    assert!(shell_thumbnail::video_thumbnail_png(&missing, 160).is_none());
    assert!(shell_thumbnail::video_thumbnail_png("relative.mp4", 160).is_none());
    assert!(shell_thumbnail::video_thumbnail_png(&temp.norm, 160).is_none());
    assert!(shell_thumbnail::video_thumbnail_png("", 160).is_none());
    // 公开入口对视频扩展也返回 None（不因不存在路径 panic 或报错）。
    for name in [
        "missing.mp4",
        "missing.MOV",
        "missing.mkv",
        "missing.avi",
        "missing.m4v",
        "missing.mts",
        "missing.m2ts",
        "missing.webm",
        "missing.wmv",
        "missing.mpg",
        "missing.mpeg",
    ] {
        assert!(
            file_thumbnail_data_url(&temp.child(name)).is_none(),
            "{name} 不存在时应返回 None"
        );
    }
    // 带控制字符/ADS 的路径同样拒绝。
    let control = format!("{}\n", temp.child("x.mp4"));
    assert!(shell_thumbnail::video_thumbnail_png(&control, 160).is_none());
}

#[test]
fn dispatch_is_case_insensitive_and_unknown_extensions_fail() {
    let temp = TempDir::new("thumb-dispatch");
    let png = write_bytes(&temp, "UPPER.PNG", &sample_png(32, 16));
    assert_thumbnail_dims(&png, 32, 16);
    for name in ["none", "file.", "archive.zip", "doc.pdf", "video.unknown"] {
        let p = write_bytes(&temp, name, &sample_png(16, 16));
        assert!(file_thumbnail_data_url(&p).is_none(), "{name} 应返回 None");
    }
    assert!(file_thumbnail_data_url("").is_none());
}
