//! `crates/spacelume-core/src/category_labels.rs` 的单元测试（合成临时库，不触碰真实数据）。

use super::*;
use crate::classify::Kind;
use crate::model::models::{Snapshot, Volume};
use crate::query::{
    get_disk_categories, get_overview, list_categories, list_manual_category_children,
    list_manual_category_targets,
};
use crate::store::Store;
use crate::test_support::TempDir;
use crate::win::CancelToken;
use rusqlite::params;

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
                // 目录节点：(g, n, p, depth, name, folder, dir)
                let folders = [
                    (1, 1, 0, 0, "F:\\", 1, "F:\\"),
                    (1, 2, 1, 1, "Games", 1, "F:\\Games"),
                    (1, 3, 2, 2, "Steam", 1, "F:\\Games\\Steam"),
                    (1, 4, 2, 2, "Other", 1, "F:\\Games\\Other"),
                    (1, 5, 1, 1, "Docs", 1, "F:\\Docs"),
                    (1, 6, 3, 3, "steamapps", 1, "F:\\Games\\Steam\\steamapps"),
                    (1, 7, 6, 4, "common", 1, "F:\\Games\\Steam\\steamapps\\common"),
                    (
                        1,
                        8,
                        7,
                        5,
                        "CS2",
                        1,
                        "F:\\Games\\Steam\\steamapps\\common\\CS2",
                    ),
                    (
                        1,
                        9,
                        7,
                        5,
                        "Extra",
                        1,
                        "F:\\Games\\Steam\\steamapps\\common\\Extra",
                    ),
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
                // (g, n, t, bytes, files)：根 n=1 为全卷汇总，n=2.. 为目录节点子树归属汇总。
                let rolls = [
                    (1, 1, 101, 600, 3),
                    (1, 1, 102, 300, 2),
                    (1, 1, 103, 100, 1),
                    (1, 2, 101, 600, 3),
                    (1, 2, 103, 100, 1),
                    (1, 3, 101, 600, 3),
                    (1, 4, 103, 100, 1),
                    (1, 5, 102, 300, 2),
                    (1, 6, 101, 600, 3),
                    (1, 7, 101, 600, 3),
                    (1, 8, 101, 400, 2),
                    (1, 9, 101, 200, 1),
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

    fn read(&self) -> ReadStore {
        ReadStore::open(self.dir.db_path()).expect("只读打开合成库")
    }

    fn store(&self) -> Store {
        Store::open(self.dir.db_path()).expect("打开合成写连接")
    }
}

fn category_bytes(overview: &crate::query::Overview, name: &str) -> u64 {
    overview
        .categories
        .iter()
        .find(|category| category.name == name)
        .map(|category| category.bytes)
        .unwrap_or(0)
}

fn counts(overview: &crate::query::Overview) -> Vec<(&str, u64)> {
    [
        "游戏",
        "项目",
        "文档",
        "应用",
        "照片",
        "视频",
        "音乐",
        "其他已用",
    ]
    .into_iter()
    .map(|name| (name, category_bytes(overview, name)))
    .collect()
}

#[test]
fn targets_expose_first_and_second_level_directories_and_apps() {
    let fx = Fixture::new("targets");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(overview.categories.len(), Kind::CATEGORIES.len());
    assert_eq!(
        counts(&overview),
        vec![
            ("游戏", 1100),
            ("项目", 0),
            ("文档", 300),
            ("应用", 200),
            ("照片", 0),
            ("视频", 0),
            ("音乐", 0),
            ("其他已用", 0),
        ]
    );
    assert_eq!(
        list_categories(&read).expect("分类列表"),
        overview.categories
    );

    let targets = list_manual_category_targets(&read).expect("目标列表");
    assert_eq!(targets.manual_dir_count, 0);
    let dirs: Vec<(&str, u64, u64, &str, Option<&str>)> = targets
        .directories
        .iter()
        .map(|row| {
            (
                row.path.as_str(),
                row.bytes,
                row.files,
                row.auto_category.as_str(),
                row.manual.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        dirs,
        vec![
            ("F:\\Games", 700, 4, "游戏", None),
            ("G:\\SteamLibrary", 400, 4, "游戏", None),
            ("F:\\Docs", 300, 2, "文档", None),
            ("G:\\Apps", 200, 2, "应用", None),
        ]
    );
    let games = &targets.directories[0];
    let children: Vec<(&str, u64, u64, &str, Option<&str>)> = games
        .children
        .iter()
        .map(|row| {
            (
                row.path.as_str(),
                row.bytes,
                row.files,
                row.auto_category.as_str(),
                row.manual.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        children,
        vec![
            ("F:\\Games\\Steam", 600, 3, "游戏", None),
            ("F:\\Games\\Other", 100, 1, "游戏", None),
        ]
    );
    let apps: Vec<(&str, &str, u64, &str, Option<&str>)> = targets
        .apps
        .iter()
        .map(|row| {
            (
                row.id.as_str(),
                row.name.as_str(),
                row.bytes,
                row.auto_category.as_str(),
                row.manual.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        apps,
        vec![
            ("steam:730", "CS2", 1000, "游戏", None),
            ("msix:wechat", "微信", 200, "应用", None),
            ("steam:999", "Other", 100, "游戏", None),
        ]
    );
}

#[test]
fn directory_and_app_rules_apply_with_level_two_over_level_one_over_app_priority() {
    let fx = Fixture::new("priority");
    let store = fx.store();

    // 1) 应用规则：steam:730 跨两卷共 1000 字节从「游戏」改记「项目」。
    set_manual_category(&store, "app", "steam:730", "项目").expect("应用规则");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(
        counts(&overview),
        vec![
            ("游戏", 100),
            ("项目", 1000),
            ("文档", 300),
            ("应用", 200),
            ("照片", 0),
            ("视频", 0),
            ("音乐", 0),
            ("其他已用", 0),
        ]
    );
    let f_disk: Vec<(String, u64)> = get_disk_categories(&read, "F:")
        .expect("F 盘分类")
        .into_iter()
        .map(|c| (c.name, c.bytes))
        .collect();
    assert_eq!(
        f_disk,
        vec![
            ("项目".to_owned(), 600u64),
            ("文档".to_owned(), 300),
            ("游戏".to_owned(), 100),
        ]
    );
    let g_disk: Vec<(String, u64)> = get_disk_categories(&read, "G:")
        .expect("G 盘分类")
        .into_iter()
        .map(|c| (c.name, c.bytes))
        .collect();
    assert_eq!(
        g_disk,
        vec![("项目".to_owned(), 400u64), ("应用".to_owned(), 200)]
    );
    let targets = list_manual_category_targets(&read).expect("目标列表");
    assert_eq!(
        targets
            .apps
            .iter()
            .find(|a| a.id == "steam:730")
            .and_then(|a| a.manual.as_deref()),
        Some("项目")
    );
    // 目录 append 自动分类仍是自然口径（没有被应用规则算成手动）。
    assert_eq!(targets.directories[0].path, "F:\\Games");
    assert_eq!(targets.directories[0].auto_category, "游戏");
    drop(read);

    // 2) 一级目录规则：F:\Games 全部 700 字节覆盖应用规则与各自自然分类 → 文档。
    set_manual_category(&store, "dir", "f:/games/", "文档").expect("一级目录规则");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(
        counts(&overview),
        vec![
            ("游戏", 0),
            ("项目", 400),
            ("文档", 1000),
            ("应用", 200),
            ("照片", 0),
            ("视频", 0),
            ("音乐", 0),
            ("其他已用", 0),
        ]
    );
    let targets = list_manual_category_targets(&read).expect("目标列表");
    let games = targets
        .directories
        .iter()
        .find(|row| row.path == "F:\\Games")
        .expect("一级目录");
    assert_eq!(games.manual.as_deref(), Some("文档"));
    assert_eq!(games.children.len(), 2);
    assert!(games.children.iter().all(|child| child.manual.is_none()));
    drop(read);

    // 3) 二级目录规则：F:\Games\Steam 600 字节从一级规则的「文档」再挪到「音乐」。
    set_manual_category(&store, "dir", "F:\\Games\\Steam", "音乐").expect("二级目录规则");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(
        counts(&overview),
        vec![
            ("游戏", 0),
            ("项目", 400),
            ("文档", 400),
            ("应用", 200),
            ("照片", 0),
            ("视频", 0),
            ("音乐", 600),
            ("其他已用", 0),
        ]
    );
    let targets = list_manual_category_targets(&read).expect("目标列表");
    let steam = targets
        .directories
        .iter()
        .find(|row| row.path == "F:\\Games")
        .and_then(|games| {
            games
                .children
                .iter()
                .find(|row| row.path == "F:\\Games\\Steam")
        })
        .expect("二级目录");
    assert_eq!(steam.manual.as_deref(), Some("音乐"));
    assert_eq!(steam.auto_category, "游戏");
    drop(read);

    // 4) 改标二级目录为照片。
    set_manual_category(&store, "dir", "F:\\GAMES\\steam", "照片").expect("改标");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(category_bytes(&overview, "照片"), 600);
    assert_eq!(category_bytes(&overview, "音乐"), 0);
    assert_eq!(category_bytes(&overview, "文档"), 400);
    drop(read);

    // 5) 清除二级规则回到一级规则；清除一级规则回到应用规则；清除应用规则回到自动。
    set_manual_category(&store, "dir", "F:\\Games\\Steam", "").expect("清除二级规则");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(category_bytes(&overview, "照片"), 0);
    assert_eq!(category_bytes(&overview, "文档"), 1000);
    assert_eq!(category_bytes(&overview, "项目"), 400);
    drop(read);

    set_manual_category(&store, "dir", "F:\\Games", "").expect("清除一级规则");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(category_bytes(&overview, "文档"), 300);
    assert_eq!(category_bytes(&overview, "项目"), 1000);
    assert_eq!(category_bytes(&overview, "游戏"), 100);
    drop(read);

    set_manual_category(&store, "app", "STEAM:730", "").expect("清除应用规则");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(
        counts(&overview),
        vec![
            ("游戏", 1100),
            ("项目", 0),
            ("文档", 300),
            ("应用", 200),
            ("照片", 0),
            ("视频", 0),
            ("音乐", 0),
            ("其他已用", 0),
        ]
    );
    let targets = list_manual_category_targets(&read).expect("目标列表");
    assert!(targets.apps.iter().all(|row| row.manual.is_none()));
    assert!(targets.directories.iter().all(|row| row.manual.is_none()));
    assert!(
        targets
            .directories
            .iter()
            .all(|row| row.children.iter().all(|child| child.manual.is_none()))
    );
}

#[test]
fn rules_persist_across_connections_and_upsert_is_case_insensitive() {
    let fx = Fixture::new("persist");
    {
        let store = fx.store();
        set_manual_category(&store, "dir", "F:\\Games", "照片").expect("写入目录规则");
        set_manual_category(&store, "app", "Steam:730", "项目").expect("写入应用规则");
    }
    {
        let store = fx.store();
        let rows = store
            .with_conn(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT scope, key, path, category FROM category_rules ORDER BY scope, key",
                )?;
                let mapped = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                })?;
                let mut out = Vec::new();
                for row in mapped {
                    out.push(row?);
                }
                Ok(out)
            })
            .expect("读规则表");
        assert_eq!(
            rows,
            vec![
                (
                    "app".to_owned(),
                    "steam:730".to_owned(),
                    "Steam:730".to_owned(),
                    "项目".to_owned(),
                ),
                (
                    "dir".to_owned(),
                    "f:\\games".to_owned(),
                    "F:\\Games".to_owned(),
                    "照片".to_owned(),
                ),
            ]
        );
    }
    // 路径大小写/斜杠/尾斜杠不同，仍命中同一规则并覆盖分类。
    {
        let store = fx.store();
        set_manual_category(&store, "dir", "f:/GAMES/", "视频").expect("改标");
        set_manual_category(&store, "app", "steam:730", "文档").expect("按小写改标应用");
    }
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    // F:\Games 700 → 视频；steam:730 只剩 G:\SteamLibrary 400 在目录规则范围外 → 文档；
    // 文档另有基线 F:\Docs 300，合计 700。
    assert_eq!(category_bytes(&overview, "视频"), 700);
    assert_eq!(category_bytes(&overview, "文档"), 700);
    assert_eq!(category_bytes(&overview, "照片"), 0);
    assert_eq!(category_bytes(&overview, "项目"), 0);
    let targets = list_manual_category_targets(&read).expect("目标列表");
    assert_eq!(
        targets
            .directories
            .iter()
            .find(|d| d.path == "F:\\Games")
            .and_then(|d| d.manual.as_deref()),
        Some("视频")
    );
    assert_eq!(
        targets
            .apps
            .iter()
            .find(|a| a.id == "steam:730")
            .and_then(|a| a.manual.as_deref()),
        Some("文档")
    );
    drop(read);
    // 重复清除幂等。
    {
        let store = fx.store();
        set_manual_category(&store, "dir", "F:\\Games", "").expect("清除目录规则");
        set_manual_category(&store, "dir", "F:\\Games", "").expect("重复清除目录规则");
        set_manual_category(&store, "app", "steam:730", "").expect("清除应用规则");
        let remaining: i64 = store
            .with_conn(|conn| {
                Ok(conn.query_row("SELECT count(*) FROM category_rules", [], |row| row.get(0))?)
            })
            .expect("统计规则");
        assert_eq!(remaining, 0);
    }
}

#[test]
fn validation_rejects_unknown_scope_category_and_unsafe_paths() {
    let fx = Fixture::new("validate");
    let store = fx.store();
    let rule_count = |store: &Store| -> i64 {
        store
            .with_conn(|conn| {
                Ok(conn.query_row("SELECT count(*) FROM category_rules", [], |row| row.get(0))?)
            })
            .expect("统计规则")
    };

    let err = set_manual_category(&store, "folder", "F:\\Games", "照片").expect_err("非法范围");
    assert!(matches!(err, SpacelumeError::InvalidData(_)), "{err}");
    assert!(err.to_string().contains("范围"), "{err}");

    for bad in ["不存在", "其他已用", "媒体", "照片视频音乐"] {
        let err = set_manual_category(&store, "dir", "F:\\Games", bad).expect_err("非法分类");
        assert!(matches!(err, SpacelumeError::InvalidData(_)), "{err}");
        assert!(err.to_string().contains("不支持的手动分类"), "{err}");
    }
    assert_eq!(rule_count(&store), 0);

    for bad_path in [
        "",
        "   ",
        "F:\\",
        "f:/",
        "F:\\Games\\Steam\\steamapps\\common\\CS2\\bin",
        "F:Games",
        "Games",
        "F:\\Games\\..\\Docs",
        "F:\\Games\\.",
        "F:\\Games\\\\Steam",
        "F:\\Ga\tmes",
        "F:",
    ] {
        let err = set_manual_category(&store, "dir", bad_path, "照片").expect_err("非法目录");
        assert!(
            matches!(err, SpacelumeError::InvalidData(_)),
            "{bad_path:?}: {err}"
        );
        assert_eq!(rule_count(&store), 0, "失败不得写规则：{bad_path:?}");
    }
    let too_long = format!("F:\\{}", "a".repeat(1100));
    assert!(set_manual_category(&store, "dir", &too_long, "照片").is_err());
    assert!(set_manual_category(&store, "dir", "F:\\fine", "照片").is_ok());

    for bad_app in ["", "   ", "steam:\u{0007}730"] {
        let err = set_manual_category(&store, "app", bad_app, "游戏").expect_err("非法应用");
        assert!(matches!(err, SpacelumeError::InvalidData(_)), "{err}");
    }
    assert_eq!(rule_count(&store), 1);

    // 清除不存在的规则幂等且不报错。
    set_manual_category(&store, "dir", "F:\\Never", "").expect("清除不存在目录规则");
    set_manual_category(&store, "app", "nobody", "").expect("清除不存在应用规则");
    assert_eq!(rule_count(&store), 1);
}

#[test]
fn old_database_without_rule_table_reads_as_automatic_and_writer_recreates_it() {
    let fx = Fixture::new("oldtable");
    {
        let store = fx.store();
        store
            .with_conn(|conn| {
                conn.execute_batch("DROP TABLE category_rules")?;
                Ok(())
            })
            .expect("模拟旧库缺少规则表");
    }
    let read = fx.read();
    assert_eq!(
        get_overview(&read).expect("总览").categories.len(),
        Kind::CATEGORIES.len()
    );
    let targets = list_manual_category_targets(&read).expect("旧库读目标列表");
    assert!(!targets.directories.is_empty());
    assert!(targets.directories.iter().all(|row| row.manual.is_none()));
    assert!(targets.apps.iter().all(|row| row.manual.is_none()));
    let rules = rules(&read).expect("旧库读规则");
    assert!(rules.dirs.is_empty() && rules.apps.is_empty());
    drop(read);

    let store = fx.store();
    let exists: i64 = store
        .with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name='category_rules'",
                [],
                |row| row.get(0),
            )?)
        })
        .expect("查规则表");
    assert_eq!(exists, 1, "写连接打开旧库后自动补建 category_rules");
    set_manual_category(&store, "dir", "F:\\Games", "照片").expect("补表后写入");
    drop(store);

    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(category_bytes(&overview, "照片"), 700);
    assert_eq!(category_bytes(&overview, "游戏"), 400);
    assert_eq!(category_bytes(&overview, "文档"), 300);
}

#[test]
fn normalization_keeps_level_and_case_insensitive_keys() {
    let (key, display) = normalize_dir_rule_path("  g:/Data/Sub/  ").expect("合法二级目录");
    assert_eq!(key, "g:\\data\\sub");
    assert_eq!(display, "g:\\Data\\Sub");
    let (key1, display1) = normalize_dir_rule_path("G:\\data").expect("合法一级目录");
    assert_eq!(key1, "g:\\data");
    assert_eq!(display1, "G:\\data");
    let (key, display) = normalize_app_rule_key(" Steam:730 ").expect("合法应用标识");
    assert_eq!(key, "steam:730");
    assert_eq!(display, "Steam:730");
    assert_eq!(normalized_dir_key("G:\\Data\\"), "g:\\data");
    assert_eq!(normalized_dir_key("g:/data/"), "g:\\data");
    let deep = "  F:/Games/Steam/steamapps/common/CS2/  ";
    let (key5, display5) = normalize_dir_rule_path(deep).expect("合法五级目录");
    assert_eq!(key5, "f:\\games\\steam\\steamapps\\common\\cs2");
    assert_eq!(display5, "F:\\Games\\Steam\\steamapps\\common\\CS2");
    assert_eq!(dir_key_depth(&key5), 5);
    assert_eq!(
        parent_dir_key(&key5).as_deref(),
        Some("f:\\games\\steam\\steamapps\\common")
    );
    assert_eq!(parent_dir_key("f:\\games").as_deref(), None);
    let too_deep = "F:\\Games\\Steam\\steamapps\\common\\CS2\\bin";
    let err = normalize_dir_rule_path(too_deep).expect_err("第六级目录应拒绝");
    assert!(matches!(err, SpacelumeError::InvalidData(_)), "{err}");
    assert!(err.to_string().contains("最多支持第 5 级"), "{err}");
}

#[test]
fn deep_directory_rules_and_lazy_children_work_to_level_five() {
    let fx = Fixture::new("deep");
    let store = fx.store();
    let read = fx.read();

    // 初始目标仍只带一级/二级；更深目录按需取直接子目录。
    let targets = list_manual_category_targets(&read).expect("初始目标");
    assert_eq!(targets.manual_dir_count, 0);
    let games = targets
        .directories
        .iter()
        .find(|row| row.path == "F:\\Games")
        .expect("F:\\Games");
    assert!(games.children.iter().all(|child| child.children.is_empty()));

    let level2_rows = list_manual_category_children(&read, "F:\\Games").expect("展开第 2 级");
    let level2: Vec<(&str, u64, &str)> = level2_rows
        .iter()
        .map(|r| (r.path.as_str(), r.bytes, r.auto_category.as_str()))
        .collect();
    assert_eq!(
        level2,
        vec![
            ("F:\\Games\\Steam", 600, "游戏"),
            ("F:\\Games\\Other", 100, "游戏")
        ]
    );

    let level3 = list_manual_category_children(&read, "F:\\Games\\Steam").expect("展开第 3 级");
    assert_eq!(level3.len(), 1);
    assert_eq!(level3[0].path, "F:\\Games\\Steam\\steamapps");
    assert_eq!(level3[0].bytes, 600);
    assert_eq!(level3[0].files, 3);
    assert!(level3[0].children.is_empty());

    // 大小写/正斜杠写法仍能命中原目录。
    let level4 =
        list_manual_category_children(&read, "f:/games/steam/steamapps").expect("展开第 4 级");
    assert_eq!(level4.len(), 1);
    assert_eq!(level4[0].path, "F:\\Games\\Steam\\steamapps\\common");
    assert_eq!(level4[0].bytes, 600);

    let level5 = list_manual_category_children(&read, "F:\\Games\\Steam\\steamapps\\common")
        .expect("展开第 5 级");
    let level5_rows: Vec<(&str, u64, u64, &str, Option<&str>)> = level5
        .iter()
        .map(|r| {
            (
                r.path.as_str(),
                r.bytes,
                r.files,
                r.auto_category.as_str(),
                r.manual.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        level5_rows,
        vec![
            (
                "F:\\Games\\Steam\\steamapps\\common\\CS2",
                400,
                2,
                "游戏",
                None
            ),
            (
                "F:\\Games\\Steam\\steamapps\\common\\Extra",
                200,
                1,
                "游戏",
                None
            ),
        ]
    );
    assert!(
        list_manual_category_children(&read, "F:\\Games\\Steam\\steamapps\\common\\CS2")
            .expect_err("第 5 级不能继续展开")
            .to_string()
            .contains("第 5 级")
    );
    assert!(
        list_manual_category_children(&read, "F:\\Docs")
            .expect("无子目录")
            .is_empty()
    );
    assert!(list_manual_category_children(&read, "F:\\Games\\..").is_err());
    drop(read);

    // 第 4 级规则：common 下 600 从游戏改记音乐。
    set_manual_category(&store, "dir", "F:\\Games\\Steam\\steamapps\\common", "音乐")
        .expect("第 4 级规则");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(category_bytes(&overview, "音乐"), 600);
    assert_eq!(category_bytes(&overview, "游戏"), 500);
    assert_eq!(category_bytes(&overview, "文档"), 300);
    let targets = list_manual_category_targets(&read).expect("目标");
    assert_eq!(targets.manual_dir_count, 1);
    let common_rows = list_manual_category_children(&read, "F:\\Games\\Steam\\steamapps\\common")
        .expect("common 子目录");
    assert!(common_rows.iter().all(|row| row.manual.is_none()));
    drop(read);

    // 第 5 级规则：CS2 400 从最近祖先（第 4 级音乐）再挪到照片，Extra 仍跟随音乐。
    set_manual_category(
        &store,
        "dir",
        "F:\\Games\\Steam\\steamapps\\common\\CS2",
        "照片",
    )
    .expect("第 5 级规则");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(category_bytes(&overview, "照片"), 400);
    assert_eq!(category_bytes(&overview, "音乐"), 200);
    assert_eq!(category_bytes(&overview, "游戏"), 500);
    assert_eq!(category_bytes(&overview, "文档"), 300);
    let targets = list_manual_category_targets(&read).expect("目标");
    assert_eq!(targets.manual_dir_count, 2);
    let common_rows = list_manual_category_children(&read, "F:\\Games\\Steam\\steamapps\\common")
        .expect("common 子目录");
    assert_eq!(
        common_rows
            .iter()
            .find(|row| row.path.ends_with("\\CS2"))
            .and_then(|row| row.manual.as_deref()),
        Some("照片")
    );
    assert_eq!(
        common_rows
            .iter()
            .find(|row| row.path.ends_with("\\Extra"))
            .and_then(|row| row.manual.as_deref()),
        None
    );
    drop(read);

    // 清除深层规则回到自动；若只有第 1 级规则，第 5 级规则可从跨级祖先（第 1 级）正确挪出。
    set_manual_category(&store, "dir", "F:\\Games\\Steam\\steamapps\\common", "")
        .expect("清除第 4 级");
    set_manual_category(
        &store,
        "dir",
        "F:\\Games\\Steam\\steamapps\\common\\CS2",
        "",
    )
    .expect("清除第 5 级");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(category_bytes(&overview, "照片"), 0);
    assert_eq!(category_bytes(&overview, "音乐"), 0);
    assert_eq!(category_bytes(&overview, "游戏"), 1100);
    drop(read);

    set_manual_category(&store, "dir", "F:\\Games", "项目").expect("第 1 级规则");
    set_manual_category(
        &store,
        "dir",
        "F:\\Games\\Steam\\steamapps\\common\\CS2",
        "照片",
    )
    .expect("第 5 级规则");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(category_bytes(&overview, "项目"), 300);
    assert_eq!(category_bytes(&overview, "照片"), 400);
    assert_eq!(category_bytes(&overview, "游戏"), 400);
    assert_eq!(category_bytes(&overview, "文档"), 300);
    assert_eq!(category_bytes(&overview, "应用"), 200);
    assert_eq!(
        list_manual_category_targets(&read)
            .expect("目标")
            .manual_dir_count,
        2
    );
    drop(read);

    set_manual_category(&store, "dir", "F:\\Games", "").expect("清除第 1 级");
    set_manual_category(
        &store,
        "dir",
        "F:\\Games\\Steam\\steamapps\\common\\CS2",
        "",
    )
    .expect("清除第 5 级");
    let read = fx.read();
    let overview = get_overview(&read).expect("总览");
    assert_eq!(category_bytes(&overview, "游戏"), 1100);
    assert_eq!(category_bytes(&overview, "项目"), 0);
    assert_eq!(category_bytes(&overview, "照片"), 0);
    assert_eq!(
        list_manual_category_targets(&read)
            .expect("目标")
            .manual_dir_count,
        0
    );
}
