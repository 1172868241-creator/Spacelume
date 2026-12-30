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

// ---------------------------------------------------------------------------
// 微信/QQ 自定义缓存目录（docs/scope.md §4.15）
// ---------------------------------------------------------------------------

const WECHAT_APP_ID: &str = "app:wechat-demo";
const QQ_APP_ID: &str = "app:qq-demo";
const WECHAT_REASON: &str = "微信自定义存储目录，聊天与用户资料只读保护";
const QQ_REASON: &str = "QQ 自定义存储目录，聊天与用户资料只读保护";
const XWECHAT_REASON: &str = "微信账户数据结构，个人资料只读保护";

fn im_apps() -> Vec<Installed> {
    vec![
        with_root(
            app(
                WECHAT_APP_ID,
                "微信",
                "腾讯",
                "应用程序\\微信\\Weixin.exe",
                "桌面应用",
            ),
            "应用程序\\微信",
            "应用本体",
            "测试登记",
        ),
        with_root(
            app(QQ_APP_ID, "QQ", "腾讯", "应用程序\\QQ\\QQ.exe", "桌面应用"),
            "应用程序\\QQ",
            "应用本体",
            "测试登记",
        ),
    ]
}

fn assert_im_dir(out: &Output, rel: &str, owner: &str, title: &str, reason: &str) {
    let b = out
        .folder(rel)
        .boundary
        .as_ref()
        .unwrap_or_else(|| panic!("目录缺少归属边界：{rel}"));
    assert_eq!(b.category, CAT_APP, "{rel}");
    assert_eq!(b.owner, owner, "{rel}");
    assert_eq!(b.title, title, "{rel}");
    assert_eq!(b.role, "聊天与用户资料", "{rel}");
    assert_eq!(b.reason, reason, "{rel}");
}

fn assert_im_file(out: &Output, rel: &str, owner: &str, title: &str, reason: &str) {
    let o = out.own(rel);
    assert_eq!(o.category, CAT_APP, "{rel}");
    assert_eq!(o.owner, owner, "{rel}");
    assert_eq!(o.title, title, "{rel}");
    assert_eq!(o.role, "聊天与用户资料", "{rel}");
    assert_eq!(o.reason, reason, "{rel}");
}

#[test]
fn companion_custom_wechat_files_tree_merges_installed_wechat() {
    let tree = D::new().dir(
        "自定义目录",
        D::new()
            .dir(
                "WeChat Files",
                D::new()
                    .dir(
                        "wxid_demo",
                        D::new()
                            .dir(
                                "FileStorage",
                                D::new()
                                    .dir("Image", D::new().file("照片.jpg"))
                                    .dir("Video", D::new().file("视频.mp4"))
                                    .file("未知.xyz"),
                            )
                            .dir("Tencent Files", D::new().file("跨名文件.png")),
                    )
                    .dir("WMPF", D::new().dir("Applet", D::new().file("小程序.png")))
                    .dir("Applet", D::new().file("小程序2.png"))
                    .dir(
                        "All Users",
                        D::new().dir("config", D::new().file("配置.dat")),
                    )
                    .file("顶层未知.unknown"),
            )
            .dir("普通图片", D::new().file("a.jpg"))
            .dir("其他目录", D::new().file("b.xyz")),
    );

    let out = run(&tree, im_apps(), &CiMap::new(), None);

    // 任意父目录下的固定目录名 WeChat Files：整棵子树归微信并只读保护
    let wechat = out.folder("自定义目录\\WeChat Files");
    assert!(wechat.protect);
    assert_im_dir(
        &out,
        "自定义目录\\WeChat Files",
        WECHAT_APP_ID,
        "微信",
        WECHAT_REASON,
    );
    for rel in [
        "自定义目录\\WeChat Files\\wxid_demo",
        "自定义目录\\WeChat Files\\wxid_demo\\FileStorage",
        "自定义目录\\WeChat Files\\wxid_demo\\FileStorage\\Image",
        "自定义目录\\WeChat Files\\wxid_demo\\FileStorage\\Video",
        "自定义目录\\WeChat Files\\wxid_demo\\Tencent Files",
        "自定义目录\\WeChat Files\\WMPF",
        "自定义目录\\WeChat Files\\WMPF\\Applet",
        "自定义目录\\WeChat Files\\Applet",
        "自定义目录\\WeChat Files\\All Users",
        "自定义目录\\WeChat Files\\All Users\\config",
    ] {
        assert_im_dir(&out, rel, WECHAT_APP_ID, "微信", WECHAT_REASON);
    }
    for rel in [
        "自定义目录\\WeChat Files\\wxid_demo\\FileStorage\\Image\\照片.jpg",
        "自定义目录\\WeChat Files\\wxid_demo\\FileStorage\\Video\\视频.mp4",
        "自定义目录\\WeChat Files\\wxid_demo\\FileStorage\\未知.xyz",
        "自定义目录\\WeChat Files\\wxid_demo\\Tencent Files\\跨名文件.png",
        "自定义目录\\WeChat Files\\WMPF\\Applet\\小程序.png",
        "自定义目录\\WeChat Files\\Applet\\小程序2.png",
        "自定义目录\\WeChat Files\\All Users\\config\\配置.dat",
        "自定义目录\\WeChat Files\\顶层未知.unknown",
    ] {
        assert_im_file(&out, rel, WECHAT_APP_ID, "微信", WECHAT_REASON);
    }
    // 已归属微信的边界内的 Tencent Files 不抢归 QQ，继承微信
    assert_im_dir(
        &out,
        "自定义目录\\WeChat Files\\wxid_demo\\Tencent Files",
        WECHAT_APP_ID,
        "微信",
        WECHAT_REASON,
    );
    // 自定义根及其它兄弟目录不被误归为应用，仍按原规则
    assert!(
        out.folder("自定义目录")
            .boundary
            .as_ref()
            .is_none_or(|b| b.owner != WECHAT_APP_ID && b.owner != QQ_APP_ID)
    );
    assert_eq!(out.own("自定义目录\\普通图片\\a.jpg").category, CAT_PHOTO);
    assert_eq!(out.own("自定义目录\\其他目录\\b.xyz").category, CAT_PENDING);
}

#[test]
fn companion_custom_tencent_files_tree_merges_installed_qq() {
    let tree = D::new().dir(
        "自定义目录",
        D::new()
            .dir(
                "Tencent Files",
                D::new()
                    .dir(
                        "123456789",
                        D::new()
                            .dir("Image", D::new().file("照片.png"))
                            .dir("Video", D::new().file("视频.mp4"))
                            .file("未知.xyz"),
                    )
                    .dir("12345", D::new().file("短号未知.dat"))
                    .dir(
                        "nt_qq",
                        D::new()
                            .dir("global", D::new().file("nt_data.dat"))
                            .dir("nt_db", D::new().file("nt.db")),
                    )
                    .dir("All Users", D::new().file("配置.ini")),
            )
            .dir("普通视频", D::new().file("v.mp4")),
    );

    let out = run(&tree, im_apps(), &CiMap::new(), None);

    let qq = out.folder("自定义目录\\Tencent Files");
    assert!(qq.protect);
    assert_im_dir(
        &out,
        "自定义目录\\Tencent Files",
        QQ_APP_ID,
        "QQ",
        QQ_REASON,
    );
    for rel in [
        "自定义目录\\Tencent Files\\123456789",
        "自定义目录\\Tencent Files\\123456789\\Image",
        "自定义目录\\Tencent Files\\123456789\\Video",
        "自定义目录\\Tencent Files\\12345",
        "自定义目录\\Tencent Files\\nt_qq",
        "自定义目录\\Tencent Files\\nt_qq\\global",
        "自定义目录\\Tencent Files\\nt_qq\\nt_db",
        "自定义目录\\Tencent Files\\All Users",
    ] {
        assert_im_dir(&out, rel, QQ_APP_ID, "QQ", QQ_REASON);
    }
    for rel in [
        "自定义目录\\Tencent Files\\123456789\\Image\\照片.png",
        "自定义目录\\Tencent Files\\123456789\\Video\\视频.mp4",
        "自定义目录\\Tencent Files\\123456789\\未知.xyz",
        "自定义目录\\Tencent Files\\12345\\短号未知.dat",
        "自定义目录\\Tencent Files\\nt_qq\\global\\nt_data.dat",
        "自定义目录\\Tencent Files\\nt_qq\\nt_db\\nt.db",
        "自定义目录\\Tencent Files\\All Users\\配置.ini",
    ] {
        assert_im_file(&out, rel, QQ_APP_ID, "QQ", QQ_REASON);
    }
    assert_eq!(out.own("自定义目录\\普通视频\\v.mp4").category, CAT_VIDEO);
}

#[test]
fn companion_existing_xwechat_and_qq_files_rules_still_hit() {
    let tree = D::new().dir(
        "自定义目录",
        D::new()
            .dir(
                "xwechat_files",
                D::new()
                    .dir("all_users", D::new().file("账户.dat"))
                    .dir("wxid_demo", D::new().file("照片.jpg")),
            )
            .dir(
                "QQ Files",
                D::new().dir(
                    "Tencent Files",
                    D::new().dir(
                        "123456789",
                        D::new().dir("Image", D::new().file("图片.jpg")),
                    ),
                ),
            ),
    );

    let out = run(&tree, im_apps(), &CiMap::new(), None);

    // 既有微信 4.x 结构：xwechat_files（all_users + wxid_）仍识别为微信
    assert!(out.folder("自定义目录\\xwechat_files").protect);
    assert_im_dir(
        &out,
        "自定义目录\\xwechat_files",
        WECHAT_APP_ID,
        "微信",
        XWECHAT_REASON,
    );
    for rel in [
        "自定义目录\\xwechat_files\\all_users",
        "自定义目录\\xwechat_files\\wxid_demo",
    ] {
        assert_im_dir(&out, rel, WECHAT_APP_ID, "微信", XWECHAT_REASON);
    }
    for rel in [
        "自定义目录\\xwechat_files\\all_users\\账户.dat",
        "自定义目录\\xwechat_files\\wxid_demo\\照片.jpg",
    ] {
        assert_im_file(&out, rel, WECHAT_APP_ID, "微信", XWECHAT_REASON);
    }

    // 既有 QQ Files\Tencent Files 继续识别为 QQ
    assert!(out.folder("自定义目录\\QQ Files\\Tencent Files").protect);
    assert_im_dir(
        &out,
        "自定义目录\\QQ Files\\Tencent Files",
        QQ_APP_ID,
        "QQ",
        QQ_REASON,
    );
    for rel in [
        "自定义目录\\QQ Files\\Tencent Files\\123456789",
        "自定义目录\\QQ Files\\Tencent Files\\123456789\\Image",
    ] {
        assert_im_dir(&out, rel, QQ_APP_ID, "QQ", QQ_REASON);
    }
    assert_im_file(
        &out,
        "自定义目录\\QQ Files\\Tencent Files\\123456789\\Image\\图片.jpg",
        QQ_APP_ID,
        "QQ",
        QQ_REASON,
    );
}

#[test]
fn companion_wechat_qq_dirs_require_installed_app() {
    let tree = D::new().dir(
        "自定义目录",
        D::new()
            .dir("WeChat Files", D::new().file("照片.jpg").file("未知.xyz"))
            .dir("Tencent Files", D::new().file("视频.mp4").file("未知.xyz"))
            .dir(
                "xwechat_files",
                D::new()
                    .dir("all_users", D::new())
                    .dir("wxid_demo", D::new().file("照片.jpg")),
            )
            .dir(
                "QQ Files",
                D::new().dir(
                    "Tencent Files",
                    D::new().dir("123456789", D::new().file("视频.mp4")),
                ),
            ),
    );

    // 未登记微信/QQ 产品：不认这两个目录，也不新建 local-app: 伪应用
    let out = run(&tree, Vec::new(), &CiMap::new(), None);

    for rel in [
        "自定义目录\\WeChat Files",
        "自定义目录\\Tencent Files",
        "自定义目录\\xwechat_files",
        "自定义目录\\QQ Files\\Tencent Files",
    ] {
        let f = out.folder(rel);
        assert!(!f.protect, "{rel}");
        assert!(f.boundary.is_none(), "{rel} 不应建立应用边界");
    }
    assert_eq!(
        out.own("自定义目录\\WeChat Files\\照片.jpg").category,
        CAT_PHOTO
    );
    assert_eq!(
        out.own("自定义目录\\WeChat Files\\未知.xyz").category,
        CAT_PENDING
    );
    assert_eq!(
        out.own("自定义目录\\Tencent Files\\视频.mp4").category,
        CAT_VIDEO
    );
    assert_eq!(
        out.own("自定义目录\\Tencent Files\\未知.xyz").category,
        CAT_PENDING
    );
    assert_eq!(
        out.own("自定义目录\\xwechat_files\\wxid_demo\\照片.jpg")
            .category,
        CAT_PHOTO
    );
    assert_eq!(
        out.own("自定义目录\\QQ Files\\Tencent Files\\123456789\\视频.mp4")
            .category,
        CAT_VIDEO
    );
    assert!(
        out.files
            .values()
            .all(|o| !o.owner.starts_with("local-app:"))
    );
}

#[test]
fn companion_wechat_qq_names_are_case_insensitive_and_dirs_only() {
    let tree = D::new().dir(
        "自定义目录",
        D::new()
            .dir(
                "wechat files",
                D::new().dir("wxid_demo", D::new().file("照片.jpg")),
            )
            .dir(
                "tencent files",
                D::new().dir("nt_qq", D::new().file("视频.mp4")),
            )
            .dir("WECHAT FILES", D::new().file("未知.dat"))
            .dir("TENCENT FILES", D::new().file("未知2.dat"))
            .dir(
                "文件同名测试",
                D::new().file("WeChat Files").file("Tencent Files"),
            ),
    );

    let out = run(&tree, im_apps(), &CiMap::new(), None);

    // 固定目录名忽略大小写
    for rel in ["自定义目录\\wechat files", "自定义目录\\WECHAT FILES"] {
        assert!(out.folder(rel).protect, "{rel}");
        assert_im_dir(&out, rel, WECHAT_APP_ID, "微信", WECHAT_REASON);
    }
    assert_im_file(
        &out,
        "自定义目录\\wechat files\\wxid_demo\\照片.jpg",
        WECHAT_APP_ID,
        "微信",
        WECHAT_REASON,
    );
    assert_im_file(
        &out,
        "自定义目录\\WECHAT FILES\\未知.dat",
        WECHAT_APP_ID,
        "微信",
        WECHAT_REASON,
    );
    for rel in ["自定义目录\\tencent files", "自定义目录\\TENCENT FILES"] {
        assert!(out.folder(rel).protect, "{rel}");
        assert_im_dir(&out, rel, QQ_APP_ID, "QQ", QQ_REASON);
    }
    assert_im_file(
        &out,
        "自定义目录\\tencent files\\nt_qq\\视频.mp4",
        QQ_APP_ID,
        "QQ",
        QQ_REASON,
    );
    assert_im_file(
        &out,
        "自定义目录\\TENCENT FILES\\未知2.dat",
        QQ_APP_ID,
        "QQ",
        QQ_REASON,
    );

    // 名为 WeChat Files / Tencent Files 的非目录条目不得命中
    assert!(out.folder("自定义目录\\文件同名测试").boundary.is_none());
    for name in ["WeChat Files", "Tencent Files"] {
        let rel = format!("自定义目录\\文件同名测试\\{name}");
        let o = out.own(&rel);
        assert_eq!(o.category, CAT_PENDING, "{rel}");
        assert_eq!(o.role, "归属不明", "{rel}");
        assert_ne!(o.owner, WECHAT_APP_ID, "{rel}");
        assert_ne!(o.owner, QQ_APP_ID, "{rel}");
        assert!(!o.owner.starts_with("local-app:"), "{rel}");
    }
}

#[test]
fn companion_wechat_qq_names_do_not_take_over_other_app_boundary() {
    let mut apps = im_apps();
    apps.push(with_root(
        app(
            "app:other",
            "其他应用",
            "测试",
            "已登记应用\\Other.exe",
            "桌面应用",
        ),
        "已登记应用",
        "应用本体",
        "测试登记",
    ));
    let tree = D::new().dir(
        "已登记应用",
        D::new()
            .dir("WeChat Files", D::new().file("照片.jpg"))
            .dir("Tencent Files", D::new().file("视频.mp4")),
    );

    let out = run(&tree, apps, &CiMap::new(), None);

    // 位于另一已识别应用边界内：不抢归，继承原应用边界
    let root = out.folder("已登记应用").boundary.as_ref().unwrap();
    assert_eq!(root.owner, "app:other");
    for (dir, file) in [
        (
            "已登记应用\\WeChat Files",
            "已登记应用\\WeChat Files\\照片.jpg",
        ),
        (
            "已登记应用\\Tencent Files",
            "已登记应用\\Tencent Files\\视频.mp4",
        ),
    ] {
        let b = out.folder(dir).boundary.as_ref().unwrap();
        assert_eq!(b.owner, "app:other", "{dir}");
        assert_ne!(b.owner, WECHAT_APP_ID, "{dir}");
        assert_ne!(b.owner, QQ_APP_ID, "{dir}");
        assert_eq!(out.own(file).owner, "app:other", "{file}");
        assert!(!out.folder(dir).protect, "{dir}");
    }
}

// ---------------------------------------------------------------------------
// 通用 AppData 应用数据目录归属（docs/scope.md §4.16）
// ---------------------------------------------------------------------------

fn registered_app(id: &str, name: &str, exe_rel: &str, roots: &[(&str, &str)]) -> Installed {
    let mut a = app(id, name, "测试发布者", exe_rel, "桌面应用");
    for (path, role) in roots {
        a = with_root(a, path, role, "测试登记");
    }
    a
}

fn alice_appdata_tree(local: D, roaming: D, local_low: D) -> D {
    D::new().dir(
        "Users",
        D::new().dir(
            "Alice",
            D::new()
                .dir(
                    "AppData",
                    D::new()
                        .dir("Local", local)
                        .dir("Roaming", roaming)
                        .dir("LocalLow", local_low),
                )
                .dir("Documents", D::new().file("Trae CN")),
        ),
    )
}

fn merge_tree(mut left: D, right: D) -> D {
    left.files.extend(right.files);
    for (name, child) in right.dirs {
        left.dirs.insert(name, child);
    }
    if left.rail.is_none() {
        left.rail = right.rail;
    }
    left
}

fn assert_app_claimed(out: &Output, rel: &str, owner: &str, title: &str) {
    let f = out.folder(rel);
    assert!(f.protect, "{rel} 应受只读保护");
    let b = f
        .boundary
        .as_ref()
        .unwrap_or_else(|| panic!("缺少归属边界：{rel}"));
    assert_eq!(b.category, CAT_APP, "{rel}");
    assert_eq!(b.owner, owner, "{rel}");
    assert_eq!(b.title, title, "{rel}");
    assert_eq!(b.role, "应用数据", "{rel}");
    assert!(b.reason.contains(title), "{rel}：{}", b.reason);
    assert!(b.reason.contains("只读保护"), "{rel}：{}", b.reason);
}

fn assert_app_file(out: &Output, rel: &str, owner: &str) {
    let o = out.own(rel);
    assert_eq!(o.category, CAT_APP, "{rel}");
    assert_eq!(o.owner, owner, "{rel}");
    assert_eq!(o.role, "应用数据", "{rel}");
}

#[test]
fn appdata_links_claim_trae_and_inherit_whole_tree() {
    let tree = merge_tree(
        D::new().dir(
            "Program Files",
            D::new().dir("Trae CN", D::new().file("Trae.exe")),
        ),
        alice_appdata_tree(
            D::new().dir("SiblingLocal", D::new().file("photo.jpg")),
            D::new()
                .dir(
                    "Trae CN",
                    D::new()
                        .file("state.db")
                        .file("image.png")
                        .file("unknown.xyz")
                        .dir("workspace", D::new().file("video.mp4").file("data.bin")),
                )
                .dir("Sibling", D::new().file("photo.jpg").file("unknown.xyz")),
            D::new(),
        ),
    );
    let apps = vec![registered_app(
        "app:trae",
        "TRAE CN (User)",
        "Program Files\\Trae CN\\Trae.exe",
        &[("Program Files\\Trae CN", "应用本体")],
    )];
    let areas = test_areas(&tree, "Users\\Alice");
    let out = run(&tree, apps, &CiMap::new(), Some(areas));

    let rel = "Users\\Alice\\AppData\\Roaming\\Trae CN";
    assert_app_claimed(&out, rel, "app:trae", "TRAE CN (User)");
    assert_eq!(
        out.folder(rel).boundary.as_ref().unwrap().reason,
        "应用数据目录名与已安装应用「TRAE CN (User)」的安装身份匹配，只读保护"
    );
    assert_app_file(&out, &format!("{rel}\\state.db"), "app:trae");
    // 图片与未知格式继承应用边界，不落照片/待确认
    assert_app_file(&out, &format!("{rel}\\image.png"), "app:trae");
    assert_app_file(&out, &format!("{rel}\\unknown.xyz"), "app:trae");
    let workspace = format!("{rel}\\workspace");
    let wb = out.folder(&workspace).boundary.as_ref().unwrap();
    assert_eq!(wb.category, CAT_APP);
    assert_eq!(wb.owner, "app:trae");
    assert_eq!(wb.role, "应用数据");
    assert_app_file(&out, &format!("{workspace}\\video.mp4"), "app:trae");
    assert_app_file(&out, &format!("{workspace}\\data.bin"), "app:trae");

    // 同根兄弟普通目录不受影响
    let sibling = "Users\\Alice\\AppData\\Roaming\\Sibling";
    assert!(
        out.folder(sibling)
            .boundary
            .as_ref()
            .is_none_or(|b| b.owner != "app:trae")
    );
    assert_eq!(
        out.own(&format!("{sibling}\\photo.jpg")).category,
        CAT_PENDING
    );
    assert_eq!(
        out.own(&format!("{sibling}\\unknown.xyz")).category,
        CAT_PENDING
    );
    let local_sibling = "Users\\Alice\\AppData\\Local\\SiblingLocal";
    assert_eq!(
        out.own(&format!("{local_sibling}\\photo.jpg")).category,
        CAT_PENDING
    );
    assert_ne!(
        out.own(&format!("{local_sibling}\\photo.jpg")).owner,
        "app:trae"
    );
}

#[test]
fn appdata_links_second_batch_aliases_and_scopes() {
    let tree = merge_tree(
        D::new(),
        alice_appdata_tree(
            D::new()
                .dir("com.ugreen.desktop-updater", D::new().file("data.bin"))
                .dir("ugreen_nas-updater", D::new().file("data.bin"))
                .dir("lx-music-desktop-updater", D::new().file("data.bin"))
                .dir("comfyui-desktop-2-updater", D::new().file("data.bin"))
                .dir("com.bilingify.readest", D::new().file("data.bin"))
                .dir("Steam", D::new().file("data.bin"))
                .dir("dev.argus.taskmanager", D::new().file("data.bin"))
                .dir("Thunder Network", D::new().file("data.bin"))
                .dir("Arke", D::new().file("data.bin")),
            D::new()
                .dir("UGREEN_Nas_Pro", D::new().file("data.bin"))
                .dir("com.ugreen.desktop", D::new().file("data.bin"))
                .dir(
                    "io.github.clash-verge-rev.clash-verge-rev",
                    D::new().file("data.bin"),
                )
                .dir("lx-music-desktop", D::new().file("data.bin"))
                .dir("Comfy Desktop", D::new().file("data.bin"))
                .dir("com.bilingify.readest", D::new().file("data.bin"))
                .dir("ollama app.exe", D::new().file("data.bin"))
                .dir("PotPlayerMini64", D::new().file("data.bin"))
                .dir("Oray", D::new().file("data.bin"))
                .dir("thunder", D::new().file("data.bin"))
                .dir("baidunetdisk", D::new().file("data.bin"))
                .dir("leigod", D::new().file("data.bin")),
            D::new().dir("leigod", D::new().file("data.bin")),
        ),
    );
    let apps = vec![
        registered_app(
            "app:ugreen",
            "UGREEN NAS",
            "Program Files\\UGREEN NAS\\UGREEN NAS.exe",
            &[("Program Files\\UGREEN NAS", "应用本体")],
        ),
        registered_app(
            "app:clash",
            "Clash Verge",
            "Program Files\\Clash Verge\\Clash Verge.exe",
            &[("Program Files\\Clash Verge", "应用本体")],
        ),
        registered_app(
            "app:lx",
            "lx-music-desktop 2.12.5",
            "Program Files\\lx-music-desktop\\lx-music-desktop.exe",
            &[("Program Files\\lx-music-desktop", "应用本体")],
        ),
        registered_app(
            "app:comfy",
            "Comfy Desktop 1.1.10",
            "Program Files\\Comfy Desktop\\Comfy Desktop.exe",
            &[("Program Files\\Comfy Desktop", "应用本体")],
        ),
        registered_app(
            "app:readest",
            "Readest",
            "Program Files\\Readest\\Readest.exe",
            &[("Program Files\\Readest", "应用本体")],
        ),
        registered_app(
            "app:steam",
            "Steam",
            "Program Files (x86)\\Steam\\steam.exe",
            &[("Program Files (x86)\\Steam", "应用本体")],
        ),
        registered_app(
            "app:argus",
            "Argus",
            "Program Files\\Argus\\Argus.exe",
            &[("Program Files\\Argus", "应用本体")],
        ),
        registered_app(
            "app:ollama",
            "Ollama version 0.40.5",
            "Program Files\\Ollama\\ollama app.exe",
            &[("Program Files\\Ollama", "应用本体")],
        ),
        registered_app(
            "app:potplayer",
            "PotPlayer-64 bit",
            "Program Files\\PotPlayer\\PotPlayer.exe",
            &[("Program Files\\PotPlayer", "应用本体")],
        ),
        registered_app(
            "app:sunlogin",
            "向日葵远程控制",
            "Program Files\\Oray\\AweSun\\AweSun.exe",
            &[("Program Files\\Oray\\AweSun", "应用本体")],
        ),
        registered_app(
            "app:thunder",
            "迅雷",
            "Program Files (x86)\\Thunder Network\\Thunder\\Thunder.exe",
            &[("Program Files (x86)\\Thunder Network\\Thunder", "应用本体")],
        ),
        registered_app(
            "app:baidu",
            "百度网盘",
            "Program Files\\Baidu\\BaiduNetdisk\\BaiduNetdisk.exe",
            &[("Program Files\\Baidu\\BaiduNetdisk", "应用本体")],
        ),
        registered_app(
            "app:leigod",
            "雷神加速器",
            "Program Files\\leigod\\leigod.exe",
            &[("Program Files\\leigod", "应用本体")],
        ),
        registered_app(
            "app:arke",
            "Arke",
            "Program Files\\Arke\\Arke.exe",
            &[("Program Files\\Arke", "应用本体")],
        ),
    ];
    let areas = test_areas(&tree, "Users\\Alice");
    let out = run(&tree, apps, &CiMap::new(), Some(areas));

    let cases = [
        (
            "Users\\Alice\\AppData\\Roaming\\UGREEN_Nas_Pro",
            "app:ugreen",
            "UGREEN NAS",
        ),
        (
            "Users\\Alice\\AppData\\Local\\com.ugreen.desktop-updater",
            "app:ugreen",
            "UGREEN NAS",
        ),
        (
            "Users\\Alice\\AppData\\Roaming\\com.ugreen.desktop",
            "app:ugreen",
            "UGREEN NAS",
        ),
        (
            "Users\\Alice\\AppData\\Local\\ugreen_nas-updater",
            "app:ugreen",
            "UGREEN NAS",
        ),
        (
            "Users\\Alice\\AppData\\Roaming\\io.github.clash-verge-rev.clash-verge-rev",
            "app:clash",
            "Clash Verge",
        ),
        (
            "Users\\Alice\\AppData\\Local\\lx-music-desktop-updater",
            "app:lx",
            "lx-music-desktop 2.12.5",
        ),
        (
            "Users\\Alice\\AppData\\Roaming\\lx-music-desktop",
            "app:lx",
            "lx-music-desktop 2.12.5",
        ),
        (
            "Users\\Alice\\AppData\\Roaming\\Comfy Desktop",
            "app:comfy",
            "Comfy Desktop 1.1.10",
        ),
        (
            "Users\\Alice\\AppData\\Local\\comfyui-desktop-2-updater",
            "app:comfy",
            "Comfy Desktop 1.1.10",
        ),
        (
            "Users\\Alice\\AppData\\Local\\com.bilingify.readest",
            "app:readest",
            "Readest",
        ),
        (
            "Users\\Alice\\AppData\\Roaming\\com.bilingify.readest",
            "app:readest",
            "Readest",
        ),
        ("Users\\Alice\\AppData\\Local\\Steam", "app:steam", "Steam"),
        (
            "Users\\Alice\\AppData\\Local\\dev.argus.taskmanager",
            "app:argus",
            "Argus",
        ),
        (
            "Users\\Alice\\AppData\\Roaming\\ollama app.exe",
            "app:ollama",
            "Ollama version 0.40.5",
        ),
        (
            "Users\\Alice\\AppData\\Roaming\\PotPlayerMini64",
            "app:potplayer",
            "PotPlayer-64 bit",
        ),
        (
            "Users\\Alice\\AppData\\Roaming\\Oray",
            "app:sunlogin",
            "向日葵远程控制",
        ),
        (
            "Users\\Alice\\AppData\\Local\\Thunder Network",
            "app:thunder",
            "迅雷",
        ),
        (
            "Users\\Alice\\AppData\\Roaming\\thunder",
            "app:thunder",
            "迅雷",
        ),
        (
            "Users\\Alice\\AppData\\Roaming\\baidunetdisk",
            "app:baidu",
            "百度网盘",
        ),
        (
            "Users\\Alice\\AppData\\Roaming\\leigod",
            "app:leigod",
            "雷神加速器",
        ),
        (
            "Users\\Alice\\AppData\\LocalLow\\leigod",
            "app:leigod",
            "雷神加速器",
        ),
        ("Users\\Alice\\AppData\\Local\\Arke", "app:arke", "Arke"),
    ];
    for (rel, owner, title) in cases {
        assert_app_claimed(&out, rel, owner, title);
        assert_app_file(&out, &format!("{rel}\\data.bin"), owner);
    }
}

#[test]
fn appdata_links_companion_alias_claims_roaming_wechat_only() {
    let tree = merge_tree(
        D::new(),
        alice_appdata_tree(
            D::new(),
            D::new().dir(
                "Tencent",
                D::new()
                    .dir(
                        "WeChat",
                        D::new().file("Msg.db").file("照片.jpg").file("未知.xyz"),
                    )
                    .dir("WeMeet", D::new().file("data.xyz")),
            ),
            D::new(),
        ),
    );
    let areas = test_areas(&tree, "Users\\Alice");
    let out = run(&tree, im_apps(), &CiMap::new(), Some(areas));

    let wechat = "Users\\Alice\\AppData\\Roaming\\Tencent\\WeChat";
    assert_app_claimed(&out, wechat, WECHAT_APP_ID, "微信");
    for name in ["Msg.db", "照片.jpg", "未知.xyz"] {
        assert_app_file(&out, &format!("{wechat}\\{name}"), WECHAT_APP_ID);
    }

    // 未登记的 WeMeet 不认，保持原分类；Tencent 容器自身不被认领
    let meet = "Users\\Alice\\AppData\\Roaming\\Tencent\\WeMeet";
    assert!(out.folder(meet).boundary.is_none());
    assert!(!out.folder(meet).protect);
    let meet_file = out.own(&format!("{meet}\\data.xyz"));
    assert_ne!(meet_file.category, CAT_APP);
    assert_eq!(meet_file.category, CAT_PENDING);
    assert_ne!(meet_file.owner, WECHAT_APP_ID);
    let tencent = "Users\\Alice\\AppData\\Roaming\\Tencent";
    assert!(out.folder(tencent).boundary.is_none());
    assert!(!out.folder(tencent).protect);
}

#[test]
fn appdata_links_skip_scope_empty_file_offline_msix_and_installed_roots() {
    let tree = merge_tree(
        D::new().dir(
            "Program Files",
            D::new()
                .dir("EmptyTarget", D::new().file("EmptyTarget.exe"))
                .dir("OfflineOnly", D::new().file("OfflineOnly.exe"))
                .dir(
                    "Google",
                    D::new().dir(
                        "Chrome",
                        D::new().dir("Application", D::new().file("chrome.exe")),
                    ),
                ),
        ),
        alice_appdata_tree(
            D::new()
                .dir(
                    "Programs",
                    D::new().dir("Common", D::new().file("data.xyz")),
                )
                .dir(
                    "Packages",
                    D::new()
                        .dir("Demo", D::new().file("data.xyz"))
                        .dir("OtherSub", D::new().file("data.xyz")),
                )
                .dir(
                    "Google",
                    D::new().dir(
                        "Chrome",
                        D::new().dir("User Data", D::new().file("data.xyz")),
                    ),
                )
                .dir(
                    "SomeVendor",
                    D::new().dir("Trae CN", D::new().file("data.xyz")),
                )
                .dir("EmptyTarget", D::new())
                .dir("OfflineOnly", D::new().file("data.xyz"))
                .dir("MsixThing", D::new().file("data.xyz"))
                .dir(
                    "Microsoft",
                    D::new().dir(
                        "Windows",
                        D::new().dir("Explorer", D::new().file("iconcache_16.db")),
                    ),
                ),
            D::new()
                .dir("Trae CN", D::new())
                .dir("EmptyTarget", D::new())
                .dir("OfflineOnly", D::new().file("data.xyz"))
                .dir("MsixThing", D::new().file("data.xyz"))
                .dir("Microsoft", D::new().file("data.xyz"))
                .dir(
                    "baidu",
                    D::new().dir(
                        "BaiduNetdisk",
                        D::new().file("BaiduNetdisk.exe").file("data.bin"),
                    ),
                ),
            D::new().dir(
                "SomeVendor",
                D::new().dir("Trae CN", D::new().file("data.xyz")),
            ),
        ),
    );

    let mut offline = registered_app(
        "app:offline",
        "OfflineOnly",
        "Program Files\\OfflineOnly\\OfflineOnly.exe",
        &[("Program Files\\OfflineOnly", "应用本体")],
    );
    offline.offline = true;
    let msix = with_root(
        Installed {
            id: "msix:demo".to_owned(),
            name: "MsixThing".to_owned(),
            kind: "商店应用".to_owned(),
            source: "测试登记".to_owned(),
            ..Installed::default()
        },
        "Users\\Alice\\AppData\\Local\\Packages\\Demo",
        "应用本体",
        "测试登记",
    );
    let apps = vec![
        registered_app(
            "app:trae",
            "TRAE CN (User)",
            "Program Files\\Trae CN\\Trae.exe",
            &[("Program Files\\Trae CN", "应用本体")],
        ),
        registered_app(
            "app:empty",
            "EmptyTarget",
            "Program Files\\EmptyTarget\\EmptyTarget.exe",
            &[("Program Files\\EmptyTarget", "应用本体")],
        ),
        offline,
        msix,
        registered_app(
            "app:google",
            "Google Chrome",
            "Program Files\\Google\\Chrome\\Application\\chrome.exe",
            &[
                ("Program Files\\Google\\Chrome\\Application", "应用本体"),
                (
                    "Users\\Alice\\AppData\\Local\\Google\\Chrome\\User Data",
                    "浏览器数据",
                ),
            ],
        ),
        registered_app(
            "app:office",
            "Microsoft Office",
            "Program Files\\Microsoft Office\\root\\Office16\\WINWORD.EXE",
            &[("Program Files\\Microsoft Office", "应用本体")],
        ),
        registered_app(
            "app:baidu-root",
            "百度网盘",
            "Users\\Alice\\AppData\\Roaming\\baidu\\BaiduNetdisk\\BaiduNetdisk.exe",
            &[(
                "Users\\Alice\\AppData\\Roaming\\baidu\\BaiduNetdisk",
                "应用本体",
            )],
        ),
    ];
    let areas = test_areas(&tree, "Users\\Alice");
    let out = run(&tree, apps, &CiMap::new(), Some(areas));

    // Local/LocalLow 的二级目录不认（即便叶子名与别名一致）
    for rel in [
        "Users\\Alice\\AppData\\Local\\Programs\\Common",
        "Users\\Alice\\AppData\\Local\\Packages\\OtherSub",
        "Users\\Alice\\AppData\\Local\\SomeVendor\\Trae CN",
        "Users\\Alice\\AppData\\LocalLow\\SomeVendor\\Trae CN",
    ] {
        assert!(out.folder(rel).boundary.is_none(), "{rel} 不应被通用层认领");
    }
    // MSIX 登记根由既有 root 逻辑识别为应用本体，不是通用层认领的「应用数据」
    let msix_root = out.folder("Users\\Alice\\AppData\\Local\\Packages\\Demo");
    let mb = msix_root.boundary.as_ref().unwrap();
    assert_eq!(mb.owner, "msix:demo");
    assert_ne!(mb.role, "应用数据");
    // Local\Programs / Local\Packages / Local\Microsoft / Local\Google 等容器/祖先不认
    for rel in [
        "Users\\Alice\\AppData\\Local\\Programs",
        "Users\\Alice\\AppData\\Local\\Packages",
        "Users\\Alice\\AppData\\Local\\Microsoft",
        "Users\\Alice\\AppData\\Roaming\\Microsoft",
        "Users\\Alice\\AppData\\Local\\Google",
    ] {
        assert!(out.folder(rel).boundary.is_none(), "{rel} 不应被通用层认领");
    }
    // 空目录、离线应用、MSIX 应用不认
    for rel in [
        "Users\\Alice\\AppData\\Roaming\\Trae CN",
        "Users\\Alice\\AppData\\Local\\EmptyTarget",
        "Users\\Alice\\AppData\\Roaming\\EmptyTarget",
        "Users\\Alice\\AppData\\Local\\OfflineOnly",
        "Users\\Alice\\AppData\\Roaming\\OfflineOnly",
        "Users\\Alice\\AppData\\Local\\MsixThing",
        "Users\\Alice\\AppData\\Roaming\\MsixThing",
    ] {
        let f = out.folder(rel);
        assert!(f.boundary.is_none(), "{rel} 不应建立应用边界");
        assert!(!f.protect, "{rel} 不应受通用层只读保护");
    }
    // 文件条目不进入规则：普通文档文件同名目录也不归应用
    let doc = out.own("Users\\Alice\\Documents\\Trae CN");
    assert_ne!(doc.category, CAT_APP);
    assert_ne!(doc.owner, "app:trae");

    // 安装根自身保持既有应用本体识别，其祖先不被通用层抢占
    let root = out.folder("Users\\Alice\\AppData\\Roaming\\baidu\\BaiduNetdisk");
    assert!(!root.protect);
    let rb = root.boundary.as_ref().unwrap();
    assert_eq!(rb.category, CAT_APP);
    assert_eq!(rb.owner, "app:baidu-root");
    assert_eq!(rb.title, "百度网盘");
    assert_eq!(rb.role, "应用本体");
    assert_ne!(rb.role, "应用数据");
    let root_file = out.own("Users\\Alice\\AppData\\Roaming\\baidu\\BaiduNetdisk\\data.bin");
    assert_eq!(root_file.category, CAT_APP);
    assert_eq!(root_file.owner, "app:baidu-root");
    assert_ne!(root_file.role, "应用数据");
    let baidu_parent = out.folder("Users\\Alice\\AppData\\Roaming\\baidu");
    assert!(baidu_parent.boundary.is_none());
    assert!(!baidu_parent.protect);
}

#[test]
fn appdata_links_skip_verified_anchor_ancestors_and_shared_tokens() {
    let tree = merge_tree(
        D::new(),
        alice_appdata_tree(
            D::new()
                .dir(
                    "NVIDIA",
                    D::new().dir("SomeData", D::new().file("data.bin")),
                )
                .dir(
                    "NVIDIA Corporation",
                    D::new().dir("NVIDIA Overlay", D::new().file("data.bin")),
                ),
            D::new().dir(
                "NVIDIA",
                D::new().dir("ComputeCache", D::new().file("data.bin")),
            ),
            D::new(),
        ),
    );

    // 已验证锚点 Local\NVIDIA\GLCache 的祖先 Local\NVIDIA 不被通用层认领
    let anchor_apps = vec![registered_app(
        "app:nv-only",
        "NVIDIA",
        "Program Files\\NVIDIA\\NVIDIA.exe",
        &[("Program Files\\NVIDIA", "应用本体")],
    )];
    let areas = test_areas(&tree, "Users\\Alice");
    let anchor_out = run(&tree, anchor_apps, &CiMap::new(), Some(areas.clone()));
    let nvidia = anchor_out.folder("Users\\Alice\\AppData\\Local\\NVIDIA");
    assert!(nvidia.boundary.is_none());
    assert!(!nvidia.protect);

    // 多应用共享 token（NVIDIA）歧义跳过，整棵子树均不认领
    let shared_apps = vec![
        registered_app(
            "app:nv-a",
            "NVIDIA App",
            "Program Files\\NVIDIA Corporation\\NVIDIA App\\NVIDIA App.exe",
            &[("Program Files\\NVIDIA Corporation\\NVIDIA App", "应用本体")],
        ),
        registered_app(
            "app:nv-b",
            "NVIDIA 图形驱动程序 560.94",
            "Program Files\\NVIDIA Corporation\\NVIDIA.exe",
            &[("Program Files\\NVIDIA Corporation\\NVIDIA", "应用本体")],
        ),
    ];
    let out = run(&tree, shared_apps, &CiMap::new(), Some(areas));
    for rel in [
        "Users\\Alice\\AppData\\Local\\NVIDIA Corporation",
        "Users\\Alice\\AppData\\Local\\NVIDIA Corporation\\NVIDIA Overlay",
        "Users\\Alice\\AppData\\Roaming\\NVIDIA",
        "Users\\Alice\\AppData\\Roaming\\NVIDIA\\ComputeCache",
    ] {
        let f = out.folder(rel);
        assert!(f.boundary.is_none(), "{rel} 不应被歧义认领");
        assert!(!f.protect, "{rel} 不应受通用层只读保护");
    }
    assert_eq!(
        out.own("Users\\Alice\\AppData\\Roaming\\NVIDIA\\ComputeCache\\data.bin")
            .category,
        CAT_PENDING
    );
}

// ---------------------------------------------------------------------------
// 华硕奥创组件归属（docs/scope.md §4.17）
// ---------------------------------------------------------------------------

const ARMOURY_EVIDENCE: &str = "华硕奥创（Armoury Crate）硬件控制、灯效与系统组件目录，只读保护";

fn armoury_msix_apps() -> (Installed, Installed) {
    let main = Installed {
        id: "msix:B9ECED6F.ArmouryCrate_test".to_owned(),
        name: "Armoury Crate".to_owned(),
        package_family: "B9ECED6F.ArmouryCrate_qmba6cd70vzyy".to_owned(),
        kind: "商店应用".to_owned(),
        source: "测试登记".to_owned(),
        ..Installed::default()
    };
    let sub = Installed {
        id: "msix:ASUSAmbientHAL64_test".to_owned(),
        name: "Armoury Crate".to_owned(),
        package_family: "ASUSAmbientHAL64_test".to_owned(),
        kind: "商店应用".to_owned(),
        source: "测试登记".to_owned(),
        ..Installed::default()
    };
    (main, sub)
}

fn armoury_framework_app() -> Installed {
    registered_app(
        "app:asus-framework",
        "ASUS Framework Service",
        "Program Files (x86)\\ASUS\\ArmouryDevice\\ArmouryDevice.exe",
        &[("Program Files (x86)\\ASUS\\ArmouryDevice", "应用本体")],
    )
}

fn asus_tree() -> D {
    D::new()
        .dir(
            "ProgramData",
            D::new()
                .dir(
                    "ASUS",
                    D::new()
                        .file("组件.dat")
                        .file("图片.png")
                        .dir("Aac", D::new().file("fan.dat"))
                        .dir("AURA", D::new().dir("ASUS", D::new().file("nested.dat"))),
                )
                .dir("Other", D::new().file("other.dat")),
        )
        .dir(
            "Program Files",
            D::new()
                .dir("ASUS", D::new().dir("AI Suite III", D::new().file("a.dat")))
                .dir("Windows Kits", D::new().file("kit.dat"))
                .dir("OtherApp", D::new().file("other.dat")),
        )
        .dir(
            "Program Files (x86)",
            D::new()
                .dir(
                    "ASUS",
                    D::new()
                        .dir(
                            "ArmouryDevice",
                            D::new()
                                .file("ArmouryDevice.exe")
                                .file("data.bin")
                                .dir("ASUS", D::new().file("nested.dat")),
                        )
                        .dir("AURA", D::new().file("light.dat")),
                )
                .dir("OtherApp", D::new().file("other.dat")),
        )
        .dir(
            "Users",
            D::new().dir(
                "User",
                D::new().dir(
                    "AppData",
                    D::new().dir(
                        "Local",
                        D::new().dir(
                            "ASUS",
                            D::new()
                                .dir("ARMOURY CRATE Diagnosis", D::new().file("diag.dat"))
                                .dir("Armoury Crate Service", D::new().file("service.dat")),
                        ),
                    ),
                ),
            ),
        )
}

fn assert_armoury_boundary(out: &Output, rel: &str, owner: &str, title: &str, role: &str) {
    let f = out.folder(rel);
    assert!(f.protect, "{rel} 应受只读保护");
    let b = f
        .boundary
        .as_ref()
        .unwrap_or_else(|| panic!("缺少归属边界：{rel}"));
    assert_eq!(b.category, CAT_APP, "{rel}");
    assert_eq!(b.owner, owner, "{rel}");
    assert_eq!(b.title, title, "{rel}");
    assert_eq!(b.role, role, "{rel}");
}

#[test]
fn armoury_crate_components_claim_three_roots_and_keep_framework_root() {
    let tree = asus_tree();
    let (main, sub) = armoury_msix_apps();
    let main_id = main.id.clone();
    let apps = vec![main, sub, armoury_framework_app()];
    let areas = test_areas(&tree, "Users\\User");
    let out = run(&tree, apps, &CiMap::new(), Some(areas));

    for (rel, file) in [
        ("ProgramData\\ASUS", "ProgramData\\ASUS\\组件.dat"),
        (
            "Program Files\\ASUS",
            "Program Files\\ASUS\\AI Suite III\\a.dat",
        ),
        (
            "Program Files (x86)\\ASUS",
            "Program Files (x86)\\ASUS\\AURA\\light.dat",
        ),
        (
            "Users\\User\\AppData\\Local\\ASUS",
            "Users\\User\\AppData\\Local\\ASUS\\ARMOURY CRATE Diagnosis\\diag.dat",
        ),
    ] {
        assert_armoury_boundary(&out, rel, &main_id, "Armoury Crate", "奥创组件");
        assert_eq!(
            out.folder(rel).boundary.as_ref().unwrap().reason,
            ARMOURY_EVIDENCE
        );
        let o = out.own(file);
        assert_eq!(o.category, CAT_APP, "{file}");
        assert_eq!(o.owner, main_id, "{file}");
        assert_eq!(o.role, "奥创组件", "{file}");
    }
    for file in [
        "ProgramData\\ASUS\\图片.png",
        "ProgramData\\ASUS\\Aac\\fan.dat",
        "ProgramData\\ASUS\\AURA\\ASUS\\nested.dat",
    ] {
        let o = out.own(file);
        assert_eq!(o.category, CAT_APP, "{file}");
        assert_eq!(o.owner, main_id, "{file}");
    }
    // 更深层同名 ASUS 不重复命中：继承 ArmouryDevice 的既有应用本体边界
    let nested = out.folder("Program Files (x86)\\ASUS\\ArmouryDevice\\ASUS");
    let nb = nested.boundary.as_ref().unwrap();
    assert_eq!(nb.owner, "app:asus-framework");
    assert_eq!(nb.role, "应用本体");
    assert_eq!(
        out.own("Program Files (x86)\\ASUS\\ArmouryDevice\\ASUS\\nested.dat")
            .owner,
        "app:asus-framework"
    );

    // 已登记 ArmouryDevice 应用根优先保持应用本体及文件归属
    let device = out.folder("Program Files (x86)\\ASUS\\ArmouryDevice");
    let db = device.boundary.as_ref().unwrap();
    assert_eq!(db.category, CAT_APP);
    assert_eq!(db.owner, "app:asus-framework");
    assert_eq!(db.title, "ASUS Framework Service");
    assert_eq!(db.role, "应用本体");
    for file in [
        "Program Files (x86)\\ASUS\\ArmouryDevice\\ArmouryDevice.exe",
        "Program Files (x86)\\ASUS\\ArmouryDevice\\data.bin",
    ] {
        let o = out.own(file);
        assert_eq!(o.category, CAT_APP, "{file}");
        assert_eq!(o.owner, "app:asus-framework", "{file}");
    }

    // 其它 ProgramData / Program Files 目录不受影响
    for rel in [
        "ProgramData\\Other",
        "Program Files\\Windows Kits",
        "Program Files\\OtherApp",
        "Program Files (x86)\\OtherApp",
    ] {
        let f = out.folder(rel);
        assert!(
            f.boundary
                .as_ref()
                .is_none_or(|b| b.owner != main_id && b.role != "奥创组件"),
            "{rel} 不应被认作奥创组件"
        );
    }
}

#[test]
fn armoury_crate_fallback_and_missing_installation() {
    let tree = asus_tree();
    let areas = test_areas(&tree, "Users\\User");

    // 只有 ASUS Framework Service 时回退归它
    let out = run(
        &tree,
        vec![armoury_framework_app()],
        &CiMap::new(),
        Some(areas.clone()),
    );
    for rel in [
        "ProgramData\\ASUS",
        "Program Files\\ASUS",
        "Program Files (x86)\\ASUS",
    ] {
        assert_armoury_boundary(
            &out,
            rel,
            "app:asus-framework",
            "ASUS Framework Service",
            "奥创组件",
        );
    }
    assert_eq!(
        out.own("ProgramData\\ASUS\\Aac\\fan.dat").owner,
        "app:asus-framework"
    );

    // 两者都不存在时不认，不创建 local-app
    let none = run(&tree, Vec::new(), &CiMap::new(), Some(areas));
    for rel in [
        "ProgramData\\ASUS",
        "Program Files\\ASUS",
        "Program Files (x86)\\ASUS",
    ] {
        let f = none.folder(rel);
        assert!(f.boundary.is_none(), "{rel} 不应建立边界");
        assert!(!f.protect, "{rel} 不应受只读保护");
    }
    assert!(
        none.files
            .values()
            .all(|o| !o.owner.starts_with("local-app:"))
    );
}

// ---------------------------------------------------------------------------
// Rockstar Games 客户端组件归属（docs/scope.md §4.18）
// ---------------------------------------------------------------------------

const ROCKSTAR_EVIDENCE: &str = "Rockstar Games 启动器与 Social Club 客户端组件目录，只读保护";

fn rockstar_tree() -> D {
    D::new()
        .dir(
            "Program Files",
            D::new()
                .dir(
                    "Rockstar Games",
                    D::new()
                        .dir(
                            "Launcher",
                            D::new().file("Launcher.exe").file("launcher.dat"),
                        )
                        .dir(
                            "Social Club",
                            D::new()
                                .file("图片.png")
                                .file("未知.xyz")
                                .dir("Redistributables", D::new().file("vcredist.dat")),
                        )
                        .file("Rockstar Games Launcher.exe")
                        .file("root.dat"),
                )
                .dir("Other", D::new().file("other.dat")),
        )
        .dir(
            "Program Files (x86)",
            D::new().dir("Rockstar Games", D::new().file("other.dat")),
        )
}

#[test]
fn rockstar_games_client_components_claim_and_keep_launcher_root() {
    let tree = rockstar_tree();
    let areas = test_areas(&tree, "Users\\User");
    let apps = vec![registered_app(
        "app:rockstar",
        "Rockstar Games Launcher",
        "Program Files\\Rockstar Games\\Launcher\\Launcher.exe",
        &[("Program Files\\Rockstar Games\\Launcher", "应用本体")],
    )];
    let out = run(&tree, apps, &CiMap::new(), Some(areas.clone()));

    let root = out.folder("Program Files\\Rockstar Games");
    assert!(root.protect);
    let rb = root.boundary.as_ref().unwrap();
    assert_eq!(rb.category, CAT_APP);
    assert_eq!(rb.owner, "app:rockstar");
    assert_eq!(rb.title, "Rockstar Games Launcher");
    assert_eq!(rb.role, "客户端组件");
    assert_eq!(rb.reason, ROCKSTAR_EVIDENCE);

    // Social Club 整树（含图片/未知格式）继承客户端组件归属
    let club = out.folder("Program Files\\Rockstar Games\\Social Club");
    let cb = club.boundary.as_ref().unwrap();
    assert_eq!(cb.category, CAT_APP);
    assert_eq!(cb.owner, "app:rockstar");
    assert_eq!(cb.role, "客户端组件");
    for file in [
        "Program Files\\Rockstar Games\\Social Club\\图片.png",
        "Program Files\\Rockstar Games\\Social Club\\未知.xyz",
        "Program Files\\Rockstar Games\\Social Club\\Redistributables\\vcredist.dat",
        "Program Files\\Rockstar Games\\root.dat",
    ] {
        let o = out.own(file);
        assert_eq!(o.category, CAT_APP, "{file}");
        assert_eq!(o.owner, "app:rockstar", "{file}");
        assert_eq!(o.role, "客户端组件", "{file}");
    }
    assert_eq!(
        out.own("Program Files\\Rockstar Games\\Social Club\\图片.png")
            .reason,
        ROCKSTAR_EVIDENCE
    );

    // Launcher 已登记根保持应用本体，不被客户端组件角色覆盖
    let launcher = out.folder("Program Files\\Rockstar Games\\Launcher");
    let lb = launcher.boundary.as_ref().unwrap();
    assert_eq!(lb.category, CAT_APP);
    assert_eq!(lb.owner, "app:rockstar");
    assert_eq!(lb.title, "Rockstar Games Launcher");
    assert_eq!(lb.role, "应用本体");
    for file in [
        "Program Files\\Rockstar Games\\Launcher\\Launcher.exe",
        "Program Files\\Rockstar Games\\Launcher\\launcher.dat",
    ] {
        let o = out.own(file);
        assert_eq!(o.category, CAT_APP, "{file}");
        assert_eq!(o.owner, "app:rockstar", "{file}");
        assert_eq!(o.role, "应用本体", "{file}");
    }

    // 其它目录（含非 Program Files 父目录的同名目录）不自动认领
    assert!(
        out.folder("Program Files\\Other")
            .boundary
            .as_ref()
            .is_none_or(|b| b.owner != "app:rockstar")
    );
    assert!(
        out.folder("Program Files (x86)\\Rockstar Games")
            .boundary
            .as_ref()
            .is_none_or(|b| b.owner != "app:rockstar")
    );

    // 未安装 Rockstar Games Launcher 时不认
    let none = run(&tree, Vec::new(), &CiMap::new(), Some(areas));
    let root_none = none.folder("Program Files\\Rockstar Games");
    assert!(root_none.boundary.is_none());
    assert!(!root_none.protect);
    assert_ne!(
        none.own("Program Files\\Rockstar Games\\Social Club\\图片.png")
            .category,
        CAT_APP
    );
}

// ---------------------------------------------------------------------------
// 2026-12-31 补充规则：UU / EA / Hikari Field 游戏库 / QMT / Steam common 兜底
// ---------------------------------------------------------------------------

#[test]
fn netease_uu_data_claims_only_netease_uu_under_roaming_or_local() {
    let tree = D::new().dir(
        "Users",
        D::new().dir(
            "User",
            D::new().dir(
                "AppData",
                D::new()
                    .dir(
                        "Roaming",
                        D::new()
                            .dir(
                                "Netease",
                                D::new()
                                    .dir(
                                        "UU",
                                        D::new()
                                            .dir("cef", D::new().file("libcef.dll"))
                                            .dir("webview2cache", D::new().file("cache.dat"))
                                            .file("state.dat"),
                                    )
                                    .dir("Other", D::new().file("other.dat")),
                            )
                            .dir("Tencent", D::new().dir("UU", D::new().file("x.dat"))),
                    )
                    .dir(
                        "Local",
                        D::new()
                            .dir(
                                "Netease",
                                D::new().dir("UU", D::new().file("local-cache.dat")),
                            )
                            .dir("Other", D::new().dir("UU", D::new().file("other.dat"))),
                    ),
            ),
        ),
    );
    let areas = test_areas(&tree, "Users\\User");
    let apps = vec![registered_app(
        "app:uu",
        "UU加速器",
        "Program Files (x86)\\Netease\\UU\\uu_launcher.exe",
        &[],
    )];
    let out = run(&tree, apps, &CiMap::new(), Some(areas.clone()));

    for rel in [
        "Users\\User\\AppData\\Roaming\\Netease\\UU",
        "Users\\User\\AppData\\Local\\Netease\\UU",
    ] {
        let f = out.folder(rel);
        assert!(f.protect, "{rel} 应受只读保护");
        let b = f
            .boundary
            .as_ref()
            .unwrap_or_else(|| panic!("缺少 UU 应用数据边界：{rel}"));
        assert_eq!(b.category, CAT_APP, "{rel}");
        assert_eq!(b.owner, "app:uu", "{rel}");
        assert_eq!(b.title, "UU加速器", "{rel}");
        assert_eq!(b.role, "应用数据", "{rel}");
        assert!(
            b.reason.contains("网易 UU 加速器") && b.reason.contains("只读保护"),
            "{rel}: {}",
            b.reason
        );
    }
    for (rel, want) in [
        (
            "Users\\User\\AppData\\Roaming\\Netease\\UU\\cef\\libcef.dll",
            CAT_APP,
        ),
        (
            "Users\\User\\AppData\\Roaming\\Netease\\UU\\webview2cache\\cache.dat",
            CAT_APP,
        ),
        (
            "Users\\User\\AppData\\Local\\Netease\\UU\\local-cache.dat",
            CAT_APP,
        ),
    ] {
        let o = out.own(rel);
        assert_eq!(o.category, want, "{rel}");
        assert_eq!(o.owner, "app:uu", "{rel}");
        assert_eq!(o.role, "应用数据", "{rel}");
    }
    for rel in [
        "Users\\User\\AppData\\Roaming\\Tencent\\UU",
        "Users\\User\\AppData\\Local\\Other\\UU",
    ] {
        let f = out.folder(rel);
        assert!(
            f.boundary
                .as_ref()
                .is_none_or(|b| b.owner != "app:uu" && b.role != "应用数据"),
            "{rel} 不应被认作 UU 应用数据"
        );
    }
    assert!(
        out.folder("Users\\User\\AppData\\Roaming\\Netease\\Other")
            .boundary
            .as_ref()
            .is_none_or(|b| b.owner != "app:uu")
    );

    // 未安装 UU 加速器时不认
    let none = run(&tree, Vec::new(), &CiMap::new(), Some(areas));
    let root = none.folder("Users\\User\\AppData\\Roaming\\Netease\\UU");
    assert!(root.boundary.is_none());
    assert!(!root.protect);
    assert_ne!(
        none.own("Users\\User\\AppData\\Roaming\\Netease\\UU\\cef\\libcef.dll")
            .category,
        CAT_APP
    );
}

#[test]
fn ea_client_components_claim_program_files_and_keep_registered_root() {
    let tree = D::new()
        .dir(
            "Program Files",
            D::new()
                .dir(
                    "Electronic Arts",
                    D::new().file("root.dat").dir(
                        "EA Desktop",
                        D::new()
                            .dir(
                                "EA Desktop",
                                D::new()
                                    .file("EAapp.exe")
                                    .file("图片.png")
                                    .dir("bearer", D::new().file("token.dat")),
                            )
                            .dir(
                                "StagedEADesktop",
                                D::new().dir("EA Desktop", D::new().file("staged.dat")),
                            )
                            .dir("VC", D::new().file("vcredist.dll")),
                    ),
                )
                .dir("Other", D::new().file("other.dat")),
        )
        .dir(
            "Program Files (x86)",
            D::new()
                .dir(
                    "Electronic Arts",
                    D::new().dir("EA Desktop", D::new().file("x86.dll")),
                )
                .dir("Other", D::new().file("other.dat")),
        )
        .dir(
            "Other",
            D::new().dir("Electronic Arts", D::new().file("not-programs.dat")),
        );
    let areas = test_areas(&tree, "User");
    let apps = vec![registered_app(
        "app:ea",
        "EA app",
        "Program Files\\Electronic Arts\\EA Desktop\\EA Desktop\\EAapp.exe",
        &[(
            "Program Files\\Electronic Arts\\EA Desktop\\EA Desktop",
            "应用本体",
        )],
    )];
    let out = run(&tree, apps, &CiMap::new(), Some(areas.clone()));

    for rel in [
        "Program Files\\Electronic Arts",
        "Program Files (x86)\\Electronic Arts",
    ] {
        let f = out.folder(rel);
        assert!(f.protect, "{rel} 应受只读保护");
        let b = f
            .boundary
            .as_ref()
            .unwrap_or_else(|| panic!("缺少 EA 客户端组件边界：{rel}"));
        assert_eq!(b.category, CAT_APP, "{rel}");
        assert_eq!(b.owner, "app:ea", "{rel}");
        assert_eq!(b.title, "EA app", "{rel}");
        assert_eq!(b.role, "客户端组件", "{rel}");
        assert!(
            b.reason.contains("EA 客户端（EA app）") && b.reason.contains("只读保护"),
            "{rel}: {}",
            b.reason
        );
    }
    // StagedEADesktop / VC 与根目录散落文件继承客户端组件
    for rel in [
        "Program Files\\Electronic Arts\\root.dat",
        "Program Files\\Electronic Arts\\EA Desktop\\StagedEADesktop\\EA Desktop\\staged.dat",
        "Program Files\\Electronic Arts\\EA Desktop\\VC\\vcredist.dll",
        "Program Files (x86)\\Electronic Arts\\EA Desktop\\x86.dll",
    ] {
        let o = out.own(rel);
        assert_eq!(o.category, CAT_APP, "{rel}");
        assert_eq!(o.owner, "app:ea", "{rel}");
        assert_eq!(o.title, "EA app", "{rel}");
        assert_eq!(o.role, "客户端组件", "{rel}");
    }
    let staged = out.folder("Program Files\\Electronic Arts\\EA Desktop\\StagedEADesktop");
    assert_eq!(
        staged.boundary.as_ref().map(|b| b.role.as_str()),
        Some("客户端组件")
    );

    // 已登记 EA Desktop 根保持应用本体与原文件归属
    let desktop = out.folder("Program Files\\Electronic Arts\\EA Desktop\\EA Desktop");
    let db = desktop.boundary.as_ref().unwrap();
    assert_eq!(db.category, CAT_APP);
    assert_eq!(db.owner, "app:ea");
    assert_eq!(db.title, "EA app");
    assert_eq!(db.role, "应用本体");
    for rel in [
        "Program Files\\Electronic Arts\\EA Desktop\\EA Desktop\\EAapp.exe",
        "Program Files\\Electronic Arts\\EA Desktop\\EA Desktop\\图片.png",
        "Program Files\\Electronic Arts\\EA Desktop\\EA Desktop\\bearer\\token.dat",
    ] {
        let o = out.own(rel);
        assert_eq!(o.category, CAT_APP, "{rel}");
        assert_eq!(o.owner, "app:ea", "{rel}");
        assert_eq!(o.role, "应用本体", "{rel}");
    }

    // 其它位置同名目录不认
    for rel in ["Program Files\\Other", "Other\\Electronic Arts"] {
        let f = out.folder(rel);
        assert!(
            f.boundary
                .as_ref()
                .is_none_or(|b| b.owner != "app:ea" && b.role != "客户端组件"),
            "{rel} 不应被认作 EA 客户端组件"
        );
    }

    // 未安装 EA app 时不认
    let none = run(&tree, Vec::new(), &CiMap::new(), Some(areas));
    let root = none.folder("Program Files\\Electronic Arts");
    assert!(root.boundary.is_none());
    assert!(!root.protect);
    assert_ne!(
        none.own("Program Files\\Electronic Arts\\EA Desktop\\VC\\vcredist.dll")
            .category,
        CAT_APP
    );
}

#[test]
fn hikari_field_games_library_is_game_and_requires_client() {
    let tree = D::new()
        .dir(
            "HikariFieldGames",
            D::new()
                .dir(
                    "TenShiSouZou",
                    D::new()
                        .file("TenShi.exe")
                        .file("data.xp3")
                        .file("bg.arc")
                        .file("cover.png")
                        .file("unknown.bin"),
                )
                .dir(
                    "Magical_Charming",
                    D::new()
                        .file("arc.xp3")
                        .file("系统.arc")
                        .dir("save", D::new().file("data.ksd")),
                ),
        )
        .dir(
            "HikariFieldCopies",
            D::new().file("copy.xp3").file("普通图片.png"),
        );
    let apps = vec![registered_app(
        "app:hikari",
        "HIKARI FIELD CLIENT",
        "Program Files\\HIKARI FIELD CLIENT\\HIKARI FIELD CLIENT.exe",
        &[("Program Files\\HIKARI FIELD CLIENT", "应用本体")],
    )];
    let areas = test_areas(&tree, "User");
    let out = run(&tree, apps, &CiMap::new(), Some(areas));

    let root = out.folder("HikariFieldGames");
    assert!(root.protect, "HikariFieldGames 应受只读保护");
    let rb = root
        .boundary
        .as_ref()
        .unwrap_or_else(|| panic!("缺少 Hikari Field 游戏库边界"));
    assert_eq!(rb.category, CAT_GAME);
    assert_eq!(rb.owner, "app:hikari");
    assert_eq!(rb.title, "HIKARI FIELD CLIENT");
    assert_eq!(rb.role, "游戏库");
    assert!(
        rb.reason.contains("Hikari Field") && rb.reason.contains("只读保护"),
        "{}",
        rb.reason
    );
    let child = out.folder("HikariFieldGames\\TenShiSouZou");
    let cb = child
        .boundary
        .as_ref()
        .unwrap_or_else(|| panic!("子目录应继承游戏库边界"));
    assert_eq!(cb.category, CAT_GAME);
    assert_eq!(cb.owner, "app:hikari");
    assert_eq!(cb.role, "游戏库");
    for rel in [
        "HikariFieldGames\\TenShiSouZou\\TenShi.exe",
        "HikariFieldGames\\TenShiSouZou\\data.xp3",
        "HikariFieldGames\\TenShiSouZou\\bg.arc",
        "HikariFieldGames\\TenShiSouZou\\cover.png",
        "HikariFieldGames\\TenShiSouZou\\unknown.bin",
        "HikariFieldGames\\Magical_Charming\\arc.xp3",
        "HikariFieldGames\\Magical_Charming\\系统.arc",
    ] {
        let o = out.own(rel);
        assert_eq!(o.category, CAT_GAME, "{rel}");
        assert_eq!(o.owner, "app:hikari", "{rel}");
        assert_eq!(o.title, "HIKARI FIELD CLIENT", "{rel}");
        assert_eq!(o.role, "游戏库", "{rel}");
    }
    // 游戏存档子目录保留既有的「游戏存档」角色，归属仍是游戏库应用
    let save = out.own("HikariFieldGames\\Magical_Charming\\save\\data.ksd");
    assert_eq!(save.category, CAT_GAME);
    assert_eq!(save.owner, "app:hikari");
    assert_eq!(save.title, "HIKARI FIELD CLIENT");
    assert_eq!(save.role, "游戏存档");
    // 其它同名片段/普通游戏资源目录不被认领
    assert!(
        out.own("HikariFieldCopies\\copy.xp3").category != CAT_GAME,
        "命名不同的目录不应命中 Hikari 游戏库"
    );

    // 未安装 HIKARI FIELD CLIENT 时不认、不建 local-game
    let none = run(
        &tree,
        Vec::new(),
        &CiMap::new(),
        Some(test_areas(&tree, "User")),
    );
    let root_none = none.folder("HikariFieldGames");
    assert!(root_none.boundary.is_none());
    assert!(!root_none.protect);
    assert_ne!(
        none.own("HikariFieldGames\\TenShiSouZou\\data.xp3")
            .category,
        CAT_GAME
    );
    assert!(
        none.files
            .values()
            .all(|o| !o.owner.starts_with("local-game:"))
    );
}

#[test]
fn qmt_trading_terminal_structure_claims_as_app() {
    let tree = D::new()
        .dir(
            "江海证券QMT实盘_交易",
            D::new()
                .file("readme.txt")
                .dir(
                    "bin.x64",
                    D::new()
                        .file("XtItClient.exe")
                        .file("XtMiniQmt.exe")
                        .file("lib.dll"),
                )
                .dir("datadir", D::new().dir("Finance", D::new().file("SH.dat")))
                .dir("userdata", D::new().file("user.cfg"))
                .dir("config", D::new().file("cfg.json"))
                .dir("luaScripts", D::new().file("s.lua")),
        )
        .dir(
            "qmt_live",
            D::new()
                .dir("bin.x64", D::new().file("XtMiniQmt.exe"))
                .dir("datadir", D::new().file("quote.dat"))
                .dir("userdata", D::new().file("user.cfg")),
        )
        .dir(
            "QMT小工具",
            D::new()
                .dir("bin.x64", D::new().file("tool.exe"))
                .dir("datadir", D::new().file("a.dat"))
                .file("userdata"),
        )
        .dir(
            "交易终端",
            D::new()
                .dir("bin.x64", D::new().file("trade.exe"))
                .dir("datadir", D::new().file("b.dat"))
                .dir("userdata", D::new().file("user.cfg")),
        );
    let out = run(&tree, Vec::new(), &CiMap::new(), None);

    for rel in ["江海证券QMT实盘_交易", "qmt_live"] {
        let f = out.folder(rel);
        assert!(f.protect, "{rel} 应受只读保护");
        let b = f
            .boundary
            .as_ref()
            .unwrap_or_else(|| panic!("缺少 QMT 边界：{rel}"));
        assert_eq!(b.category, CAT_APP, "{rel}");
        assert_eq!(b.owner, "local-app:QMT 量化交易终端", "{rel}");
        assert_eq!(b.title, "QMT 量化交易终端", "{rel}");
        assert_eq!(b.role, "应用本体", "{rel}");
        assert!(
            b.reason.contains("QMT 量化交易终端") && b.reason.contains("只读保护"),
            "{rel}: {}",
            b.reason
        );
    }
    for rel in [
        "江海证券QMT实盘_交易\\readme.txt",
        "江海证券QMT实盘_交易\\bin.x64\\XtItClient.exe",
        "江海证券QMT实盘_交易\\bin.x64\\lib.dll",
        "江海证券QMT实盘_交易\\datadir\\Finance\\SH.dat",
        "江海证券QMT实盘_交易\\userdata\\user.cfg",
        "江海证券QMT实盘_交易\\config\\cfg.json",
        "qmt_live\\datadir\\quote.dat",
    ] {
        let o = out.own(rel);
        assert_eq!(o.category, CAT_APP, "{rel}");
        assert_eq!(o.owner, "local-app:QMT 量化交易终端", "{rel}");
        assert_eq!(o.title, "QMT 量化交易终端", "{rel}");
        assert_eq!(o.role, "应用本体", "{rel}");
    }
    // 缺结构或名称不含 QMT 的目录不命中
    for rel in ["QMT小工具", "交易终端"] {
        let f = out.folder(rel);
        assert!(
            f.boundary
                .as_ref()
                .is_none_or(|b| !b.owner.starts_with("local-app:QMT")),
            "{rel} 不应被认作 QMT 终端"
        );
    }
    assert!(
        out.own("QMT小工具\\datadir\\a.dat").category != CAT_APP,
        "缺 userdata 目录的 QMT 片段不应认领"
    );
}

#[test]
fn steam_common_unregistered_game_is_game_and_keeps_registered_roots() {
    let tree = D::new()
        .dir(
            "SteamLibrary",
            D::new().dir(
                "steamapps",
                D::new()
                    .dir(
                        "common",
                        D::new()
                            .dir(
                                "StellarBlade",
                                D::new().file("_MODS-说明.md").dir(
                                    "SB",
                                    D::new()
                                        .dir(
                                            "Content",
                                            D::new().dir(
                                                "Paks",
                                                D::new()
                                                    .file("pakchunk0.ucas")
                                                    .file("pakchunk0.utoc")
                                                    .file("data.pak")
                                                    .file("图片.png"),
                                            ),
                                        )
                                        .dir(
                                            "Binaries",
                                            D::new()
                                                .dir("Win64", D::new().file("StellarBlade.exe")),
                                        ),
                                ),
                            )
                            .dir(
                                "Registered Game",
                                D::new().file("game.exe").file("data.ucas"),
                            )
                            .dir(
                                "Princess Project",
                                D::new().file("www.bundle").file("index.html"),
                            ),
                    )
                    .dir("downloading", D::new().dir("fake", D::new().file("a.dat"))),
            ),
        )
        .dir(
            "Program Files (x86)",
            D::new().dir(
                "Steam",
                D::new().dir(
                    "steamapps",
                    D::new().dir(
                        "common",
                        D::new().dir("Steam Controller Configs", D::new().file("config.vdf")),
                    ),
                ),
            ),
        );
    let apps = vec![
        registered_app(
            "app:steam",
            "Steam",
            "Program Files (x86)\\Steam\\steam.exe",
            &[("Program Files (x86)\\Steam", "应用本体")],
        ),
        registered_app(
            "app:registered",
            "Registered Game",
            "SteamLibrary\\steamapps\\common\\Registered Game\\game.exe",
            &[(
                "SteamLibrary\\steamapps\\common\\Registered Game",
                "游戏本体",
            )],
        ),
    ];
    let out = run(&tree, apps, &CiMap::new(), None);

    for (rel, title) in [
        (
            "SteamLibrary\\steamapps\\common\\StellarBlade",
            "StellarBlade",
        ),
        (
            "SteamLibrary\\steamapps\\common\\Princess Project",
            "Princess Project",
        ),
    ] {
        let f = out.folder(rel);
        assert!(f.protect, "{rel} 应受只读保护");
        let b = f
            .boundary
            .as_ref()
            .unwrap_or_else(|| panic!("缺少 Steam common 游戏边界：{rel}"));
        assert_eq!(b.category, CAT_GAME, "{rel}");
        assert!(b.owner.starts_with("local-game:"), "{rel}: {}", b.owner);
        assert_eq!(b.title, title, "{rel}");
        assert_eq!(b.role, "游戏本体", "{rel}");
        assert!(
            b.reason.contains("Steam 游戏库 common") && b.reason.contains("本地清单缺失"),
            "{rel}: {}",
            b.reason
        );
    }
    for rel in [
        "SteamLibrary\\steamapps\\common\\StellarBlade\\_MODS-说明.md",
        "SteamLibrary\\steamapps\\common\\StellarBlade\\SB\\Content\\Paks\\pakchunk0.ucas",
        "SteamLibrary\\steamapps\\common\\StellarBlade\\SB\\Content\\Paks\\pakchunk0.utoc",
        "SteamLibrary\\steamapps\\common\\StellarBlade\\SB\\Content\\Paks\\data.pak",
        "SteamLibrary\\steamapps\\common\\StellarBlade\\SB\\Content\\Paks\\图片.png",
        "SteamLibrary\\steamapps\\common\\StellarBlade\\SB\\Binaries\\Win64\\StellarBlade.exe",
        "SteamLibrary\\steamapps\\common\\Princess Project\\www.bundle",
        "SteamLibrary\\steamapps\\common\\Princess Project\\index.html",
    ] {
        let o = out.own(rel);
        assert_eq!(o.category, CAT_GAME, "{rel}");
        assert!(o.owner.starts_with("local-game:"), "{rel}: {}", o.owner);
        let expected_title = if rel.contains("Princess Project") {
            "Princess Project"
        } else {
            "StellarBlade"
        };
        assert_eq!(o.title, expected_title, "{rel}");
        assert_eq!(o.role, "游戏本体", "{rel}");
    }
    assert_eq!(
        out.own("SteamLibrary\\steamapps\\common\\StellarBlade\\SB\\Content\\Paks\\pakchunk0.ucas")
            .owner,
        out.folder("SteamLibrary\\steamapps\\common\\StellarBlade")
            .boundary
            .as_ref()
            .map(|b| b.owner.as_str())
            .unwrap_or_default()
    );
    // Playwright/Packages 等非 common 直系子目录不适用
    assert_ne!(
        out.own("SteamLibrary\\steamapps\\downloading\\fake\\a.dat")
            .category,
        CAT_GAME,
        "steamapps 下非 common 子目录不应命中"
    );

    // 已登记游戏根保持应用登记归属，不被 local-game 兜底覆盖
    let registered = out.folder("SteamLibrary\\steamapps\\common\\Registered Game");
    let rb = registered
        .boundary
        .as_ref()
        .unwrap_or_else(|| panic!("已登记游戏根缺少边界"));
    assert_eq!(rb.owner, "app:registered");
    assert_eq!(rb.title, "Registered Game");
    assert_eq!(rb.role, "游戏本体");
    assert_eq!(
        out.own("SteamLibrary\\steamapps\\common\\Registered Game\\data.ucas")
            .owner,
        "app:registered"
    );

    // Steam 安装目录内部（已有应用边界）的 Steam Controller Configs 不被当成游戏
    let configs =
        out.folder("Program Files (x86)\\Steam\\steamapps\\common\\Steam Controller Configs");
    let cb = configs
        .boundary
        .as_ref()
        .unwrap_or_else(|| panic!("Steam 安装目录下子目录应继承 Steam 边界"));
    assert_eq!(cb.owner, "app:steam");
    assert_ne!(cb.category, CAT_GAME);
    assert_ne!(
        out.own(
            "Program Files (x86)\\Steam\\steamapps\\common\\Steam Controller Configs\\config.vdf"
        )
        .category,
        CAT_GAME
    );
}
