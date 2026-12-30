//! `crates/spacelume-core/src/classify/kind.rs` 的单元测试。

use super::*;

#[test]
fn fixed_categories_are_complete_and_mapping_is_total() {
    assert_eq!(
        Kind::CATEGORIES,
        [
            "照片",
            "视频",
            "音乐",
            "其他已用",
            "游戏",
            "项目",
            "文档",
            "应用",
            "Windows 系统",
            "AI 模型",
            "数据文件",
            "备份与归档",
            "下载"
        ]
    );
    let expected = [
        (Kind::PHOTO, "照片"),
        (Kind::VIDEO, "视频"),
        (Kind::MUSIC, "音乐"),
        (Kind::AI_MODELS, "AI 模型"),
        (Kind::DATA_FILES, "数据文件"),
        (Kind::DOWNLOADS, "下载"),
        (Kind::SYSTEM, "Windows 系统"),
        (Kind::APP, "应用"),
        (Kind::GAME, "游戏"),
        (Kind::PROJECT, "项目"),
        (Kind::DOCS, "文档"),
        (Kind::ARCHIVE, "备份与归档"),
        // 不在固定分类内的归属分类 → 其他已用
        (Kind::PENDING, "其他已用"),
        (Kind::SHARED, "其他已用"),
        (Kind::RESIDUAL, "其他已用"),
        // 旧版媒体索引值、DiskBreakdown / AppPurpose 的其他值、空与未知 → 其他已用
        ("媒体", "其他已用"),
        ("照片视频音乐", "其他已用"),
        (crate::model::DiskBreakdown::OTHER, "其他已用"),
        (crate::model::AppPurpose::OTHER, "其他已用"),
        ("", "其他已用"),
        ("某个未知类别", "其他已用"),
    ];
    for (input, want) in expected {
        assert_eq!(Kind::category(input), want, "input={input}");
    }
    // 展示名也可直接喂入（幂等）
    for c in Kind::CATEGORIES {
        assert_eq!(Kind::category(c), c);
        assert!(Kind::is_category(c));
    }
    // 结果只会落在固定分类里
    for old in [
        Kind::PHOTO,
        Kind::VIDEO,
        Kind::MUSIC,
        Kind::AI_MODELS,
        Kind::DATA_FILES,
        Kind::DOCS,
        Kind::DOWNLOADS,
        Kind::ARCHIVE,
        Kind::SYSTEM,
        Kind::PENDING,
        Kind::SHARED,
        Kind::RESIDUAL,
        Kind::APP,
        Kind::GAME,
        Kind::PROJECT,
        "媒体",
        "任意",
    ] {
        assert!(Kind::is_category(Kind::category(old)));
    }
    // DiskBreakdown 的常量直接映射
    assert_eq!(Kind::category("文档"), "文档");
}

#[test]
fn display_and_from_display_round_trip() {
    assert_eq!(Kind::display(Kind::PHOTO), "照片");
    assert_eq!(Kind::display(Kind::VIDEO), "视频");
    assert_eq!(Kind::display(Kind::MUSIC), "音乐");
    assert_eq!(Kind::display(Kind::AI_MODELS), "AI 模型");
    assert_eq!(Kind::display(Kind::DATA_FILES), "数据文件");
    assert_eq!(Kind::display(Kind::DOWNLOADS), "下载");
    assert_eq!(Kind::display(Kind::SYSTEM), "Windows 系统");
    assert_eq!(Kind::display(Kind::PENDING), "已找到，尚未分类");
    assert_eq!(Kind::display(Kind::RESIDUAL), "文件统计以外的占用");
    assert_eq!(Kind::display(Kind::SHARED), "共享占用");
    assert_eq!(Kind::display(Kind::APP), "应用");
    assert_eq!(Kind::display(Kind::GAME), "游戏");
    assert_eq!(Kind::display(Kind::PROJECT), "项目");
    assert_eq!(Kind::display(Kind::DOCS), "文档");
    assert_eq!(Kind::display(Kind::ARCHIVE), "备份与归档");
    assert_eq!(Kind::from_display("照片"), Kind::PHOTO);
    assert_eq!(Kind::from_display("视频"), Kind::VIDEO);
    assert_eq!(Kind::from_display("音乐"), Kind::MUSIC);
    assert_eq!(Kind::from_display("下载"), Kind::DOWNLOADS);
    assert_eq!(Kind::from_display("应用"), "应用");
    assert_eq!(Kind::from_display("Windows 系统"), "Windows 系统");
}

#[test]
fn predicates_follow_updated_sets() {
    assert!(Kind::personal(Kind::APP));
    assert!(Kind::personal(Kind::ARCHIVE));
    assert!(Kind::personal(Kind::PHOTO));
    assert!(Kind::personal(Kind::AI_MODELS));
    assert!(!Kind::personal(Kind::SYSTEM));
    assert!(!Kind::personal(Kind::PENDING));
    assert!(Kind::personal("应用"));
    // 主类判断区分大小写（中文/固定值无影响，但索引值非 CI）
    assert!(!Kind::personal("应用 "));
    assert!(Kind::on_home(Kind::SYSTEM));
    assert!(!Kind::on_home(Kind::SHARED));
    assert!(Kind::paged(Kind::PENDING));
    assert!(Kind::paged(Kind::SHARED));
    assert!(!Kind::paged(Kind::RESIDUAL));
    assert!(Kind::by_file(Kind::PHOTO));
    assert!(Kind::by_file(Kind::VIDEO));
    assert!(Kind::by_file(Kind::MUSIC));
    assert!(Kind::by_file(Kind::AI_MODELS));
    assert!(Kind::by_file(Kind::DATA_FILES));
    assert!(Kind::by_file(Kind::PENDING));
    assert!(!Kind::by_file(Kind::APP));
    assert_eq!(Kind::MAIN.len(), 11);
    assert_eq!(Kind::SELECTABLE.len(), 12);
    assert!(Kind::is("应用", "应用"));
    assert!(Kind::is("Windows 系统", "windows 系统"));
    assert!(!Kind::is("应用", "游戏"));
}
