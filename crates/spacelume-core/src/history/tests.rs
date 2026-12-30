//! `crates/spacelume-core/src/history.rs` 的单元测试（合成临时库，不触碰真实数据）。

use super::*;
use crate::category_labels::set_manual_category;
use crate::model::models::{Snapshot, Volume};
use crate::model::time::utc_day;
use crate::store::Store;
use crate::test_support::TempDir;
use crate::win::CancelToken;

/// 2026-12-30 12:00:00 UTC。
const NOW: i64 = 1_798_632_000;

fn volume(id: &str, root: &str, generation: i64, total: i64, free: i64) -> Volume {
    Volume {
        id: id.to_owned(),
        root: root.to_owned(),
        label: "合成卷".to_owned(),
        format: "NTFS".to_owned(),
        online: true,
        total,
        free,
        available: free,
        generation,
        revision: generation,
        index_root: root.to_owned(),
        whole: true,
        ..Volume::default()
    }
}

struct Fixture {
    dir: TempDir,
}

impl Fixture {
    /// 两个在线卷：F:\Games=700、F:\Docs=300、G:\Apps=200、G:\SteamLibrary=400；
    /// 应用 steam:730=1000、steam:999=100、msix:wechat=200；分类合计 1600。
    fn new(tag: &str) -> Self {
        let dir = TempDir::new(tag);
        let snapshot = Snapshot {
            volumes: vec![
                volume("VOL-F", "F:\\", 1, 10_000, 4_000),
                volume("VOL-G", "G:\\", 2, 20_000, 5_000),
            ],
            saved: 639_000_000_000_000_000,
            ..Snapshot::default()
        };
        let store = Store::open(dir.db_path()).expect("打开合成库");
        store
            .with_conn(|conn| {
                conn.execute_batch("BEGIN IMMEDIATE")?;
                conn.execute(
                    "INSERT INTO scan(g,vol,root,full) VALUES(1,'VOL-F','F:\\',1),(2,'VOL-G','G:\\',1)",
                    [],
                )?;
                conn.execute(
                    "INSERT INTO head(vol,g) VALUES('VOL-F',1),('VOL-G',2)",
                    [],
                )?;
                let decisions = [
                    (
                        101,
                        1,
                        "游戏",
                        "steam:730",
                        "CS2",
                        "游戏本体",
                        "F:\\Games\\Steam\\CS2",
                    ),
                    (102, 1, "文档", "location:docs", "Docs", "文档", "F:\\Docs"),
                    (
                        103,
                        1,
                        "游戏",
                        "steam:999",
                        "Other",
                        "游戏本体",
                        "F:\\Games\\Other\\X",
                    ),
                    (
                        201,
                        2,
                        "应用",
                        "msix:wechat",
                        "微信",
                        "应用本体",
                        "G:\\Apps\\WeChat",
                    ),
                    (
                        202,
                        2,
                        "游戏",
                        "steam:730",
                        "CS2",
                        "游戏本体",
                        "G:\\SteamLibrary\\CS2",
                    ),
                ];
                for (t, g, kind, owner, title, role, origin) in decisions {
                    conn.execute(
                        "INSERT INTO decision(t,g,kind,owner,title,role,why,related,origin) VALUES(?1,?2,?3,?4,?5,?6,'依据','',?7)",
                        params![t, g, kind, owner, title, role, origin],
                    )?;
                }
                let folders = [
                    (1, 1, 0, 0, "F:\\", 1, "F:\\"),
                    (1, 2, 1, 1, "Games", 1, "F:\\Games"),
                    (1, 3, 2, 2, "Steam", 1, "F:\\Games\\Steam"),
                    (1, 4, 2, 2, "Other", 1, "F:\\Games\\Other"),
                    (1, 5, 1, 1, "Docs", 1, "F:\\Docs"),
                    (2, 1, 0, 0, "G:\\", 1, "G:\\"),
                    (2, 2, 1, 1, "Apps", 1, "G:\\Apps"),
                    (2, 4, 1, 1, "SteamLibrary", 1, "G:\\SteamLibrary"),
                ];
                for (g, n, p, depth, name, folder, dir) in folders {
                    conn.execute(
                        "INSERT INTO entry(g,n,p,depth,name,k,folder,dir,bytes,logical,changed,links,flags,skip,marker,tag,bill,search_alias) VALUES(?1,?2,?3,?4,?5,'',?6,?7,NULL,NULL,0,1,16,NULL,NULL,0,0,'')",
                        params![g, n, p, depth, name, folder, dir],
                    )?;
                }
                let rolls = [
                    (1, 1, 101, 600, 3),
                    (1, 1, 102, 300, 2),
                    (1, 1, 103, 100, 1),
                    (1, 2, 101, 600, 3),
                    (1, 2, 103, 100, 1),
                    (1, 3, 101, 600, 3),
                    (1, 4, 103, 100, 1),
                    (1, 5, 102, 300, 2),
                    (2, 1, 201, 200, 2),
                    (2, 1, 202, 400, 4),
                    (2, 2, 201, 200, 2),
                    (2, 4, 202, 400, 4),
                ];
                for (g, n, t, bytes, files) in rolls {
                    conn.execute(
                        "INSERT INTO roll(g,n,t,bytes,logical,files) VALUES(?1,?2,?3,?4,?4,?5)",
                        params![g, n, t, bytes, files],
                    )?;
                }
                conn.execute_batch("COMMIT")?;
                Ok(())
            })
            .expect("写入合成数据");
        store
            .save_snapshot(&snapshot, &CancelToken::new())
            .expect("保存合成快照");
        drop(store);
        Self { dir }
    }

    fn store(&self) -> Store {
        Store::open(self.dir.db_path()).expect("打开合成写连接")
    }

    fn read(&self) -> ReadStore {
        ReadStore::open(self.dir.db_path()).expect("只读打开合成库")
    }
}

/// 把 F:\Docs 的字节从 300 改成 500（根卷汇总与目录节点同时改，保持口径一致）。
fn bump_docs(store: &Store) {
    store
        .with_conn(|conn| {
            conn.execute(
                "UPDATE roll SET bytes=500, logical=500 WHERE g=1 AND n IN (1,5) AND t=102",
                [],
            )?;
            Ok(())
        })
        .expect("修改合成数据");
}

fn count(store: &Store, table: &str) -> i64 {
    store
        .with_conn(|conn| {
            let sql = format!("SELECT count(*) FROM {table}");
            Ok(conn.query_row(&sql, [], |r| r.get(0))?)
        })
        .expect("计数")
}

fn insert_manual_point(
    store: &Store,
    day: &str,
    captured_at: i64,
    total_bytes: u64,
    dim: (&str, &str, &str, u64),
) -> i64 {
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO space_history(day, captured_at, total_bytes) VALUES(?1, ?2, ?3)",
                params![day, captured_at, to_i64(total_bytes)],
            )?;
            let id = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO space_history_dim(snap, dim, key, name, bytes) VALUES(?1, ?2, ?3, ?4, ?5)",
                params![id, dim.0, dim.1, dim.2, to_i64(dim.3)],
            )?;
            Ok(id)
        })
        .expect("插入手工快照")
}

fn insert_manual_dim(store: &Store, snap: i64, dim: &str, key: &str, name: &str, bytes: u64) {
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO space_history_dim(snap, dim, key, name, bytes) VALUES(?1, ?2, ?3, ?4, ?5)",
                params![snap, dim, key, name, to_i64(bytes)],
            )?;
            Ok(())
        })
        .expect("插入手工维度");
}

fn change_by<'a>(changes: &'a [HistoryChange], key: &str) -> &'a HistoryChange {
    changes
        .iter()
        .find(|c| c.key == key)
        .unwrap_or_else(|| panic!("缺少变化项 {key}"))
}

#[test]
fn utc_day_and_dir_key() {
    assert_eq!(utc_day(0), "1970-01-01");
    assert_eq!(utc_day(NOW), "2026-12-30");
    assert_eq!(utc_day(1_709_164_800), "2024-02-29");
    assert_eq!(utc_day(-1), "1969-12-31");
    assert_eq!(normalize_dir_key("G:\\Data\\"), "g:\\data");
    assert_eq!(normalize_dir_key("G:/Data"), "g:\\data");
    assert_eq!(normalize_dir_key("G:\\"), "g:\\");
}

#[test]
fn empty_store_records_nothing_and_reports_empty() {
    let dir = TempDir::new("history-empty");
    let store = Store::open(dir.db_path()).expect("打开合成库");
    assert!(!record_snapshot(&store, NOW).expect("空库不记录"));
    let read = ReadStore::open(dir.db_path()).expect("只读打开");
    for days in [7, 30, 90] {
        let report = get_history(&read, days).expect("查询空历史");
        assert_eq!(report.days, days);
        assert!(report.latest.is_none());
        assert!(report.baseline.is_none());
        assert!(report.points.is_empty());
        assert!(report.categories.is_empty());
        assert!(report.directories.is_empty());
        assert!(report.apps.is_empty());
    }
    let err = get_history(&read, 15).expect_err("非法窗口应报错");
    match err {
        SpacelumeError::InvalidData(message) => {
            assert_eq!(message, "不支持的时间范围：15（应为 7、30 或 90 天）");
        }
        other => panic!("应为 InvalidData，实际 {other:?}"),
    }
    for days in [0, 1, 31, 365] {
        assert!(get_history(&read, days).is_err());
    }
}

#[test]
fn records_baseline_with_categories_directories_and_apps() {
    let fixture = Fixture::new("history-baseline");
    let store = fixture.store();
    assert!(record_snapshot(&store, NOW).expect("记录首份基线"));
    let read = fixture.read();
    let report = get_history(&read, 7).expect("查询历史");
    assert_eq!(report.days, 7);
    assert_eq!(report.points.len(), 1);
    let latest = report.latest.clone().expect("最新快照");
    assert_eq!(report.baseline, Some(latest.clone()));
    assert_eq!(report.points[0], latest);
    assert_eq!(latest.day, "2026-12-30");
    assert_eq!(latest.captured_at, NOW);
    assert_eq!(latest.total_bytes, 1600);

    let overview = crate::query::get_overview(&read).expect("总览");
    assert_eq!(report.categories.len(), 13);
    assert_eq!(report.categories.len(), overview.categories.len());
    for category in &overview.categories {
        let change = change_by(&report.categories, &category.name);
        assert_eq!(change.name, category.name);
        assert_eq!(change.latest_bytes, category.bytes);
        assert_eq!(change.baseline_bytes, category.bytes);
        assert_eq!(change.delta_bytes, 0);
    }
    assert_eq!(
        report
            .categories
            .iter()
            .map(|c| c.latest_bytes)
            .sum::<u64>(),
        overview.categories.iter().map(|c| c.bytes).sum::<u64>()
    );

    // 只记一级目录，不出现二级路径。
    let dirs: Vec<(&str, u64)> = report
        .directories
        .iter()
        .map(|c| (c.name.as_str(), c.latest_bytes))
        .collect();
    assert_eq!(
        dirs,
        vec![
            ("F:\\Docs", 300),
            ("F:\\Games", 700),
            ("G:\\Apps", 200),
            ("G:\\SteamLibrary", 400),
        ]
    );
    assert!(
        report
            .directories
            .iter()
            .all(|c| c.key == normalize_dir_key(&c.name) && c.delta_bytes == 0)
    );
    assert!(report.directories.iter().all(|c| {
        c.key != "f:\\games\\steam" && c.key != "f:\\games\\other" && !c.key.contains("wechat")
    }));

    // 应用只含应用归属实体（按 ID 合并、0 字节不记）。
    let apps: Vec<(&str, &str, u64)> = report
        .apps
        .iter()
        .map(|c| (c.key.as_str(), c.name.as_str(), c.latest_bytes))
        .collect();
    assert_eq!(
        apps,
        vec![
            ("steam:730", "CS2", 1000),
            ("steam:999", "Other", 100),
            ("msix:wechat", "微信", 200),
        ]
    );
    assert!(report.apps.iter().all(|c| c.delta_bytes == 0));

    assert_eq!(count(&store, "space_history"), 1);
    assert_eq!(count(&store, "space_history_dim"), 13 + 4 + 3);
    assert_eq!(count(&store, "category_rules"), 0);
}

#[test]
fn same_day_overwrites_and_unchanged_skips() {
    let fixture = Fixture::new("history-same-day");
    let store = fixture.store();
    assert!(record_snapshot(&store, NOW).expect("首次记录"));
    assert!(!record_snapshot(&store, NOW + 3600).expect("同日同数据跳过"));
    let report = get_history(&fixture.read(), 30).expect("查询");
    assert_eq!(report.points.len(), 1);
    let latest = report.latest.expect("最新");
    assert_eq!(latest.captured_at, NOW, "数据一致时不更新 captured_at");
    assert_eq!(latest.total_bytes, 1600);

    bump_docs(&store);
    let later = NOW + 7200;
    assert!(record_snapshot(&store, later).expect("同日数据变化覆盖"));
    let report = get_history(&fixture.read(), 30).expect("查询");
    assert_eq!(report.points.len(), 1, "同一 UTC 日只保留一份");
    let latest = report.latest.expect("最新");
    assert_eq!(latest.id, report.points[0].id);
    assert_eq!(latest.captured_at, later);
    assert_eq!(latest.total_bytes, 1800);
    assert_eq!(latest.day, "2026-12-30");
    assert_eq!(report.baseline, Some(latest));
    let docs = change_by(&report.directories, "f:\\docs");
    assert_eq!(docs.name, "F:\\Docs");
    assert_eq!(docs.latest_bytes, 500);
    assert_eq!(docs.baseline_bytes, 500);
    assert_eq!(docs.delta_bytes, 0);
    assert_eq!(count(&store, "space_history"), 1);
    assert_eq!(count(&store, "space_history_dim"), 13 + 4 + 3);
    assert!(!record_snapshot(&store, later + 1).expect("覆盖后同数据跳过"));
}

#[test]
fn new_day_without_change_skips_and_change_adds_point() {
    let fixture = Fixture::new("history-next-day");
    let store = fixture.store();
    assert!(record_snapshot(&store, NOW).expect("首次记录"));
    let next_day = NOW + DAY_SECS;
    assert!(!record_snapshot(&store, next_day).expect("次日无变化不新增"));
    assert_eq!(
        get_history(&fixture.read(), 7).expect("查询").points.len(),
        1
    );

    bump_docs(&store);
    assert!(record_snapshot(&store, next_day).expect("次日有变化新增"));
    let report = get_history(&fixture.read(), 7).expect("查询");
    assert_eq!(report.points.len(), 2);
    assert_eq!(report.points[0].day, "2026-12-30");
    assert_eq!(report.points[1].day, "2026-12-31");
    let baseline = report.baseline.clone().expect("基线");
    let latest = report.latest.clone().expect("最新");
    assert_eq!(baseline.id, report.points[0].id);
    assert_eq!(latest.id, report.points[1].id);
    assert_eq!(baseline.total_bytes, 1600);
    assert_eq!(latest.total_bytes, 1800);
    assert_eq!(report.days, 7, "不足 7 天时基线退回最早一份");

    assert_eq!(report.categories[0].name, "文档");
    assert_eq!(report.categories[0].delta_bytes, 200);
    assert_eq!(report.categories[0].latest_bytes, 500);
    assert_eq!(report.categories[0].baseline_bytes, 300);
    assert_eq!(report.directories[0].key, "f:\\docs");
    assert_eq!(report.directories[0].delta_bytes, 200);
    assert_eq!(report.directories[0].latest_bytes, 500);
    assert_eq!(report.directories[0].baseline_bytes, 300);
    assert!(report.apps.iter().all(|c| c.delta_bytes == 0));
    assert!(report.apps.iter().all(|c| !c.name.is_empty()));

    // 同日再改仍覆盖第二天，不新增第三份。
    bump_docs_again(&store);
    assert!(record_snapshot(&store, next_day + 60).expect("同日再次覆盖"));
    let report = get_history(&fixture.read(), 7).expect("查询");
    assert_eq!(report.points.len(), 2);
    let latest = report.latest.expect("最新");
    assert_eq!(latest.total_bytes, 2400);
    assert_eq!(latest.captured_at, next_day + 60);
}

fn bump_docs_again(store: &Store) {
    store
        .with_conn(|conn| {
            conn.execute(
                "UPDATE roll SET bytes=1100, logical=1100 WHERE g=1 AND n IN (1,5) AND t=102",
                [],
            )?;
            Ok(())
        })
        .expect("再次修改合成数据");
}

#[test]
fn baseline_selection_for_each_window_and_diff_sorting() {
    let fixture = Fixture::new("history-baseline-pick");
    let store = fixture.store();
    let day_a = utc_day(NOW - 100 * DAY_SECS);
    let day_b = utc_day(NOW - 40 * DAY_SECS);
    let day_c = utc_day(NOW - 10 * DAY_SECS);
    let day_d = utc_day(NOW - DAY_SECS);
    let a = insert_manual_point(
        &store,
        &day_a,
        NOW - 100 * DAY_SECS,
        100,
        ("category", "视频", "视频", 100),
    );
    insert_manual_dim(&store, a, "dir", "g:\\data", "G:\\data", 60);
    insert_manual_dim(&store, a, "app", "app:a", "应用甲", 10);

    let b = insert_manual_point(
        &store,
        &day_b,
        NOW - 40 * DAY_SECS,
        200,
        ("category", "视频", "视频", 80),
    );
    insert_manual_dim(&store, b, "category", "音乐", "音乐", 10);
    insert_manual_dim(&store, b, "category", "文档", "文档", 20);
    insert_manual_dim(&store, b, "dir", "g:\\data", "G:\\data", 50);
    insert_manual_dim(&store, b, "dir", "e:\\old", "E:\\old", 40);

    let c = insert_manual_point(
        &store,
        &day_c,
        NOW - 10 * DAY_SECS,
        250,
        ("category", "视频", "视频", 100),
    );
    insert_manual_dim(&store, c, "category", "文档", "文档", 50);
    insert_manual_dim(&store, c, "dir", "g:\\data", "G:\\data", 100);
    insert_manual_dim(&store, c, "app", "app:a", "应用甲", 10);

    let d = insert_manual_point(
        &store,
        &day_d,
        NOW - DAY_SECS,
        300,
        ("category", "视频", "视频", 160),
    );
    insert_manual_dim(&store, d, "category", "文档", "文档", 20);
    insert_manual_dim(&store, d, "category", "照片", "照片", 30);
    insert_manual_dim(&store, d, "dir", "g:\\data", "G:\\data", 130);
    insert_manual_dim(&store, d, "dir", "g:\\docs", "G:\\docs", 20);
    insert_manual_dim(&store, d, "dir", "e:\\old", "E:\\旧目录", 40);
    insert_manual_dim(&store, d, "app", "app:a", "应用甲", 5);
    insert_manual_dim(&store, d, "app", "app:new", "新应用", 25);

    let read = fixture.read();
    let report7 = get_history(&read, 7).expect("近 7 天");
    assert_eq!(report7.points.len(), 4);
    assert_eq!(report7.latest.expect("最新").id, d);
    assert_eq!(report7.baseline.expect("基线").id, c);

    let report30 = get_history(&read, 30).expect("近 30 天");
    assert_eq!(report30.baseline.expect("基线").id, b);
    assert_eq!(report30.latest.expect("最新").id, d);

    let report90 = get_history(&read, 90).expect("近 90 天");
    assert_eq!(report90.baseline.expect("基线").id, a);
    assert_eq!(report90.latest.expect("最新").id, d);

    // 30 天：分类按 delta 降序，同值按 name 升序；仅基线有的取基线名。
    let video = change_by(&report30.categories, "视频");
    assert_eq!(
        (video.baseline_bytes, video.latest_bytes, video.delta_bytes),
        (80, 160, 80)
    );
    assert_eq!(report30.categories[0].key, "视频");
    let photos = change_by(&report30.categories, "照片");
    assert_eq!(
        (
            photos.baseline_bytes,
            photos.latest_bytes,
            photos.delta_bytes
        ),
        (0, 30, 30)
    );
    let docs = change_by(&report30.categories, "文档");
    assert_eq!(
        (docs.baseline_bytes, docs.latest_bytes, docs.delta_bytes),
        (20, 20, 0)
    );
    let music = change_by(&report30.categories, "音乐");
    assert_eq!(music.name, "音乐");
    assert_eq!(
        (music.baseline_bytes, music.latest_bytes, music.delta_bytes),
        (10, 0, -10)
    );
    assert_eq!(report30.categories.last().expect("最后一项").key, "音乐");
    assert_eq!(report30.categories.len(), 4, "只含基线与最新出现过的分类");
    assert!(
        report30
            .categories
            .windows(2)
            .all(|pair| pair[0].delta_bytes >= pair[1].delta_bytes)
    );
    for pair in report30.categories.windows(2) {
        if pair[0].delta_bytes == pair[1].delta_bytes {
            assert!(pair[0].name <= pair[1].name, "同值按 name 升序");
        }
    }

    // 30 天：目录并集、最新名优先与排序。
    let dirs: Vec<(&str, &str, i64)> = report30
        .directories
        .iter()
        .map(|c| (c.name.as_str(), c.key.as_str(), c.delta_bytes))
        .collect();
    assert_eq!(
        dirs,
        vec![
            ("G:\\data", "g:\\data", 80),
            ("G:\\docs", "g:\\docs", 20),
            ("E:\\旧目录", "e:\\old", 0),
        ]
    );

    // 30 天：应用并集与排序。
    let apps: Vec<(&str, &str, i64)> = report30
        .apps
        .iter()
        .map(|c| (c.name.as_str(), c.key.as_str(), c.delta_bytes))
        .collect();
    assert_eq!(
        apps,
        vec![("新应用", "app:new", 25), ("应用甲", "app:a", 5)]
    );

    // 7 天：基线 C 的目录只有 G:\data，E:\旧目录 属于新增；应用有增有减。
    let dirs7: Vec<(&str, i64)> = report7
        .directories
        .iter()
        .map(|c| (c.name.as_str(), c.delta_bytes))
        .collect();
    assert_eq!(
        dirs7,
        vec![("E:\\旧目录", 40), ("G:\\data", 30), ("G:\\docs", 20),]
    );
    let apps7: Vec<(&str, i64)> = report7
        .apps
        .iter()
        .map(|c| (c.name.as_str(), c.delta_bytes))
        .collect();
    assert_eq!(apps7, vec![("新应用", 25), ("应用甲", -5)]);
    let video7 = change_by(&report7.categories, "视频");
    assert_eq!(video7.delta_bytes, 60);
    let docs7 = change_by(&report7.categories, "文档");
    assert_eq!(docs7.delta_bytes, -30);
    let photos7 = change_by(&report7.categories, "照片");
    assert_eq!(photos7.delta_bytes, 30);
}

#[test]
fn retention_keeps_recent_and_month_last_old() {
    let fixture = Fixture::new("history-retention");
    let store = fixture.store();
    let old_specs = [
        ("2026-07-05", NOW - 190 * DAY_SECS, 5u64),
        ("2026-08-10", NOW - 150 * DAY_SECS, 6),
        ("2026-08-31", NOW - 140 * DAY_SECS, 7),
        ("2026-09-10", NOW - 120 * DAY_SECS, 8),
        ("2026-09-25", NOW - 110 * DAY_SECS, 9),
    ];
    let mut old_ids = Vec::new();
    for (day, captured_at, bytes) in old_specs {
        let id = insert_manual_point(
            &store,
            day,
            captured_at,
            1000,
            ("category", "视频", "视频", bytes),
        );
        old_ids.push((day, id));
    }
    let recent_specs = [
        (NOW - 76 * DAY_SECS, 10u64),
        (NOW - 40 * DAY_SECS, 11),
        (NOW - 10 * DAY_SECS, 12),
    ];
    let mut recent_days = Vec::new();
    for (captured_at, bytes) in recent_specs {
        let day = utc_day(captured_at);
        insert_manual_point(
            &store,
            &day,
            captured_at,
            900,
            ("category", "视频", "视频", bytes),
        );
        recent_days.push(day);
    }

    assert!(record_snapshot(&store, NOW).expect("记录并裁剪"));
    let read = fixture.read();
    let report = get_history(&read, 90).expect("查询");
    let days: Vec<String> = report.points.iter().map(|p| p.day.clone()).collect();
    let mut expected = vec![
        "2026-07-05".to_owned(),
        "2026-08-31".to_owned(),
        "2026-09-25".to_owned(),
    ];
    expected.extend(recent_days.iter().cloned());
    expected.push("2026-12-30".to_owned());
    assert_eq!(days, expected);

    let ids: HashSet<i64> = report.points.iter().map(|p| p.id).collect();
    for (day, id) in &old_ids {
        if *day == "2026-07-05" || *day == "2026-08-31" || *day == "2026-09-25" {
            assert!(ids.contains(id), "每月最后一份应保留：{day}");
        } else {
            assert!(!ids.contains(id), "旧月份较早快照应删除：{day}");
            let leftovers: i64 = store
                .with_conn(|conn| {
                    Ok(conn.query_row(
                        "SELECT count(*) FROM space_history_dim WHERE snap=?1",
                        params![id],
                        |r| r.get(0),
                    )?)
                })
                .expect("统计维度行");
            assert_eq!(leftovers, 0, "删除快照时维度行一并清理：{day}");
        }
    }
    let orphan_dims: i64 = store
        .with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT count(*) FROM space_history_dim WHERE snap NOT IN (SELECT id FROM space_history)",
                [],
                |r| r.get(0),
            )?)
        })
        .expect("统计孤儿维度");
    assert_eq!(orphan_dims, 0);
    // 6 份保留的手工快照（各 1 条维度）+ 今天的新快照（13 分类 + 4 目录 + 3 应用）。
    assert_eq!(count(&store, "space_history"), 7);
    assert_eq!(count(&store, "space_history_dim"), 6 + 13 + 4 + 3);

    // 最近 90 天内的旧快照全部保留，即使与相邻快照同月。
    assert!(days.contains(&recent_days[0]));
    assert!(days.contains(&recent_days[1]));
}

#[test]
fn missing_history_tables_return_empty_report() {
    let fixture = Fixture::new("history-missing-tables");
    let store = fixture.store();
    store
        .with_conn(|conn| {
            conn.execute_batch("DROP TABLE space_history_dim; DROP TABLE space_history;")?;
            Ok(())
        })
        .expect("模拟缺历史表的旧库");
    drop(store);
    let read = ReadStore::open(fixture.dir.db_path()).expect("只读打开旧库");
    let report = get_history(&read, 30).expect("缺表应返回空报告");
    assert_eq!(report.days, 30);
    assert!(report.latest.is_none());
    assert!(report.baseline.is_none());
    assert!(report.points.is_empty());
    assert!(report.categories.is_empty());
    assert!(report.directories.is_empty());
    assert!(report.apps.is_empty());

    // 重新以写连接打开时自动补建历史表。
    let reopened = fixture.store();
    assert_eq!(count(&reopened, "space_history"), 0);
    assert_eq!(count(&reopened, "space_history_dim"), 0);
}

#[test]
fn manual_category_rules_apply_only_to_new_snapshots() {
    let fixture = Fixture::new("history-manual-rules");
    let store = fixture.store();
    set_manual_category(&store, "dir", "G:\\Apps", "游戏").expect("设置手动分类");
    assert!(record_snapshot(&store, NOW).expect("记录首份快照"));
    let first = get_history(&fixture.read(), 30).expect("查询");
    assert_eq!(change_by(&first.categories, "游戏").latest_bytes, 1300);
    assert_eq!(change_by(&first.categories, "应用").latest_bytes, 0);
    let first_games = change_by(&first.categories, "游戏").latest_bytes;

    set_manual_category(&store, "dir", "G:\\Apps", "").expect("恢复自动分类");
    assert!(record_snapshot(&store, NOW + DAY_SECS).expect("次日记录"));
    let report = get_history(&fixture.read(), 30).expect("查询");
    assert_eq!(report.points.len(), 2);
    let games = change_by(&report.categories, "游戏");
    assert_eq!(games.latest_bytes, 1100);
    assert_eq!(games.baseline_bytes, 1300);
    assert_eq!(games.delta_bytes, -200);
    let apps = change_by(&report.categories, "应用");
    assert_eq!(apps.latest_bytes, 200);
    assert_eq!(apps.baseline_bytes, 0);
    assert_eq!(apps.delta_bytes, 200);
    // 旧快照仍保存当时的分类口径，不被规则变化回改。
    let old_games: i64 = store
        .with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT bytes FROM space_history_dim WHERE snap=?1 AND dim='category' AND key='游戏'",
                params![report.points[0].id],
                |r| r.get(0),
            )?)
        })
        .expect("读旧快照");
    assert_eq!(to_u64(old_games), first_games);
    let old_apps: i64 = store
        .with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT bytes FROM space_history_dim WHERE snap=?1 AND dim='category' AND key='应用'",
                params![report.points[0].id],
                |r| r.get(0),
            )?)
        })
        .expect("读旧快照");
    assert_eq!(to_u64(old_apps), 0);
}

#[test]
fn offline_or_unindexed_volumes_are_not_recorded() {
    let dir = TempDir::new("history-offline");
    let snapshot = Snapshot {
        volumes: vec![volume("VOL-OFF", "Z:\\", 0, 10_000, 5_000)],
        ..Snapshot::default()
    };
    let store = Store::open(dir.db_path()).expect("打开合成库");
    store
        .save_snapshot(&snapshot, &CancelToken::new())
        .expect("保存快照");
    assert!(!record_snapshot(&store, NOW).expect("未索引卷不记录"));
    let read = ReadStore::open(dir.db_path()).expect("只读打开");
    assert!(get_history(&read, 30).expect("查询").latest.is_none());
}
