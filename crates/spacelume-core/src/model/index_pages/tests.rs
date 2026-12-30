//! `model/index_pages.rs` 的单元测试。

use super::*;
use crate::model::Volume;

#[test]
fn row_range_clamps_offset_and_expands_window() {
    // count=100, height=20, viewport=200 → 最大 offset=1800
    let r = RowRange::new(100, 20.0, 200.0, 300.0);
    assert_eq!(r.offset, 300.0);
    assert_eq!(r.first, 15);
    assert_eq!(r.start, 13);
    assert_eq!(r.end, 27);

    // 负偏移夹到 0
    let r = RowRange::new(100, 20.0, 200.0, -50.0);
    assert_eq!(r.offset, 0.0);
    assert_eq!(r.first, 0);
    assert_eq!(r.start, 0);
    assert_eq!(r.end, 12);

    // 超大偏移夹到末尾
    let r = RowRange::new(100, 20.0, 200.0, 99_999.0);
    assert_eq!(r.offset, 1800.0);
    assert_eq!(r.first, 90);
    assert_eq!(r.start, 88);
    assert_eq!(r.end, 100);

    // 空列表
    let r = RowRange::new(0, 20.0, 200.0, 0.0);
    assert_eq!(r.first, 0);
    assert_eq!(r.start, 0);
    assert_eq!(r.end, 0);

    // 视口比内容还高 → max offset 为负，offset 夹到该负值（落到负值）
    let r = RowRange::new(2, 10.0, 200.0, 0.0);
    assert_eq!(r.offset, -180.0);
    assert_eq!(r.first, 0);
    assert_eq!(r.end, 2);

    // 小数像素位置
    let r = RowRange::new(50, 24.5, 400.0, 100.0);
    assert_eq!(r.offset, 100.0);
    assert_eq!(r.first, (100.0_f64 / 24.5).floor() as i32);
}

#[test]
fn target_stays_in_bounds() {
    assert_eq!(RowRange::target(10, 5, 100), 9);
    assert_eq!(RowRange::target(10, 5, -100), 0);
    assert_eq!(RowRange::target(0, 3, 1), 0);
    assert_eq!(RowRange::target(10, 9, 1), 9);
    assert_eq!(RowRange::target(10, 0, 0), 0);
}

#[test]
fn nav_frame_caption_and_analysis_row_token() {
    let mut f = NavFrame::default();
    assert_eq!(f.mode, "folder");
    assert_eq!(f.caption(), "");
    f.path = "C:\\".into();
    assert_eq!(f.caption(), "C:\\");
    f.path = "C:\\Games\\Demo".into();
    assert_eq!(f.caption(), "Demo");
    f.label = "示例".into();
    assert_eq!(f.caption(), "示例");
    let row = AnalysisRow {
        key: "k".into(),
        path: "C:\\p".into(),
        owner: "o".into(),
        ..AnalysisRow::default()
    };
    assert_eq!(row.mode, "folder");
    assert_eq!(row.token(), "k|C:\\p|o");
    let copied = f.copy();
    assert_eq!(copied, f);
}

fn row(i: i32) -> AnalysisRow {
    AnalysisRow {
        name: format!("row {i}"),
        ..AnalysisRow::default()
    }
}

fn full_page(total: i32, number: i32, size: i32) -> AnalysisPage {
    let first = number * size;
    let count = size.min(total - first).max(0) as usize;
    AnalysisPage {
        items: (0..count).map(|j| row(first + j as i32)).collect(),
        total,
        ..AnalysisPage::default()
    }
}

#[test]
fn page_missing_detects_before_inside_and_after_window() {
    let mut page = AnalysisPage {
        total: 100,
        start: 10,
        items: (10..20).map(row).collect(),
        ..AnalysisPage::default()
    };
    let range = RowRange {
        first: 0,
        start: 0,
        end: 12,
        offset: 0.0,
    };
    // 视口第一行不在缓存 → 需要该行所在页
    assert_eq!(page.missing(&range, 10), 0);
    let range = RowRange {
        first: 12,
        start: 10,
        end: 14,
        offset: 0.0,
    };
    assert_eq!(page.missing(&range, 10), -1);
    // 窗口起始早于缓存 → 返回前一页
    let range = RowRange {
        first: 12,
        start: 5,
        end: 14,
        offset: 0.0,
    };
    assert_eq!(page.missing(&range, 10), 0);
    // 窗口末端超过缓存+6 → 返回缓存之后的一页
    let range = RowRange {
        first: 12,
        start: 12,
        end: 25,
        offset: 0.0,
    };
    assert_eq!(page.missing(&range, 10), 2);
    // 全部都在缓存里 → -1
    page.start = 0;
    page.items = (0..100).map(row).collect();
    assert_eq!(page.missing(&range, 10), -1);
}

#[test]
fn page_include_appends_prepends_replaces_and_trims() {
    let range = RowRange {
        first: 0,
        start: 0,
        end: 25,
        offset: 0.0,
    };
    let mut page = AnalysisPage {
        total: 100,
        ..AnalysisPage::default()
    };
    // 初始：页 1（行 10..20），start=10
    page.include(full_page(100, 1, 10), 1, 10, &range).unwrap();
    assert_eq!(page.start, 10);
    assert_eq!(page.items.len(), 10);
    assert_eq!(page.at(10).unwrap().name, "row 10");
    assert!(page.at(9).is_none());

    // 追加页 2（行 20..30）到尾部
    page.include(full_page(100, 2, 10), 2, 10, &range).unwrap();
    assert_eq!(page.start, 10);
    assert_eq!(page.items.len(), 20);
    // 裁剪：lower = max(0, 0/10-1)*10 = 0；upper = min(100, (25/10+2)*10)=40 → 不裁
    assert_eq!(page.at(29).unwrap().name, "row 29");

    // 前插页 0（行 0..10）到头部
    page.include(full_page(100, 0, 10), 0, 10, &range).unwrap();
    assert_eq!(page.start, 0);
    assert_eq!(page.items.len(), 30);
    assert_eq!(page.items[0].name, "row 0");

    // 不连续（跳到远处）→ 整体替换为页 5；此时视口 range 也跟着到 53..65
    let far = RowRange {
        first: 55,
        start: 53,
        end: 65,
        offset: 0.0,
    };
    page.include(full_page(100, 5, 10), 5, 10, &far).unwrap();
    assert_eq!(page.start, 50);
    assert_eq!(page.items.len(), 10);
    assert_eq!(page.at(50).unwrap().name, "row 50");
    assert!(page.at(59).is_some());
    assert!(page.at(60).is_none());

    // 不匹配的 total → InvalidData 错误
    let mut bad = full_page(99, 0, 10);
    bad.total = 99;
    let err = page.include(bad, 0, 10, &range).unwrap_err();
    assert_eq!(err.to_string(), "数据无效：索引已变化，请刷新后重试。");
    let mut short = full_page(100, 0, 10);
    short.items.pop();
    assert!(page.include(short, 0, 10, &range).is_err());
}

#[test]
fn page_include_trims_to_viewport_window() {
    let mut page = AnalysisPage {
        total: 100,
        ..AnalysisPage::default()
    };
    let far_range = RowRange {
        first: 60,
        start: 58,
        end: 78,
        offset: 0.0,
    };
    // 前置建立页 4/5/6/7/8，视口在 6 附近会裁掉远处页
    page.include(full_page(100, 4, 10), 4, 10, &far_range)
        .unwrap();
    page.include(full_page(100, 5, 10), 5, 10, &far_range)
        .unwrap();
    page.include(full_page(100, 6, 10), 6, 10, &far_range)
        .unwrap();
    page.include(full_page(100, 7, 10), 7, 10, &far_range)
        .unwrap();
    page.include(full_page(100, 8, 10), 8, 10, &far_range)
        .unwrap();
    // lower = max(0, 58/10-1)*10 = 40；upper = min(100,(78/10+2)*10)=90
    assert_eq!(page.start, 40);
    assert_eq!(page.items.len(), 50);
    assert_eq!(page.at(40).unwrap().name, "row 40");
    assert_eq!(page.at(89).unwrap().name, "row 89");
}

#[test]
fn current_checks_search_frame_identity_without_privacy() {
    let mut data = Snapshot::default();
    data.volumes.push(Volume {
        id: "C:".into(),
        generation: 1,
        revision: 2,
        online: true,
        ..Volume::default()
    });
    let read = NavFrame {
        mode: "search".into(),
        by_name: true,
        query: "x".into(),
        volume: "C:".into(),
        ..NavFrame::default()
    };
    let active = read.clone();
    let page = AnalysisPage {
        stamp: AnalysisPage::read_stamp(&data, &read),
        ..AnalysisPage::default()
    };
    assert!(page.current(&data, &read, Some(&active), "x"));
    assert!(!page.current(&data, &read, Some(&active), "y"));
    assert!(!page.current(&data, &read, None, "x"));
    let mut not_search = active.clone();
    not_search.mode = "folder".into();
    assert!(!page.current(&data, &read, Some(&not_search), "x"));
    let mut other_read = read.clone();
    other_read.mode = "folder".into();
    assert!(!page.current(&data, &other_read, Some(&active), "x"));
    // 卷状态改变 → stamp 失效
    data.volumes[0].revision = 3;
    assert!(!page.current(&data, &read, Some(&active), "x"));

    // 读戳格式：搜索模式含全部卷；普通模式仅匹配 Id（区分大小写）
    data.volumes.push(Volume {
        id: "D:".into(),
        generation: 7,
        revision: 8,
        online: false,
        connection_pending: true,
        index_error: Some("e".into()),
        ..Volume::default()
    });
    let stamp = AnalysisPage::read_stamp(&data, &read);
    assert_eq!(stamp, "C::1:3:True:False:False|D::7:8:False:True:True");
    let folder = NavFrame {
        mode: "folder".into(),
        volume: "C:".into(),
        ..NavFrame::default()
    };
    assert_eq!(
        AnalysisPage::read_stamp(&data, &folder),
        "C::1:3:True:False:False"
    );
    let lower = NavFrame {
        mode: "folder".into(),
        volume: "c:".into(),
        ..NavFrame::default()
    };
    assert_eq!(AnalysisPage::read_stamp(&data, &lower), "");
}
