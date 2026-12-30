//! 音频内嵌封面的纯内存解析：MP3（ID3v2.3/2.4 `APIC`）与 FLAC（`PICTURE` 元数据块）。
//!
//! 只解析已读入内存的前缀字节，不访问文件系统、不联网、不访问 URL、不解码音轨；
//! 所有长度/偏移用 `checked_add` 与 `get(..)` 边界检查，畸形或截断安全返回 `None`。

/// 内嵌封面原始图片字节上限（8 MiB）。
pub(super) const MAX_COVER_BYTES: usize = 8 * 1024 * 1024;
/// 读取 MP3 前缀的上限：10 字节 ID3v2 头 + 8 MiB 标签体。
pub(super) const MP3_PREFIX_BYTES: u64 = 10 + 8 * 1024 * 1024;
/// 读取 FLAC 前缀的上限（12 MiB）：元数据块只允许在前 12 MiB 内扫描。
pub(super) const FLAC_PREFIX_BYTES: u64 = 12 * 1024 * 1024;

/// ID3v2 标签体大小上限（8 MiB，不含 10 字节标签头）。
const MAX_ID3_TAG_BYTES: usize = 8 * 1024 * 1024;
/// 单个 ID3v2 标签最多遍历的帧数，避免密集空帧占用过多 CPU。
const MAX_ID3_FRAMES: usize = 4096;

/// FLAC 元数据块最多扫描的块数。
const MAX_FLAC_BLOCKS: usize = 128;
/// FLAC `PICTURE` 块类型。
const FLAC_PICTURE_BLOCK: u8 = 6;
/// FLAC `PICTURE` 块最小长度（32 字节固定字段）。
const MIN_PICTURE_BLOCK_BYTES: usize = 32;
/// FLAC `PICTURE` 块最大长度（8 MiB）。
const MAX_PICTURE_BLOCK_BYTES: usize = 8 * 1024 * 1024;

/// 读取 MP3 前缀中的内嵌封面字节。
///
/// 仅支持 ID3v2.3 / v2.4：校验 10 字节头（`ID3`、版本 3/4、保留标志位为 0、同步安全标签大小
/// ≤ 8 MiB），未同步标志与 v2.4 页脚不解析而直接返回 `None`；跳过合法扩展头后逐帧遍历，
/// 仅解析 `APIC`。帧头非法、长度越界或标签截断按畸形安全失败；非 `APIC` 帧与不合格的
/// `APIC`（编码非 0..=3、MIME 非 `image/jpeg`/`image/png`/`image/jpg`、图片类型非 0/3、
/// 图片字节为空或超过 8 MiB、格式标志非 0）跳过并继续后续帧。
pub(super) fn mp3_cover(bytes: &[u8]) -> Option<&[u8]> {
    let header = bytes.get(0..10)?;
    if header.get(0..3) != Some(&b"ID3"[..]) {
        return None;
    }
    let version = *header.get(3)?;
    if version != 3 && version != 4 {
        return None;
    }
    let flags = *header.get(5)?;
    // v2.3 允许高 3 位（未同步、扩展头、实验性），v2.4 允许高 4 位（再加页脚）；低位保留必须为 0。
    let allowed_flags: u8 = if version == 3 { 0xE0 } else { 0xF0 };
    if flags & !allowed_flags != 0 {
        return None;
    }
    // 未同步会改写标签字节布局，v2.4 页脚会额外占用尾部；均不解析，安全返回失败。
    if flags & 0x80 != 0 || (version == 4 && flags & 0x10 != 0) {
        return None;
    }
    let tag_size = usize::try_from(syncsafe_u32(header.get(6..10)?)?).ok()?;
    if tag_size > MAX_ID3_TAG_BYTES {
        return None;
    }
    let tag_end = 10usize.checked_add(tag_size)?;
    // 前缀必须完整包含整个标签体；截断返回 None。
    let body = bytes.get(10..tag_end)?;

    let mut pos = 0usize;
    if flags & 0x40 != 0 {
        // 扩展头：v2.3 的大小字段不含自身 4 字节且至少 6 字节；v2.4 大小字段含自身且至少 6 字节。
        let raw = body.get(0..4)?;
        let ext_total = if version == 3 {
            let size = usize::try_from(be_u32(raw)?).ok()?;
            if size < 6 {
                return None;
            }
            4usize.checked_add(size)?
        } else {
            let size = usize::try_from(syncsafe_u32(raw)?).ok()?;
            if size < 6 {
                return None;
            }
            size
        };
        if ext_total > body.len() {
            return None;
        }
        pos = ext_total;
    }

    let mut frames = 0usize;
    while frames < MAX_ID3_FRAMES {
        let remaining = body.get(pos..)?;
        if remaining.is_empty() {
            break;
        }
        if remaining.len() < 10 {
            // 不足一个帧头：只接受全 0 填充，否则按畸形失败。
            if remaining.iter().all(|&b| b == 0) {
                break;
            }
            return None;
        }
        let frame_header = remaining.get(0..10)?;
        let id = frame_header.get(0..4)?;
        if id.iter().all(|&b| b == 0) {
            // 到达标签填充区。
            break;
        }
        if !is_frame_id(id) {
            return None;
        }
        let size_field = frame_header.get(4..8)?;
        let frame_size = if version == 3 {
            usize::try_from(be_u32(size_field)?).ok()?
        } else {
            usize::try_from(syncsafe_u32(size_field)?).ok()?
        };
        let data_start = pos.checked_add(10)?;
        let frame_end = data_start.checked_add(frame_size)?;
        let Some(frame_data) = body.get(data_start..frame_end) else {
            // 帧长度越过标签边界：标签畸形，安全失败。
            return None;
        };
        frames += 1;
        if id == b"APIC" {
            let format_flags = *frame_header.get(9)?;
            if let Some(image) = apic_image(frame_data, format_flags) {
                return Some(image);
            }
        }
        pos = frame_end;
    }
    None
}

/// 是否为合法的 4 字节帧 ID（`A-Z` 或 `0-9`）。
fn is_frame_id(id: &[u8]) -> bool {
    id.len() == 4
        && id
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// 是否为支持的封面 MIME 类型（ASCII 大小写不敏感，仅 `image/jpeg`/`image/png`/`image/jpg`）。
fn is_supported_cover_mime(mime: &[u8]) -> bool {
    mime.eq_ignore_ascii_case(b"image/jpeg")
        || mime.eq_ignore_ascii_case(b"image/png")
        || mime.eq_ignore_ascii_case(b"image/jpg")
}

/// 大端无符号 32 位整数；长度必须恰为 4。
fn be_u32(bytes: &[u8]) -> Option<u32> {
    let array: [u8; 4] = bytes.try_into().ok()?;
    Some(u32::from_be_bytes(array))
}

/// ID3 同步安全整数（4 字节，每字节最高位必须为 0）。
fn syncsafe_u32(bytes: &[u8]) -> Option<u32> {
    let array: [u8; 4] = bytes.try_into().ok()?;
    if array.iter().any(|b| b & 0x80 != 0) {
        return None;
    }
    let [a, b, c, d] = array;
    Some((u32::from(a) << 21) | (u32::from(b) << 14) | (u32::from(c) << 7) | u32::from(d))
}

/// 解析一个 `APIC` 帧负载，返回内嵌图片字节。
///
/// 负载布局：encoding(1) + Latin1 MIME(NUL 终止) + picture type(1) + 描述(NUL/0x0000 终止) +
/// 图片字节。任何不合格项返回 `None`（由调用方继续扫描后面的帧）。
fn apic_image(data: &[u8], format_flags: u8) -> Option<&[u8]> {
    // 压缩/加密/分组/数据长度指示/帧级未同步会改变负载布局；格式标志非 0 的帧一律跳过。
    if format_flags != 0 {
        return None;
    }
    let encoding = *data.first()?;
    if encoding > 3 {
        return None;
    }
    let mut pos = 1usize;
    let mime_rel = data.get(pos..)?.iter().position(|&b| b == 0)?;
    let mime_end = pos.checked_add(mime_rel)?;
    if !is_supported_cover_mime(data.get(pos..mime_end)?) {
        return None;
    }
    pos = mime_end.checked_add(1)?;
    let picture_type = *data.get(pos)?;
    pos = pos.checked_add(1)?;
    if picture_type != 0 && picture_type != 3 {
        return None;
    }
    match encoding {
        // ISO-8859-1 / UTF-8：描述以单字节 NUL 终止。
        0 | 3 => {
            let rel = data.get(pos..)?.iter().position(|&b| b == 0)?;
            pos = pos.checked_add(rel)?.checked_add(1)?;
        }
        // UTF-16（带 BOM）/ UTF-16BE：描述以 0x0000 终止，从描述起点按 2 字节对齐查找。
        1 | 2 => {
            let mut cursor = pos;
            loop {
                let pair_end = cursor.checked_add(2)?;
                let pair = data.get(cursor..pair_end)?;
                if matches!(pair, [0, 0]) {
                    break;
                }
                cursor = pair_end;
            }
            pos = cursor.checked_add(2)?;
        }
        _ => return None,
    }
    let image = data.get(pos..)?;
    if image.is_empty() || image.len() > MAX_COVER_BYTES {
        return None;
    }
    Some(image)
}

/// 从 FLAC 前缀中取出优先的封面图片字节。
///
/// `bytes` 是文件开头最多 [`FLAC_PREFIX_BYTES`] 字节的前缀，`file_size` 是文件真实大小。
/// 校验 `fLaC` 魔数后遍历最多 [`MAX_FLAC_BLOCKS`] 个元数据块；只解析长度为 32..=8 MiB 的
/// `PICTURE` 块（类型 6）。`picture type` 3（正面封面）优先于 0（其他）；其它类型、非法 MIME
/// 或畸形/超限的 `PICTURE` 块跳过。块长度越过文件尾或前缀边界时停止扫描并返回已找到的最佳
/// 候选（没有则 `None`）。
pub(super) fn flac_cover(bytes: &[u8], file_size: u64) -> Option<&[u8]> {
    if bytes.get(0..4) != Some(&b"fLaC"[..]) {
        return None;
    }
    let mut pos = 4usize;
    let mut blocks = 0usize;
    let mut front: Option<&[u8]> = None;
    let mut other: Option<&[u8]> = None;
    while blocks < MAX_FLAC_BLOCKS {
        let Some(header_end) = pos.checked_add(4) else {
            break;
        };
        let Some(header) = bytes.get(pos..header_end) else {
            break;
        };
        let first = *header.first()?;
        let last = first & 0x80 != 0;
        let block_type = first & 0x7F;
        let block_len = ((usize::from(*header.get(1)?)) << 16)
            | ((usize::from(*header.get(2)?)) << 8)
            | usize::from(*header.get(3)?);
        let Some(data_start) = pos.checked_add(4) else {
            break;
        };
        let Some(data_end) = data_start.checked_add(block_len) else {
            break;
        };
        // 元数据块越过文件尾：块长度损坏/文件截断，停止扫描（没有封面则返回 None）。
        if (data_end as u64) > file_size {
            break;
        }
        // 块延伸到本次读取前缀之外（文件很大且块跨过 12 MiB 边界）：无法继续解析后续块。
        let Some(block) = bytes.get(data_start..data_end) else {
            break;
        };
        blocks += 1;
        if block_type == FLAC_PICTURE_BLOCK
            && (MIN_PICTURE_BLOCK_BYTES..=MAX_PICTURE_BLOCK_BYTES).contains(&block_len)
            && let Some((picture_type, image)) = flac_picture(block)
        {
            if picture_type == 3 {
                front = Some(image);
                break;
            }
            if picture_type == 0 && other.is_none() {
                other = Some(image);
            }
        }
        if last {
            break;
        }
        pos = data_end;
    }
    front.or(other)
}

/// 解析一个 FLAC `PICTURE` 块，返回 `(picture_type, 图片字节)`。
///
/// 布局：type(4) + MIME 长度(4) + MIME + 描述长度(4) + 描述 + 宽/高/色深/索引色数(16) +
/// 数据长度(4) + 数据；所有长度均大端。数据长度必须与块剩余字节数完全一致。
fn flac_picture(block: &[u8]) -> Option<(u32, &[u8])> {
    if block.len() < MIN_PICTURE_BLOCK_BYTES {
        return None;
    }
    let picture_type = be_u32(block.get(0..4)?)?;
    if picture_type != 0 && picture_type != 3 {
        return None;
    }
    let mut pos = 4usize;
    let mime_len = usize::try_from(be_u32(block.get(pos..pos.checked_add(4)?)?)?).ok()?;
    pos = pos.checked_add(4)?;
    let mime = block.get(pos..pos.checked_add(mime_len)?)?;
    pos = pos.checked_add(mime_len)?;
    if !is_supported_cover_mime(mime) {
        return None;
    }
    let desc_len = usize::try_from(be_u32(block.get(pos..pos.checked_add(4)?)?)?).ok()?;
    pos = pos.checked_add(4)?;
    // 描述文本不参与缩略图输出，只核对长度在块边界内。
    let _description = block.get(pos..pos.checked_add(desc_len)?)?;
    pos = pos.checked_add(desc_len)?;
    let fixed = block.get(pos..pos.checked_add(16)?)?;
    pos = pos.checked_add(16)?;
    // 宽高/色深/索引色数只核对字段存在；真实像素以图片字节解码结果为准。
    let (_, _, _, _) = (
        be_u32(fixed.get(0..4)?)?,
        be_u32(fixed.get(4..8)?)?,
        be_u32(fixed.get(8..12)?)?,
        be_u32(fixed.get(12..16)?)?,
    );
    let data_len_u32 = be_u32(block.get(pos..pos.checked_add(4)?)?)?;
    pos = pos.checked_add(4)?;
    let data_len = usize::try_from(data_len_u32).ok()?;
    if data_len == 0 || data_len > MAX_COVER_BYTES {
        return None;
    }
    let data = block.get(pos..pos.checked_add(data_len)?)?;
    if pos.checked_add(data_len)? != block.len() {
        return None;
    }
    Some((picture_type, data))
}
