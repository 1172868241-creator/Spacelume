//! `crates/spacelume-core/src/model/app_purpose.rs` 的单元测试。

use super::*;
use crate::model::RootInfo;

fn app(name: &str) -> Installed {
    Installed {
        name: name.to_owned(),
        kind: "桌面应用".to_owned(),
        ..Installed::default()
    }
}

#[test]
fn manual_tags_win_over_platform_evidence() {
    let mut a = app("游戏开发工具");
    assert_eq!(AppPurpose::resolve(&a, None).name, "应用");
    a.steam_id = "777".into();
    assert_eq!(AppPurpose::resolve(&a, None).name, "游戏");
    assert_eq!(AppPurpose::resolve(&a, None).reason, "游戏平台登记");

    let pref = Preference {
        id: a.id.clone(),
        keep: true,
        tags: "工作，应用".into(),
        ..Preference::default()
    };
    assert_eq!(pref.tag_list(), vec!["工作", "应用"]);
    let resolved = AppPurpose::resolve(&a, Some(&pref));
    assert_eq!(resolved.name, "应用");
    assert_eq!(resolved.subtitle, "应用");
    assert_eq!(resolved.reason, "来自手动标签");

    let game_pref = Preference {
        tags: "游戏".into(),
        ..Preference::default()
    };
    assert_eq!(AppPurpose::resolve(&a, Some(&game_pref)).name, "游戏");
}

#[test]
fn kind_and_roots_can_mark_a_game() {
    let mut steam = app("工具");
    steam.kind = "Steam 游戏".into();
    assert_eq!(AppPurpose::resolve(&steam, None).name, "游戏");
    let mut kind = app("工具");
    kind.kind = "游戏".into();
    assert_eq!(AppPurpose::resolve(&kind, None).name, "游戏");
    let mut rooted = app("工具");
    rooted.roots = vec![RootInfo {
        role: "游戏本体".into(),
        ..RootInfo::default()
    }];
    assert_eq!(AppPurpose::resolve(&rooted, None).name, "游戏");
    // FromIndex 的根不算证据
    rooted.roots[0].from_index = true;
    assert_eq!(AppPurpose::resolve(&rooted, None).name, "应用");
    // 非游戏本体角色不算
    rooted.roots[0].from_index = false;
    rooted.roots[0].role = "应用本体".into();
    assert_eq!(AppPurpose::resolve(&rooted, None).name, "应用");
}

#[test]
fn registered_products_are_games_unless_manually_app() {
    let genshin = app("原神");
    let resolved = AppPurpose::resolve(&genshin, None);
    assert_eq!(resolved.name, "游戏");
    assert_eq!(resolved.reason, "已登记游戏产品 · 原神");
    // 手动标签「应用」压过产品证据 → 回到合理原因前的优先分支
    let manual_app = Preference {
        tags: "应用".into(),
        ..Preference::default()
    };
    let resolved = AppPurpose::resolve(&genshin, Some(&manual_app));
    assert_eq!(resolved.name, "应用");
    assert_eq!(resolved.reason, "来自手动标签");

    // 产品用途判断：已登记产品与手动标签覆盖
    let nte = Installed {
        name: "异环".into(),
        publisher: "Perfect World".into(),
        exe: "C:\\x\\NTELauncher.exe".into(),
        ..Installed::default()
    };
    assert_eq!(AppPurpose::resolve(&nte, None).name, "游戏");
    let forced_app = Preference {
        tags: "应用".into(),
        ..Preference::default()
    };
    assert_eq!(AppPurpose::resolve(&nte, Some(&forced_app)).name, "应用");
    let silver_editor = Installed {
        name: "白银之城攻略编辑器".into(),
        exe: "Launcher.exe".into(),
        ..Installed::default()
    };
    assert_eq!(AppPurpose::resolve(&silver_editor, None).name, "应用");
    // Steam 产品不按登记项判定
    let steam_genshin = Installed {
        name: "原神".into(),
        steam_id: "9".into(),
        ..Installed::default()
    };
    assert_eq!(
        AppPurpose::resolve(&steam_genshin, None).reason,
        "游戏平台登记"
    );
}
