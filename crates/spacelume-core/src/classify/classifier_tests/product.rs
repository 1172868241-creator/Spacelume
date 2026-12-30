//! 产品目录与结构核验（PR-01..PR-05）。

use crate::model::ci::CiMap;
use crate::model::models::Preference;

use super::common::*;

// ---------------------------------------------------------------------------
// 场景 PR-01..PR-05：产品目录 + 结构核验
// ---------------------------------------------------------------------------

#[test]
fn product_recognition_and_counterexamples() {
    let out = run(&product_tree(), product_apps(), &CiMap::new(), None);

    // PR-01：启动器、BrownDust2 数字子目录、Gamfs 与拼写变体归到同一游戏
    let launcher = out.own("BrownDust2Starter\\BrownDust2Starter.exe");
    assert_eq!(launcher.category, CAT_GAME);
    assert_eq!(launcher.owner, "app:brown");
    assert_eq!(launcher.title, "BrownDust2");
    assert_eq!(launcher.role, "游戏启动器");
    assert_eq!(
        launcher.reason,
        "已登记游戏产品 · BrownDust2 · 本机安装登记"
    );

    let client = out.folder("Browndust2\\BrownDust2_173");
    let cb = client.boundary.as_ref().unwrap();
    assert_eq!(cb.category, CAT_GAME);
    assert_eq!(cb.owner, "app:brown");
    assert_eq!(cb.role, "游戏本体");
    assert!(client.protect);
    let screen = out.own("Browndust2\\BrownDust2_173\\BrownDust II_Data\\画面.png");
    assert_eq!(screen.owner, "app:brown");
    assert_eq!(screen.category, CAT_GAME);
    assert_eq!(screen.title, "BrownDust2");
    let alias = out.own("Browndsut2\\BrownDust2.exe");
    assert_eq!(alias.category, CAT_GAME);
    assert_eq!(alias.owner, "app:brown");
    assert_eq!(alias.title, "BrownDust2");
    // Gamfs 资源库：登记 + ≥2 个 32 位十六进制子目录
    let gamfs = out.folder("Gamfs_BrownDust II");
    assert_eq!(gamfs.boundary.as_ref().unwrap().role, "游戏资源");
    assert_eq!(gamfs.boundary.as_ref().unwrap().category, CAT_GAME);
    assert_eq!(gamfs.boundary.as_ref().unwrap().owner, "app:brown");
    let res_file = out.own("Gamfs_BrownDust II\\aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\\data");
    assert_eq!(res_file.title, "BrownDust2");
    assert_eq!(res_file.category, CAT_GAME);

    // PR-02：无安装根（未登记 RootInfo）→ 独立程序与缓存仍按登记 + 结构匹配
    let music_dir = out.folder("CloudMusic");
    let mb = music_dir.boundary.as_ref().unwrap();
    assert_eq!(mb.category, CAT_APP);
    assert_eq!(mb.owner, "app:music");
    assert_eq!(mb.title, "网易云音乐");
    assert_eq!(mb.role, "音乐播放器");
    let ui = out.own("CloudMusic\\package\\ui.png");
    assert_eq!(ui.owner, "app:music");
    assert_eq!(ui.category, CAT_APP);
    let cache_dir = out.folder("其他位置\\cloudmusic\\Cache");
    let cb = cache_dir.boundary.as_ref().unwrap();
    assert_eq!(cb.category, CAT_APP);
    assert_eq!(cb.owner, "app:music");
    assert_eq!(cb.title, "网易云音乐");
    assert_eq!(cb.role, "音乐缓存（只读）");
    assert!(cb.reason.starts_with("网易云音乐"));
    assert!(cache_dir.protect);
    let uc = out.own("其他位置\\cloudmusic\\Cache\\模拟.uc");
    assert_eq!(uc.role, "音乐缓存（只读）");
    assert_eq!(uc.category, CAT_APP);
    assert_eq!(
        out.own("其他位置\\cloudmusic\\Cache\\模拟.uc.idx").role,
        "音乐缓存（只读）"
    );
    assert_eq!(
        out.own("其他位置\\cloudmusic\\Cache\\模拟.uc.info").role,
        "音乐缓存（只读）"
    );
    let mp3 = out.own("其他位置\\cloudmusic\\Cache\\我的歌.mp3");
    assert_eq!(mp3.category, CAT_MUSIC);
    assert_eq!(mp3.role, "歌曲与离线资料");
    assert_eq!(mp3.owner, "songs:app:music");
    let ncm = out.own("其他位置\\cloudmusic\\Cache\\私人.ncm");
    assert_eq!(ncm.category, CAT_MUSIC);
    assert_eq!(ncm.title, "网易云音乐 · 歌曲与离线资料");
    let kept = out.own("其他位置\\cloudmusic\\Cache\\保留.dat");
    assert_eq!(kept.category, CAT_PENDING);
    assert_eq!(kept.title, "网易云音乐 · 待核对");
    assert_eq!(kept.role, "归属不明");
    assert!(kept.owner.starts_with("music-unknown:"));
    assert_eq!(kept.related, "app:music");

    // PR-03：鹰角启动器及其游戏库、异环、白银之城
    for rel in [
        "Hypergryph Launcher\\Launcher.exe",
        "Neverness To Everness\\hd\\content.pak",
    ] {
        assert_eq!(out.own(rel).category, CAT_GAME, "{rel}");
    }
    let hb = out.folder("Hypergryph Launcher").boundary.clone().unwrap();
    assert_eq!(hb.role, "游戏启动器");
    assert_eq!(hb.owner, "app:hyper");
    let endfield = out.folder("Hypergryph Launcher\\games\\Arknights Endfield");
    let eb = endfield.boundary.as_ref().unwrap();
    assert_eq!(eb.category, CAT_GAME);
    assert_eq!(eb.title, "明日方舟：终末地");
    assert_eq!(eb.owner, "product:明日方舟：终末地");
    assert_eq!(eb.role, "游戏本体");
    assert_eq!(eb.related, "app:hyper");
    assert_eq!(eb.reason, "鹰角启动器 · 独立游戏程序和专用数据结构");
    assert!(endfield.protect);
    let pak = out.own("Hypergryph Launcher\\games\\Arknights Endfield\\Endfield_Data\\base.pak");
    assert_eq!(pak.title, "明日方舟：终末地");
    assert_eq!(pak.category, CAT_GAME);
    assert_eq!(pak.owner, "product:明日方舟：终末地");
    let nte = out.own("Neverness To Everness\\hd\\content.pak");
    assert_eq!(nte.owner, "app:nte");
    assert_eq!(nte.title, "异环");
    assert_eq!(nte.role, "游戏本体");
    assert_eq!(nte.reason, "已登记游戏产品 · 异环 · 本机安装登记");
    let silver = out.own("SilverPalaceLauncherCN\\Silver Palace\\Engine\\core.dll");
    assert_eq!(silver.category, CAT_GAME);
    assert_eq!(silver.owner, "app:silver");
    assert_eq!(silver.title, "白银之城");

    // PR-04：同名普通目录、游戏攻略、通用启动器与 Unity 工具不误判
    assert_eq!(out.own("文档\\异环\\备忘录.txt").category, CAT_DOCS);
    assert_eq!(
        out.own("文档\\CloudMusic\\Cache\\报告.pdf").category,
        CAT_DOCS
    );
    assert_eq!(out.own("文档\\CloudMusic\\notes.md").category, CAT_DOCS);
    assert_eq!(out.own("文档\\BrownDust2\\影片.mov").category, CAT_VIDEO);
    assert_eq!(
        out.own("文档\\Gamfs_BrownDust II\\notes.txt").category,
        CAT_DOCS
    );
    assert_eq!(out.own("文档\\Silver Palace\\攻略.txt").category, CAT_DOCS);
    assert_eq!(
        out.own("文档\\Hypergryph Launcher\\Launcher.exe").category,
        CAT_PENDING
    );
    assert_eq!(
        out.own("开发样本\\CloudMusic\\cloudmusic.exe").category,
        CAT_PROJECT
    );
    assert_eq!(
        out.own("开发样本\\CloudMusic\\cloudmusic.dll").category,
        CAT_PROJECT
    );
    assert_eq!(
        out.own("独立设计工具\\UnityPlayer.dll").category,
        CAT_PENDING
    );
    assert!(out.folder("独立设计工具").boundary.is_none());

    // PR-05：手动标签「应用」把已登记产品改回应用（仅偏好变化，不改文件事实）
    let mut prefs = CiMap::new();
    for id in ["app:brown", "app:hyper"] {
        prefs.insert(
            id,
            Preference {
                id: id.to_owned(),
                tags: "应用".into(),
                ..Preference::default()
            },
        );
    }
    let out2 = run(&product_tree(), product_apps(), &prefs, None);
    let brown_start = out2.own("BrownDust2Starter\\BrownDust2Starter.exe");
    assert_eq!(brown_start.category, CAT_APP);
    assert_eq!(brown_start.owner, "app:brown");
    assert_eq!(brown_start.role, "应用本体");
    assert_eq!(brown_start.reason, "来自手动标签 · 本机安装登记");
    let brown_game = out2.own("Browndust2\\BrownDust2_173\\BrownDust II.exe");
    assert_eq!(brown_game.category, CAT_APP);
    assert_eq!(brown_game.owner, "app:brown");
    assert_eq!(brown_game.role, "游戏本体");
    let hyper_start = out2.own("Hypergryph Launcher\\Launcher.exe");
    assert_eq!(hyper_start.category, CAT_APP);
    assert_eq!(hyper_start.owner, "app:hyper");
    // 未打标签的白银之城仍为游戏
    assert_eq!(
        out2.own("SilverPalaceLauncherCN\\Silver Palace\\Engine\\core.dll")
            .category,
        CAT_GAME
    );
}
