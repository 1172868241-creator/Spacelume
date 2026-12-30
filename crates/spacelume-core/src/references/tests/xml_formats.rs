//! FCPXML、Kdenlive/MLT、SLNX 与 MSBuild 工程解析测试。

use super::*;

#[test]
fn fcpxml_extracts_assets_and_proxy_media_reps() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<fcpxml version="1.11">
 <resources>
  <asset id="r1" name="A" src="file:///C:/Media/a%20b.mov" kind="video"/>
  <asset id="r2" name="NoSrc"/>
  <media-rep kind="proxy-media" src="../Proxy/r2.mov"/>
  <media-rep kind="original-media" src="C:\Media\orig.mov"/>
  <asset id="r3" src="" kind="video"/>
  <project><sequence><asset-clip ref="r1"/></sequence></project>
 </resources>
</fcpxml>"#;
    let report = analyze(r"C:\Proj\edit\cut.fcpxml", xml.as_bytes());
    assert_eq!(report.format, "FCPXML");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert_eq!(report.references.len(), 3);
    assert_eq!(
        report.references[0],
        hint(r"C:\Media\a b.mov", "工程引用", "FCPXML · asset.src", true)
    );
    assert_eq!(
        report.references[1],
        hint(
            r"C:\Proj\Proxy\r2.mov",
            "代理媒体",
            "FCPXML · media-rep.src",
            false
        )
    );
    assert_eq!(
        report.references[2],
        hint(
            r"C:\Media\orig.mov",
            "工程引用",
            "FCPXML · media-rep.src",
            true
        )
    );

    // 根不是 fcpxml → 损坏报告
    let wrong_root = analyze(r"C:\Proj\edit\cut.fcpxml", b"<project/>");
    assert_eq!(wrong_root.format, "FCPXML");
    assert_eq!(wrong_root.note, DAMAGED);
    assert!(wrong_root.references.is_empty());

    // 已出现有效 asset 后文件被截断 → 损坏报告，不保留半成品
    let partial = br#"<fcpxml><resources><asset src="a.mov"/><broken"#;
    let partial_report = analyze(r"C:\Proj\edit\cut.fcpxml", partial);
    assert_eq!(partial_report.note, DAMAGED);
    assert!(partial_report.references.is_empty());
}

#[test]
fn mlt_uses_root_attribute_and_reads_producer_properties() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<mlt LC_NUMERIC="C" root="C:/Projects/clip">
 <profile/>
 <producer id="p0">
  <property name="resource">media/raw%20clip.mp4</property>
  <property name="kdenlive:originalurl">media/original.mp4</property>
  <property name="length">100</property>
 </producer>
 <chain id="c0">
  <property name="kdenlive:proxy">proxy/low.mp4</property>
  <property name="warp_resource">C:\Warp\warped.mp4</property>
 </chain>
 <property name="resource">not-under-producer.mp4</property>
 <playlist><entry producer="p0"/></playlist>
</mlt>"#;
    let report = analyze(r"C:\Proj\edit\cut.mlt", xml.as_bytes());
    assert_eq!(report.format, "MLT");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert_eq!(report.references.len(), 4);
    assert_eq!(
        report.references[0],
        hint(
            r"C:\Projects\clip\media\raw clip.mp4",
            "工程引用",
            "MLT · resource",
            false
        )
    );
    assert_eq!(
        report.references[1],
        hint(
            r"C:\Projects\clip\media\original.mp4",
            "工程引用",
            "MLT · kdenlive:originalurl",
            false
        )
    );
    assert_eq!(
        report.references[2],
        hint(
            r"C:\Projects\clip\proxy\low.mp4",
            "代理媒体",
            "MLT · kdenlive:proxy",
            false
        )
    );
    assert_eq!(
        report.references[3],
        hint(
            r"C:\Warp\warped.mp4",
            "工程引用",
            "MLT · warp_resource",
            true
        )
    );

    // .kdenlive 走同一解析，但报告标签是 KDENLIVE
    let kdenlive = analyze(r"C:\Proj\edit\cut.kdenlive", xml.as_bytes());
    assert_eq!(kdenlive.format, "KDENLIVE");
    assert_eq!(kdenlive.references, report.references);

    // root 属性无法解析时保持源文件父目录作为基准
    let bad_root = r#"<mlt root="/home/user/project"><producer><property name="resource">media/clip.mp4</property></producer></mlt>"#;
    let fallback = analyze(r"C:\Proj\edit\cut.mlt", bad_root.as_bytes());
    assert_eq!(fallback.note, "");
    assert_eq!(
        fallback.references,
        vec![hint(
            r"C:\Proj\edit\media\clip.mp4",
            "工程引用",
            "MLT · resource",
            false
        )]
    );

    // 根不是 mlt → 损坏报告
    let wrong_root = analyze(r"C:\Proj\edit\cut.mlt", b"<kdenlivetitle/>");
    assert_eq!(wrong_root.format, "MLT");
    assert_eq!(wrong_root.note, DAMAGED);
    assert!(wrong_root.references.is_empty());
}

#[test]
fn slnx_and_msbuild_extract_project_references() {
    let slnx = r#"<Solution>
  <Folder Name="/src/"><Project Path="src\App\App.csproj"/></Folder>
  <Project Path="C:\Shared\Lib\Lib.vbproj"/>
  <Project/>
</Solution>"#;
    let report = analyze(r"C:\Proj\All.slnx", slnx.as_bytes());
    assert_eq!(report.format, "SLNX");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert_eq!(
        report.references,
        vec![
            hint(
                r"C:\Proj\src\App\App.csproj",
                "项目依赖",
                "SLNX · Project.Path",
                false
            ),
            hint(
                r"C:\Shared\Lib\Lib.vbproj",
                "项目依赖",
                "SLNX · Project.Path",
                true
            ),
        ]
    );
    // SLNX 根不是 Solution → 损坏报告（不会落入 MSBuild 规则）
    let slnx_wrong_root = analyze(
        r"C:\Proj\All.slnx",
        br#"<Project><ProjectReference Include="a.csproj"/></Project>"#,
    );
    assert_eq!(slnx_wrong_root.format, "SLNX");
    assert_eq!(slnx_wrong_root.note, DAMAGED);
    assert!(slnx_wrong_root.references.is_empty());

    let csproj = r#"<?xml version="1.0" encoding="utf-8"?>
<Project ToolsVersion="15.0" xmlns="http://schemas.microsoft.com/developer/msbuild/2003">
 <ItemGroup>
  <Reference Include="Lib"><HintPath>..\packages\Lib\lib.dll</HintPath></Reference>
  <ProjectReference Include="..\Core\Core.csproj;C:\Shared\Extra\Extra.csproj"/>
  <Content Include="assets\tex.png" />
  <Compile Include="src\a.cs;src\b.cs"/>
  <None Include="readme.txt"/>
  <EmbeddedResource Include="res\a.resx"/>
  <Resource Include="res\logo.png"/>
  <Page Include="views\Main.xaml"/>
  <ClCompile Include="native\main.cpp"/>
  <ClInclude Include="native\main.h"/>
  <Reference Include="NoHint"/>
 </ItemGroup>
</Project>"#;
    let report = analyze(r"C:\Proj\App\App.csproj", csproj.as_bytes());
    assert_eq!(report.format, "CSPROJ");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert_eq!(
        report.references,
        vec![
            hint(
                r"C:\Proj\packages\Lib\lib.dll",
                "项目依赖",
                "MSBuild · HintPath",
                false
            ),
            hint(
                r"C:\Proj\Core\Core.csproj",
                "项目依赖",
                "MSBuild · ProjectReference.Include",
                false
            ),
            hint(
                r"C:\Shared\Extra\Extra.csproj",
                "项目依赖",
                "MSBuild · ProjectReference.Include",
                true
            ),
            hint(
                r"C:\Proj\App\assets\tex.png",
                "工程引用",
                "MSBuild · Content.Include",
                false
            ),
            hint(
                r"C:\Proj\App\src\a.cs",
                "工程引用",
                "MSBuild · Compile.Include",
                false
            ),
            hint(
                r"C:\Proj\App\src\b.cs",
                "工程引用",
                "MSBuild · Compile.Include",
                false
            ),
            hint(
                r"C:\Proj\App\readme.txt",
                "工程引用",
                "MSBuild · None.Include",
                false
            ),
            hint(
                r"C:\Proj\App\res\a.resx",
                "工程引用",
                "MSBuild · EmbeddedResource.Include",
                false
            ),
            hint(
                r"C:\Proj\App\res\logo.png",
                "工程引用",
                "MSBuild · Resource.Include",
                false
            ),
            hint(
                r"C:\Proj\App\views\Main.xaml",
                "工程引用",
                "MSBuild · Page.Include",
                false
            ),
            hint(
                r"C:\Proj\App\native\main.cpp",
                "工程引用",
                "MSBuild · ClCompile.Include",
                false
            ),
            hint(
                r"C:\Proj\App\native\main.h",
                "工程引用",
                "MSBuild · ClInclude.Include",
                false
            ),
        ]
    );

    // 其它工程扩展名共用 MSBuild 解析，只是格式标签不同
    for (name, label) in [
        ("App.vcxproj", "VCXPROJ"),
        ("App.vbproj", "VBPROJ"),
        ("App.fsproj", "FSPROJ"),
        ("App.vcproj", "VCPROJ"),
    ] {
        let path = format!(r"C:\Proj\App\{name}");
        let other = analyze(&path, csproj.as_bytes());
        assert_eq!(other.format, label);
        assert_eq!(other.references, report.references);
    }

    // 根不是 Project → 损坏报告
    let wrong_root = analyze(
        r"C:\Proj\App\App.csproj",
        br#"<ProjectReference Include="x.csproj"/>"#,
    );
    assert_eq!(wrong_root.format, "CSPROJ");
    assert_eq!(wrong_root.note, DAMAGED);
    assert!(wrong_root.references.is_empty());
}

#[test]
fn xml_rejects_doctype_excess_depth_events_and_bad_structure() {
    let path = r"C:\Proj\doc.xmp";
    // DTD 拒绝（即便带外部实体声明也不解析、不展开）
    let doctype = r#"<!DOCTYPE xmpmeta [<!ENTITY xxe SYSTEM "file:///C:/Windows/win.ini">]><x:xmpmeta xmlns:x="adobe:ns:meta/"><x:note>&xxe;</x:note></x:xmpmeta>"#;
    assert_eq!(analyze(path, doctype.as_bytes()).note, DAMAGED);

    // 嵌套 65 层超过 64 上限
    let mut deep = String::new();
    for _ in 0..65 {
        deep.push_str("<a>");
    }
    for _ in 0..65 {
        deep.push_str("</a>");
    }
    assert_eq!(analyze(path, deep.as_bytes()).note, DAMAGED);

    // 恰好 64 层可以解析（无 RDF → 空报告，不是损坏）
    let mut ok_deep = String::new();
    for _ in 0..64 {
        ok_deep.push_str("<a>");
    }
    for _ in 0..64 {
        ok_deep.push_str("</a>");
    }
    let ok = analyze(path, ok_deep.as_bytes());
    assert_eq!(ok.format, "XMP");
    assert_eq!(ok.note, "");
    assert!(ok.references.is_empty());

    // 事件总数超过上限（单个根下放满空元素）
    let many_events = format!("<r>{}</r>", "<a/>".repeat(MAX_XML_EVENTS));
    assert!(many_events.len() <= DOCUMENT_LIMIT as usize);
    assert_eq!(analyze(path, many_events.as_bytes()).note, DAMAGED);

    // 多根、空内容、标签错配、非法 UTF-8 → 损坏报告
    assert_eq!(analyze(path, b"<a/><b/>").note, DAMAGED);
    assert_eq!(analyze(path, b"   ").note, DAMAGED);
    assert_eq!(analyze(path, b"<a><b></a>").note, DAMAGED);
    assert_eq!(
        analyze(path, &[0x3C, 0x61, 0x3E, 0xFF, 0x3C, 0x2F, 0x61, 0x3E]).note,
        DAMAGED
    );
}
