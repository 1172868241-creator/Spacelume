//! glTF、OpenTimelineIO、code-workspace 与 package.json 解析测试。

use super::*;

#[test]
fn gltf_extracts_images_and_buffers_and_ignores_embedded_data() {
    let gltf = r#"{
      "asset": {"version": "2.0", "generator": "test"},
      "images": [
        {"uri": "textures/albedo%20map.png"},
        {"uri": "data:image/png;base64,iVBORw0KGgo="},
        {"uri": 42},
        {},
        "not-an-object"
      ],
      "buffers": [
        {"uri": "model.bin", "byteLength": 16},
        {"uri": "C:/Shared/buffer%201.bin"},
        {"uri": "data:application/octet-stream;base64,AAAA"}
      ]
    }"#;
    let report = analyze(r"C:\Proj\Models\scene.gltf", gltf.as_bytes());
    assert_eq!(report.format, "GLTF");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert!(!report.truncated);
    assert_eq!(
        report.references,
        vec![
            hint(
                r"C:\Proj\Models\textures\albedo map.png",
                "贴图",
                "glTF · images.uri",
                false
            ),
            hint(
                r"C:\Proj\Models\model.bin",
                "模型数据",
                "glTF · buffers.uri",
                false
            ),
            hint(
                r"C:\Shared\buffer 1.bin",
                "模型数据",
                "glTF · buffers.uri",
                true
            ),
        ]
    );
}

#[test]
fn gltf_marks_incomplete_for_extensions_and_rejects_bad_shapes() {
    let path = r"C:\Proj\Models\scene.gltf";
    for key in [
        "extensionsRequired",
        "extensionsUsed",
        "extensions",
        "extras",
    ] {
        let json =
            format!(r#"{{"asset":{{"version":"2.0"}},"{key}":{{}},"images":[{{"uri":"a.png"}}]}}"#);
        let report = analyze(path, json.as_bytes());
        assert_eq!(report.note, "");
        assert!(report.incomplete, "存在 {key} 时应标记 incomplete");
        assert_eq!(
            report.references,
            vec![hint(
                r"C:\Proj\Models\a.png",
                "贴图",
                "glTF · images.uri",
                false
            )]
        );
    }

    // 远程 URI：不收录并标记 incomplete
    let remote = r#"{"asset":{"version":"2.0"},"images":[{"uri":"https://example.com/a.png"}]}"#;
    let report = analyze(path, remote.as_bytes());
    assert_eq!(report.note, "");
    assert!(report.incomplete);
    assert!(report.references.is_empty());

    // 版本不是 2.0、缺 asset、asset 非对象、根不是对象、截断 JSON、空输入 → 损坏报告
    for bad in [
        r#"{"asset":{"version":"1.0"},"images":[{"uri":"a.png"}]}"#,
        r#"{"images":[{"uri":"a.png"}]}"#,
        r#"{"asset":"2.0"}"#,
        r#"["not","object"]"#,
        r#"{"asset":{"version":"2.0"},"#,
        "",
    ] {
        let report = analyze(path, bad.as_bytes());
        assert_eq!(report.format, "GLTF");
        assert_eq!(report.note, DAMAGED, "输入 {bad:?} 应报告损坏");
        assert!(report.references.is_empty() && report.tools.is_empty());
        assert!(!report.incomplete && !report.truncated);
    }
}

#[test]
fn otio_recurses_nested_external_references() {
    let otio = r#"{
      "OTIO_SCHEMA": "Timeline.1",
      "tracks": {
        "OTIO_SCHEMA": "Stack.1",
        "children": [
          {"OTIO_SCHEMA": "Track.1", "children": [
            {"OTIO_SCHEMA": "Clip.2", "media_reference": {
              "OTIO_SCHEMA": "ExternalReference.1",
              "target_url": "media/shots/shot%20010.mov",
              "available_range": {"OTIO_SCHEMA": "TimeRange.1"}
            }},
            {"OTIO_SCHEMA": "Clip.2", "media_reference": {
              "OTIO_SCHEMA": "ExternalReference.1",
              "target_url": "file:///D:/Media/shot%20020.mov"
            }},
            {"OTIO_SCHEMA": "Clip.2", "media_reference": {
              "OTIO_SCHEMA": "ExternalReference.1",
              "target_url": "media/shots/shot%20010.mov"
            }},
            {"OTIO_SCHEMA": "Clip.2", "media_reference": {
              "OTIO_SCHEMA": "ExternalReference.1",
              "target_url": "https://example.com/remote.mov"
            }},
            {"OTIO_SCHEMA": "Gap.1", "metadata": {"OTIO_SCHEMA": "ExternalReference.1", "target_url": "deep/inside/gap.png"}}
          ]}
        ]
      },
      "global_start_time": {"OTIO_SCHEMA": "RationalTime.1", "value": 1.0}
    }"#;
    let report = analyze(r"C:\Proj\edit\seq.otio", otio.as_bytes());
    assert_eq!(report.format, "OTIO");
    assert_eq!(report.note, "");
    assert!(report.incomplete); // 远程 URL 被拒
    assert_eq!(
        report.references,
        vec![
            hint(
                r"C:\Proj\edit\media\shots\shot 010.mov",
                "工程引用",
                "OpenTimelineIO · ExternalReference.target_url",
                false
            ),
            hint(
                r"D:\Media\shot 020.mov",
                "工程引用",
                "OpenTimelineIO · ExternalReference.target_url",
                true
            ),
            hint(
                r"C:\Proj\edit\deep\inside\gap.png",
                "工程引用",
                "OpenTimelineIO · ExternalReference.target_url",
                false
            ),
        ]
    );

    // 没有 ExternalReference → 空报告，不是损坏
    let empty = analyze(
        r"C:\Proj\edit\seq.otio",
        br#"{"OTIO_SCHEMA":"Timeline.1","tracks":[]}"#,
    );
    assert_eq!(empty.note, "");
    assert!(empty.references.is_empty() && !empty.incomplete);
    // 根不是对象 → 损坏报告
    assert_eq!(analyze(r"C:\Proj\edit\seq.otio", b"[]").note, DAMAGED);
}

#[test]
fn code_workspace_and_package_json_extract_local_references() {
    let workspace = r#"{
      "folders": [
        {"path": "packages/app"},
        {"path": "C:/Shared/lib"},
        {"path": "http://example.com/repo"},
        {"name": "no path"}
      ],
      "settings": {"files.exclude": {"**/dist": true}}
    }"#;
    let report = analyze(r"C:\Proj\dev\team.code-workspace", workspace.as_bytes());
    assert_eq!(report.format, "CODE-WORKSPACE");
    assert_eq!(report.note, "");
    assert!(report.incomplete); // 远程文件夹被拒
    assert_eq!(
        report.references,
        vec![
            hint(
                r"C:\Proj\dev\packages\app",
                "项目依赖",
                "工作区 · folders.path",
                false
            ),
            hint(r"C:\Shared\lib", "项目依赖", "工作区 · folders.path", true),
        ]
    );
    let clean = analyze(
        r"C:\Proj\dev\team.code-workspace",
        br#"{"folders":[{"path":"app"}]}"#,
    );
    assert!(!clean.incomplete);
    assert_eq!(clean.references.len(), 1);

    let package = r#"{
      "name": "demo",
      "dependencies": {
        "local-a": "file:../packages/a",
        "regular": "^1.2.3",
        "remote-git": "git+https://example.com/x.git",
        "remote-http": "https://example.com/x.tgz"
      },
      "devDependencies": {
        "local-b": "FILE:./tools/b",
        "local-c": "file:///D:/Libs/c"
      },
      "optionalDependencies": {
        "local-d": "file:../optional/d"
      },
      "peerDependencies": {
        "not-handled": "file:../peer/e"
      }
    }"#;
    let report = analyze(r"C:\Proj\app\package.json", package.as_bytes());
    assert_eq!(report.format, "PACKAGE.JSON");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert!(!report.truncated);
    // 所有 file: 依赖原值都是 file: 开头 → absolute 均为 true
    assert_eq!(
        report.references,
        vec![
            hint(
                r"C:\Proj\packages\a",
                "项目依赖",
                "package.json · dependencies · file",
                true
            ),
            hint(
                r"C:\Proj\app\tools\b",
                "项目依赖",
                "package.json · devDependencies · file",
                true
            ),
            hint(
                r"D:\Libs\c",
                "项目依赖",
                "package.json · devDependencies · file",
                true
            ),
            hint(
                r"C:\Proj\optional\d",
                "项目依赖",
                "package.json · optionalDependencies · file",
                true
            ),
        ]
    );
}

#[test]
fn json_rejects_malformed_deep_and_non_utf8_inputs() {
    let path = r"C:\Proj\app\package.json";
    assert_eq!(analyze(path, b"{not json").note, DAMAGED);
    assert_eq!(analyze(path, b"[]").note, DAMAGED);
    assert_eq!(analyze(path, b"\"text\"").note, DAMAGED);
    assert_eq!(analyze(path, &[b'{', 0xFF, b'}']).note, DAMAGED);

    // 容器嵌套 37 层超过上限；36 层可解析（无非 file 依赖 → 空报告）
    let nested = |depth: usize| {
        let mut text = String::new();
        for _ in 0..depth {
            text.push_str("{\"a\":");
        }
        text.push('1');
        for _ in 0..depth {
            text.push('}');
        }
        text.into_bytes()
    };
    let ok36 = analyze(path, &nested(36));
    assert_eq!(ok36.note, "");
    assert!(ok36.references.is_empty());
    let bad37 = analyze(path, &nested(37));
    assert_eq!(bad37.note, DAMAGED);
    // 超过 serde_json 自带递归上限的极深输入同样只按损坏报告处理
    assert_eq!(analyze(path, &nested(200)).note, DAMAGED);

    // UTF-8 BOM 容忍
    let mut with_bom = vec![0xEF, 0xBB, 0xBF];
    with_bom.extend_from_slice(br#"{"dependencies":{"x":"file:../x"}}"#);
    let report = analyze(path, &with_bom);
    assert_eq!(report.note, "");
    assert_eq!(report.references.len(), 1);
    assert_eq!(report.references[0].path, r"C:\Proj\x");
}
