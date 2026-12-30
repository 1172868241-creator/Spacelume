//! JSON 引用解析：glTF 2.0、OpenTimelineIO、`.code-workspace` 与 `package.json`。
//!
//! 输入必须是 UTF-8（容忍并去掉 UTF-8 BOM），根必须是对象，容器嵌套最多 36 层；
//! 其余情况一律视为损坏报告。`package.json` 只关心本地 `file:` 依赖。

use serde_json::{Map, Value};

use super::collect::{Collector, Malformed, decode_utf8_bom};

/// JSON 容器嵌套层数上限（根容器算第 1 层）。
pub(super) const MAX_JSON_DEPTH: usize = 36;

/// JSON 解析器种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum JsonKind {
    Gltf,
    Otio,
    CodeWorkspace,
    PackageJson,
}

/// 解析 JSON 文档并把线索写入 `collector`。
pub(super) fn parse(
    data: &[u8],
    kind: JsonKind,
    collector: &mut Collector,
) -> Result<(), Malformed> {
    let text = decode_utf8_bom(data).ok_or(Malformed)?;
    let value: Value = serde_json::from_str(text).map_err(|_| Malformed)?;
    let root = value.as_object().ok_or(Malformed)?;
    if !depth_ok(&value, 1) {
        return Err(Malformed);
    }
    match kind {
        JsonKind::Gltf => parse_gltf(root, collector)?,
        JsonKind::CodeWorkspace => parse_code_workspace(root, collector),
        JsonKind::PackageJson => parse_package_json(root, collector),
        JsonKind::Otio => walk_otio(&value, collector),
    }
    Ok(())
}

/// 容器嵌套是否不超过上限（标量不增加层数）。
fn depth_ok(value: &Value, depth: usize) -> bool {
    match value {
        Value::Array(items) => {
            depth <= MAX_JSON_DEPTH && items.iter().all(|item| depth_ok(item, depth + 1))
        }
        Value::Object(map) => {
            depth <= MAX_JSON_DEPTH && map.values().all(|item| depth_ok(item, depth + 1))
        }
        _ => true,
    }
}

/// 对象中指定键的字符串值；缺失或不是字符串时为空串。
fn string_field<'a>(map: &'a Map<String, Value>, key: &str) -> &'a str {
    map.get(key).and_then(Value::as_str).unwrap_or("")
}

/// 对象中指定键的数组里的对象元素；缺失、不是数组或元素不是对象时跳过。
fn rows<'a>(
    root: &'a Map<String, Value>,
    key: &'a str,
) -> impl Iterator<Item = &'a Map<String, Value>> {
    root.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
}

/// glTF：要求 `asset.version == "2.0"`，否则返回错误（按损坏/不支持的版本报告）。
///
/// 存在 `extensionsRequired`/`extensionsUsed`/`extensions`/`extras` 任一键时标记 `incomplete`。
/// `images[].uri` → 贴图（字段 `glTF · images.uri`）；`buffers[].uri` → 模型数据
/// （字段 `glTF · buffers.uri`）。`data:` 内嵌数据由统一路径校验拒绝且不标记 `incomplete`。
fn parse_gltf(root: &Map<String, Value>, collector: &mut Collector) -> Result<(), Malformed> {
    let asset = root
        .get("asset")
        .and_then(Value::as_object)
        .ok_or(Malformed)?;
    if string_field(asset, "version") != "2.0" {
        return Err(Malformed);
    }
    if [
        "extensionsRequired",
        "extensionsUsed",
        "extensions",
        "extras",
    ]
    .iter()
    .any(|key| root.contains_key(*key))
    {
        collector.incomplete = true;
    }
    for image in rows(root, "images") {
        collector.add(
            string_field(image, "uri"),
            "贴图",
            "glTF · images.uri",
            "",
            "",
        );
    }
    for buffer in rows(root, "buffers") {
        collector.add(
            string_field(buffer, "uri"),
            "模型数据",
            "glTF · buffers.uri",
            "",
            "",
        );
    }
    Ok(())
}

/// `.code-workspace`：`folders[].path`（字符串）→ 项目依赖，字段 `工作区 · folders.path`。
fn parse_code_workspace(root: &Map<String, Value>, collector: &mut Collector) {
    for folder in rows(root, "folders") {
        collector.add(
            string_field(folder, "path"),
            "项目依赖",
            "工作区 · folders.path",
            "",
            "",
        );
    }
}

/// `package.json`：只处理 dependencies/devDependencies/optionalDependencies 中字符串值以 `file:`
/// 开头（ASCII 大小写不敏感）的依赖 → 项目依赖，字段 `package.json · <段名> · file`；
/// 其他版本范围、git 或 http 依赖忽略。
fn parse_package_json(root: &Map<String, Value>, collector: &mut Collector) {
    for section in ["dependencies", "devDependencies", "optionalDependencies"] {
        let Some(deps) = root.get(section).and_then(Value::as_object) else {
            continue;
        };
        let field = format!("package.json · {section} · file");
        for value in deps.values() {
            let Some(spec) = value.as_str() else {
                continue;
            };
            let is_file = spec
                .get(.."file:".len())
                .is_some_and(|head| head.eq_ignore_ascii_case("file:"));
            if is_file {
                collector.add(spec, "项目依赖", &field, "", "");
            }
        }
    }
}

/// OpenTimelineIO：递归遍历整个 JSON（对象与数组），任意对象 `OTIO_SCHEMA` 为以
/// `ExternalReference.` 开头的字符串时，把 `target_url` 作为工程引用，字段
/// `OpenTimelineIO · ExternalReference.target_url`。
fn walk_otio(value: &Value, collector: &mut Collector) {
    match value {
        Value::Array(items) => {
            for item in items {
                walk_otio(item, collector);
            }
        }
        Value::Object(map) => {
            if map
                .get("OTIO_SCHEMA")
                .and_then(Value::as_str)
                .is_some_and(|schema| schema.starts_with("ExternalReference."))
            {
                collector.add(
                    string_field(map, "target_url"),
                    "工程引用",
                    "OpenTimelineIO · ExternalReference.target_url",
                    "",
                    "",
                );
            }
            for child in map.values() {
                walk_otio(child, collector);
            }
        }
        _ => {}
    }
}
