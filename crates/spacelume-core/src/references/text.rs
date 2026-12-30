//! 文本行格式引用解析：SLN、USDA、OBJ 与 MTL。
//!
//! 输入按 UTF-8 严格解码（容忍并去掉 UTF-8 BOM）。最多处理 60 000 行，超出的部分不再读取
//! 并标记 `truncated`；每行 trim 后跳过空行、`#` 开头的行以及字符长度超过 4096 的行。

use super::collect::{Collector, Malformed, decode_utf8_bom};

/// 最多处理的行数；第 60 001 行触发 `truncated`。
const MAX_LINES: usize = 60_000;
/// 单行（trim 后）允许的最大字符数；更长的行直接跳过。
const MAX_LINE_CHARS: usize = 4096;

/// 文本行解析器种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TextKind {
    Sln,
    Usda,
    Obj,
    Mtl,
}

/// 按行解析文本格式并把线索写入 `collector`。
pub(super) fn parse(
    data: &[u8],
    kind: TextKind,
    collector: &mut Collector,
) -> Result<(), Malformed> {
    let text = decode_utf8_bom(data).ok_or(Malformed)?;
    let mut count = 0usize;
    for raw_line in text.lines() {
        count += 1;
        if count > MAX_LINES {
            collector.truncated = true;
            break;
        }
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.chars().count() > MAX_LINE_CHARS {
            continue;
        }
        match kind {
            TextKind::Sln => parse_sln_line(line, collector),
            TextKind::Usda => parse_usda_line(line, collector),
            TextKind::Obj => parse_obj_line(line, collector),
            TextKind::Mtl => parse_mtl_line(line, collector),
        }
    }
    Ok(())
}

/// SLN：以 `Project(` 开头的行按 `"` 分割，第 6 个字段（索引 5）为工程路径 → 项目依赖。
fn parse_sln_line(line: &str, collector: &mut Collector) {
    if !line.starts_with("Project(") {
        return;
    }
    if let Some(path) = line.split('"').nth(5) {
        collector.add(path, "项目依赖", "Visual Studio · Project", "", "");
    }
}

/// USDA：按 `@` 分割，取成对的片段（索引 1、3、…，必须有闭合的 `@`）作为资源路径 → 贴图或资源。
fn parse_usda_line(line: &str, collector: &mut Collector) {
    let mut parts = line.split('@');
    let _ = parts.next();
    while let Some(value) = parts.next() {
        // 只有后面还有一个 `@` 才算成对片段。
        if parts.next().is_none() {
            break;
        }
        collector.add(value, "贴图或资源", "USD · asset", "", "");
    }
}

/// 把一行拆成“首个空白前的属性名”与“其后的 trim 后的值”；没有空白或属性名为空时返回 `None`。
fn split_property(line: &str) -> Option<(&str, &str)> {
    let pos = line.find([' ', '\t'])?;
    if pos == 0 {
        return None;
    }
    let property = line.get(..pos)?;
    let value = line.get(pos + 1..)?.trim();
    Some((property, value))
}

/// OBJ：`mtllib` 行的值为材质库 → 材质库，字段 `OBJ · mtllib`。
fn parse_obj_line(line: &str, collector: &mut Collector) {
    let Some((property, value)) = split_property(line) else {
        return;
    };
    if property == "mtllib" {
        collector.add(value, "材质库", "OBJ · mtllib", "", "");
    }
}

/// MTL：任意行的值以 `-` 开头时标记 `incomplete`；值不以 `-` 开头且属性为
/// map_Kd/map_Ka/map_Ks/map_d/map_Bump/bump/norm/disp/map_Ke 时 → 贴图，字段 `MTL · <属性>`。
fn parse_mtl_line(line: &str, collector: &mut Collector) {
    let Some((property, value)) = split_property(line) else {
        return;
    };
    if value.starts_with('-') {
        collector.incomplete = true;
        return;
    }
    if matches!(
        property,
        "map_Kd" | "map_Ka" | "map_Ks" | "map_d" | "map_Bump" | "bump" | "norm" | "disp" | "map_Ke"
    ) {
        collector.add(value, "贴图", &format!("MTL · {property}"), "", "");
    }
}
