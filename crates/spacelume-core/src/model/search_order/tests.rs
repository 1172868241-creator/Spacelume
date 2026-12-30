//! `crates/spacelume-core/src/model/search_order.rs` 的单元测试。

use super::*;
use crate::model::disk_breakdown::StoragePart;
use crate::model::{Installed, RootInfo, Volume};

#[test]
fn slice_matches_every_boundary_like_old_s10() {
    for &count in &[
        0i64, 1, 2, 3, 63, 64, 65, 127, 128, 129, 511, 1025, 4095, 4096, 4097,
    ] {
        for &size in &[1i32, 7, 63, 64, 65, 128] {
            for skip in 0..count + i64::from(size) {
                let slice = SearchOrder::slice(count, skip, size).unwrap();
                let take = (count - skip).min(i64::from(size)).max(0);
                assert_eq!(i64::from(slice.take), take);
                if take > 0 {
                    let first = if slice.reverse {
                        count - slice.skip - i64::from(slice.take)
                    } else {
                        slice.skip
                    };
                    assert_eq!(first, skip);
                    assert!(slice.skip <= skip && slice.skip <= count - skip - take);
                }
            }
        }
    }
    assert_eq!(
        SearchOrder::slice(i64::MAX, i64::MAX - 3, 64).unwrap(),
        Slice {
            reverse: true,
            skip: 0,
            take: 3
        }
    );
    assert_eq!(
        SearchOrder::slice(10, 10, 10).unwrap(),
        Slice {
            reverse: false,
            skip: 0,
            take: 0
        }
    );
    assert_eq!(
        SearchOrder::slice(10, 0, 0).unwrap(),
        Slice {
            reverse: false,
            skip: 0,
            take: 0
        }
    );
    assert!(SearchOrder::slice(-1, 0, 10).is_err());
    assert!(SearchOrder::slice(10, -1, 10).is_err());
    assert!(SearchOrder::slice(10, 0, -1).is_err());
}

fn sample_snapshot() -> Snapshot {
    Snapshot {
        apps: vec![
            Installed {
                id: "via-tags".into(),
                name: "Tagged".into(),
                roots: vec![RootInfo {
                    path: "C:\\Tagged".into(),
                    vol_id: "C:".into(),
                    bytes: Some(300),
                    ..RootInfo::default()
                }],
                ..Installed::default()
            },
            Installed {
                id: "via-author".into(),
                name: "Foreign".into(),
                publisher: "écran".into(),
                ..Installed::default()
            },
            Installed {
                id: "other".into(),
                name: "Other App".into(),
                ..Installed::default()
            },
        ],
        volumes: vec![
            Volume {
                id: "C:".into(),
                root: "C:\\".into(),
                generation: 1,
                online: true,
                breakdown: vec![
                    StoragePart {
                        kind: "项目".into(),
                        owner: "project".into(),
                        title: "Écran".into(),
                        bytes: 500,
                        role: "工程文件".into(),
                        ..StoragePart::default()
                    },
                    StoragePart {
                        kind: "应用".into(),
                        owner: "via-tags".into(),
                        title: "Tagged".into(),
                        bytes: 999,
                        ..StoragePart::default()
                    },
                    StoragePart {
                        kind: "其他已用".into(),
                        owner: "misc".into(),
                        title: "Écran 辅助".into(),
                        bytes: 100,
                        ..StoragePart::default()
                    },
                ],
                ..Volume::default()
            },
            Volume {
                id: "D:".into(),
                root: "D:\\".into(),
                generation: 0, // 未索引 → 不参与分组
                online: true,
                breakdown: vec![StoragePart {
                    kind: "项目".into(),
                    owner: "p2".into(),
                    title: "Écran offline".into(),
                    bytes: 1,
                    ..StoragePart::default()
                }],
                ..Volume::default()
            },
            Volume {
                id: "E:".into(),
                root: "E:\\".into(),
                generation: 2,
                index_error: Some("bad".into()),
                breakdown: vec![StoragePart {
                    kind: "项目".into(),
                    owner: "p3".into(),
                    title: "Écran error".into(),
                    bytes: 1,
                    ..StoragePart::default()
                }],
                ..Volume::default()
            },
        ],
        ..Snapshot::default()
    }
}

fn prefs() -> CiMap<Preference> {
    let mut prefs = CiMap::new();
    prefs.insert(
        "via-tags",
        Preference {
            id: "via-tags".into(),
            tags: "e\u{301}cran".into(),
            ..Preference::default()
        },
    );
    prefs
}

#[test]
fn objects_search_unicode_folds_and_groups() {
    // 对象搜索：应用名/发布者/标签 + 分类分组标题
    let snap = sample_snapshot();
    let frame = NavFrame {
        volume: "C:".into(),
        ..NavFrame::default()
    };
    let hits = SearchOrder::objects(&frame, &snap, &prefs(), &SearchText::key("écran"), &|| {
        false
    })
    .expect("未取消");
    let names: Vec<&str> = hits.iter().map(|h| h.name.as_str()).collect();
    // 按字节降序：Écran(500) > Tagged(300) > Écran 辅助(100)；Foreign 无字节 → 最后
    assert_eq!(names, vec!["Écran", "Tagged", "Écran 辅助", "Foreign"]);
    let group = &hits[0];
    assert_eq!(group.mode, "places");
    assert!(group.directory);
    assert_eq!(group.category, "项目");
    assert_eq!(group.role, "C: · 项目");
    assert_eq!(group.volume, "C:");
    assert_eq!(group.owner, "project");
    assert_eq!(group.bytes, Some(500));
    assert!(
        !hits
            .iter()
            .any(|h| h.owner == "via-tags" && h.mode == "places")
    );

    // 应用行：Tagged 走标签匹配（组合字符），Foreign 走发布者匹配
    let tagged = hits.iter().find(|h| h.owner == "via-tags").unwrap();
    assert_eq!(tagged.mode, "app");
    assert_eq!(tagged.category, "应用");
    assert_eq!(tagged.role, "桌面应用 · 应用");
    assert_eq!(tagged.bytes, Some(300));
    assert_eq!(tagged.volume, "C:");
    let foreign = hits.iter().find(|h| h.owner == "via-author").unwrap();
    assert_eq!(foreign.mode, "app");
    assert_eq!(foreign.bytes, None);
    assert_eq!(foreign.reason, "écran");

    // 按名称（大小写不敏感）排序
    let by_name = NavFrame {
        volume: "Z:".into(),
        by_name: true,
        ..NavFrame::default()
    };
    let sorted = SearchOrder::objects(
        &by_name,
        &snap,
        &prefs(),
        &SearchText::key("écran"),
        &|| false,
    )
    .unwrap();
    let names: Vec<&str> = sorted.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(names, vec!["Foreign", "Tagged", "Écran", "Écran 辅助"]);
    // 应用行的 Volume 取导航帧的卷；分组行取所属卷 Id
    assert_eq!(sorted[0].volume, "Z:");
    assert_eq!(sorted[2].volume, "C:");

    // 取消 → OperationCancelled
    let cancelled = SearchOrder::objects(&frame, &snap, &prefs(), "x", &|| true);
    assert_eq!(cancelled, Err(OperationCancelled));
}

#[test]
fn objects_empty_query_lists_everything_and_skips_offline_or_errored_volumes() {
    let snap = sample_snapshot();
    let frame = NavFrame::default();
    let hits = SearchOrder::objects(&frame, &snap, &CiMap::new(), "", &|| false).unwrap();
    // 3 个应用 + C: 上 2 个非应用分组（Tagged 组因 Owner 属于已有应用而跳过）
    assert_eq!(hits.len(), 5);
    assert!(
        !hits
            .iter()
            .any(|h| h.name.contains("offline") || h.name.contains("error"))
    );
}
