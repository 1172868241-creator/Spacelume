//! XML 引用解析：XMP、FCPXML、Kdenlive/MLT、SLNX 与 MSBuild 工程文件。
//!
//! 统一用 `quick-xml` 事件流构建受限的小型节点树（字节数、事件数、嵌套深度、元素深度都有上限），
//! 再按各格式的规则提取引用线索。遇到 DTD、未定义实体、结构损坏或超限都返回错误，由调用方
//! 转换为带提示的报告。这里从不解析外部实体、不访问外部资源。

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::model::ci::contains_ci;

use super::DOCUMENT_LIMIT;
use super::collect::{Collector, Malformed, decode_utf8_bom, identifier, local_path};

/// XML 事件总数上限（含文本、实体引用、注释等所有事件）。
pub(super) const MAX_XML_EVENTS: usize = 200_000;
/// 元素嵌套层数上限（根元素算第 1 层）。
pub(super) const MAX_XML_DEPTH: usize = 64;

/// XML 解析器种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum XmlKind {
    Xmp,
    Fcpxml,
    Kdenlive,
    Mlt,
    Slnx,
    MsBuild,
}

/// 按格式解析 XML 文档；成功把线索写入 `collector`，结构损坏或超限返回错误。
pub(super) fn parse(
    data: &[u8],
    kind: XmlKind,
    collector: &mut Collector,
) -> Result<(), Malformed> {
    if data.len() as u64 > DOCUMENT_LIMIT {
        return Err(Malformed);
    }
    let text = decode_utf8_bom(data).ok_or(Malformed)?;
    let root = build_dom(text)?;
    match kind {
        XmlKind::Xmp => {
            parse_xmp(&root, collector);
            Ok(())
        }
        XmlKind::Fcpxml => parse_fcpxml(&root, collector),
        XmlKind::Kdenlive | XmlKind::Mlt => parse_mlt(&root, collector),
        XmlKind::Slnx => parse_slnx(&root, collector),
        XmlKind::MsBuild => parse_msbuild(&root, collector),
    }
}

/// 解析后的元素节点（只保留本地名、解码后的属性、子元素与直接文本）。
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
    text: String,
}

impl Node {
    /// 按本地名取第一个属性值（精确匹配）。
    fn attr(&self, local: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == local)
            .map(|(_, value)| value.as_str())
    }

    /// 按本地名取第一个属性值；精确匹配不到时退回 ASCII 大小写不敏感匹配。
    fn attr_ci(&self, local: &str) -> Option<&str> {
        self.attr(local).or_else(|| {
            self.attrs
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(local))
                .map(|(_, value)| value.as_str())
        })
    }

    /// 按本地名取第一个直接子元素（精确匹配）。
    fn child(&self, local: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name == local)
    }

    /// 按本地名取第一个直接子元素；精确匹配不到时退回 ASCII 大小写不敏感匹配。
    fn child_ci(&self, local: &str) -> Option<&Node> {
        self.child(local).or_else(|| {
            self.children
                .iter()
                .find(|child| child.name.eq_ignore_ascii_case(local))
        })
    }

    /// 该元素的全部文本内容（直接文本加所有后代文本，按文档顺序拼接）。
    fn text_content(&self) -> String {
        let mut out = String::new();
        self.push_text(&mut out);
        out
    }

    fn push_text(&self, out: &mut String) {
        out.push_str(&self.text);
        for child in &self.children {
            child.push_text(out);
        }
    }
}

/// 构建节点树时的中间态。
struct Builder {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
    text: String,
}

impl Builder {
    fn finish(self) -> Node {
        Node {
            name: self.name,
            attrs: self.attrs,
            children: self.children,
            text: self.text,
        }
    }
}

/// 用事件流构建受限节点树。
///
/// 拒绝：DTD、未定义或非法实体引用、多个根元素、无根元素、未闭合/错配标签、
/// 超过 64 层嵌套、超过 200 000 个事件、根外非空白文本。
fn build_dom(text: &str) -> Result<Node, Malformed> {
    let mut reader = Reader::from_str(text);
    let mut stack: Vec<Builder> = Vec::new();
    let mut root: Option<Node> = None;
    let mut events = 0usize;
    loop {
        events += 1;
        if events > MAX_XML_EVENTS {
            return Err(Malformed);
        }
        let event = reader.read_event().map_err(|_| Malformed)?;
        match event {
            Event::Start(e) => {
                if stack.len() + 1 > MAX_XML_DEPTH {
                    return Err(Malformed);
                }
                let (name, attrs) = element_head(&e)?;
                stack.push(Builder {
                    name,
                    attrs,
                    children: Vec::new(),
                    text: String::new(),
                });
            }
            Event::Empty(e) => {
                if stack.len() + 1 > MAX_XML_DEPTH {
                    return Err(Malformed);
                }
                let (name, attrs) = element_head(&e)?;
                let node = Node {
                    name,
                    attrs,
                    children: Vec::new(),
                    text: String::new(),
                };
                attach(&mut stack, &mut root, node)?;
            }
            Event::End(e) => {
                let Some(builder) = stack.pop() else {
                    return Err(Malformed);
                };
                if builder.name != e.name().local_name().into_inner() {
                    return Err(Malformed);
                }
                attach(&mut stack, &mut root, builder.finish())?;
            }
            Event::Text(t) => {
                let content = t.xml10_content();
                let decoded = quick_xml::escape::unescape(&content).map_err(|_| Malformed)?;
                push_text(&mut stack, root.as_ref(), &decoded)?;
            }
            Event::CData(c) => {
                let content: &str = &c;
                push_text(&mut stack, root.as_ref(), content)?;
            }
            Event::GeneralRef(r) => {
                let name = r.into_inner();
                let raw = format!("&{};", &*name);
                let decoded = quick_xml::escape::unescape(&raw).map_err(|_| Malformed)?;
                push_text(&mut stack, root.as_ref(), &decoded)?;
            }
            Event::DocType(_) => return Err(Malformed),
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) => {}
            Event::Eof => break,
        }
    }
    if !stack.is_empty() {
        return Err(Malformed);
    }
    root.ok_or(Malformed)
}

/// 提取开始/空元素的本地名与解码后的属性列表。
fn element_head(e: &BytesStart<'_>) -> Result<(String, Vec<(String, String)>), Malformed> {
    let name = e.name().local_name().into_inner().to_string();
    let mut attrs = Vec::new();
    for attr in e.attributes() {
        let attr = attr.map_err(|_| Malformed)?;
        let key = attr.key.local_name().into_inner().to_string();
        let value = quick_xml::escape::unescape(&attr.value)
            .map_err(|_| Malformed)?
            .into_owned();
        attrs.push((key, value));
    }
    Ok((name, attrs))
}

/// 把一个完成的节点挂到当前父元素，或作为唯一的根元素。
fn attach(stack: &mut [Builder], root: &mut Option<Node>, node: Node) -> Result<(), Malformed> {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
        Ok(())
    } else if root.is_some() {
        Err(Malformed)
    } else {
        *root = Some(node);
        Ok(())
    }
}

/// 追加文本内容：元素内直接追加，根外只允许空白。
fn push_text(stack: &mut [Builder], root: Option<&Node>, text: &str) -> Result<(), Malformed> {
    if let Some(current) = stack.last_mut() {
        current.text.push_str(text);
        Ok(())
    } else if text.trim().is_empty() && root.is_none() {
        Ok(())
    } else {
        Err(Malformed)
    }
}

/// 先序遍历 `node` 的全部后代（不含自身）。
fn walk_descendants<'a>(node: &'a Node, visit: &mut impl FnMut(&'a Node)) {
    for child in &node.children {
        visit(child);
        walk_descendants(child, visit);
    }
}

/// 先序遍历后代并传入父节点（根的直接子元素的父节点是 `node`）。
fn walk_with_parent<'a>(node: &'a Node, visit: &mut impl FnMut(&'a Node, &'a Node)) {
    for child in &node.children {
        visit(child, node);
        walk_with_parent(child, visit);
    }
}

/// 先序遍历 `node` 后代中本地名等于 `local` 的元素。
fn for_each_named<'a>(node: &'a Node, local: &str, visit: &mut impl FnMut(&'a Node)) {
    for child in &node.children {
        if child.name == local {
            visit(child);
        }
        for_each_named(child, local, visit);
    }
}

/// 文档顺序第一个本地名等于 `local` 的元素（含 `node` 自身）。
fn find_first<'a>(node: &'a Node, local: &str) -> Option<&'a Node> {
    if node.name == local {
        return Some(node);
    }
    for child in &node.children {
        if let Some(found) = find_first(child, local) {
            return Some(found);
        }
    }
    None
}

/// 取 XMP 字符串字段：优先用属性值，否则取同名直接子元素的全文本；结果去掉首尾空白。
fn field(node: &Node, local: &str) -> String {
    if let Some(value) = node.attr_ci(local) {
        return value.trim().to_string();
    }
    node.child_ci(local)
        .map(|child| child.text_content().trim().to_string())
        .unwrap_or_default()
}

/// 解析 XMP：从文档第一个 `RDF` 元素（含根自身）的直接 `Description` 子元素提取线索。
///
/// 每个 Description（sheet）支持：
/// - `DocumentID`/`InstanceID` 作为内部文档元数据（DTO 不输出）；
/// - `OriginalDocumentID`：有效且与当前文档标识不同（ASCII 大小写不敏感）时生成一条
///   path 为空、document 为原标识、类型为“版本来源”的线索；
/// - `CreatorTool` 与 History 中 action 属于 saved/created/converted/derived/edited 的
///   `softwareAgent` → 工具名；
/// - `DerivedFrom`（版本来源）与 `Ingredients` 下后代 `li`（共同素材）的
///   filePath/documentID/instanceID；Resource 优先取直接子元素 `Description` 作为取值节点，
///   否则用节点自身。属性与子元素两种写法都支持。
///
/// 元素与属性按本地名匹配，因此不依赖具体命名空间前缀。
fn parse_xmp(root: &Node, collector: &mut Collector) {
    let Some(rdf) = find_first(root, "RDF") else {
        return;
    };
    let mut document_id = String::new();
    for sheet in rdf
        .children
        .iter()
        .filter(|child| child.name == "Description")
    {
        if document_id.is_empty() {
            document_id = identifier(&field(sheet, "DocumentID"));
        }
        let origin = identifier(&field(sheet, "OriginalDocumentID"));
        if !origin.is_empty() && !origin.eq_ignore_ascii_case(&document_id) {
            collector.add("", "版本来源", "XMP · OriginalDocumentID", &origin, "");
        }
        collector.tool(&field(sheet, "CreatorTool"));
        for derived in sheet
            .children
            .iter()
            .filter(|child| child.name == "DerivedFrom")
        {
            add_resource(derived, "版本来源", "DerivedFrom", collector);
        }
        for ingredients in sheet
            .children
            .iter()
            .filter(|child| child.name == "Ingredients")
        {
            for_each_named(ingredients, "li", &mut |item| {
                add_resource(item, "共同素材", "Ingredients", collector);
            });
        }
        for history in sheet
            .children
            .iter()
            .filter(|child| child.name == "History")
        {
            for_each_named(history, "li", &mut |item| {
                let action = field(item, "action");
                if matches!(
                    action.as_str(),
                    "saved" | "created" | "converted" | "derived" | "edited"
                ) {
                    collector.tool(&field(item, "softwareAgent"));
                }
            });
        }
    }
}

/// 处理一条资源记录（DerivedFrom、Ingredients 中的 `li`）：
/// 取值节点优先为直接子元素 `Description`，否则为节点自身；从 filePath/documentID/instanceID
/// 取字段并添加线索。
fn add_resource(node: &Node, reference_type: &str, key: &str, collector: &mut Collector) {
    let value = node.child_ci("Description").unwrap_or(node);
    let file_path = field(value, "filePath");
    let document = field(value, "documentID");
    let instance = field(value, "instanceID");
    collector.add(
        &file_path,
        reference_type,
        &format!("XMP · {key}"),
        &document,
        &instance,
    );
}

/// FCPXML：根必须是 `fcpxml`；所有后代 `asset`/`media-rep` 的 `src` 属性为引用。
/// `kind` 含 `proxy`（ASCII 大小写不敏感）时类型为“代理媒体”，否则“工程引用”。
fn parse_fcpxml(root: &Node, collector: &mut Collector) -> Result<(), Malformed> {
    if root.name != "fcpxml" {
        return Err(Malformed);
    }
    walk_descendants(root, &mut |node| {
        if node.name != "asset" && node.name != "media-rep" {
            return;
        }
        let Some(src) = node.attr("src") else {
            return;
        };
        if src.is_empty() {
            return;
        }
        let reference_type = if node
            .attr("kind")
            .is_some_and(|kind| contains_ci(kind, "proxy"))
        {
            "代理媒体"
        } else {
            "工程引用"
        };
        collector.add(
            src,
            reference_type,
            &format!("FCPXML · {}.src", node.name),
            "",
            "",
        );
    });
    Ok(())
}

/// Kdenlive/MLT：根必须是 `mlt`。
///
/// 根元素的 `root` 属性先按源文件父目录解析为新的相对路径基准（解析失败保持原基准）。
/// `producer`/`chain` 直接子元素 `property` 的 `name` 为 resource、kdenlive:originalurl、
/// kdenlive:proxy、warp_resource 时，其文本内容作为引用；`kdenlive:proxy` 类型为“代理媒体”，
/// 其余为“工程引用”。
fn parse_mlt(root: &Node, collector: &mut Collector) -> Result<(), Malformed> {
    if root.name != "mlt" {
        return Err(Malformed);
    }
    if let Some(root_value) = root.attr("root") {
        let named = local_path(&collector.basis, root_value);
        if !named.is_empty() {
            collector.basis = named;
        }
    }
    walk_with_parent(root, &mut |node, parent| {
        if node.name != "property" {
            return;
        }
        if parent.name != "producer" && parent.name != "chain" {
            return;
        }
        let Some(name) = node.attr("name") else {
            return;
        };
        if !matches!(
            name,
            "resource" | "kdenlive:originalurl" | "kdenlive:proxy" | "warp_resource"
        ) {
            return;
        }
        let reference_type = if name.ends_with(":proxy") {
            "代理媒体"
        } else {
            "工程引用"
        };
        let value = node.text_content();
        collector.add(&value, reference_type, &format!("MLT · {name}"), "", "");
    });
    Ok(())
}

/// SLNX：根必须是 `Solution`；所有后代 `Project` 的 `Path` 属性为“项目依赖”。
fn parse_slnx(root: &Node, collector: &mut Collector) -> Result<(), Malformed> {
    if root.name != "Solution" {
        return Err(Malformed);
    }
    walk_descendants(root, &mut |node| {
        if node.name == "Project" {
            collector.add(
                node.attr("Path").unwrap_or(""),
                "项目依赖",
                "SLNX · Project.Path",
                "",
                "",
            );
        }
    });
    Ok(())
}

/// MSBuild 工程文件（CSPROJ/VCPROJ/VCXPROJ/VBPROJ/FSPROJ）：根必须是 `Project`。
///
/// - 后代 `HintPath` 元素的文本内容 → “项目依赖”，字段 `MSBuild · HintPath`；
/// - 后代 ProjectReference/Content/Compile/None/EmbeddedResource/Resource/Page/ClCompile/
///   ClInclude 的 `Include` 属性按 `;` 拆成多个路径：ProjectReference 为“项目依赖”，
///   其余为“工程引用”，字段 `MSBuild · <元素>.Include`。
fn parse_msbuild(root: &Node, collector: &mut Collector) -> Result<(), Malformed> {
    if root.name != "Project" {
        return Err(Malformed);
    }
    const INCLUDE_ITEMS: [&str; 9] = [
        "ProjectReference",
        "Content",
        "Compile",
        "None",
        "EmbeddedResource",
        "Resource",
        "Page",
        "ClCompile",
        "ClInclude",
    ];
    walk_descendants(root, &mut |node| {
        if node.name == "HintPath" {
            collector.add(
                &node.text_content(),
                "项目依赖",
                "MSBuild · HintPath",
                "",
                "",
            );
        }
        if INCLUDE_ITEMS.contains(&node.name.as_str()) {
            let reference_type = if node.name == "ProjectReference" {
                "项目依赖"
            } else {
                "工程引用"
            };
            let include = node.attr("Include").unwrap_or("");
            let field = format!("MSBuild · {}.Include", node.name);
            for part in include.split(';') {
                collector.add(part, reference_type, &field, "", "");
            }
        }
    });
    Ok(())
}
