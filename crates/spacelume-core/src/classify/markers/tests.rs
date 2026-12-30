//! `crates/spacelume-core/src/classify/markers.rs` 的单元测试。

use super::*;

fn child(name: &str, folder: bool) -> IndexedChild {
    IndexedChild {
        name: name.to_owned(),
        folder,
        ..IndexedChild::default()
    }
}

fn folder(name: &str, parent: i64) -> FolderFacts {
    FolderFacts {
        id: 10,
        parent,
        path: format!("C:\\Work\\{name}"),
        ..FolderFacts::default()
    }
}

#[test]
fn rail_marker_parser_matches_old_json_rules() {
    assert_eq!(
        parse_rail_game_identify("{\"game_id\":711}"),
        Some("rail:711".into())
    );
    assert_eq!(
        parse_rail_game_identify("{\"game_id\":\"922\"}"),
        Some("rail:922".into())
    );
    assert_eq!(
        parse_rail_game_identify(" {\"game_id\" : \"007\"} "),
        Some("rail:7".into())
    );
    assert_eq!(
        parse_rail_game_identify("{\"other\":1,\"game_id\":\"5\"}"),
        Some("rail:5".into())
    );
    // 转义属性名（\u0069 = i）
    assert_eq!(
        parse_rail_game_identify("{\"game_\\u0069d\":\"12\"}"),
        Some("rail:12".into())
    );
    // 重复属性取最后一个
    assert_eq!(
        parse_rail_game_identify("{\"game_id\":\"1\",\"game_id\":\"2\"}"),
        Some("rail:2".into())
    );
    // 18446744073709551615 = u64::MAX
    assert_eq!(
        parse_rail_game_identify("{\"game_id\":\"18446744073709551615\"}"),
        Some("rail:18446744073709551615".into())
    );
    for bad in [
        "{\"game_id\":0}",
        "{\"game_id\":\"0\"}",
        "{\"game_id\":\"000\"}",
        "{\"game_id\":-1}",
        "{\"game_id\":\"-1\"}",
        "{\"game_id\":1.0}",
        "{\"game_id\":1e3}",
        "{\"game_id\":\" 1\"}",
        "{\"game_id\":\"1 \"}",
        "{\"game_id\":\"+1\"}",
        "{\"game_id\":\"18446744073709551616\"}",
        "{\"game_id\":18446744073709551616}",
        "{\"game_id\":true}",
        "{\"game_id\":null}",
        "{\"game_id\":[1]}",
        "{\"game_id\":{}}",
        "{\"GAME_ID\":\"1\"}",
        "{\"other\":\"1\"}",
        "[]",
        "\"rail\"",
        "{\"game_id\":\"1\",}",
        "{\"a\":01,\"game_id\":\"1\"}",
        "{\"a\":+1,\"game_id\":\"1\"}",
        "{\"a\":.5,\"game_id\":\"1\"}",
        "{\"a\":1.,\"game_id\":\"1\"}",
        "{\"game_id\":\"1\"",
        "{\"game_id\":\"1\"} trailing",
        "{'game_id':'1'}",
        "#include \"x\"",
        "{\"a\":\"\\x\",\"game_id\":\"1\"}",
        "{\"a\":\"\t\",\"game_id\":\"1\"}",
        "{\"a\":\"\\uD800\",\"game_id\":\"1\"}",
        "",
        "{\"game_id\":\"1\"} {\"game_id\":\"2\"}",
    ] {
        assert_eq!(parse_rail_game_identify(bad), None, "应拒绝: {bad}");
    }
    // 合法非 game_id 字段的各种 JSON 形态都应被接受（完整语法校验）
    let ok = "{\"a\":[true,false,null,-1.5e+10,\"x\\\"y\\\\z\\/\\b\\f\\n\\r\\t\",{\"b\":[]}],\"game_id\":\"3\"}";
    assert_eq!(parse_rail_game_identify(ok), Some("rail:3".into()));
    // 代理对字符串合法
    assert_eq!(
        parse_rail_game_identify("{\"a\":\"\\uD83C\\uDF31\",\"game_id\":\"4\"}"),
        Some("rail:4".into())
    );
    // 根对象嵌套层级边界：depth 0 为根；容器嵌套 8 层以内允许，超过即非法
    let nested_ok = "{\"game_id\":\"9\",\"a\":{\"b\":{\"c\":{\"d\":{\"e\":{\"f\":{\"g\":{}}}}}}}}"; // 根 + 7 层容器
    assert_eq!(parse_rail_game_identify(nested_ok), Some("rail:9".into()));
    let nested_bad =
        "{\"game_id\":\"9\",\"a\":{\"b\":{\"c\":{\"d\":{\"e\":{\"f\":{\"g\":{\"h\":{}}}}}}}}}"; // 9 层容器
    assert_eq!(parse_rail_game_identify(nested_bad), None);
}

#[test]
fn rail_marker_reader_rejects_non_marker_paths() {
    // 不触碰真实盘：仅校验路径形状
    assert_eq!(read_rail_marker("C:\\fake\\rail_files\\other.json"), None);
    assert_eq!(read_rail_marker("C:\\fake\\rail_game_identify.json"), None);
    assert_eq!(read_rail_marker(""), None);
}

#[test]
fn project_type_detects_old_structures() {
    // 开发工程（package.json + src/*.ts）
    let f = folder("相册工具", 1);
    let members = vec![
        child("package.json", false),
        child("src", true),
        child("dist", true),
        child("node_modules", true),
    ];
    assert_eq!(project_type(&f, &members), "开发工程");
    // 开发工程（Cargo.toml + src/main.rs）
    assert_eq!(
        project_type(&f, &[child("Cargo.toml", false), child("src", true)]),
        "开发工程"
    );
    // .sln + .cs 源文件
    assert_eq!(
        project_type(
            &f,
            &[
                child("工具.sln", false),
                child("Main.cs", false),
                child("src", true)
            ]
        ),
        "开发工程"
    );
    // .git 目录本身即开发工程（即使无其它文件）
    assert_eq!(project_type(&f, &[child(".git", true)]), "开发工程");
    // 只有 package.json 没有源码目录/开发扩展名 → 不是工程
    assert_eq!(project_type(&f, &[child("package.json", false)]), "");
    // 建模工程：.blend + textures
    assert_eq!(
        project_type(&f, &[child("室内.blend", false), child("textures", true)]),
        "建模工程"
    );
    // .blend 无媒体/工程文件夹 → 不算
    assert_eq!(project_type(&f, &[child("室内.blend", false)]), "");
    // 建模工程：Exchange 扩展名（.blend）与交换格式（.fbx/.obj）并存
    assert_eq!(
        project_type(&f, &[child("a.blend", false), child("b.fbx", false)]),
        "建模工程"
    );
    // 只有 .fbx/.obj：Exchange 集合不含它们 → 不是建模工程
    assert_eq!(
        project_type(&f, &[child("a.fbx", false), child("b.obj", false)]),
        ""
    );
    // 设计工程：.psd + 素材文件夹
    assert_eq!(
        project_type(&f, &[child("春日.psd", false), child("素材", true)]),
        "设计工程"
    );
    // 设计工程：.psd + links
    assert_eq!(
        project_type(&f, &[child("a.fig", false), child("links", true)]),
        "设计工程"
    );
    // 设计工程：只有 .psd 无 links/媒体 → 不算
    assert_eq!(project_type(&f, &[child("春日.psd", false)]), "");
    // AI 工作流
    assert_eq!(
        project_type(
            &f,
            &[
                child("workflows", true),
                child("models", true),
                child(".venv", true)
            ]
        ),
        "AI 工作流"
    );
    assert_eq!(
        project_type(
            &f,
            &[
                child("workflow.json", false),
                child("custom_nodes", true),
                child("requirements.txt", false)
            ]
        ),
        "AI 工作流"
    );
    // 剪辑工程：.drp + ProxyMedia
    assert_eq!(
        project_type(
            &f,
            &[child("海边的一天.drp", false), child("ProxyMedia", true)]
        ),
        "剪辑工程"
    );
    // 剪辑工程：.prproj + .mp4 媒体扩展名
    assert_eq!(
        project_type(&f, &[child("a.prproj", false), child("clip.mp4", false)]),
        "剪辑工程"
    );
    // 剪辑工程：.dra 无媒体/工程文件夹 → 不算
    assert_eq!(project_type(&f, &[child("a.dra", false)]), "");
    // 网页工程：index.html + js/css 或 js/css 目录
    assert_eq!(
        project_type(
            &f,
            &[
                child("index.html", false),
                child("js", true),
                child("style.css", false)
            ]
        ),
        "网页工程"
    );
    assert_eq!(
        project_type(
            &f,
            &[
                child("index.htm", false),
                child("app.js", false),
                child("css", true)
            ]
        ),
        "网页工程"
    );
    assert_eq!(
        project_type(
            &f,
            &[child("index.html", false), child("readme.txt", false)]
        ),
        ""
    );
    // 剪辑归档：目录名 .dra + MediaFiles
    let dra = folder("旧工程.dra", 1);
    assert_eq!(project_type(&dra, &[child("MediaFiles", true)]), "剪辑归档");
    assert_eq!(project_type(&dra, &[child("clip.drp", false)]), "剪辑归档");
    assert_eq!(project_type(&dra, &[]), "");
    // 通用名、根目录（parent=0）与依赖目录：永不判为工程
    for generic in ["Users", "Downloads", "桌面", "新建文件夹"] {
        let g = folder(generic, 1);
        assert_eq!(
            project_type(&g, &[child("package.json", false), child("src", true)]),
            "",
            "generic {generic}"
        );
    }
    let mut at_root = folder("Proj", 0);
    at_root.parent = 0;
    assert_eq!(
        project_type(
            &at_root,
            &[child("package.json", false), child("src", true)]
        ),
        ""
    );
    let mut dep = folder("node_modules", 1);
    dep.path = "C:\\Work\\app\\node_modules".into();
    assert_eq!(dep.parent, 1);
    assert_eq!(
        project_type(&dep, &[child("package.json", false), child("src", true)]),
        ""
    );
}

#[test]
fn affects_boundary_and_in_path() {
    assert!(affects_boundary("anything", true));
    assert!(affects_boundary("project.db", false));
    assert!(affects_boundary("movie.MKV", false));
    assert!(affects_boundary("style.css", false));
    assert!(affects_boundary("Cargo.toml", false));
    assert!(affects_boundary("rail_game_identify.json", false));
    assert!(affects_boundary("launcher.exe", false));
    assert!(affects_boundary("workflow.json", false));
    assert!(affects_boundary("index.html", false));
    assert!(affects_boundary("note.cache", false));
    assert!(affects_boundary("model.fbx", false));
    assert!(affects_boundary("mesh.obj", false));
    assert!(affects_boundary("app.py", false));
    // .tsx 不在影响边界的扩展名列表里（目录会是 true；文件 false）
    assert!(!affects_boundary("Component.tsx", false));
    assert!(!affects_boundary("readme.txt", false));
    assert!(affects_boundary("IconCache_16.db", false)); // iconcache_ 前缀 → touch_evidence

    let deps = &*DEPENDENCIES;
    assert!(in_path("\\node_modules\\x\\y", deps));
    assert!(in_path("\\x\\NODE_MODULES", deps));
    assert!(!in_path("\\x\\mynode_modules", deps));
    assert!(!in_path("\\x\\y", deps));
}

#[test]
fn identify_and_product_build_ownership() {
    let f = FolderFacts {
        path: "C:\\x\\y".into(),
        ..FolderFacts::default()
    };
    let o = identify(&f, "应用", "标题", "owner:1", "角色", "依据", None);
    assert_eq!(o.category, "应用");
    assert_eq!(o.owner, "owner:1");
    assert_eq!(o.origin, "C:\\x\\y");
    assert_eq!(o.related, "");
    let app = Installed {
        id: "app:1".into(),
        name: "某个应用".into(),
        ..Installed::default()
    };
    let o = product(&f, &app, "应用数据", "原因");
    assert_eq!(o.category, Kind::APP);
    assert_eq!(o.owner, "app:1");
    assert_eq!(o.title, "某个应用");
    assert_eq!(o.role, "应用数据");
    assert_eq!(o.reason, "原因");
    assert_eq!(o.related, "");
}

#[test]
fn info_title_is_spacelume() {
    use crate::model::ci::{contains_ci, starts_with_ci};
    use crate::model::models::Info;
    assert_eq!(Info::TITLE, "Spacelume");
    assert!(contains_ci("WindowsApps", "windowsapps"));
    assert!(starts_with_ci("rail_files", "RAIL"));
}
