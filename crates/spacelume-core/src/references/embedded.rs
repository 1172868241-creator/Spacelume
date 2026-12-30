//! 从 JPEG / PNG 文件头里提取标准内嵌 XMP 数据块。
//!
//! 只检查标准 APP1（XMP 标识头）与未压缩的 PNG `iTXt`（`XML:com.adobe.xmp` 关键字），
//! 不解析像素、EXIF 或其他文本。所有长度/偏移都做边界与溢出检查，遇到无效、截断或
//! 不支持的标记立即安全停止，返回 `None`。

/// 支持的图片容器类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ImageKind {
    Jpeg,
    Png,
}

/// JPEG APP1 中 XMP 段的标识头（含结尾 NUL）。
const JPEG_XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
/// PNG iTXt 块中 XMP 关键字的标识头（含结尾 NUL）。
const PNG_XMP_KEYWORD: &[u8] = b"XML:com.adobe.xmp\0";
/// PNG 文件签名。
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// 从图片数据（可只是文件头前缀）提取 XMP XML 字节；没有可用的内嵌 XMP 时返回 `None`。
pub(super) fn extract(kind: ImageKind, data: &[u8]) -> Option<&[u8]> {
    match kind {
        ImageKind::Jpeg => jpeg_xmp(data),
        ImageKind::Png => png_xmp(data),
    }
}

/// 扫描 JPEG 段：从 `FF D8` 之后逐个读取标记段，命中 APP1 的 XMP 标识后返回其剩余负载。
///
/// 遇到 `FF DA`（扫描开始）、`FF D9`（图像结束）、非 `FF` 标记、长度小于 2 或越界、截断时停止。
/// 返回的是负载中标识头之后的全部字节（借用输入）。
fn jpeg_xmp(data: &[u8]) -> Option<&[u8]> {
    if data.len() < 2 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut pos = 2usize;
    while pos.checked_add(4)? <= data.len() {
        if data[pos] != 0xFF {
            return None;
        }
        let marker = data[pos + 1];
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }
        let length = usize::from(u16::from_be_bytes([data[pos + 2], data[pos + 3]]));
        if length < 2 {
            return None;
        }
        let payload_start = pos.checked_add(4)?;
        let segment_end = pos.checked_add(2)?.checked_add(length)?;
        if segment_end > data.len() {
            return None;
        }
        let payload = data.get(payload_start..segment_end)?;
        if marker == 0xE1
            && payload.len() > JPEG_XMP_HEADER.len()
            && payload.starts_with(JPEG_XMP_HEADER)
        {
            return payload.get(JPEG_XMP_HEADER.len()..);
        }
        pos = segment_end;
    }
    None
}

/// 扫描 PNG 块：从 8 字节签名之后按块长度跳过 CRC，找到未压缩且关键字匹配的 `iTXt` 块。
///
/// 块结构：4 字节大端长度 + 4 字节类型 + 数据 + 4 字节 CRC。长度超过剩余可用字节时停止。
/// `iTXt` 数据依次为关键字（`XML:com.adobe.xmp` + NUL）、压缩标志、压缩方法、语言标签（NUL 结尾）、
/// 翻译关键字（NUL 结尾）与文本。只接受压缩标志为 0 的块；返回文本部分（借用输入）。
fn png_xmp(data: &[u8]) -> Option<&[u8]> {
    if !data.starts_with(&PNG_SIGNATURE) {
        return None;
    }
    let mut pos = PNG_SIGNATURE.len();
    while pos.checked_add(12)? <= data.len() {
        let length_bytes = data.get(pos..pos + 4)?;
        let chunk_length = u64::from(u32::from_be_bytes([
            length_bytes[0],
            length_bytes[1],
            length_bytes[2],
            length_bytes[3],
        ]));
        let remaining = (data.len() - pos - 12) as u64;
        if chunk_length > remaining {
            return None;
        }
        let chunk_length = usize::try_from(chunk_length).ok()?;
        let chunk_type = data.get(pos + 4..pos + 8)?;
        let payload_start = pos.checked_add(8)?;
        let payload_end = payload_start.checked_add(chunk_length)?;
        let payload = data.get(payload_start..payload_end)?;
        if chunk_type == b"iTXt"
            && payload.len() > PNG_XMP_KEYWORD.len() + 4
            && let Some(xmp) = uncompressed_xmp_text(payload)
        {
            return Some(xmp);
        }
        pos = payload_end.checked_add(4)?;
    }
    None
}

/// 检查 `iTXt` 负载是否携带未压缩的 XMP 文本，并返回文本部分。
///
/// 关键字后依次是压缩标志（必须为 0）、压缩方法（跳过）、语言标签与翻译关键字（各以 NUL 结尾）。
/// 缺少完整 NUL 结尾或没有文本部分时返回 `None`。
fn uncompressed_xmp_text(payload: &[u8]) -> Option<&[u8]> {
    if payload.len() <= PNG_XMP_KEYWORD.len() + 4 || !payload.starts_with(PNG_XMP_KEYWORD) {
        return None;
    }
    let mut cursor = PNG_XMP_KEYWORD.len();
    // 压缩标志必须为 0（未压缩）；随后跳过压缩方法字节。
    if payload.get(cursor).copied() != Some(0) {
        return None;
    }
    cursor += 2;
    for _ in 0..2 {
        let tail = payload.get(cursor..)?;
        let nul = tail.iter().position(|&byte| byte == 0)?;
        cursor += nul + 1;
    }
    payload.get(cursor..).filter(|text| !text.is_empty())
}
