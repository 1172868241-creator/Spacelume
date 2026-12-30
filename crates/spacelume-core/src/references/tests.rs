//! 引用解析模块的合成测试：所有输入均为内存构造的字节/字符串或临时目录里的合成文件，
//! 不读取任何真实用户文件。

mod files;
mod images;
mod json;
mod text;
mod xml_formats;
mod xmp;

use super::collect::{Collector, identifier, local_path};
use super::xml::MAX_XML_EVENTS;
use super::{DOCUMENT_LIMIT, ReferenceHint, ReferenceReport, classify, file_references, parse};
use crate::model::paths;
use crate::test_support::TempDir;

const DAMAGED: &str = "文件格式损坏或当前版本不支持";
const NO_XMP: &str = "未读到可用的内嵌 XMP";
const SRC_XMP: &str = r"C:\Proj\work\main.psd.xmp";

/// 通过格式判定 + 解析入口处理内存数据（与 `file_references` 走同一解析路径，只跳过文件读取）。
fn analyze(path: &str, data: &[u8]) -> ReferenceReport {
    let kind = classify(path).expect("测试路径应属于支持的格式");
    parse(kind, data, path)
}

/// 无 document/instance 的简单线索。
fn hint(path: &str, reference_type: &str, field: &str, absolute: bool) -> ReferenceHint {
    ReferenceHint {
        path: path.to_string(),
        document: String::new(),
        instance: String::new(),
        reference_type: reference_type.to_string(),
        field: field.to_string(),
        absolute,
    }
}

// ---------------------------------------------------------------------------
// 路径与标识
// ---------------------------------------------------------------------------

#[test]
fn local_path_resolves_relative_and_project_dir() {
    let parent = r"C:\Proj\Sub";
    assert_eq!(local_path(parent, r"..\img\a.png"), r"C:\Proj\img\a.png");
    assert_eq!(
        local_path(parent, r".\tools\b.bin"),
        r"C:\Proj\Sub\tools\b.bin"
    );
    assert_eq!(
        local_path(parent, "media/clip.mov"),
        r"C:\Proj\Sub\media\clip.mov"
    );
    assert_eq!(
        local_path(parent, r"  $(ProjectDir)assets/tex.png  "),
        r"C:\Proj\Sub\assets\tex.png"
    );
    assert_eq!(
        local_path(parent, r"$(projectdir)..\shared\x.wav"),
        r"C:\Proj\shared\x.wav"
    );
    assert_eq!(
        local_path(parent, r"D:/Rooted/File.txt"),
        r"D:\Rooted\File.txt"
    );
    assert_eq!(
        local_path(parent, r#""C:\Quoted\path.txt""#),
        r"C:\Quoted\path.txt"
    );
    assert_eq!(local_path(r"C:\", r"root.txt"), r"C:\root.txt");
    assert_eq!(local_path(parent, r"C:\Proj\Sub\..\x\y"), r"C:\Proj\x\y");
    // 相对路径向上越出后仍被限制在盘符内
    assert_eq!(local_path(parent, r"..\..\..\..\top.txt"), r"C:\top.txt");
}

#[test]
fn local_path_accepts_file_uri_and_percent_encoding() {
    let parent = r"C:\Proj\Sub";
    assert_eq!(
        local_path(parent, "file:///C:/Media/a%20b.png"),
        r"C:\Media\a b.png"
    );
    assert_eq!(
        local_path(parent, "file://localhost/C:/Media/c.png"),
        r"C:\Media\c.png"
    );
    assert_eq!(
        local_path(parent, "FILE://LOCALHOST/C:/Media/d.png"),
        r"C:\Media\d.png"
    );
    assert_eq!(
        local_path(parent, "file:///D:/Media/%E4%B8%AD%E6%96%87.png"),
        r"D:\Media\中文.png"
    );
    assert_eq!(
        local_path(parent, "%43%3a%5cDir%5Cfile.png"),
        r"C:\Dir\file.png"
    );
    assert_eq!(
        local_path(parent, "file:..%2Fimg%2Fa.png"),
        r"C:\Proj\img\a.png"
    );
    assert_eq!(
        local_path(parent, "file:img/rel.png"),
        r"C:\Proj\Sub\img\rel.png"
    );
    assert_eq!(
        local_path(parent, "dir/my%20file.txt"),
        r"C:\Proj\Sub\dir\my file.txt"
    );
    assert_eq!(
        local_path(parent, "file:///C:/a/b%2Bc%23d.png"),
        r"C:\a\b+c#d.png"
    );
    // 百分号只解码一次，%25 解出的 % 不再参与再次解码
    assert_eq!(local_path(parent, "x%25y.png"), r"C:\Proj\Sub\x%y.png");
    // 不完整的百分号序列保留字面 %
    assert_eq!(
        local_path(parent, "bad%ZZname.png"),
        r"C:\Proj\Sub\bad%ZZname.png"
    );
}

#[test]
fn local_path_rejects_remote_unc_and_unsafe_values() {
    let parent = r"C:\Proj\Sub";
    let bad_values = [
        "",
        "   ",
        "\"\"",
        "https://example.com/a.png",
        "http://example.com/a.png",
        "ftp://host/a",
        "//server/share/a.png",
        r"\\server\share\a.png",
        "data:image/png;base64,AAAA",
        "DATA:text/plain,x",
        "file://server/share/a.png",
        "file://localhost/C:/a.png?x=1",
        "file:///C:/a.png#frag",
        "file://",
        "file:///",
        "C:relative-without-slash",
        "foo:bar",
        r"C:\a*b.png",
        r"C:\a?b.png",
        r"C:\a|b.png",
        r#"C:\a"b.png"#,
        r"C:\$(Foo)\a.png",
        r"C:\${Foo}\a.png",
        "C:\\bad\nname.png",
        "%00.png",
        "%FF%FE.png",
        r"\rooted.png",
        "$(ProjectDir)",
        r"$(ProjectDir)\rooted.png",
        "file:%2F%2Fserver%2Fshare%2Fa.png",
        "file:///C:/decoded%3Fquery.png",
        "file:///C:/decoded%00.png",
    ];
    for bad in bad_values {
        assert_eq!(local_path(parent, bad), "", "应拒绝 {bad:?}");
    }
    // 长度：处理后 1504 字符拒绝，恰好 1500 字符接受
    let long = format!("{}.png", "a".repeat(1500));
    assert_eq!(local_path(parent, &long), "");
    let at_limit = format!("{}.png", "a".repeat(1496));
    assert_eq!(at_limit.chars().count(), 1500);
    assert!(!local_path(parent, &at_limit).is_empty());
    // 基准目录不是盘符路径时，一律不解析（正常调用中基准来自已校验的规范源文件路径）
    assert_eq!(local_path("relative\\dir", "a.png"), "");
    assert_eq!(local_path("relative\\dir", r"C:\Abs\a.png"), "");
}

#[test]
fn identifier_rules_match_contract() {
    assert_eq!(
        identifier("  xmp.did:1234-AB_cd{e}  "),
        "xmp.did:1234-AB_cd{e}"
    );
    assert_eq!(identifier("中文标识中文标识"), "中文标识中文标识");
    assert_eq!(identifier("short7!"), "");
    assert_eq!(identifier("abc def gh"), "");
    assert_eq!(identifier("bad/slash-id"), "");
    assert_eq!(identifier("xmp.did:1234567"), "xmp.did:1234567");
    assert_eq!(identifier(&"a".repeat(7)), "");
    assert_eq!(identifier(&"a".repeat(8)), "aaaaaaaa");
    assert_eq!(identifier(&"a".repeat(192)), "a".repeat(192));
    assert_eq!(identifier(&"a".repeat(193)), "");
    assert_eq!(identifier(""), "");
}

// ---------------------------------------------------------------------------
// 收集器：去重、自引用、不完整标记、上限
// ---------------------------------------------------------------------------

#[test]
fn collector_dedupes_filters_and_tracks_incomplete() {
    let source = r"C:\Proj\work\doc.xmp";
    let mut collector = Collector::new("TEST", source);

    // 相对路径按源文件父目录解析；重复组合键（大小写不敏感）跳过
    collector.add(r"..\img\a.png", "贴图", "F · a", "", "");
    collector.add(r"..\IMG\A.PNG", "贴图", "F · a", "", "");
    // 同路径但类型不同 → 组合键不同，保留
    collector.add(r"..\img\a.png", "工程引用", "F · b", "", "");
    assert_eq!(collector.references.len(), 2);
    assert_eq!(collector.references[0].path, r"C:\Proj\img\a.png");
    assert!(!collector.references[0].absolute);
    assert!(!collector.incomplete);
    assert!(!collector.truncated);

    // 指向源文件自身：不收录并标记 incomplete
    collector.add("doc.xmp", "工程引用", "F · self", "", "");
    assert_eq!(collector.references.len(), 2);
    assert!(collector.incomplete);

    // data: 内嵌数据被拒且不标记 incomplete
    collector.incomplete = false;
    collector.add("data:image/png;base64,AAAA", "贴图", "F · data", "", "");
    assert!(!collector.incomplete);
    assert_eq!(collector.references.len(), 2);

    // 无效且非 data: 的非空原值 → incomplete
    collector.add("https://example.com/x.png", "贴图", "F · web", "", "");
    assert!(collector.incomplete);

    // 空原值且没有标识 → 直接跳过，不标记 incomplete
    collector.incomplete = false;
    collector.add("", "工程引用", "F · empty", "", "");
    assert!(!collector.incomplete);
    // 非空但只有空白的原值同样解析失败，且不是 data: → 标记 incomplete
    collector.add("   ", "工程引用", "F · blank", "bad id", "");
    assert!(collector.incomplete);
    assert_eq!(collector.references.len(), 2);

    // path 为空但 document 有效 → 收录空路径线索
    collector.add(
        "",
        "版本来源",
        "XMP · OriginalDocumentID",
        "xmp.did:ORIGINAL-0001",
        "",
    );
    assert_eq!(collector.references.len(), 3);
    assert_eq!(collector.references[2].path, "");
    assert_eq!(collector.references[2].document, "xmp.did:ORIGINAL-0001");
    assert!(!collector.references[2].absolute);

    // 无效标识和无效路径 → 全部为空，非 data: 原值标记 incomplete
    collector.incomplete = false;
    collector.add("not a path?", "工程引用", "F · bad", "short", "also/short");
    assert!(collector.incomplete);
    assert_eq!(collector.references.len(), 3);
}

#[test]
fn collector_sets_absolute_flag_from_original_value() {
    let mut collector = Collector::new("TEST", r"C:\Proj\doc.xmp");
    collector.add(r"D:\abs\a.png", "贴图", "F1", "", "");
    collector.add("file:rel/from-file.png", "贴图", "F2", "", "");
    collector.add("E%3A%5Cencoded%5Cb.png", "贴图", "F3", "", "");
    collector.add(r"rel\c.png", "贴图", "F4", "", "");
    collector.add("file:///C:/x/d.png", "贴图", "F5", "", "");
    assert_eq!(collector.references.len(), 5);
    assert!(collector.references[0].absolute);
    // file: 相对 URI 仍标记 absolute
    assert!(collector.references[1].absolute);
    assert_eq!(collector.references[1].path, r"C:\Proj\rel\from-file.png");
    // 含编码冒号 %3a 标记 absolute，并解出盘符路径
    assert!(collector.references[2].absolute);
    assert_eq!(collector.references[2].path, r"E:\encoded\b.png");
    assert!(!collector.references[3].absolute);
    assert!(collector.references[4].absolute);
}

#[test]
fn collector_caps_references_and_tools() {
    let mut collector = Collector::new("TEST", r"C:\Proj\doc.xmp");
    for index in 0..(super::MAX_REFERENCES + 5) {
        collector.add(&format!(r"assets\f{index}.png"), "贴图", "F", "", "");
    }
    assert_eq!(collector.references.len(), super::MAX_REFERENCES);
    assert!(collector.truncated);
    let report = collector.report();
    assert_eq!(report.references.len(), super::MAX_REFERENCES);
    assert!(report.truncated);

    let mut collector = Collector::new("TEST", r"C:\Proj\doc.xmp");
    collector.tool("");
    collector.tool(&"x".repeat(121));
    collector.tool("bad\\tool");
    collector.tool("http://tool.example");
    collector.tool("ctl\u{0007}tool");
    assert!(collector.tools.is_empty());
    let longest = "a".repeat(120);
    collector.tool(&longest);
    collector.tool("Adobe Photoshop");
    collector.tool("adobe photoshop");
    for index in 0..15 {
        collector.tool(&format!("Tool {index}"));
    }
    assert_eq!(collector.tools.len(), 12);
    assert_eq!(collector.tools[0], longest);
    assert_eq!(collector.tools[1], "Adobe Photoshop");
    assert_eq!(collector.tools[2], "Tool 0");
    assert_eq!(collector.tools[11], "Tool 9");

    // 非 ASCII 工具名按字符数限制 120
    let mut collector = Collector::new("TEST", r"C:\Proj\doc.xmp");
    collector.tool(&"工".repeat(120));
    collector.tool(&"具".repeat(121));
    assert_eq!(collector.tools.len(), 1);
}

#[test]
fn report_serializes_contract_field_names() {
    let hint = ReferenceHint {
        path: r"C:\a.png".to_string(),
        document: "doc-id-0001".to_string(),
        instance: String::new(),
        reference_type: "贴图".to_string(),
        field: "F".to_string(),
        absolute: false,
    };
    let value = serde_json::to_value(&hint).expect("序列化引用线索");
    let object = value.as_object().expect("线索应序列化为对象");
    assert!(object.contains_key("reference_type"));
    assert!(!object.contains_key("type"));
    assert_eq!(
        object.get("reference_type").and_then(|v| v.as_str()),
        Some("贴图")
    );

    let report = ReferenceReport {
        format: "OBJ".to_string(),
        ..ReferenceReport::default()
    };
    let serialized = serde_json::to_value(&report).expect("序列化报告为值");
    let keys: Vec<&str> = serialized
        .as_object()
        .expect("报告应为对象")
        .keys()
        .map(String::as_str)
        .collect();
    for key in [
        "format",
        "note",
        "incomplete",
        "truncated",
        "tools",
        "references",
    ] {
        assert!(keys.contains(&key), "缺少字段 {key}");
    }
    assert_eq!(keys.len(), 6);
    let round: ReferenceReport =
        serde_json::from_str(&serde_json::to_string(&report).expect("序列化报告"))
            .expect("反序列化报告");
    assert_eq!(round, report);
}

// ---------------------------------------------------------------------------
// 共享解析夹具：XMP 包装与 JPEG/PNG 合成字节
// ---------------------------------------------------------------------------

fn wrap_xmp(attrs: &str, body: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="Test 1.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/" xmlns:stRef="http://ns.adobe.com/xap/1.0/sType/ResourceRef#" xmlns:stEvt="http://ns.adobe.com/xap/1.0/sType/ResourceEvent#" {attrs}>
   {body}
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#
    )
    .into_bytes()
}

fn image_xmp(creator: &str, derived: &str) -> Vec<u8> {
    format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/" xmlns:stRef="http://ns.adobe.com/xap/1.0/sType/ResourceRef#" xmp:CreatorTool="{creator}"><xmpMM:DerivedFrom stRef:filePath="{derived}" stRef:documentID="xmp.did:IMG-BASE-0001"/></rdf:Description></rdf:RDF></x:xmpmeta>"#
    )
    .into_bytes()
}

/// 用若干 `(marker, payload)` 段合成 JPEG；`tail` 为真时补上最小的扫描段与结束标记。
fn jpeg_with_payloads(segments: &[(u8, &[u8])], tail: bool) -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    for (marker, payload) in segments {
        out.push(0xFF);
        out.push(*marker);
        let length = u16::try_from(payload.len() + 2).expect("合成 JPEG 段长度不超过 u16");
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(payload);
    }
    if tail {
        out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&[0xFF, 0xD9]);
    }
    out
}

fn jpeg_xmp_payload(xmp: &[u8]) -> Vec<u8> {
    let mut payload = b"http://ns.adobe.com/xap/1.0/\0".to_vec();
    payload.extend_from_slice(xmp);
    payload
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 12);
    let length = u32::try_from(data.len()).expect("合成 PNG 块长度不超过 u32");
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    // 测试不校验 CRC，用 4 个 0 占位
    out.extend_from_slice(&[0, 0, 0, 0]);
    out
}

fn png_header() -> Vec<u8> {
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    out.extend_from_slice(&png_chunk(b"IHDR", &[0u8; 13]));
    out
}

fn itxt_payload(flag: u8, xmp: &[u8]) -> Vec<u8> {
    let mut data = b"XML:com.adobe.xmp\0".to_vec();
    data.push(flag);
    data.push(0); // compression method
    data.extend_from_slice(b"en\0");
    data.push(0); // translated keyword 为空
    data.extend_from_slice(xmp);
    data
}

fn png_with_xmp(xmp: &[u8], compressed_first: bool) -> Vec<u8> {
    let mut out = png_header();
    if compressed_first {
        out.extend_from_slice(&png_chunk(b"iTXt", &itxt_payload(1, b"ignored")));
    }
    out.extend_from_slice(&png_chunk(b"iTXt", &itxt_payload(0, xmp)));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}
