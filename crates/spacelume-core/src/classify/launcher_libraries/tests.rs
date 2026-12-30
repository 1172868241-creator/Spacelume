//! `crates/spacelume-core/src/classify/launcher_libraries.rs` 的单元测试。

use super::*;

#[test]
fn library_names_and_filters_match_old() {
    assert!(game_library_name("games"));
    assert!(game_library_name("Game Library"));
    assert!(!game_library_name("www"));
    assert!(!game_library_name("games2"));
    assert!(CREATE_PLATFORM_INDEX.contains("by_platform ON entry(g,n)"));
    assert!(CREATE_PLATFORM_INDEX.contains("WHERE folder=1 AND skip IS NULL"));
    assert!(
        PLATFORM_QUERY
            .starts_with("SELECT n,p,name,dir FROM entry INDEXED BY by_platform WHERE g=$0 AND ")
    );
    assert!(PLATFORM_FILTER.contains("'hypergryphlauncher'"));
    assert!(PLATFORM_FILTER.contains("'鹰角启动器'"));
    assert!(PLATFORM_FILTER.contains("'mihoyo launcher'"));
}

#[test]
fn verified_client_requires_platform_and_engine_evidence() {
    let files: Vec<String> = ["Endfield.exe", "UnityPlayer.dll"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let dirs = vec!["Endfield_Data".to_owned()];
    assert_eq!(
        verified_client(
            &files,
            &dirs,
            "Arknights Endfield",
            Some(ProductCatalog::HYPER)
        ),
        Some(ProductCatalog::ENDFIELD)
    );
    // platform 不匹配 → 不认
    assert_eq!(
        verified_client(
            &files,
            &dirs,
            "Arknights Endfield",
            Some(ProductCatalog::MIHOYO)
        ),
        None
    );
    // 没有 _Data 目录也没有 UnityPlayer → 不认
    assert_eq!(verified_client(&files[..1], &dirs, "x", None), None);
    // 没有同名 _Data 目录、也没有 verify_files.json → 不认
    assert_eq!(
        verified_client(&files, &[][..], "Arknights Endfield", None),
        None
    );
    // 只靠目录名线索 + verify_files.json + UnityPlayer.dll（无 <exe>_Data 目录）
    let genshin_files: Vec<String> = ["GenshinImpact.exe", "verify_files.json", "UnityPlayer.dll"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        verified_client(
            &genshin_files,
            &[],
            "Genshin Impact",
            Some(ProductCatalog::MIHOYO)
        ),
        Some(ProductCatalog::GENSHIN)
    );
    // 目录名线索不匹配 → 不认
    assert_eq!(
        verified_client(
            &genshin_files,
            &[],
            "Some Folder",
            Some(ProductCatalog::MIHOYO)
        ),
        None
    );
    // 非已知客户端 exe 即使有 _Data 也不认（第一道过滤是可执行文件名 → 游戏标准名）
    let unknown: Vec<String> = ["mystery.exe", "UnityPlayer.dll"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        verified_client(&unknown, &["mystery_Data".to_owned()], "mystery", None),
        None
    );
    // 大小写不敏感
    let upper: Vec<String> = ["ENDFIELD.EXE", "unityplayer.dll"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let upper_dirs = vec!["endfield_data".to_owned()];
    assert_eq!(
        verified_client(&upper, &upper_dirs, "x", Some(ProductCatalog::HYPER)),
        Some(ProductCatalog::ENDFIELD)
    );
}

#[test]
fn game_web_tree_requirements() {
    let ok: CiSet = [
        "index.html",
        "js",
        "data",
        "img",
        "audio",
        "package.json",
        "other.txt",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert!(is_game_web_tree(&ok));
    let mut missing_audio = ok.clone();
    missing_audio.remove("audio");
    assert!(!is_game_web_tree(&missing_audio));
    let mut no_js = ok.clone();
    no_js.remove("js");
    no_js.remove("data");
    assert!(!is_game_web_tree(&no_js));
    let mut with_git = ok.clone();
    with_git.insert(".git");
    assert!(!is_game_web_tree(&with_git));
    let mut rpg = ok.clone();
    rpg.insert("Game.rpgproject");
    assert!(!is_game_web_tree(&rpg));
    let mut rmmz = ok.clone();
    rmmz.insert("Game.rmmzproject");
    assert!(!is_game_web_tree(&rmmz));
    let mut rmmz_lower = ok.clone();
    rmmz_lower.insert("game.rmmzproject");
    assert!(!is_game_web_tree(&rmmz_lower));
}
