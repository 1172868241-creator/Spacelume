//! 伴随数据：剪辑工程、代理/缓存、Resolve、Prism 应用数据、QQ 音乐与开发/建模/设计工程。

use crate::model::ci::CiMap;
use crate::model::models::Installed;

use super::common::*;

// ---------------------------------------------------------------------------
// CLS-02/03/04：剪辑工程/代理/缓存、Resolve、Prism 应用数据、QQ 音乐、开发/建模/设计工程
// ---------------------------------------------------------------------------

fn demo_library_apps() -> Vec<Installed> {
    vec![
        with_root(
            app(
                "qq",
                "QQ 音乐",
                "",
                "应用程序\\QQ 音乐\\QQMusic.exe",
                "桌面应用",
            ),
            "应用程序\\QQ 音乐",
            "应用本体",
            "测试登记",
        ),
        with_root(
            app(
                "resolve",
                "DaVinci Resolve",
                "",
                "应用程序\\DaVinci Resolve\\Resolve.exe",
                "桌面应用",
            ),
            "应用程序\\DaVinci Resolve",
            "应用本体",
            "测试登记",
        ),
        with_root(
            app(
                "wg",
                "WeGame",
                "",
                "应用程序\\WeGame\\WeGame.exe",
                "桌面应用",
            ),
            "应用程序\\WeGame",
            "应用本体",
            "测试登记",
        ),
        with_root(
            app("prism", "Prism Studio", "", "", "桌面应用"),
            "应用程序\\Prism Studio",
            "应用本体",
            "测试登记",
        ),
    ]
}

#[test]
fn companion_project_qqmusic_resolve_and_appdata_rules() {
    let tree = D::new()
        .dir(
            "创作",
            D::new()
                .dir(
                    "海边的一天",
                    D::new()
                        .file("海边的一天.drp")
                        .dir("素材", D::new().file("清晨.mov"))
                        .dir("ProxyMedia", D::new().file("代理.mov"))
                        .dir("CacheClip", D::new().file("渲染.mxf"))
                        .dir("成片", D::new().file("短片.mp4"))
                        .dir("备份", D::new().file("旧版.drp")),
                )
                .dir(
                    "相册工具",
                    D::new()
                        .file("package.json")
                        .dir("src", D::new().file("main.rs"))
                        .dir(
                            "node_modules",
                            D::new().dir("package4", D::new().file("package.json")),
                        )
                        .dir("dist", D::new().file("bundle.js")),
                )
                .dir(
                    "湖畔小屋",
                    D::new()
                        .file("室内.blend")
                        .dir("textures", D::new().file("木纹.png")),
                ),
        )
        .dir(
            "DaVinci Resolve",
            D::new()
                .dir("ProxyMedia", D::new().file("镜头.mov"))
                .dir("CacheClip", D::new().file("片段.mxf")),
        )
        .dir(
            "Resolve Disk Database",
            D::new().dir(
                "Users",
                D::new().dir(
                    "演示",
                    D::new().dir("Projects", D::new().file("Project.db")),
                ),
            ),
        )
        .dir(
            "用户",
            D::new().dir(
                "AppData",
                D::new().dir(
                    "Roaming",
                    D::new().dir(
                        "Prism Studio",
                        D::new().dir("GPUCache", D::new().file("data_1")),
                    ),
                ),
            ),
        )
        .dir(
            "QQMusicCache",
            D::new()
                .files(&["stream.cache", "专辑.flac", "未知.dat"])
                .dir("Lyric", D::new().file("歌词.lrc")),
        )
        .dir("公共素材库", D::new().file("城市航拍.mov"))
        .dir("下载", D::new().files(&["单个模型.max", "standalone.html"]));

    let out = run(&tree, demo_library_apps(), &CiMap::new(), None);

    // --- CLS-02 剪辑工程 ---
    let clip = out.folder("创作\\海边的一天");
    let clip_b = clip.boundary.as_ref().unwrap();
    assert_eq!(clip_b.category, CAT_PROJECT);
    assert_eq!(clip_b.role, "剪辑工程");
    assert_eq!(clip_b.related, "resolve");
    assert_eq!(clip_b.reason, "剪辑工程 · 工程文件与配套目录结构");
    assert_eq!(
        out.own("创作\\海边的一天\\素材\\清晨.mov").category,
        CAT_PROJECT
    );
    assert_eq!(out.own("创作\\海边的一天\\素材\\清晨.mov").role, "原始素材");
    assert_eq!(
        out.own("创作\\海边的一天\\ProxyMedia\\代理.mov").role,
        "代理媒体"
    );
    assert_eq!(out.own("创作\\海边的一天\\备份\\旧版.drp").role, "工程备份");
    assert_eq!(out.own("创作\\海边的一天\\成片\\短片.mp4").role, "导出成品");
    for name in ["素材", "ProxyMedia", "备份", "成片"] {
        assert_eq!(
            out.own(&format!(
                "创作\\海边的一天\\{name}\\{}",
                match name {
                    "素材" => "清晨.mov",
                    "ProxyMedia" => "代理.mov",
                    "备份" => "旧版.drp",
                    _ => "短片.mp4",
                }
            ))
            .category,
            CAT_PROJECT
        );
    }

    // 独立 Resolve 软件数据目录：登记 + 结构 → 代理/渲染缓存
    let proxy = out.own("DaVinci Resolve\\ProxyMedia\\镜头.mov");
    assert_eq!(proxy.category, CAT_APP);
    assert_eq!(proxy.owner, "resolve");
    assert_eq!(proxy.title, "DaVinci Resolve");
    assert_eq!(proxy.role, "代理媒体");
    assert!(out.folder("DaVinci Resolve\\ProxyMedia").protect);
    let render = out.own("DaVinci Resolve\\CacheClip\\片段.mxf");
    assert_eq!(render.category, CAT_APP);
    assert_eq!(render.role, "渲染缓存");

    // 工程数据库
    let db = out.own("Resolve Disk Database\\Users\\演示\\Projects\\Project.db");
    assert_eq!(db.category, CAT_PROJECT);
    assert_eq!(db.role, "工程数据库");
    assert_eq!(db.related, "resolve");
    assert!(out.folder("Resolve Disk Database").protect);

    // AppData 生成名（Prism Studio）→ 应用数据 → GPUCache 缓存角色
    let cache = out.own("用户\\AppData\\Roaming\\Prism Studio\\GPUCache\\data_1");
    assert_eq!(cache.category, CAT_APP);
    assert_eq!(cache.owner, "prism");
    assert_eq!(cache.title, "Prism Studio");
    assert_eq!(cache.role, "应用缓存（只读）");
    let appdata_dir = out
        .folder("用户\\AppData\\Roaming\\Prism Studio")
        .boundary
        .clone()
        .unwrap();
    assert_eq!(appdata_dir.role, "应用数据");
    assert_eq!(appdata_dir.reason, "软件全名与应用数据位置及目录结构匹配。");

    // --- CLS-03 QQ 音乐缓存：歌曲/缓存/未知各归其位 ---
    let qq = out.folder("QQMusicCache");
    assert_eq!(qq.boundary.as_ref().unwrap().category, CAT_APP);
    assert_eq!(qq.boundary.as_ref().unwrap().owner, "qq");
    assert_eq!(qq.boundary.as_ref().unwrap().role, "音乐缓存候选");
    assert!(qq.protect);
    let stream = out.own("QQMusicCache\\stream.cache");
    assert_eq!(stream.category, CAT_APP);
    assert_eq!(stream.role, "音乐缓存（只读）");
    assert_eq!(stream.owner, "qq");
    let idx = out.own("QQMusicCache\\stream.cache");
    assert_eq!(idx.title, "QQ 音乐");
    let song = out.own("QQMusicCache\\专辑.flac");
    assert_eq!(song.category, CAT_MUSIC);
    assert_eq!(song.title, "QQ 音乐 · 歌曲与离线资料");
    assert_eq!(song.role, "歌曲与离线资料");
    assert_eq!(song.owner, "music:qq");
    assert_eq!(song.related, "qq");
    let unknown = out.own("QQMusicCache\\未知.dat");
    assert_eq!(unknown.category, CAT_PENDING);
    assert_eq!(unknown.role, "待确认");
    assert_eq!(unknown.title, "QQ 音乐 · 待确认");
    assert_eq!(unknown.owner, "qq-pending:qq");
    assert_eq!(unknown.related, "qq");
    let lrc = out.own("QQMusicCache\\Lyric\\歌词.lrc");
    assert_eq!(lrc.category, CAT_APP);
    assert_eq!(lrc.role, "歌词与封面");
    assert_eq!(lrc.owner, "qq");

    // --- CLS-04 开发 / 建模 / 设计工程与依赖排除 ---
    let album = out.folder("创作\\相册工具");
    assert_eq!(album.boundary.as_ref().unwrap().role, "开发工程");
    let dep = out.own("创作\\相册工具\\node_modules\\package4\\package.json");
    assert_eq!(dep.role, "项目依赖");
    assert_eq!(dep.category, CAT_PROJECT);
    let dist = out.own("创作\\相册工具\\dist\\bundle.js");
    assert_eq!(dist.role, "构建产物");
    assert_eq!(dist.category, CAT_PROJECT);
    let src = out.own("创作\\相册工具\\src\\main.rs");
    assert_eq!(src.category, CAT_PROJECT);
    assert_eq!(src.role, "开发工程");

    let lake = out.folder("创作\\湖畔小屋");
    assert_eq!(lake.boundary.as_ref().unwrap().role, "建模工程");
    let blend = out.own("创作\\湖畔小屋\\室内.blend");
    assert_eq!(blend.category, CAT_PROJECT);
    assert_eq!(blend.role, "工程文件");
    let texture = out.own("创作\\湖畔小屋\\textures\\木纹.png");
    assert_eq!(texture.category, CAT_PROJECT);
    assert_eq!(texture.role, "原始素材");

    // 公共素材库 → 媒体；素材目录下的媒体文件仍按文件类型归媒体
    let public = out.own("公共素材库\\城市航拍.mov");
    assert_eq!(public.category, CAT_VIDEO);
    assert_eq!(public.title, "公共素材库");
    assert!(public.owner.starts_with("library:"));
    assert_eq!(public.role, "公共素材库");

    // 下载目录：交换格式文件仅凭扩展名 → 疑似项目（待确认）；单独 HTML 文档 → 文档
    let max = out.own("下载\\单个模型.max");
    assert_eq!(max.category, CAT_PENDING);
    assert_eq!(max.role, "疑似项目");
    assert_eq!(max.title, "下载");
    assert!(max.owner.starts_with("candidate:"));
    let html = out.own("下载\\standalone.html");
    assert_eq!(html.category, CAT_DOCS);
}
