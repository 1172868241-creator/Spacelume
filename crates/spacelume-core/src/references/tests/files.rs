//! 格式判定与 file_references 端到端测试（仅使用临时目录合成文件）。

use super::*;

#[test]
fn classify_maps_extensions_and_exact_package_json_name() {
    let cases = [
        (".xmp", "XMP"),
        (".fcpxml", "FCPXML"),
        (".kdenlive", "KDENLIVE"),
        (".mlt", "MLT"),
        (".otio", "OTIO"),
        (".gltf", "GLTF"),
        (".obj", "OBJ"),
        (".mtl", "MTL"),
        (".usda", "USDA"),
        (".csproj", "CSPROJ"),
        (".vcproj", "VCPROJ"),
        (".vcxproj", "VCXPROJ"),
        (".vbproj", "VBPROJ"),
        (".fsproj", "FSPROJ"),
        (".sln", "SLN"),
        (".slnx", "SLNX"),
        (".code-workspace", "CODE-WORKSPACE"),
        (".jpg", "JPG · XMP"),
        (".jpeg", "JPG · XMP"),
        (".png", "PNG · XMP"),
    ];
    for (extension, label) in cases {
        for ext in [extension.to_string(), extension.to_ascii_uppercase()] {
            let path = format!(r"C:\Proj\file{ext}");
            assert_eq!(
                classify(&path).map(|kind| kind.label),
                Some(label),
                "扩展名 {ext} 应映射为 {label}"
            );
        }
    }
    // package.json 按完整文件名（ASCII 大小写不敏感）识别；其他 .json 不支持
    for name in ["package.json", "PACKAGE.JSON", "Package.Json"] {
        assert_eq!(
            classify(&format!(r"C:\Proj\app\{name}")).map(|kind| kind.label),
            Some("PACKAGE.JSON")
        );
    }
    for unsupported in [
        r"C:\Proj\app\other.json",
        r"C:\Proj\app\package.json.bak",
        r"C:\Proj\notes.txt",
        r"C:\Proj\photo.webp",
        r"C:\Proj\noext",
    ] {
        assert_eq!(classify(unsupported), None, "{unsupported} 不应被支持");
    }
}

#[test]
fn file_references_end_to_end_with_synthetic_temp_files() {
    let dir = TempDir::new("refs");

    // 支持的工程文件（有引用）
    let csproj = dir.child("App.csproj");
    std::fs::write(
        &csproj,
        r#"<Project><ItemGroup><HintPath>libs\a.dll</HintPath></ItemGroup></Project>"#,
    )
    .expect("写入合成 csproj");
    let report = file_references(&csproj).expect("支持的 csproj 应返回报告");
    assert_eq!(report.format, "CSPROJ");
    assert_eq!(report.note, "");
    assert_eq!(
        report.references,
        vec![hint(
            dir.child(r"libs\a.dll").as_str(),
            "项目依赖",
            "MSBuild · HintPath",
            false
        )]
    );

    // 支持的 XMP 文件
    let xmp = dir.child("meta.xmp");
    let xmp_content = wrap_xmp(
        r#"xmp:CreatorTool="Test Tool""#,
        r#"<xmpMM:DerivedFrom stRef:filePath="C:\Media\base.psd"/>"#,
    );
    std::fs::write(&xmp, &xmp_content).expect("写入合成 xmp");
    let report = file_references(&xmp).expect("支持的 xmp 应返回报告");
    assert_eq!(report.format, "XMP");
    assert_eq!(report.note, "");
    assert_eq!(report.tools, vec!["Test Tool"]);
    assert_eq!(
        report.references,
        vec![hint(
            r"C:\Media\base.psd",
            "版本来源",
            "XMP · DerivedFrom",
            true
        )]
    );

    // 支持的图片（内嵌 XMP）
    let jpg = dir.child("photo.jpg");
    let jpg_bytes = jpeg_with_payloads(
        &[(
            0xE1,
            &jpeg_xmp_payload(&image_xmp("Image Tool", r"C:\Media\source.psd")),
        )],
        true,
    );
    std::fs::write(&jpg, &jpg_bytes).expect("写入合成 jpg");
    let report = file_references(&jpg).expect("支持的 jpg 应返回报告");
    assert_eq!(report.format, "JPG · XMP");
    assert_eq!(report.references.len(), 1);
    assert_eq!(report.references[0].path, r"C:\Media\source.psd");

    // 大图（超过文档 2 MiB 上限）仍只按前缀解析内嵌 XMP，不整体拒绝
    let huge_jpg = dir.child("huge.jpg");
    let mut huge_bytes = jpg_bytes.clone();
    huge_bytes.resize((DOCUMENT_LIMIT as usize) + 512 * 1024, 0);
    std::fs::write(&huge_jpg, &huge_bytes).expect("写入合成大图");
    let report = file_references(&huge_jpg).expect("大图仍应返回报告");
    assert_eq!(report.format, "JPG · XMP");
    assert_eq!(report.references.len(), 1);

    // 无 XMP 的图片 → 带提示的报告（不是 None）
    let plain_png = dir.child("plain.png");
    let mut png_bytes = png_header();
    png_bytes.extend_from_slice(&png_chunk(b"IEND", &[]));
    std::fs::write(&plain_png, &png_bytes).expect("写入合成 png");
    let report = file_references(&plain_png).expect("无内嵌 XMP 的 png 应返回提示报告");
    assert_eq!(report.format, "PNG · XMP");
    assert_eq!(report.note, NO_XMP);
    assert!(report.references.is_empty());

    // 无引用的正常文档 → Some(空引用报告)
    let obj = dir.child("empty.obj");
    std::fs::write(&obj, "# only comment\n").expect("写入合成 obj");
    let report = file_references(&obj).expect("无引用的 obj 应返回空引用报告");
    assert_eq!(report.format, "OBJ");
    assert_eq!(report.note, "");
    assert!(report.references.is_empty());

    // 不支持的扩展名 → None
    let txt = dir.child("notes.txt");
    std::fs::write(&txt, "mtllib x.mtl\n").expect("写入合成 txt");
    assert_eq!(file_references(&txt), None);

    // 相对路径 → None；ADS 路径 → None；不存在的文件 → None
    assert_eq!(file_references("App.csproj"), None);
    let ads = format!("{csproj}:stream.csproj");
    assert_eq!(file_references(&ads), None);
    let missing = dir.child("missing.csproj");
    assert_eq!(file_references(&missing), None);

    // 超过 2 MiB 的文档 → None；空文件 → None
    let oversized = dir.child("big.csproj");
    std::fs::write(
        &oversized,
        vec![b' '; usize::try_from(DOCUMENT_LIMIT).expect("上限可放入 usize") + 1],
    )
    .expect("写入合成超大 csproj");
    assert_eq!(file_references(&oversized), None);
    let empty = dir.child("empty.csproj");
    std::fs::write(&empty, []).expect("写入合成空文件");
    assert_eq!(file_references(&empty), None);

    // 恰好 2 MiB 的文档可解析（末尾留合法内容，其余用空白填充）
    let at_limit = dir.child("limit.obj");
    let mut limit_bytes = String::from("mtllib atlimit.mtl\n").into_bytes();
    limit_bytes.resize(
        usize::try_from(DOCUMENT_LIMIT).expect("上限可放入 usize"),
        b' ',
    );
    std::fs::write(&at_limit, &limit_bytes).expect("写入恰好 2 MiB 的 obj");
    let report = file_references(&at_limit).expect("恰好达到大小上限的文档应返回报告");
    assert_eq!(report.references.len(), 1);
    assert_eq!(report.references[0].path, dir.child("atlimit.mtl"));

    // 临时目录路径确实符合规范盘符路径
    assert!(paths::is_drive_path(&dir.norm));
}
