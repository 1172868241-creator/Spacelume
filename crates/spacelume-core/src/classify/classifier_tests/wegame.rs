//! WeGame 库、rail 标识、跨库同 ID 与组件角色。

use crate::model::ci::CiMap;

use super::common::*;

// ---------------------------------------------------------------------------
// CLS-01：WeGame 库、rail 标识、跨库同 ID、组件角色
// ---------------------------------------------------------------------------

#[test]
fn wegame_libraries_games_saves_and_counterexamples() {
    let tree = D::new()
        .dir(
            "游戏库甲",
            D::new().dir(
                "WeGameApps",
                D::new()
                    .dir("星岛列车 (711)", wegame_game("711"))
                    .dir("晨雾山谷", wegame_game("922"))
                    .dir("Common", D::new().file("resource.bin"))
                    .dir("Patch", D::new().file("update.bin")),
            ),
        )
        .dir(
            "游戏库乙",
            D::new().dir("WeGameApps", D::new().dir("星岛列车", wegame_game("711"))),
        )
        .dir(
            "同名反例",
            D::new().dir("WeGameApps", D::new().file("notes.bin")),
        )
        .dir("空目录", D::new().dir("WeGameApps", D::new()))
        .dir(
            "库外",
            D::new().dir(
                "伪游戏",
                D::new().dir("rail_files", D::new().file("rail_game_identify.json")),
            ),
        );
    let apps = vec![app(
        "wg",
        "WeGame",
        "Tencent",
        "应用程序\\WeGame\\WeGame.exe",
        "桌面应用",
    )];
    let out = run(&tree, apps, &CiMap::new(), None);

    // CLS-01：两个 WeGame 库、同一游戏 ID 711 在两个库、独立组件和同名反例
    let save = out.own("游戏库甲\\WeGameApps\\星岛列车 (711)\\Saves\\player.sav");
    assert_eq!(save.category, CAT_GAME);
    assert_eq!(save.owner, "wegame:711");
    assert_eq!(save.title, "星岛列车");
    assert_eq!(save.role, "游戏存档");
    let game_dir = out.folder("游戏库甲\\WeGameApps\\星岛列车 (711)");
    assert_eq!(game_dir.boundary.as_ref().unwrap().category, CAT_GAME);
    assert_eq!(game_dir.boundary.as_ref().unwrap().title, "星岛列车");
    assert!(game_dir.protect);

    // 不带编号后缀的同 ID 目录 → 名称取自目录名，仍是同一 Owner
    let second = out.own("游戏库乙\\WeGameApps\\星岛列车\\Saves\\player.sav");
    assert_eq!(second.owner, "wegame:711");
    assert_eq!(second.title, "星岛列车");
    assert_eq!(second.category, CAT_GAME);
    let other = out.own("游戏库甲\\WeGameApps\\晨雾山谷\\Saves\\player.sav");
    assert_eq!(other.owner, "wegame:922");
    assert_eq!(other.title, "晨雾山谷");

    // rail 文件本身在游戏目录下 → 也归属游戏本体
    let marker =
        out.own("游戏库甲\\WeGameApps\\星岛列车 (711)\\rail_files\\rail_game_identify.json");
    assert_eq!(marker.category, CAT_GAME);
    assert_eq!(marker.owner, "wegame:711");
    assert_eq!(marker.role, "游戏本体");

    // 库内公共组件：WeGame 已登记 → App / 公共运行库 / 补丁与下载
    let common = out.own("游戏库甲\\WeGameApps\\Common\\resource.bin");
    assert_eq!(common.category, CAT_APP);
    assert_eq!(common.role, "公共运行库");
    assert_eq!(common.owner, "wg");
    assert_eq!(common.title, "WeGame");
    let patch = out.own("游戏库甲\\WeGameApps\\Patch\\update.bin");
    assert_eq!(patch.category, CAT_APP);
    assert_eq!(patch.role, "补丁与下载");

    // 同名反例与库外 rail：不误判
    assert_eq!(
        out.own("同名反例\\WeGameApps\\notes.bin").category,
        CAT_PENDING
    );
    assert_eq!(
        out.own("库外\\伪游戏\\rail_files\\rail_game_identify.json")
            .category,
        CAT_PENDING
    );
    // 空 WeGameApps 既不成为游戏库也不成为游戏
    let empty = out.folder("空目录\\WeGameApps");
    assert!(empty.boundary.is_none());
    assert!(!empty.protect);
}
