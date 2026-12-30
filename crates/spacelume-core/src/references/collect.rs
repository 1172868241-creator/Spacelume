//! 引用线索收集与本地路径规范化。
//!
//! 解析器只把结构化字段交给 [`Collector`]；这里负责：
//! - 把各种原始写法（相对路径、`file:` URI、百分号编码、`$(ProjectDir)` 前缀）解析为规范盘符路径；
//! - 拒绝远程地址、UNC、控制字符、通配符等不安全值；
//! - 按组合键去重、限制引用/工具数量，并标记不完整与截断状态。
//!
//! 解析出的路径只作为展示线索返回，不用于任何打开、读取或写操作。

use std::collections::HashSet;

use crate::model::ci::{contains_ci, starts_with_ci};
use crate::model::paths;

use super::{MAX_REFERENCES, MAX_TOOL_CHARS, MAX_TOOLS, ReferenceHint, ReferenceReport};

/// 解析值（trim、去首尾引号后）的长度上限，按字符计。
const MAX_PATH_CHARS: usize = 1500;
/// 文档标识/实例标识的长度范围，按字符计。
const IDENTIFIER_MIN_CHARS: usize = 8;
const IDENTIFIER_MAX_CHARS: usize = 192;
/// 只移除这一种 MSBuild 目录宏前缀；其余 `$(...)` 一律视为无效路径。
const PROJECT_DIR_PREFIX: &str = "$(ProjectDir)";

/// 文档损坏、结构不符合格式，或超出事件/深度/字节限制。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Malformed;

/// 去 UTF-8 BOM 后按 UTF-8 严格解码；无效字节返回 `None`。
pub(super) fn decode_utf8_bom(data: &[u8]) -> Option<&str> {
    let body = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
    std::str::from_utf8(body).ok()
}

/// 一次解析的收集状态。
pub(super) struct Collector {
    format: String,
    /// 相对路径的基准目录（源文件父目录，可被 MLT 的 `root` 属性替换）。
    pub(super) basis: String,
    source: String,
    pub(super) tools: Vec<String>,
    pub(super) references: Vec<ReferenceHint>,
    unique: HashSet<String>,
    pub(super) incomplete: bool,
    pub(super) truncated: bool,
}

impl Collector {
    /// `source` 为已通过安全校验的规范盘符路径（只用来确定相对路径基准与“指向自身”判断）。
    pub(super) fn new(label: &str, source: &str) -> Self {
        let basis = paths::directory_name(source).unwrap_or("").to_string();
        Self {
            format: label.to_string(),
            basis,
            source: source.to_string(),
            tools: Vec::new(),
            references: Vec::new(),
            unique: HashSet::new(),
            incomplete: false,
            truncated: false,
        }
    }

    /// 生成成功解析的报告（`note` 为空）。
    pub(super) fn report(self) -> ReferenceReport {
        ReferenceReport {
            format: self.format,
            note: String::new(),
            incomplete: self.incomplete,
            truncated: self.truncated,
            tools: self.tools,
            references: self.references,
        }
    }

    /// 添加一条引用线索。
    ///
    /// `raw` 是原值（路径或 `file:` URI），`document`/`instance` 是轨道上的文档/实例标识。
    /// 三项都无法形成有效线索时不加入；来源无法解析且不是 `data:` 内嵌数据时标记
    /// `incomplete`。解析结果与源文件相同时跳过并标记 `incomplete`，避免自引用。
    /// 达到 384 条后不再添加并标记 `truncated`。
    pub(super) fn add(
        &mut self,
        raw: &str,
        reference_type: &str,
        field: &str,
        document: &str,
        instance: &str,
    ) {
        if self.references.len() >= MAX_REFERENCES {
            self.truncated = true;
            return;
        }
        let target = local_path(&self.basis, raw);
        let document = identifier(document);
        let instance = identifier(instance);
        if target.is_empty() && document.is_empty() && instance.is_empty() {
            if !raw.is_empty() && !starts_with_ci(raw, "data:") {
                self.incomplete = true;
            }
            return;
        }
        if paths::same(&target, &self.source) {
            self.incomplete = true;
            return;
        }
        let key = format!("{target}|{document}|{instance}|{reference_type}").to_lowercase();
        if !self.unique.insert(key) {
            return;
        }
        self.references.push(ReferenceHint {
            path: target,
            document,
            instance,
            reference_type: reference_type.to_string(),
            field: field.to_string(),
            absolute: is_absolute_original(raw),
        });
    }

    /// 记录工具名：非空、1..=120 字符、无控制字符/反斜杠/`://`，最多 12 项，ASCII 大小写不敏感去重。
    pub(super) fn tool(&mut self, text: &str) {
        let length = text.chars().count();
        if length == 0
            || length > MAX_TOOL_CHARS
            || text.chars().any(char::is_control)
            || text.contains('\\')
            || text.contains("://")
            || self.tools.len() >= MAX_TOOLS
        {
            return;
        }
        if self
            .tools
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(text))
        {
            return;
        }
        self.tools.push(text.to_string());
    }
}

/// 原值本身是否表现为绝对位置：盘符绝对路径（先把 `/` 视为 `\`）、`file:` URI，或含 `%3a`。
///
/// 只看原值、不做 trim；字段是展示提示，不参与路径解析。
fn is_absolute_original(raw: &str) -> bool {
    let slashes = raw.replace('/', "\\");
    paths::is_drive_path(&slashes) || starts_with_ci(raw, "file:") || contains_ci(raw, "%3a")
}

/// 文档标识/实例标识：trim 后 8..=192 字符，且只含字母数字（`char::is_alphanumeric`）与 `.:-_{}`。
///
/// 不满足时返回空串，表示该标识不可用。
pub(super) fn identifier(value: &str) -> String {
    let value = value.trim();
    let length = value.chars().count();
    if !(IDENTIFIER_MIN_CHARS..=IDENTIFIER_MAX_CHARS).contains(&length) {
        return String::new();
    }
    if value
        .chars()
        .any(|c| !(c.is_alphanumeric() || matches!(c, '.' | ':' | '-' | '_' | '{' | '}')))
    {
        return String::new();
    }
    value.to_string()
}

/// 百分号解码：按 UTF-8 严格校验结果字节，非法编码或无效 UTF-8 返回 `None`。
///
/// 不完整的 `%` 序列（后面不是两位十六进制）保留为字面 `%`。
fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(high), Some(low)) = (
                bytes.get(i + 1).copied().and_then(hex_value),
                bytes.get(i + 2).copied().and_then(hex_value),
            )
        {
            out.push((high << 4) | low);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// 把一条引用原值解析为规范盘符路径；无效或无法解析时返回空串。
///
/// 规则：
/// - trim 后去首尾引号；空、超过 1500 字符、含控制字符、以 `\\`/`//` 开头、`data:` 开头立即拒绝；
/// - `file:` 与 `%XX` 做百分号解码；`file://` 只接受空主机或 `localhost`，不允许 query/fragment；
/// - 其他任何 `scheme://` 都拒绝；
/// - `/` 统一为 `\`，移除开头的 `$(ProjectDir)` 宏（大小写不敏感）；
/// - 移除后仍以 `\` 开头、含 `*?|"`、`$(`、`${`、控制字符，或是非盘符路径却含 `:` → 拒绝；
/// - 相对路径拼到 `parent`（必须是规范盘符目录）后交给 [`paths::normalize`]；
/// - 最终必须是长度大于 3 的规范盘符路径。
pub(super) fn local_path(parent: &str, raw: &str) -> String {
    if !paths::is_drive_path(parent) {
        return String::new();
    }
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty()
        || trimmed.chars().count() > MAX_PATH_CHARS
        || trimmed.chars().any(char::is_control)
        || trimmed.starts_with("\\\\")
        || trimmed.starts_with("//")
        || starts_with_ci(trimmed, "data:")
    {
        return String::new();
    }

    let mut value = trimmed.to_string();
    if starts_with_ci(&value, "file:") {
        if starts_with_ci(&value, "file://") {
            let Some(rest) = value.get("file://".len()..) else {
                return String::new();
            };
            if rest.contains('?') || rest.contains('#') {
                return String::new();
            }
            let Some(split) = rest.find(['/', '\\']) else {
                return String::new();
            };
            let authority = &rest[..split];
            if !authority.is_empty() && !authority.eq_ignore_ascii_case("localhost") {
                return String::new();
            }
            let Some(decoded) = percent_decode(&rest[split..]) else {
                return String::new();
            };
            let mut path = decoded.replace('/', "\\");
            if let Some(stripped) = path.strip_prefix('\\')
                && paths::is_drive_path(stripped)
            {
                path = stripped.to_string();
            }
            value = path;
        } else {
            let Some(rest) = value.get("file:".len()..) else {
                return String::new();
            };
            let Some(decoded) = percent_decode(rest) else {
                return String::new();
            };
            value = decoded;
        }
    } else if value.contains("://") {
        return String::new();
    } else if value.contains('%') {
        let Some(decoded) = percent_decode(&value) else {
            return String::new();
        };
        value = decoded;
    }

    let mut value = value.replace('/', "\\");
    if value
        .get(..PROJECT_DIR_PREFIX.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(PROJECT_DIR_PREFIX))
    {
        value = value[PROJECT_DIR_PREFIX.len()..].to_string();
    }
    if value.is_empty()
        || value.starts_with('\\')
        || value.chars().any(char::is_control)
        || value.contains("$(")
        || value.contains("${")
        || value.contains('*')
        || value.contains('?')
        || value.contains('|')
        || value.contains('"')
    {
        return String::new();
    }
    if !paths::is_drive_path(&value) && value.contains(':') {
        return String::new();
    }
    let combined = if paths::is_drive_path(&value) {
        value
    } else {
        paths::combine(parent, &value)
    };
    let normalized = paths::normalize(&combined);
    if normalized.len() > 3 {
        normalized
    } else {
        String::new()
    }
}
