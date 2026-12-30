//! OBJ、MTL、USDA 与 SLN 文本行解析测试。

use super::*;

#[test]
fn obj_and_mtl_line_parsing_follow_field_rules() {
    let obj = "\u{FEFF}# comment\n  \nmtllib materials/my%20mat.mtl\nmtllib C:/Abs/mats.mtl\nusemtl LocalMat\nmtllib\n   mtllib   textures/indented.mtl   \n";
    let report = analyze(r"C:\Proj\models\scene.obj", obj.as_bytes());
    assert_eq!(report.format, "OBJ");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert_eq!(
        report.references,
        vec![
            hint(
                r"C:\Proj\models\materials\my mat.mtl",
                "材质库",
                "OBJ · mtllib",
                false
            ),
            hint(r"C:\Abs\mats.mtl", "材质库", "OBJ · mtllib", true),
            hint(
                r"C:\Proj\models\textures\indented.mtl",
                "材质库",
                "OBJ · mtllib",
                false
            ),
        ]
    );

    let mut mtl = String::from(
        "newmtl Mat\nKd 0.8 0.8 0.8\nmap_Kd textures/albedo%20diffuse.png\nmap_Ka ambient.jpg\nmap_Ks C:/Shared/spec%20map.jpg\nmap_d mask.png\nmap_Bump normal_main.png\nbump bump_extra.png\nnorm normal_extra.png\ndisp height.png\nmap_Ke emissive.png\nmap_Bump -bm 2.0 ignored_bump.png\nmap_Kd -s 1 1 1 skipped.png\n",
    );
    // 超过 4096 字符的行整行跳过（即使属性看起来有效）
    mtl.push_str(&format!("map_Kd {}.png\n", "a".repeat(4200)));
    let report = analyze(r"C:\Proj\models\Mat.mtl", mtl.as_bytes());
    assert_eq!(report.format, "MTL");
    assert_eq!(report.note, "");
    assert!(report.incomplete); // 存在以 - 开头的值
    assert_eq!(
        report.references,
        vec![
            hint(
                r"C:\Proj\models\textures\albedo diffuse.png",
                "贴图",
                "MTL · map_Kd",
                false
            ),
            hint(r"C:\Proj\models\ambient.jpg", "贴图", "MTL · map_Ka", false),
            hint(r"C:\Shared\spec map.jpg", "贴图", "MTL · map_Ks", true),
            hint(r"C:\Proj\models\mask.png", "贴图", "MTL · map_d", false),
            hint(
                r"C:\Proj\models\normal_main.png",
                "贴图",
                "MTL · map_Bump",
                false
            ),
            hint(
                r"C:\Proj\models\bump_extra.png",
                "贴图",
                "MTL · bump",
                false
            ),
            hint(
                r"C:\Proj\models\normal_extra.png",
                "贴图",
                "MTL · norm",
                false
            ),
            hint(r"C:\Proj\models\height.png", "贴图", "MTL · disp", false),
            hint(
                r"C:\Proj\models\emissive.png",
                "贴图",
                "MTL · map_Ke",
                false
            ),
        ]
    );

    // 文本输入必须是合法 UTF-8，否则按损坏报告
    for path in [
        r"C:\Proj\models\x.obj",
        r"C:\Proj\models\x.mtl",
        r"C:\Proj\models\x.usda",
        r"C:\Proj\App.sln",
    ] {
        let report = analyze(path, &[0xFF, 0xFE, 0x41]);
        assert_eq!(report.note, DAMAGED, "{path} 非 UTF-8 应报告损坏");
        assert!(report.references.is_empty());
    }
}

#[test]
fn usda_asset_pairs_and_sln_projects_are_extracted() {
    let usda = r#"#usda 1.0
(
    customLayerData = {
        string copyright = "no at signs here"
    }
)
def Material "Mat"
{
    def Shader "Diffuse"
    {
        asset inputs:file = @textures/albedo%20map.png@ (
            colorSpace = "sRGB"
        )
        asset inputs:multi = @tex/a.png@ @C:/Lib/b.png@
        asset inputs:unterminated = @tex/only.png
        string note = "no @ pairs"
        @C:/Lib/leading.png@
    }
}"#;
    let report = analyze(r"C:\Proj\Mat\scene.usda", usda.as_bytes());
    assert_eq!(report.format, "USDA");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert_eq!(
        report.references,
        vec![
            hint(
                r"C:\Proj\Mat\textures\albedo map.png",
                "贴图或资源",
                "USD · asset",
                false
            ),
            hint(r"C:\Proj\Mat\tex\a.png", "贴图或资源", "USD · asset", false),
            hint(r"C:\Lib\b.png", "贴图或资源", "USD · asset", true),
            hint(r"C:\Lib\leading.png", "贴图或资源", "USD · asset", true),
        ]
    );

    let sln = r#"Microsoft Visual Studio Solution File, Format Version 12.00
# Visual Studio Version 17
Project("{FAE04EC0-301F-11D3-BF4B-00C04F79EFBC}") = "App", "src\App\App.csproj", "{11111111-1111-1111-1111-111111111111}"
Project("{F2A71F9B-5D33-465A-A702-920D77279786}") = "Lib", "src\Lib\Lib.fsproj", "{22222222-2222-2222-2222-222222222222}"
Project("{BAD}") = "Broken"
Global
EndGlobal
"#;
    let report = analyze(r"C:\Proj\App.sln", sln.as_bytes());
    assert_eq!(report.format, "SLN");
    assert_eq!(report.note, "");
    assert!(!report.incomplete);
    assert_eq!(
        report.references,
        vec![
            hint(
                r"C:\Proj\src\App\App.csproj",
                "项目依赖",
                "Visual Studio · Project",
                false
            ),
            hint(
                r"C:\Proj\src\Lib\Lib.fsproj",
                "项目依赖",
                "Visual Studio · Project",
                false
            ),
        ]
    );
}

#[test]
fn text_stops_after_60000_lines() {
    // 第 1 行是工程；第 2..60000 行是注释；第 60001 行的工程不处理，且标记 truncated
    let mut sln = String::from("Project(\"t\") = \"App\", \"first.csproj\", \"{g}\"\n");
    for _ in 0..59_999 {
        sln.push_str("# filler\n");
    }
    sln.push_str("Project(\"t\") = \"Late\", \"late.csproj\", \"{g}\"\n");
    let report = analyze(r"C:\Proj\App.sln", sln.as_bytes());
    assert_eq!(report.format, "SLN");
    assert!(report.truncated);
    assert_eq!(
        report.references,
        vec![hint(
            r"C:\Proj\first.csproj",
            "项目依赖",
            "Visual Studio · Project",
            false
        )]
    );

    // 恰好第 60000 行上的工程可被处理，且没有更多行时不标记 truncated
    let mut last_line = String::new();
    for _ in 0..59_999 {
        last_line.push_str("#\n");
    }
    last_line.push_str("Project(\"t\") = \"App\", \"last.csproj\", \"{g}\"\n");
    let report = analyze(r"C:\Proj\App.sln", last_line.as_bytes());
    assert!(!report.truncated);
    assert_eq!(report.references.len(), 1);
    assert_eq!(report.references[0].path, r"C:\Proj\last.csproj");
}
