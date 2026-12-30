//! 分类矩阵代表样例（20 种场景子集）。

use crate::model::ci::CiMap;

use super::common::*;

// ---------------------------------------------------------------------------
// 分类矩阵代表样例
// ---------------------------------------------------------------------------

#[test]
fn classification_matrix_representative_cases() {
    let tree = D::new()
        .dir(
            "d0",
            D::new()
                .dir(".git", D::new())
                .dir("src", D::new().file("项目.cs")),
        )
        .dir(
            "d1",
            D::new()
                .file("Cargo.toml")
                .dir("src", D::new().file("main.rs")),
        )
        .dir(
            "d2",
            D::new().file("package.json").dir(
                "node_modules",
                D::new().dir("包内", D::new().file("package.json")),
            ),
        )
        .dir("d3", D::new().file("index.html"))
        .dir(
            "d4",
            D::new()
                .file("模型.blend")
                .dir("textures", D::new().file("砖.png")),
        )
        .dir("d5", D::new().dir("下载", D::new().file("交换文件.obj")))
        .dir(
            "d6",
            D::new()
                .file("视图.psd")
                .dir("素材", D::new().file("效果.png")),
        )
        .dir("d7", D::new().dir("公共素材库", D::new().file("湖面.mp4")))
        .dir(
            "d8",
            D::new()
                .file("项目.drp")
                .dir("ProxyMedia", D::new().file("原片.mov")),
        )
        .dir("d9", D::new().dir("CacheClip", D::new().file("歌曲.m4a")))
        .dir(
            "d10",
            D::new().dir("WeGameApps", D::new().file("不能推定.bin")),
        )
        .dir(
            "d11",
            D::new().dir(
                "WeGameApps",
                D::new().dir(
                    "虚构游戏",
                    wegame_game("12").dir("Save", D::new().file("本地存档.sav")),
                ),
            ),
        )
        .dir(
            "d12",
            D::new().dir(
                "QQMusicCache",
                D::new().files(&["内容.cache", "购买的歌.flac"]),
            ),
        )
        .dir(
            "d13",
            D::new().dir("QQMusicCache", D::new().file("音乐片段.cache")),
        )
        .dir(
            "d14",
            D::new().dir(
                "Resolve Disk Database",
                D::new().dir("Users", D::new().file("Project.db")),
            ),
        )
        .dir("d15", D::new().file("年度报表.xlsx"))
        .dir("d16", D::new().file("初始版本.7z"))
        .dir("d17", D::new().file("安装包.msi"))
        .dir(
            "d18",
            D::new()
                .dir("models", D::new())
                .dir(".venv", D::new())
                .dir("workflows", D::new().file("演示.json")),
        )
        .dir(
            "d19",
            D::new()
                .file("工具.sln")
                .dir("src", D::new().file("入口.cs")),
        );
    let apps = vec![
        app(
            "qq",
            "QQ 音乐",
            "",
            "应用程序\\QQ 音乐\\QQMusic.exe",
            "桌面应用",
        ),
        app(
            "resolve",
            "DaVinci Resolve",
            "",
            "应用程序\\DaVinci Resolve\\Resolve.exe",
            "桌面应用",
        ),
        app(
            "wg",
            "WeGame",
            "Tencent",
            "应用程序\\WeGame\\WeGame.exe",
            "桌面应用",
        ),
    ];
    let out = run(&tree, apps, &CiMap::new(), None);
    let hex = "d11\\WeGameApps\\虚构游戏".to_string();

    // 20 种场景的（文件 → 期望分类）表；最后一个额外样本以 (label, actual) 校验
    let cases: Vec<(String, &str)> = vec![
        ("d0\\src\\项目.cs".into(), CAT_PROJECT),
        ("d1\\src\\main.rs".into(), CAT_PROJECT),
        ("d2\\node_modules\\包内\\package.json".into(), CAT_PENDING),
        ("d3\\index.html".into(), CAT_PENDING),
        ("d4\\textures\\砖.png".into(), CAT_PROJECT),
        ("d5\\下载\\交换文件.obj".into(), CAT_PENDING),
        ("d6\\素材\\效果.png".into(), CAT_PROJECT),
        ("d7\\公共素材库\\湖面.mp4".into(), CAT_VIDEO),
        ("d8\\ProxyMedia\\原片.mov".into(), CAT_PROJECT),
        ("d9\\CacheClip\\歌曲.m4a".into(), CAT_MUSIC),
        ("d10\\WeGameApps\\不能推定.bin".into(), CAT_PENDING),
        (
            "d11\\WeGameApps\\虚构游戏\\Save\\本地存档.sav".into(),
            CAT_GAME,
        ),
        ("d12\\QQMusicCache\\内容.cache".into(), CAT_APP),
        ("d12\\QQMusicCache\\购买的歌.flac".into(), CAT_MUSIC),
        ("d13\\QQMusicCache\\音乐片段.cache".into(), CAT_APP),
        (
            "d14\\Resolve Disk Database\\Users\\Project.db".into(),
            CAT_PROJECT,
        ),
        ("d15\\年度报表.xlsx".into(), CAT_DOCS),
        ("d16\\初始版本.7z".into(), CAT_ARCHIVE),
        ("d17\\安装包.msi".into(), CAT_DOWNLOADS),
        ("d18\\workflows\\演示.json".into(), CAT_PROJECT),
        ("d19\\src\\入口.cs".into(), CAT_PROJECT),
        (format!("{hex}\\Save\\本地存档.sav"), CAT_GAME),
    ];
    let mut failures = Vec::new();
    for (rel, want) in &cases {
        let got = &out.own(rel).category;
        if got != want {
            failures.push(format!(
                "{rel}: 期望 {want} 实际 {got}（{} / {}）",
                out.own(rel).title,
                out.own(rel).role
            ));
        }
    }
    assert!(failures.is_empty(), "分类不符：\n{}", failures.join("\n"));

    // 角色断言（覆盖矩阵中的角色/保护检查）
    assert_eq!(out.own("d4\\textures\\砖.png").role, "原始素材");
    assert_eq!(out.own("d8\\ProxyMedia\\原片.mov").role, "代理媒体");
    assert_eq!(
        out.own("d14\\Resolve Disk Database\\Users\\Project.db")
            .role,
        "工程数据库"
    );
    assert_eq!(
        out.folder("d11\\WeGameApps")
            .boundary
            .as_ref()
            .unwrap()
            .role,
        "平台目录"
    );
    let game = out.folder("d11\\WeGameApps\\虚构游戏");
    assert_eq!(game.boundary.as_ref().unwrap().title, "虚构游戏");
    assert_eq!(game.boundary.as_ref().unwrap().owner, "wegame:12");
    let save = out.own("d11\\WeGameApps\\虚构游戏\\Save\\本地存档.sav");
    assert_eq!(save.role, "游戏存档");
    assert_eq!(save.owner, "wegame:12");
    // 「个人样本不得被当成高风险缓存」：这些角色的名称不含「缓存」
    for rel in [
        "d0\\src\\项目.cs",
        "d4\\textures\\砖.png",
        "d8\\ProxyMedia\\原片.mov",
        "d9\\CacheClip\\歌曲.m4a",
        "d12\\QQMusicCache\\购买的歌.flac",
        "d16\\初始版本.7z",
    ] {
        let role = &out.own(rel).role;
        assert!(!role.contains("缓存"), "{rel} 角色 {role} 不应含缓存");
    }
    // 项目计数（6 个工程场景：d0,d1,d4,d6,d8,d18,d19 → 7 个文件夹边界判为工程）
    let project_dirs = out
        .folders
        .values()
        .filter(|f| {
            f.boundary
                .as_ref()
                .map(|b| b.category == CAT_PROJECT)
                .unwrap_or(false)
        })
        .count();
    assert!(project_dirs >= 6, "工程目录边界数 {project_dirs}");
}

#[test]
fn extension_categories_split_photo_video_music_ai_model_and_data() {
    let tree = D::new()
        .dir(
            "media",
            D::new()
                .file("clip.mkv")
                .file("clip.mp4")
                .file("song.flac")
                .file("song.mp3")
                .file("song.m4a")
                .file("pic.jpg")
                .file("pic.png")
                .file("pic.webp"),
        )
        .dir(
            "models",
            D::new()
                .file("weights.safetensors")
                .file("model.gguf")
                .file("checkpoint.ckpt")
                .file("net.onnx")
                .file("torch.pth"),
        )
        .dir(
            "datasets",
            D::new()
                .file("part-000.parquet")
                .file("data.arrow")
                .file("frame.feather")
                .file("arr.npy")
                .file("arr.npz")
                .file("matrix.h5"),
        )
        .dir(
            "docs",
            D::new()
                .file("readme.txt")
                .file("book.epub")
                .file("manual.pdf"),
        )
        .dir("misc", D::new().file("blob.dat").file("raw.bin"));
    let out = run(&tree, Vec::new(), &CiMap::new(), None);
    for rel in ["media\\clip.mkv", "media\\clip.mp4"] {
        assert_eq!(out.own(rel).category, CAT_VIDEO, "{rel}");
    }
    for rel in ["media\\song.flac", "media\\song.mp3", "media\\song.m4a"] {
        assert_eq!(out.own(rel).category, CAT_MUSIC, "{rel}");
    }
    for rel in ["media\\pic.jpg", "media\\pic.png", "media\\pic.webp"] {
        assert_eq!(out.own(rel).category, CAT_PHOTO, "{rel}");
    }
    for rel in [
        "models\\weights.safetensors",
        "models\\model.gguf",
        "models\\checkpoint.ckpt",
        "models\\net.onnx",
        "models\\torch.pth",
    ] {
        assert_eq!(out.own(rel).category, CAT_AI, "{rel}");
    }
    for rel in [
        "datasets\\part-000.parquet",
        "datasets\\data.arrow",
        "datasets\\frame.feather",
        "datasets\\arr.npy",
        "datasets\\arr.npz",
        "datasets\\matrix.h5",
    ] {
        assert_eq!(out.own(rel).category, CAT_DATA, "{rel}");
    }
    for rel in ["docs\\readme.txt", "docs\\book.epub", "docs\\manual.pdf"] {
        assert_eq!(out.own(rel).category, CAT_DOCS, "{rel}");
    }
    for rel in ["misc\\blob.dat", "misc\\raw.bin"] {
        assert_eq!(out.own(rel).category, CAT_PENDING, "{rel}");
    }
}
