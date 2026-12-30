//! `crates/spacelume-core/src/classify/product_catalog.rs` 的单元测试。

use super::*;

fn installed(name: &str, publisher: &str, exe: &str) -> Installed {
    Installed {
        name: name.to_owned(),
        publisher: publisher.to_owned(),
        exe: exe.to_owned(),
        ..Installed::default()
    }
}

#[test]
fn aliases_map_variants_to_canonical_product_names() {
    for (alias, product) in ProductCatalog::ALIASES {
        assert_eq!(
            ProductCatalog::alias(alias),
            Some(*product),
            "alias {alias}"
        );
        assert_eq!(ProductCatalog::alias(&alias.to_uppercase()), Some(*product));
    }
    assert_eq!(
        ProductCatalog::alias("明日方舟:终末地"),
        Some(ProductCatalog::ENDFIELD)
    );
    assert_eq!(
        ProductCatalog::alias("Browndsut2"),
        Some(ProductCatalog::BROWN)
    );
    assert_eq!(
        ProductCatalog::alias("棕色塵埃2"),
        Some(ProductCatalog::BROWN)
    );
    assert_eq!(
        ProductCatalog::alias("NTELauncher"),
        Some(ProductCatalog::NTE)
    );
    assert_eq!(ProductCatalog::alias("未知"), None);
    assert_eq!(ProductCatalog::alias(""), None);
}

#[test]
fn client_names_and_hints() {
    assert!(ProductCatalog::is_client_name("BrownDust2_173"));
    assert!(ProductCatalog::is_client_name("browndust2_1"));
    assert!(ProductCatalog::is_client_name("BrownDust2"));
    assert!(ProductCatalog::is_client_name("BrownDust2Starter"));
    assert!(ProductCatalog::is_client_name("BrownDust2_12345678901234")); // 14 位
    assert!(!ProductCatalog::is_client_name(
        "BrownDust2_123456789012345"
    )); // 15 位
    assert!(!ProductCatalog::is_client_name("BrownDust2_"));
    assert!(!ProductCatalog::is_client_name("BrownDust2_x"));
    assert!(!ProductCatalog::is_client_name("BrownDust"));
    assert!(!ProductCatalog::is_client_name(""));

    assert_eq!(
        ProductCatalog::hint("Gamfs_BrownDust II"),
        Some(ProductCatalog::BROWN)
    );
    assert_eq!(
        ProductCatalog::hint("gamfs_browndust2"),
        Some(ProductCatalog::BROWN)
    );
    assert_eq!(
        ProductCatalog::hint("BrownDust2_173"),
        Some(ProductCatalog::BROWN)
    );
    assert_eq!(ProductCatalog::hint("原神"), Some(ProductCatalog::GENSHIN));
    assert_eq!(
        ProductCatalog::hint("Genshin Impact"),
        Some(ProductCatalog::GENSHIN)
    );
    assert_eq!(
        ProductCatalog::hint("明日方舟：终末地"),
        Some(ProductCatalog::ENDFIELD)
    );
    assert_eq!(
        ProductCatalog::hint("CloudMusic"),
        Some(ProductCatalog::MUSIC)
    );
    assert_eq!(ProductCatalog::hint("Endfield.exe"), None);
    assert_eq!(ProductCatalog::hint("未知"), None);
    assert_eq!(ProductCatalog::hint(""), None);
}

#[test]
fn registered_uses_alias_or_program_publisher_match() {
    // 五个已登记产品的样例
    assert_eq!(
        ProductCatalog::registered(Some(&installed(
            "BrownDust2",
            "Neowiz",
            "C:\\x\\BrownDust2Starter.exe"
        ))),
        Some(ProductCatalog::BROWN)
    );
    assert_eq!(
        ProductCatalog::registered(Some(&installed(
            "网易云音乐",
            "网易公司",
            "C:\\CloudMusic\\cloudmusic.exe"
        ))),
        Some(ProductCatalog::MUSIC)
    );
    assert_eq!(
        ProductCatalog::registered(Some(&installed(
            "鹰角启动器",
            "Hypergryph",
            "C:\\Hypergryph Launcher\\Launcher.exe"
        ))),
        Some(ProductCatalog::HYPER)
    );
    assert_eq!(
        ProductCatalog::registered(Some(&installed(
            "异环",
            "Perfect World",
            "C:\\NTE\\NTELauncher.exe"
        ))),
        Some(ProductCatalog::NTE)
    );
    assert_eq!(
        ProductCatalog::registered(Some(&installed(
            "白银之城",
            "HappyElements",
            "C:\\SP\\Launcher.exe"
        ))),
        Some(ProductCatalog::SILVER)
    );
    // 未登记的名字，但 exe + publisher 命中也可登记
    assert_eq!(
        ProductCatalog::registered(Some(&installed(
            "随便什么名字",
            "Perfect World Co.",
            "NTELauncher.exe"
        ))),
        Some(ProductCatalog::NTE)
    );
    // 标题含「白银之城」但不是登记项 → 不命中
    assert_eq!(
        ProductCatalog::registered(Some(&installed("白银之城攻略编辑器", "", "Launcher.exe"))),
        None
    );
    // 带 SteamId 不按登记项处理
    let mut steam = installed("原神", "", "");
    steam.steam_id = "9".into();
    assert_eq!(ProductCatalog::registered(Some(&steam)), None);
    assert_eq!(ProductCatalog::registered(None), None);
    // 别名命中但 only_manual 且程序/发布者不匹配 → 落到程序匹配（无）→ None
    let mut manual = installed("原神", "某个发行商", "game.exe");
    manual.only_manual = true;
    assert_eq!(ProductCatalog::registered(Some(&manual)), None);
    // only_manual 但程序证据匹配 → 仍登记
    let mut manual_brown = installed("BrownDust2", "Neowiz", "BrownDust II.exe");
    manual_brown.only_manual = true;
    assert_eq!(
        ProductCatalog::registered(Some(&manual_brown)),
        Some(ProductCatalog::BROWN)
    );
    // 发布者大小写不敏感
    assert_eq!(
        ProductCatalog::registered(Some(&installed(
            "网易云音乐",
            "netease cloud music inc.",
            "cloudmusic.exe"
        ))),
        Some(ProductCatalog::MUSIC)
    );
    // 名字两侧空白会被 Trim
    assert_eq!(
        ProductCatalog::registered(Some(&installed("  原神  ", "", ""))),
        Some(ProductCatalog::GENSHIN)
    );
}

#[test]
fn is_game_platform_role_and_client_code() {
    assert!(ProductCatalog::is_game(ProductCatalog::ENDFIELD));
    assert!(ProductCatalog::is_game(ProductCatalog::BROWN));
    assert!(!ProductCatalog::is_game(ProductCatalog::MUSIC));
    assert!(!ProductCatalog::is_game("Genshin Impact")); // 别名不是标准名
    assert!(ProductCatalog::is_game("原神")); // Genshin 的标准名就是「原神」
    assert!(ProductCatalog::is_game("崩坏：星穹铁道"));
    assert!(!ProductCatalog::is_game("原神 ")); // 精确匹配（不 Trim）

    assert_eq!(
        ProductCatalog::platform(ProductCatalog::ENDFIELD),
        Some(ProductCatalog::HYPER)
    );
    assert_eq!(
        ProductCatalog::platform(ProductCatalog::ARKNIGHTS),
        Some(ProductCatalog::HYPER)
    );
    assert_eq!(
        ProductCatalog::platform(ProductCatalog::GENSHIN),
        Some(ProductCatalog::MIHOYO)
    );
    assert_eq!(
        ProductCatalog::platform(ProductCatalog::STARRAIL),
        Some(ProductCatalog::MIHOYO)
    );
    assert_eq!(
        ProductCatalog::platform(ProductCatalog::ZENLESS),
        Some(ProductCatalog::MIHOYO)
    );
    assert_eq!(ProductCatalog::platform(ProductCatalog::NTE), None);
    assert_eq!(ProductCatalog::platform(ProductCatalog::BROWN), None);

    assert_eq!(ProductCatalog::role(ProductCatalog::HYPER), "游戏启动器");
    assert_eq!(ProductCatalog::role(ProductCatalog::MIHOYO), "游戏启动器");
    assert_eq!(ProductCatalog::role(ProductCatalog::BROWN), "游戏启动器");
    assert_eq!(ProductCatalog::role(ProductCatalog::NTE), "游戏本体");
    assert_eq!(ProductCatalog::role(ProductCatalog::SILVER), "游戏本体");
    assert_eq!(ProductCatalog::role(ProductCatalog::ARKNIGHTS), "游戏本体");
    assert_eq!(ProductCatalog::role(ProductCatalog::ENDFIELD), "游戏本体");
    assert_eq!(ProductCatalog::role(ProductCatalog::ZENLESS), "游戏本体");
    assert_eq!(ProductCatalog::role(ProductCatalog::GENSHIN), "游戏本体");
    assert_eq!(ProductCatalog::role(ProductCatalog::STARRAIL), "游戏本体");
    assert_eq!(ProductCatalog::role(ProductCatalog::MUSIC), "音乐播放器");
    assert_eq!(ProductCatalog::role("别的产品"), "应用本体");

    assert_eq!(
        ProductCatalog::client_code("Endfield.exe"),
        Some(ProductCatalog::ENDFIELD)
    );
    assert_eq!(
        ProductCatalog::client_code("ARKNIGHTS.EXE"),
        Some(ProductCatalog::ARKNIGHTS)
    );
    assert_eq!(
        ProductCatalog::client_code("ZenlessZoneZero.exe"),
        Some(ProductCatalog::ZENLESS)
    );
    assert_eq!(
        ProductCatalog::client_code("yuanshen.exe"),
        Some(ProductCatalog::GENSHIN)
    );
    assert_eq!(
        ProductCatalog::client_code("GenshinImpact.exe"),
        Some(ProductCatalog::GENSHIN)
    );
    assert_eq!(
        ProductCatalog::client_code("StarRail.exe"),
        Some(ProductCatalog::STARRAIL)
    );
    assert_eq!(ProductCatalog::client_code("Launcher.exe"), None);
    assert_eq!(ProductCatalog::client_code("BrownDust2.exe"), None);
    assert_eq!(ProductCatalog::client_code(""), None);
}

#[test]
fn affects_boundary_indicators() {
    assert!(ProductCatalog::affects("Endfield.exe"));
    assert!(ProductCatalog::affects("原神"));
    assert!(ProductCatalog::affects("Gamfs_BrownDust2"));
    assert!(ProductCatalog::affects("cloudmusic.exe"));
    assert!(ProductCatalog::affects("cloudmusic.dll"));
    assert!(ProductCatalog::affects("NTELauncher.exe"));
    assert!(ProductCatalog::affects("UnityPlayer.dll"));
    assert!(ProductCatalog::affects("SilverPalaceClient.exe"));
    assert!(ProductCatalog::affects("BrownDust II.exe"));
    assert!(ProductCatalog::affects("BrownDust2.exe"));
    assert!(ProductCatalog::affects("Launcher.exe"));
    assert!(ProductCatalog::affects("song.uc"));
    assert!(ProductCatalog::affects("song.UC!"));
    assert!(ProductCatalog::affects("Launcher.EXE"));
    assert!(!ProductCatalog::affects("cloudmusic.mp3"));
    assert!(!ProductCatalog::affects("readme.txt"));
    assert!(!ProductCatalog::affects(""));
}
