//! 本机引用文档解析（只读、按需、有界）。
//!
//! 按路径解析单个本机文件中的**结构化引用字段**，返回格式标签、提示、是否不完整/被截断、
//! 创建/编辑工具名与引用线索。不执行脚本、不调用工程程序、不联网、不按引用自动打开或修改
//! 任何文件，也不落盘缓存。
//!
//! 支持范围：
//! - XMP：独立 `.xmp` 与 JPEG/PNG 内嵌 XMP；
//! - XML：FCPXML、Kdenlive/MLT、SLNX、csproj/vbproj/fsproj/vcproj/vcxproj；
//! - JSON：glTF 2.0、OpenTimelineIO、`.code-workspace`、`package.json`（仅 `file:` 本地依赖）；
//! - 文本行：OBJ、MTL、USDA、SLN。
//!
//! 读取一律通过 [`crate::win::thumbnail_io::open_verified`]（拒绝相对路径、ADS、重解析点与
//! 离线云占位并核对最终路径）。文档类文件必须为 `1..=2 MiB` 并整份读取；图片只读取前
//! 384 KiB 前缀解析内嵌 XMP，不因图片本身较大而拒绝。不支持的扩展名、读取失败或超限返回
//! `None`；格式损坏返回带提示的报告；无引用的正常文件返回空引用报告。
//!
//! 所有解析器都有字节数、事件数、嵌套深度、行数、引用条数与工具条数上限；
//! 解析中不会 panic，也不会把解析出的路径用于任何打开/写操作。

use serde::{Deserialize, Serialize};

use crate::model::paths;
use crate::win::thumbnail_io;

mod collect;
mod embedded;
mod json;
mod text;
mod xml;

#[cfg(test)]
mod tests;

/// 文档类文件的大小上限（字节，含）：超过直接返回 `None`。
pub(crate) const DOCUMENT_LIMIT: u64 = 2 * 1024 * 1024;
/// 图片类只读取的前缀长度（字节）：用于查找内嵌 XMP。
pub(crate) const HEADER_LIMIT: u64 = 384 * 1024;
/// 报告里最多保留的引用线索条数；达到后再有线索就标记 `truncated` 并停止添加。
pub(crate) const MAX_REFERENCES: usize = 384;
/// 报告里最多保留的工具名条数。
pub(crate) const MAX_TOOLS: usize = 12;
/// 单个工具名的最大字符数。
pub(crate) const MAX_TOOL_CHARS: usize = 120;

/// 一条引用线索。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct ReferenceHint {
    /// 解析出的本地路径线索（规范盘符路径）；仅当其他标识或原始文本有效时可能为空。
    pub path: String,
    /// 引用的文档标识（轨道上的 documentID）；无效或缺失时为空。
    pub document: String,
    /// 引用的实例标识（轨道上的 instanceID）；无效或缺失时为空。
    pub instance: String,
    /// 线索类型（中文）：工程引用/代理媒体/项目依赖/版本来源/共同素材/贴图/模型数据/材质库/贴图或资源。
    pub reference_type: String,
    /// 来源字段，如 `MSBuild · HintPath`、`XMP · Ingredients`。
    pub field: String,
    /// 原值是否为盘符绝对路径、`file:` URI 或含 `%3a`（编码冒号）。
    pub absolute: bool,
}

/// 一个文件的引用解析报告。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct ReferenceReport {
    /// 人类可读的格式标签，如 `XMP`、`FCPXML`、`CSPROJ`、`JPG · XMP`。
    pub format: String,
    /// 提示信息：为空表示解析正常；否则为“未读到可用的内嵌 XMP”或“文件格式损坏或当前版本不支持”。
    pub note: String,
    /// 存在无法解析的引用、自引用，或文件包含当前版本未覆盖的扩展/结构。
    pub incomplete: bool,
    /// 引用线索或文本行数超过上限，结果不完整。
    pub truncated: bool,
    /// 创建/编辑工具名（最多 12 项，去重）。
    pub tools: Vec<String>,
    /// 引用线索（最多 384 条，去重）。
    pub references: Vec<ReferenceHint>,
}

/// 文件格式标签 + 对应的解析器/读取方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Kind {
    label: &'static str,
    input: Input,
}

/// 解析器与读取方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Input {
    Xml(xml::XmlKind),
    Json(json::JsonKind),
    Text(text::TextKind),
    Image(embedded::ImageKind),
}

/// 按路径解析本机单个文件的结构化引用。
///
/// - 不支持的扩展名、非本机规范路径、安全校验失败、读取失败、空文档、文档超过 2 MiB → `None`；
/// - 图片（jpg/jpeg/png）只读取 384 KiB 前缀解析内嵌 XMP，未找到时返回带提示的报告而非 `None`；
/// - 支持的文档解析成功（含无引用）返回报告；格式损坏或超出解析限制返回带提示的报告。
pub fn file_references(path: &str) -> Option<ReferenceReport> {
    let kind = classify(path)?;
    let file = thumbnail_io::open_verified(path)?;
    if matches!(kind.input, Input::Image(_)) {
        let data = file.read_prefix(HEADER_LIMIT)?;
        return Some(parse(kind, &data, file.normalized()));
    }
    let size = file.size();
    if !(1..=DOCUMENT_LIMIT).contains(&size) {
        return None;
    }
    let data = file.read_all(DOCUMENT_LIMIT)?;
    if data.is_empty() || data.len() as u64 != size || data.len() as u64 > DOCUMENT_LIMIT {
        return None;
    }
    Some(parse(kind, &data, file.normalized()))
}

/// 判断文件名/扩展名是否属于支持解析的结构化引用类型（纯字符串判断，不访问文件系统）。
///
/// 只做与 [`file_references`] 相同的类型归类：`package.json` 按完整文件名、其余按扩展名
/// （ASCII 大小写不敏感）；是否实际可读、是否损坏仍以调用 [`file_references`] 的结果为准。
pub fn supports_references(path: &str) -> bool {
    classify(path).is_some()
}

/// 受支持引用文档的文件名/扩展名过滤 SQL 片段（与 [`classify`] 的扩展名集合一致）。
///
/// `column` 是文件名列（不带表限定如 `name`，或带别名如 `e.name`）。返回值带外层括号，
/// 内部是一个布尔条件；`package.json` 按完整文件名匹配，其余按扩展名（ASCII 大小写不敏感）。
/// 该片段同时用于反向引用扫描的 WHERE 与部分索引 `by_reference_doc` 的 WHERE：SQLite 只会在
/// 查询条件能推出索引的 WHERE 时使用部分索引，因此改变支持格式时必须继续共用本函数。
pub(crate) fn reference_name_filter(column: &str) -> String {
    format!(
        "({column} = 'package.json' COLLATE NOCASE \
         OR lower({column}) LIKE '%.xmp' OR lower({column}) LIKE '%.fcpxml' OR lower({column}) LIKE '%.kdenlive' \
         OR lower({column}) LIKE '%.mlt' OR lower({column}) LIKE '%.otio' OR lower({column}) LIKE '%.gltf' \
         OR lower({column}) LIKE '%.obj' OR lower({column}) LIKE '%.mtl' OR lower({column}) LIKE '%.usda' \
         OR lower({column}) LIKE '%.csproj' OR lower({column}) LIKE '%.vcproj' OR lower({column}) LIKE '%.vcxproj' \
         OR lower({column}) LIKE '%.vbproj' OR lower({column}) LIKE '%.fsproj' OR lower({column}) LIKE '%.sln' \
         OR lower({column}) LIKE '%.slnx' OR lower({column}) LIKE '%.code-workspace' \
         OR lower({column}) LIKE '%.jpg' OR lower({column}) LIKE '%.jpeg' OR lower({column}) LIKE '%.png')"
    )
}

/// 根据文件名/扩展名判定支持的类型。`package.json` 按完整文件名、ASCII 大小写不敏感匹配；
/// 其余按扩展名、ASCII 大小写不敏感匹配。不支持的返回 `None`。
fn classify(path: &str) -> Option<Kind> {
    use embedded::ImageKind::{Jpeg, Png};
    use json::JsonKind::{CodeWorkspace, Gltf, Otio, PackageJson};
    use text::TextKind::{Mtl, Obj, Sln, Usda};
    use xml::XmlKind::{Fcpxml, Kdenlive, Mlt, MsBuild, Slnx, Xmp};

    let name = paths::file_name(path);
    if name.eq_ignore_ascii_case("package.json") {
        return Some(Kind {
            label: "PACKAGE.JSON",
            input: Input::Json(PackageJson),
        });
    }
    let ext = paths::extension(path).to_ascii_lowercase();
    let (label, input) = match ext.as_str() {
        ".xmp" => ("XMP", Input::Xml(Xmp)),
        ".fcpxml" => ("FCPXML", Input::Xml(Fcpxml)),
        ".kdenlive" => ("KDENLIVE", Input::Xml(Kdenlive)),
        ".mlt" => ("MLT", Input::Xml(Mlt)),
        ".otio" => ("OTIO", Input::Json(Otio)),
        ".gltf" => ("GLTF", Input::Json(Gltf)),
        ".obj" => ("OBJ", Input::Text(Obj)),
        ".mtl" => ("MTL", Input::Text(Mtl)),
        ".usda" => ("USDA", Input::Text(Usda)),
        ".csproj" => ("CSPROJ", Input::Xml(MsBuild)),
        ".vcproj" => ("VCPROJ", Input::Xml(MsBuild)),
        ".vcxproj" => ("VCXPROJ", Input::Xml(MsBuild)),
        ".vbproj" => ("VBPROJ", Input::Xml(MsBuild)),
        ".fsproj" => ("FSPROJ", Input::Xml(MsBuild)),
        ".sln" => ("SLN", Input::Text(Sln)),
        ".slnx" => ("SLNX", Input::Xml(Slnx)),
        ".code-workspace" => ("CODE-WORKSPACE", Input::Json(CodeWorkspace)),
        ".jpg" | ".jpeg" => ("JPG · XMP", Input::Image(Jpeg)),
        ".png" => ("PNG · XMP", Input::Image(Png)),
        _ => return None,
    };
    Some(Kind { label, input })
}

/// 按类型分派解析；损坏/超限时返回提示为“文件格式损坏或当前版本不支持”的空报告。
fn parse(kind: Kind, data: &[u8], source: &str) -> ReferenceReport {
    match kind.input {
        Input::Image(image) => {
            let Some(xmp) = embedded::extract(image, data) else {
                return ReferenceReport {
                    format: kind.label.to_string(),
                    note: "未读到可用的内嵌 XMP".to_string(),
                    ..ReferenceReport::default()
                };
            };
            let mut collector = collect::Collector::new(kind.label, source);
            match xml::parse(xmp, xml::XmlKind::Xmp, &mut collector) {
                Ok(()) => collector.report(),
                Err(_) => damaged_report(kind.label),
            }
        }
        Input::Xml(kind_xml) => {
            let mut collector = collect::Collector::new(kind.label, source);
            finish(
                kind.label,
                xml::parse(data, kind_xml, &mut collector),
                collector,
            )
        }
        Input::Json(kind_json) => {
            let mut collector = collect::Collector::new(kind.label, source);
            finish(
                kind.label,
                json::parse(data, kind_json, &mut collector),
                collector,
            )
        }
        Input::Text(kind_text) => {
            let mut collector = collect::Collector::new(kind.label, source);
            finish(
                kind.label,
                text::parse(data, kind_text, &mut collector),
                collector,
            )
        }
    }
}

/// 解析成功时输出收集到的报告；失败时丢弃部分结果并返回损坏提示报告。
fn finish(
    label: &str,
    result: Result<(), collect::Malformed>,
    collector: collect::Collector,
) -> ReferenceReport {
    match result {
        Ok(()) => collector.report(),
        Err(_) => damaged_report(label),
    }
}

/// 格式损坏或当前版本不支持的统一提示报告。
fn damaged_report(label: &str) -> ReferenceReport {
    ReferenceReport {
        format: label.to_string(),
        note: "文件格式损坏或当前版本不支持".to_string(),
        ..ReferenceReport::default()
    }
}
