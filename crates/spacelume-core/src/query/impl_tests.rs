//! `crates/spacelume-core/src/query.rs` 的单元测试（从内嵌 `mod impl_tests` 拆出；测试逻辑未改）。

use super::*;
use crate::model::models::{Installed, Volume};
use crate::model::time::{filetime_to_unix_seconds, iso8601_from_ticks, ticks_to_unix_seconds};
use crate::store::Store;
use crate::test_support::TempDir;
use crate::win::CancelToken;
use rusqlite::params;

fn volume(
    id: &str,
    root: &str,
    label: &str,
    generation: i64,
    revision: i64,
    total: i64,
    free: i64,
) -> Volume {
    Volume {
        id: id.to_owned(),
        root: root.to_owned(),
        label: label.to_owned(),
        format: "NTFS".to_owned(),
        online: true,
        total,
        free,
        available: free,
        generation,
        revision,
        index_root: root.to_owned(),
        whole: true,
        ..Volume::default()
    }
}

fn unix_to_filetime(secs: i64) -> i64 {
    (secs + 11_644_473_600) * 10_000_000
}

/// fixture 决策行：(t, g, kind, owner, title, role, origin, bytes)。
type DecisionRow = (
    i64,
    i64,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    i64,
);
/// fixture 文件行：(n, parent, name, bytes, changed_unix, skip, bill)。
type FileRow = (i64, i64, &'static str, i64, i64, Option<&'static str>, i64);

struct Fixture {
    db: TempDir,
    snapshot: Snapshot,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let db = TempDir::new(tag);
        let mut f = volume("VOL-F", "F:\\", "新加卷", 1, 1, 10_000, 4_000);
        f.sweep_time = 639_000_000_000_000_000;
        let mut g = volume("VOL-G", "G:\\", "资料盘", 2, 2, 20_000, 7_000);
        g.sweep_time = 639_000_000_000_000_000;
        // 快照应用登记：用于验证「中文名取自分类/Installed 数据」的映射。
        let installed = Installed {
            id: "steam:2358720".to_owned(),
            name: "黑神话：悟空".to_owned(),
            kind: "Steam 游戏".to_owned(),
            ..Installed::default()
        };
        let snapshot = Snapshot {
            volumes: vec![f, g],
            apps: vec![installed],
            saved: 639_000_000_000_000_000,
            ..Snapshot::default()
        };
        let store = Store::open(db.db_path()).expect("打开 fixture 数据库");
        let token = CancelToken::new();
        store.with_conn(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            conn.execute(
                "INSERT INTO scan(g,vol,root,full) VALUES(1,'VOL-F','F:\\',1),(2,'VOL-G','G:\\',1)",
                [],
            )?;
            conn.execute(
                "INSERT INTO head(vol,g) VALUES('VOL-F',1),('VOL-G',2)",
                [],
            )?;
            // (t, g, kind, owner, title, role, origin, bytes)
            let decisions: [DecisionRow; 12] = [
                (101, 1, "游戏", "steam:2358720", "黑神话：悟空", "游戏本体", "F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong", 1000),
                (102, 1, "应用", "msix:Tencent.WeChat_abc", "微信", "应用本体", "F:\\WeChat Files", 700),
                (103, 1, "应用", "msix:Tencent.WeChat_abc", "微信", "应用数据", "F:\\WeChatCache", 100),
                (104, 1, "应用", "local-app:JianyingPro", "剪映专业版", "应用本体", "F:\\JianyingPro Drafts", 400),
                (105, 1, "文档", "location:abc", "文档", "文档", "F:\\Docs", 300),
                (106, 1, "应用", "location:fake", "位置应用", "归属不明", "F:\\Loose", 50),
                (107, 1, "系统", "windows", "Windows", "系统文件", "F:\\Windows", 150),
                (201, 2, "游戏", "steam:2358720", "黑神话：悟空", "游戏本体", "G:\\Games\\BlackMythWukong", 1500),
                (202, 2, "应用", "msix:Tencent.WeChat_abc", "微信", "应用数据", "G:\\xwechat_files", 300),
                (203, 2, "视频", "location:media", "视频", "视频", "G:\\Media", 500),
                (204, 2, "游戏", "wegame:711", "某游戏", "游戏本体", "G:\\WeGameApps\\SomeGame", 600),
                (205, 2, "下载与安装包", "location:dl", "下载与安装包", "下载", "G:\\Downloads", 250),
            ];
            for (t, g, kind, owner, title, role, origin, bytes) in decisions {
                conn.execute(
                    "INSERT INTO decision(t,g,kind,owner,title,role,why,related,origin) VALUES(?1,?2,?3,?4,?5,?6,'依据','',?7)",
                    params![t, g, kind, owner, title, role, origin],
                )?;
                conn.execute(
                    "INSERT INTO roll(g,n,t,bytes,logical,files) VALUES(?1,1,?2,?3,?3,1)",
                    params![g, t, bytes],
                )?;
            }
            // 目录项：根/子目录 + 计费文件（含跳过项、未计费重复项）。
            conn.execute(
                "INSERT INTO entry(g,n,p,depth,name,k,folder,dir,bytes,logical,changed,links,flags,skip,marker,tag,bill,search_alias) VALUES(1,1,0,0,'F:','rootkey',1,'F:\\',NULL,NULL,0,1,16,NULL,NULL,0,0,'')",
                [],
            )?;
            conn.execute(
                "INSERT INTO entry(g,n,p,depth,name,k,folder,dir,bytes,logical,changed,links,flags,skip,marker,tag,bill,search_alias) VALUES(1,2,1,1,'Media','mediakey',1,'F:\\Media',NULL,NULL,0,1,16,NULL,NULL,0,0,'')",
                [],
            )?;
            // (n, p, name, bytes, changed_unix, skip, bill)
            let files: [FileRow; 7] = [
                (11, 2, "a.txt", 100, 1_700_000_300, None, 105),
                (12, 2, "b.mp4", 4000, 1_700_000_100, None, 101),
                (13, 2, "c.bin", 5000, 1_700_000_200, None, 101),
                (14, 2, "empty.txt", 0, 1_700_000_400, None, 105),
                (15, 1, "rootfile.log", 300, 1_700_000_050, None, 105),
                (16, 2, "skip.mp4", 9999, 1_700_000_600, Some("没有访问权限"), 101),
                (17, 2, "uncounted.mp4", 8888, 1_700_000_700, None, 0),
            ];
            for (n, p, name, bytes, changed, skip, bill) in files {
                conn.execute(
                    "INSERT INTO entry(g,n,p,depth,name,k,folder,dir,bytes,logical,changed,links,flags,skip,marker,tag,bill,search_alias) VALUES(1,?1,?2,2,?3,?4,0,NULL,?5,?5,?6,1,0,?7,NULL,?8,?8,'')",
                    params![n, p, name, format!("k{n}"), bytes, unix_to_filetime(changed), skip, bill],
                )?;
            }
            conn.execute_batch("COMMIT")?;
            Ok(())
        })
        .expect("写入 fixture 数据");
        store
            .save_snapshot(&snapshot, &token)
            .expect("保存 fixture 快照");
        drop(store);
        Self { db, snapshot }
    }

    fn read(&self) -> ReadStore {
        ReadStore::open(self.db.db_path()).expect("只读打开 fixture 库")
    }
}

#[test]
fn valid_snapshot_round_trips_and_ticks_convert_to_iso8601() {
    let fx = Fixture::new("iso");
    let snap = fx.read().read_snapshot().expect("快照读取");
    assert_eq!(snap.volumes.len(), 2);
    assert_eq!(snap.apps.len(), 1);
    // 1970-01-01 = .NET ticks 621355968000000000
    assert_eq!(
        iso8601_from_ticks(621_355_968_000_000_000).as_deref(),
        Some("1970-01-01T00:00:00Z")
    );
    // 2000-01-01 00:00:00 UTC = 630822816000000000
    assert_eq!(
        iso8601_from_ticks(630_822_816_000_000_000).as_deref(),
        Some("2000-01-01T00:00:00Z")
    );
    // 2024-02-29（闰日）UTC
    let ticks_2024 = (1_709_164_800 + 621_355_968_000_000_000 / 10_000_000) * 10_000_000;
    assert_eq!(
        iso8601_from_ticks(ticks_2024).as_deref(),
        Some("2024-02-29T00:00:00Z")
    );
    assert_eq!(iso8601_from_ticks(0), None);
    assert_eq!(ticks_to_unix_seconds(0), 0);
    assert_eq!(filetime_to_unix_seconds(0), 0);
    assert_eq!(filetime_to_unix_seconds(116_444_736_000_000_000), 0);
    assert_eq!(
        filetime_to_unix_seconds(116_444_736_000_000_000 + 5 * 10_000_000),
        5
    );
}

#[test]
fn overview_disks_and_categories_follow_contract() {
    let fx = Fixture::new("overview");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(overview.drives_online, 2);
    assert_eq!(overview.used_bytes, 6000 + 13_000);
    assert_eq!(overview.total_bytes, 10_000 + 20_000);
    assert_eq!(overview.free_bytes, 4_000 + 7_000);
    assert_eq!(overview.apps_count, 4);
    assert_eq!(overview.locations_count, 7);
    assert_eq!(overview.scanned_at.as_deref(), Some("2025-11-29T08:00:00Z"));

    // 固定 13 类，按字节降序；% 以 used_bytes 为分母，0..=100；颜色来自 tokens 色板
    assert_eq!(overview.categories.len(), 13);
    let names: Vec<&str> = overview
        .categories
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "游戏",
            "应用",
            "视频",
            "文档",
            "下载",
            "Windows 系统",
            "照片",
            "音乐",
            "其他已用",
            "项目",
            "AI 模型",
            "数据文件",
            "备份与归档",
        ]
    );
    let by_name = |name: &str| {
        overview
            .categories
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("缺分类 {name}"))
    };
    assert_eq!(by_name("游戏").bytes, 3100);
    assert_eq!(by_name("应用").bytes, 1550);
    assert_eq!(by_name("视频").bytes, 500);
    assert_eq!(by_name("文档").bytes, 300);
    assert_eq!(by_name("下载").bytes, 250);
    assert_eq!(by_name("Windows 系统").bytes, 150);
    assert_eq!(by_name("其他已用").bytes, 0);
    assert_eq!(by_name("项目").bytes, 0);
    assert_eq!(by_name("备份与归档").bytes, 0);
    assert_eq!(by_name("游戏").color, "#ffb86b");
    assert_eq!(by_name("应用").color, "#ff7ab8");
    assert_eq!(by_name("Windows 系统").color, "#6fd8e8");
    assert_eq!(by_name("其他已用").color, "#8d99ad");
    assert_eq!(by_name("下载").color, "#9be27a");
    assert_eq!(by_name("照片").color, "#7cc4ff");
    assert_eq!(by_name("音乐").color, "#2dd4bf");
    assert_eq!(by_name("AI 模型").color, "#e879f9");
    assert_eq!(by_name("数据文件").color, "#e2e8f0");
    for category in &overview.categories {
        assert!((0.0..=100.0).contains(&category.pct));
        let expected = category.bytes as f64 / overview.used_bytes as f64 * 100.0;
        assert!((category.pct - expected).abs() < 1e-9);
    }
    assert_eq!(category_color("未知分类"), "#6aa6ff");
    let categories: Vec<CategoryShare> = list_categories(&read).expect("分类列表");
    assert_eq!(categories, overview.categories);

    // 磁盘
    let disks = list_disks(&read).expect("磁盘列表");
    assert_eq!(disks.len(), 2);
    let f = &disks[0];
    assert_eq!(f.drive, "F:");
    assert_eq!(f.name, "新加卷");
    assert_eq!(f.fs, "NTFS");
    assert_eq!(f.state, "online");
    assert_eq!(
        (f.total_bytes, f.used_bytes, f.free_bytes),
        (10_000, 6_000, 4_000)
    );
    assert!((f.pct - 60.0).abs() < 1e-9);
    let g = &disks[1];
    assert_eq!(g.drive, "G:");
    assert_eq!(g.name, "资料盘");
    assert_eq!(
        (g.total_bytes, g.used_bytes, g.free_bytes),
        (20_000, 13_000, 7_000)
    );
    assert!((g.pct - 65.0).abs() < 1e-9);

    // 单盘详情/分类：F 盘的非零分类降序
    let detail = get_disk(&read, "F:").expect("F 盘详情");
    assert_eq!(detail.disk, *f);
    let f_names: Vec<(&str, u64)> = detail
        .categories
        .iter()
        .map(|c| (c.name.as_str(), c.bytes))
        .collect();
    assert_eq!(
        f_names,
        vec![
            ("应用", 1250),
            ("游戏", 1000),
            ("文档", 300),
            ("Windows 系统", 150)
        ]
    );
    assert_eq!(detail.categories[0].color, "#ff7ab8");
    assert_eq!(
        get_disk_categories(&read, "F:").expect("F 分类"),
        detail.categories
    );
    // 参数容错：无冒号/卷 Id/根路径都指向同一块盘
    assert_eq!(get_disk(&read, "f").expect("无冒号").disk, *f);
    assert_eq!(get_disk(&read, "VOL-F").expect("卷 Id").disk, *f);
    assert_eq!(get_disk(&read, "G:\\").expect("根路径").disk, *g);
    let g_categories = get_disk_categories(&read, "G:").expect("G 分类");
    let g_names: Vec<&str> = g_categories.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(g_names, vec!["游戏", "视频", "应用", "下载"]);
    for expected in ["Z:", "", "not-a-drive"] {
        let err = get_disk(&read, expected).expect_err("不存在盘");
        assert!(matches!(err, SpacelumeError::NotFound(_)), "{err}");
        assert!(err.to_string().contains("找不到该磁盘"), "{err}");
        let err = get_disk_categories(&read, expected).expect_err("不存在盘");
        assert!(matches!(err, SpacelumeError::NotFound(_)), "{err}");
    }
}

#[test]
fn offline_volume_is_listed_but_excluded_from_kpis() {
    let fx = Fixture::new("offline");
    let read = fx.read();
    let mut snap = fx.snapshot.clone();
    snap.volumes[1].online = false;
    // 直接写一份离线卷快照（仍走只读连接验证）
    drop(read);
    let store = Store::open(fx.db.db_path()).expect("重新打开写连接");
    store
        .save_snapshot(&snap, &CancelToken::new())
        .expect("保存离线快照");
    drop(store);
    let read = fx.read();
    let disks = list_disks(&read).expect("磁盘列表");
    assert_eq!(disks.len(), 2);
    assert_eq!(disks[0].state, "online");
    assert_eq!(disks[1].state, "offline");
    let overview = get_overview(&read).expect("总览");
    assert_eq!(overview.drives_online, 1);
    assert_eq!(overview.used_bytes, 6000, "离线卷不计入 KPI");
    assert_eq!(overview.total_bytes, 10_000);
    // 分类只汇总在线且已写入索引的卷 → 游戏只余 F 盘 1000
    let game = overview
        .categories
        .iter()
        .find(|c| c.name == "游戏")
        .expect("游戏类");
    assert_eq!(game.bytes, 1000);
    // 离线盘的详情仍可查（上次索引）
    let detail = get_disk(&read, "G:").expect("离线盘详情");
    assert_eq!(detail.disk.state, "offline");
    assert!(!detail.categories.is_empty());
}

#[test]
fn apps_aggregate_cross_volume_and_filter_by_kind_query_path() {
    let fx = Fixture::new("apps");
    let read = fx.read();
    let apps = list_apps(&read, None, None).expect("应用列表");
    assert_eq!(apps.len(), 4, "合成 owner 不应进入应用实体：{apps:?}");
    let ids: Vec<&str> = apps.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "steam:2358720",
            "msix:Tencent.WeChat_abc",
            "wegame:711",
            "local-app:JianyingPro"
        ],
        "默认按字节降序"
    );
    let sizes: Vec<u64> = apps.iter().map(|a| a.bytes).collect();
    assert_eq!(sizes, vec![2500, 1100, 600, 400]);

    let game = &apps[0];
    assert_eq!(game.name, "黑神话：悟空");
    assert_eq!(game.kind, AppKind::Game);
    assert_eq!(game.folder_name, "BlackMythWukong");
    assert_eq!(game.locations.len(), 2);
    assert_eq!(game.locations[0].drive, "G:");
    assert_eq!(
        game.locations[0].path.as_deref(),
        Some("G:\\Games\\BlackMythWukong")
    );
    assert_eq!(game.locations[0].bytes, 1500);
    assert_eq!(game.locations[1].drive, "F:");
    assert_eq!(
        game.locations[1].path.as_deref(),
        Some("F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong")
    );
    assert_eq!(game.locations[1].bytes, 1000);
    assert!(
        game.locations
            .iter()
            .all(|l| l.drive.len() == 2 && l.drive.ends_with(':'))
    );
    // kind JSON 中文字符串
    let value = serde_json::to_value(game).expect("序列化 AppSummary");
    assert_eq!(value["kind"], "游戏");
    assert_eq!(value["locations"][0]["drive"], "G:");
    assert_eq!(value["locations"][0]["path"], "G:\\Games\\BlackMythWukong");

    let wechat = &apps[1];
    assert_eq!(wechat.name, "微信");
    assert_eq!(wechat.kind, AppKind::Application);
    assert_eq!(
        wechat.folder_name,
        "WeChat Files · xwechat_files · WeChatCache"
    );
    assert_eq!(wechat.locations.len(), 3);
    assert_eq!(wechat.locations[0].bytes, 700);
    assert_eq!(wechat.locations[1].drive, "G:");
    assert_eq!(wechat.locations[1].bytes, 300);
    let wegame = &apps[2];
    assert_eq!(wegame.kind, AppKind::Game);
    assert_eq!(wegame.name, "某游戏");
    assert_eq!(wegame.folder_name, "SomeGame");
    assert_eq!(wegame.locations.len(), 1);
    let jianying = &apps[3];
    assert_eq!(jianying.kind, AppKind::Application);
    assert_eq!(jianying.name, "剪映专业版");
    assert_eq!(jianying.folder_name, "JianyingPro Drafts");
    assert_eq!(jianying.bytes, 400);

    // kind 过滤
    let only_games = list_apps(&read, None, Some("游戏")).expect("游戏");
    assert_eq!(only_games.len(), 2);
    assert!(only_games.iter().all(|a| a.kind == AppKind::Game));
    let only_apps = list_apps(&read, None, Some("应用")).expect("应用");
    assert_eq!(only_apps.len(), 2);
    assert!(only_apps.iter().all(|a| a.kind == AppKind::Application));
    assert_eq!(list_apps(&read, None, Some("")).expect("空 kind").len(), 4);
    assert!(matches!(
        list_apps(&read, None, Some("games")),
        Err(SpacelumeError::InvalidData(_))
    ));

    // query：中文名 / 英文文件夹名 / 位置路径（大小写不敏感）
    let q = list_apps(&read, Some("悟空"), None).expect("中文名");
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].id, "steam:2358720");
    let q = list_apps(&read, Some("WUKONG"), None).expect("英文文件夹名");
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].id, "steam:2358720");
    let q = list_apps(&read, Some("xwechat"), None).expect("位置路径");
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].id, "msix:Tencent.WeChat_abc");
    let q = list_apps(&read, Some("同道中人"), None).expect("无匹配");
    assert!(q.is_empty());
    let q = list_apps(&read, Some("  微信  "), Some("游戏")).expect("kind+query 无交集");
    assert!(q.is_empty());
    let q = list_apps(&read, Some("JianyingPro"), Some("应用")).expect("英文文件夹+应用");
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].id, "local-app:JianyingPro");

    // 带 sort/limit 的 MCP 用法
    let by_name = list_apps_query(
        &read,
        &AppListQuery {
            sort: Some("name"),
            ..AppListQuery::default()
        },
    )
    .expect("按名称");
    let mut expected_names: Vec<&str> = by_name.iter().map(|a| a.name.as_str()).collect();
    let mut sorted = expected_names.clone();
    sorted.sort_by(|a, b| ci_cmp(a, b));
    expected_names = sorted;
    assert_eq!(
        by_name.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
        expected_names
    );
    let limited = list_apps_query(
        &read,
        &AppListQuery {
            limit: Some(2),
            ..AppListQuery::default()
        },
    )
    .expect("limit");
    assert_eq!(limited.len(), 2);
    assert_eq!(limited[0].bytes, 2500);
    assert_eq!(limited[1].bytes, 1100);
    assert!(matches!(
        list_apps_query(
            &read,
            &AppListQuery {
                sort: Some("bogus"),
                ..AppListQuery::default()
            }
        ),
        Err(SpacelumeError::InvalidData(_))
    ));

    // 详情：按 id / 按中文名
    let detail = get_app(&read, "steam:2358720").expect("按 id 取详情");
    assert_eq!(detail.id, "steam:2358720");
    assert_eq!(detail.name, "黑神话：悟空");
    assert_eq!(detail.kind, AppKind::Game);
    assert_eq!(detail.folder_name, "BlackMythWukong");
    assert_eq!(detail.bytes, 2500);
    assert_eq!(
        detail.locations,
        vec![
            AppLocation {
                drive: "G:".to_owned(),
                path: "G:\\Games\\BlackMythWukong".to_owned(),
                bytes: 1500,
            },
            AppLocation {
                drive: "F:".to_owned(),
                path: "F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong".to_owned(),
                bytes: 1000,
            },
        ]
    );
    let by_name = get_app(&read, "微信").expect("按中文名取详情");
    assert_eq!(by_name.id, "msix:Tencent.WeChat_abc");
    assert_eq!(by_name.kind, AppKind::Application);
    assert_eq!(by_name.locations.len(), 3);
    let missing = get_app(&read, "不存在的应用").expect_err("不存在");
    assert!(matches!(missing, SpacelumeError::NotFound(_)), "{missing}");
    assert!(missing.to_string().contains("找不到应用"), "{missing}");
    assert!(matches!(
        get_app(&read, "   "),
        Err(SpacelumeError::NotFound(_))
    ));
}

#[test]
fn file_listings_filter_sort_and_paginate() {
    let fx = Fixture::new("files");
    let read = fx.read();
    let page = list_files(&read, None, None, None, None, None).expect("默认文件查询");
    assert_eq!(
        page.total, 5,
        "跳过项与未计费重复项应排除：{:?}",
        page.items
    );
    assert_eq!(page.items.len(), 5);
    let sizes: Vec<u64> = page.items.iter().map(|f| f.bytes).collect();
    assert_eq!(sizes, vec![5000, 4000, 300, 100, 0], "默认按大小降序");
    assert_eq!(page.items[0].path, "F:\\Media\\c.bin");
    assert_eq!(page.items[1].path, "F:\\Media\\b.mp4");
    assert_eq!(page.items[2].path, "F:\\rootfile.log");
    assert_eq!(page.items[3].path, "F:\\Media\\a.txt");
    assert_eq!(page.items[4].path, "F:\\Media\\empty.txt");
    assert_eq!(page.items[0].mtime, 1_700_000_200);
    assert!(!page.items.iter().any(|f| f.path.contains("skip.mp4")));
    assert!(!page.items.iter().any(|f| f.path.contains("uncounted.mp4")));

    // root 过滤
    let media = list_files(&read, Some("F:\\Media"), None, None, None, None).expect("root");
    assert_eq!(media.total, 4);
    assert!(
        media
            .items
            .iter()
            .all(|f| f.path.starts_with("F:\\Media\\"))
    );
    let root_f = list_files(&read, Some("F:\\"), None, Some("size"), None, None).expect("根");
    assert_eq!(root_f.total, 5);
    let other = list_files(&read, Some("F:\\Nope"), None, None, None, None).expect("无匹配");
    assert_eq!(other.total, 0);
    assert!(other.items.is_empty());

    // min_bytes
    assert_eq!(
        list_files(&read, None, Some(0), None, None, None)
            .expect("0")
            .total,
        5
    );
    let ge300 = list_files(&read, None, Some(300), None, None, None).expect(">=300");
    assert_eq!(ge300.total, 3);
    assert_eq!(
        ge300.items.iter().map(|f| f.bytes).collect::<Vec<_>>(),
        vec![5000, 4000, 300]
    );
    let big = list_files(&read, None, Some(4001), None, None, None).expect(">=4001");
    assert_eq!(big.total, 1);
    assert_eq!(big.items[0].bytes, 5000);

    // sort=mtime / path
    let mtime = list_files(&read, None, None, Some("mtime"), None, None).expect("mtime");
    assert_eq!(
        mtime
            .items
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        vec![
            "F:\\Media\\empty.txt",
            "F:\\Media\\a.txt",
            "F:\\Media\\c.bin",
            "F:\\Media\\b.mp4",
            "F:\\rootfile.log",
        ]
    );
    assert_eq!(
        mtime.items.iter().map(|f| f.mtime).collect::<Vec<_>>(),
        vec![
            1_700_000_400,
            1_700_000_300,
            1_700_000_200,
            1_700_000_100,
            1_700_000_050
        ]
    );
    let by_path = list_files(&read, None, None, Some("path"), None, None).expect("path");
    assert_eq!(by_path.total, 5);
    let path_list: Vec<&str> = by_path.items.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        path_list,
        vec![
            "F:\\rootfile.log",
            "F:\\Media\\a.txt",
            "F:\\Media\\b.mp4",
            "F:\\Media\\c.bin",
            "F:\\Media\\empty.txt",
        ]
    );

    // 分页
    let p1 = list_files(&read, None, None, Some("size"), Some(2), Some(0)).expect("p1");
    assert_eq!(p1.total, 5);
    assert_eq!(p1.items.len(), 2);
    assert_eq!(p1.items[0].bytes, 5000);
    let p2 = list_files(&read, None, None, Some("size"), Some(2), Some(2)).expect("p2");
    assert_eq!(p2.total, 5);
    assert_eq!(
        p2.items.iter().map(|f| f.bytes).collect::<Vec<_>>(),
        vec![300, 100]
    );
    let p3 = list_files(&read, None, None, Some("size"), Some(2), Some(4)).expect("p3");
    assert_eq!(p3.total, 5);
    assert_eq!(p3.items.len(), 1);
    assert_eq!(p3.items[0].bytes, 0);
    let p4 = list_files(&read, None, None, Some("size"), Some(2), Some(99)).expect("越界");
    assert_eq!(p4.total, 5);
    assert!(p4.items.is_empty());

    // 结构参数版本与校验
    let custom = list_files_query(
        &read,
        &FileListQuery {
            root: Some("F:\\Media"),
            min_bytes: Some(100),
            sort: Some("mtime"),
            limit: Some(1),
            offset: Some(1),
        },
    )
    .expect("结构参数");
    assert_eq!(custom.total, 3); // a.txt(100), b.mp4(4000), c.bin(5000) — empty.txt(0) 不满足
    assert_eq!(custom.items.len(), 1);
    // mtime 降序：a.txt(300) → c.bin(200) → b.mp4(100)；offset=1 取第二项。
    assert_eq!(custom.items[0].path, "F:\\Media\\c.bin");
    assert!(matches!(
        list_files(&read, None, None, Some("bogus"), None, None),
        Err(SpacelumeError::InvalidData(_))
    ));
    assert!(matches!(
        list_files(&read, None, None, None, Some(0), None),
        Err(SpacelumeError::InvalidData(_))
    ));
    assert!(matches!(
        list_files(&read, None, None, None, Some(MAX_FILE_LIMIT + 1), None),
        Err(SpacelumeError::InvalidData(_))
    ));
    assert_eq!(
        list_files(&read, None, None, None, Some(MAX_FILE_LIMIT), None)
            .expect("最大页")
            .total,
        5
    );
    assert!(matches!(
        list_files(&read, None, Some(u64::MAX), None, None, None),
        Err(SpacelumeError::InvalidData(_))
    ));
    assert!(matches!(
        list_files(&read, Some("relative\\Media"), None, None, None, None),
        Err(SpacelumeError::InvalidData(_))
    ));
    // 空串 root/sort 视作未指定
    assert_eq!(
        list_files(&read, Some("  "), None, Some(""), Some(3), None)
            .expect("空串参数")
            .items
            .len(),
        3
    );

    // 清理名单委托 clean::list_candidates（只验证对接，不重复 clean-m4 的规则单测）
    let clean = list_clean_candidates(&read).expect("清理名单");
    assert_eq!(
        clean,
        crate::scan::clean::list_candidates(&read).expect("直接委托结果应一致")
    );
}
