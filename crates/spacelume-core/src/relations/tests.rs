//! 关联画板后端单元测试：全部使用合成临时目录与合成索引数据，不读取真实用户盘或真实数据库。
//! 需要引用解析的文档都是测试临时目录里现写的小文件。

use super::*;
use crate::error::SpacelumeError;
use crate::model::models::{Installed, RootInfo, Snapshot, Volume};
use crate::store::index_writes::{EntryRow, insert_entry};
use crate::test_support::TempDir;
use crate::win::CancelToken;
use rusqlite::params;

struct Fixture {
    // `store` 先声明，析构时先于 `dir` 释放数据库连接，避免 Windows 上临时目录仍被占用。
    store: Store,
    dir: TempDir,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let dir = TempDir::new(tag);
        let store = Store::open(dir.db_path()).expect("打开合成数据库");
        Self { store, dir }
    }

    fn reader(&self) -> ReadStore {
        ReadStore::open(self.dir.db_path()).expect("只读打开合成数据库")
    }

    fn save_snapshot(&self, volumes: Vec<Volume>, apps: Vec<Installed>) {
        let snapshot = Snapshot {
            volumes,
            apps,
            saved: 1,
            ..Snapshot::default()
        };
        self.store
            .save_snapshot(&snapshot, &CancelToken::new())
            .expect("保存合成快照");
    }
}

fn drive_root(dir: &TempDir) -> String {
    paths::root_of(&dir.norm)
}

fn volume(id: &str, root: &str, online: bool, generation: i64) -> Volume {
    Volume {
        id: id.to_owned(),
        root: root.to_owned(),
        label: id.to_owned(),
        format: "NTFS".to_owned(),
        online,
        generation,
        index_root: root.to_owned(),
        whole: true,
        ..Volume::default()
    }
}

fn root_info(path: &str, vol_id: &str, role: &str, status: &str) -> RootInfo {
    RootInfo {
        path: path.to_owned(),
        vol_id: vol_id.to_owned(),
        role: role.to_owned(),
        status: status.to_owned(),
        ..RootInfo::default()
    }
}

fn folder_row(id: i64, parent: i64, depth: i64, path: &str, name: &str, key: &str) -> EntryRow {
    EntryRow {
        id,
        parent,
        depth,
        name: name.to_owned(),
        key: key.to_owned(),
        directory: Some(path.to_owned()),
        links: 1,
        ..EntryRow::default()
    }
}

fn file_row(id: i64, parent: i64, depth: i64, name: &str, key: &str, bytes: i64) -> EntryRow {
    EntryRow {
        id,
        parent,
        depth,
        name: name.to_owned(),
        key: key.to_owned(),
        bytes: Some(bytes),
        logical: Some(bytes),
        links: 1,
        ..EntryRow::default()
    }
}

fn seed_volume(store: &Store, volume_id: &str, root: &str, generation: i64, rows: &[EntryRow]) {
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO scan(g, vol, root, full) VALUES(?1, ?2, ?3, 1)",
                params![generation, volume_id, root],
            )?;
            conn.execute(
                "INSERT INTO head(vol, g) VALUES(?1, ?2)",
                params![volume_id, generation],
            )?;
            for row in rows {
                insert_entry(conn, generation, row)?;
            }
            Ok(())
        })
        .expect("写入合成卷索引");
}

fn set_bill(store: &Store, generation: i64, entry: i64, bill: i64) {
    store
        .with_conn(|conn| {
            conn.execute(
                "UPDATE entry SET bill=?1 WHERE g=?2 AND n=?3",
                params![bill, generation, entry],
            )?;
            Ok(())
        })
        .expect("设置计费索引");
}

fn set_logical(store: &Store, generation: i64, entry: i64, logical: i64) {
    store
        .with_conn(|conn| {
            conn.execute(
                "UPDATE entry SET logical=?1 WHERE g=?2 AND n=?3",
                params![logical, generation, entry],
            )?;
            Ok(())
        })
        .expect("设置逻辑大小");
}

fn add_decision(store: &Store, generation: i64, t: i64, kind: &str) {
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO decision(t, g, kind, owner, title, role, why, related, origin) \
                 VALUES(?1, ?2, ?3, 'owner', 'title', 'role', 'why', 'related', 'origin')",
                params![t, generation, kind],
            )?;
            Ok(())
        })
        .expect("写入归属决策");
}

fn add_roll(store: &Store, generation: i64, entry: i64, bytes: i64) {
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO roll(g, n, t, bytes, logical, files) VALUES(?1, ?2, 1, ?3, ?3, 1)",
                params![generation, entry, bytes],
            )?;
            Ok(())
        })
        .expect("写入目录汇总行");
}

fn write_file(dir: &TempDir, rel: &str, content: &str) -> String {
    let path = dir.child(rel);
    let os_path = std::path::PathBuf::from(&path);
    if let Some(parent) = os_path.parent() {
        std::fs::create_dir_all(parent).expect("创建合成目录");
    }
    std::fs::write(&os_path, content).expect("写入合成文件");
    path
}

fn len_of(text: &str) -> i64 {
    i64::try_from(text.len()).expect("合成文本长度可放入 i64")
}

fn read_graph(fx: &Fixture, volume: &str, key: &str, path: &str) -> RelationGraph {
    let reader = fx.reader();
    get_relations(&reader, volume, key, path).expect("读取关联图")
}

fn rule_rows(store: &Store) -> i64 {
    store
        .with_conn(
            |conn| Ok(conn.query_row("SELECT count(*) FROM link_choices", [], |r| r.get(0))?),
        )
        .expect("读取规则行数")
}

fn relation_ref(volume: &str, key: &str, path: &str, folder: bool) -> RelationRef {
    RelationRef {
        volume: volume.to_owned(),
        key: key.to_owned(),
        path: path.to_owned(),
        folder,
    }
}

#[test]
fn center_must_be_online_indexed_and_path_matching() {
    let fx = Fixture::new("rel-center");
    let root = drive_root(&fx.dir);
    let apps_dir = fx.dir.child("Apps");
    let note_path = fx.dir.child("Apps\\note.txt");
    let wrong_path = fx.dir.child("Other");
    let rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &apps_dir, "Apps", "KAPPS"),
        file_row(3, 2, 2, "note.txt", "KNOTE", 7),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    // 文件夹归属分类与 roll 汇总。
    add_decision(&fx.store, 1, 1, "应用");
    set_bill(&fx.store, 1, 2, 1);
    add_roll(&fx.store, 1, 2, 1234);
    fx.save_snapshot(
        vec![
            volume("V1", &root, true, 1),
            // 快照在线但没有任何已发布索引（无 head/scan）。
            volume("V2", "D:\\", true, 2),
            // 离线卷。
            volume("V3", "E:\\", false, 3),
        ],
        Vec::new(),
    );
    let reader = fx.reader();
    let graph = get_relations(&reader, "V1", "KAPPS", &apps_dir).expect("正常中心应返回图");
    assert_eq!(graph.center.volume, "V1");
    assert_eq!(graph.center.key, "KAPPS");
    assert_eq!(graph.center.path, apps_dir);
    assert_eq!(graph.center.name, "Apps");
    assert!(graph.center.folder);
    assert_eq!(graph.center.kind, "应用", "优先当前归属分类");
    assert_eq!(graph.center.bytes, 1234, "目录取 roll 汇总");
    assert!(graph.center.online);
    assert!(!graph.center.missing);
    assert!(graph.items.is_empty());
    assert!(graph.hidden.is_empty());

    // 卷标识、路径大小写与尾随分隔符不敏感；返回索引中的规范路径。
    let variant = format!("{}\\", apps_dir.to_ascii_lowercase());
    let graph2 = get_relations(&reader, "v1", "KAPPS", &variant).expect("路径大小写不敏感");
    assert_eq!(graph2.center.path, apps_dir);
    assert_eq!(graph2.center.kind, "应用");

    // 文件中心：无归属时类型为扩展名大写。
    let file_graph = get_relations(&reader, "V1", "KNOTE", &note_path).expect("文件中心应返回图");
    assert_eq!(file_graph.center.name, "note.txt");
    assert!(!file_graph.center.folder);
    assert_eq!(file_graph.center.kind, "TXT");
    assert_eq!(file_graph.center.bytes, 7);

    let cases: Vec<(&str, &str, &str)> = vec![
        ("V9", "KAPPS", apps_dir.as_str()),
        ("V1", "NOPE", apps_dir.as_str()),
        ("V1", "KAPPS", wrong_path.as_str()),
        ("V2", "KAPPS", apps_dir.as_str()),
        ("V3", "KAPPS", apps_dir.as_str()),
        ("", "KAPPS", apps_dir.as_str()),
        ("V1", "", apps_dir.as_str()),
        ("V1", "KAPPS", "relative\\Apps"),
    ];
    for (vol, key, path) in cases {
        let err = get_relations(&reader, vol, key, path).expect_err("中心无法核对应报错");
        assert!(matches!(err, SpacelumeError::InvalidData(_)), "{err}");
        assert_eq!(
            err.to_string(),
            "数据无效：该位置已变化或未在索引中，请刷新后重试。"
        );
    }
}

#[test]
fn app_locations_main_and_other_directions_and_file_inside() {
    let fx = Fixture::new("rel-app");
    let root = drive_root(&fx.dir);
    let main_dir = fx.dir.child("Main");
    let other_dir = "D:\\GameData";
    let file_path = fx.dir.child("Main\\save.dat");
    let rows1 = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT1"),
        folder_row(2, 1, 1, &main_dir, "Main", "KMAIN"),
        file_row(3, 2, 2, "save.dat", "KFILE", 42),
    ];
    let rows2 = vec![
        folder_row(1, 0, 0, "D:\\", "D:\\", "ROOT2"),
        folder_row(2, 1, 1, other_dir, "GameData", "KOTHER"),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows1);
    seed_volume(&fx.store, "V2", "D:\\", 2, &rows2);
    add_roll(&fx.store, 1, 2, 100);
    add_roll(&fx.store, 2, 2, 5000);
    let app = Installed {
        id: "app:demo".into(),
        name: "示例游戏".into(),
        roots: vec![
            root_info(&main_dir, "V1", "游戏本体", "索引实测"),
            root_info(other_dir, "V2", "关联资料", "待扫描"),
        ],
        ..Installed::default()
    };
    fx.save_snapshot(
        vec![volume("V1", &root, true, 1), volume("V2", "D:\\", true, 2)],
        vec![app],
    );

    // 主位置角色含「本体」优先于体积更大的其它位置；主位置对其它位置是出边。
    let main_graph = read_graph(&fx, "V1", "KMAIN", &main_dir);
    assert_eq!(main_graph.items.len(), 1, "{:?}", main_graph.items);
    let hit = &main_graph.items[0];
    assert_eq!(hit.node.volume, "V2");
    assert_eq!(hit.node.key, "KOTHER");
    assert_eq!(hit.node.path, other_dir);
    assert_eq!(hit.node.name, "GameData");
    assert_eq!(hit.node.kind, "文件夹");
    assert_eq!(hit.node.bytes, 5000);
    assert!(hit.node.online && !hit.node.missing);
    assert_eq!(hit.relation_type, "程序归属");
    assert_eq!(hit.reason, "同一应用“示例游戏”的位置");
    assert_eq!(hit.source, other_dir);
    assert!(!hit.incoming, "主位置指向其它位置为出边");
    assert_eq!(hit.action, "automatic");
    assert!(!hit.uncertain && !hit.missing);

    // 其它位置对主位置是入边。
    let other_graph = read_graph(&fx, "V2", "KOTHER", other_dir);
    assert_eq!(other_graph.items.len(), 1, "{:?}", other_graph.items);
    let back = &other_graph.items[0];
    assert_eq!(back.node.volume, "V1");
    assert_eq!(back.node.key, "KMAIN");
    assert_eq!(back.node.path, main_dir);
    assert_eq!(back.node.name, "Main");
    assert_eq!(back.node.bytes, 100);
    assert!(back.node.online && !back.node.missing);
    assert_eq!(back.relation_type, "程序归属");
    assert_eq!(back.reason, "同一应用“示例游戏”的位置");
    assert_eq!(back.source, main_dir);
    assert!(back.incoming, "其它位置被主位置指向 → 入边");

    // 中心文件位于主位置内：只连接该应用主位置（出边）。
    let file_graph = read_graph(&fx, "V1", "KFILE", &file_path);
    assert_eq!(file_graph.items.len(), 1, "{:?}", file_graph.items);
    let inside = &file_graph.items[0];
    assert_eq!(inside.node.key, "KMAIN");
    assert!(inside.node.folder);
    assert_eq!(inside.relation_type, "程序归属");
    assert_eq!(inside.reason, "位于应用“示例游戏”的位置（游戏本体）");
    assert_eq!(inside.source, main_dir);
    assert!(!inside.incoming);
    assert!(!inside.uncertain && !inside.missing);
    assert_eq!(inside.action, "automatic");
}

#[test]
fn app_locations_skip_ineligible_roots_and_pick_fallback_main() {
    let fx = Fixture::new("rel-app-filter");
    let root = drive_root(&fx.dir);
    let small = fx.dir.child("Small");
    let large = fx.dir.child("Large");
    let manual_dir = fx.dir.child("Manual");
    let hist_dir = fx.dir.child("Hist");
    let review_dir = fx.dir.child("Review");
    let bad_dir = fx.dir.child("BadStatus");
    let offline_app_dir = fx.dir.child("OfflineApp");
    let solo = fx.dir.child("Solo");
    let rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &small, "Small", "KSMALL"),
        folder_row(3, 1, 1, &large, "Large", "KLARGE"),
        folder_row(4, 1, 1, &manual_dir, "Manual", "KMAN"),
        folder_row(5, 1, 1, &hist_dir, "Hist", "KHIST"),
        folder_row(6, 1, 1, &review_dir, "Review", "KREV"),
        folder_row(7, 1, 1, &bad_dir, "BadStatus", "KBAD"),
        folder_row(8, 1, 1, &offline_app_dir, "OfflineApp", "KOFF"),
        folder_row(9, 1, 1, &solo, "Solo", "KSOLO"),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    add_roll(&fx.store, 1, 2, 10);
    add_roll(&fx.store, 1, 3, 200);

    let mut manual_root = root_info(&manual_dir, "V1", "游戏本体", "索引实测");
    manual_root.manual = true;
    let mut hist_root = root_info(&hist_dir, "V1", "游戏本体", "索引实测");
    hist_root.historical = true;
    let mut review_root = root_info(&review_dir, "V1", "游戏本体", "索引实测");
    review_root.requires_review = true;
    let tools_app = Installed {
        id: "app:tools".into(),
        name: "工具集".into(),
        roots: vec![
            manual_root,
            hist_root,
            review_root,
            root_info(&bad_dir, "V1", "游戏本体", "位置暂不可用"),
            root_info(&root, "V1", "游戏本体", "索引实测"),
            root_info(&small, "V1", "资料", "待扫描"),
            root_info(&large, "V1", "资料", "索引中未核实"),
            // 同一应用重复位置只保留一份。
            root_info(&small, "V1", "资料", "索引实测"),
            // 目标目录不在索引中 → 跳过。
            root_info(&fx.dir.child("Missing"), "V1", "游戏本体", "索引实测"),
        ],
        ..Installed::default()
    };
    let offline_app = Installed {
        id: "app:offline".into(),
        name: "离线应用".into(),
        offline: true,
        roots: vec![root_info(&offline_app_dir, "V1", "应用本体", "索引实测")],
        ..Installed::default()
    };
    let solo_app = Installed {
        id: "app:solo".into(),
        name: "单位置".into(),
        roots: vec![
            root_info(&solo, "V1", "应用本体", "索引实测"),
            root_info(&fx.dir.child("Absent"), "V1", "关联资料", "索引实测"),
        ],
        ..Installed::default()
    };
    fx.save_snapshot(
        vec![volume("V1", &root, true, 1)],
        vec![tools_app, offline_app, solo_app],
    );

    // 无「本体」角色时按字节数大者为主位置（Large 200 > Small 10）。
    let small_graph = read_graph(&fx, "V1", "KSMALL", &small);
    assert_eq!(small_graph.items.len(), 1, "{:?}", small_graph.items);
    let hit = &small_graph.items[0];
    assert_eq!(hit.node.key, "KLARGE");
    assert_eq!(hit.node.path, large);
    assert_eq!(hit.node.bytes, 200);
    assert_eq!(hit.relation_type, "程序归属");
    assert_eq!(hit.reason, "同一应用“工具集”的位置");
    assert_eq!(hit.source, large);
    assert!(hit.incoming, "非主位置指向主位置");

    let large_graph = read_graph(&fx, "V1", "KLARGE", &large);
    assert_eq!(large_graph.items.len(), 1, "{:?}", large_graph.items);
    let down = &large_graph.items[0];
    assert_eq!(down.node.key, "KSMALL");
    assert_eq!(down.node.bytes, 10);
    assert!(!down.incoming);
    assert_eq!(down.source, small);
    for excluded in ["KMAN", "KHIST", "KREV", "KBAD"] {
        assert!(
            large_graph.items.iter().all(|h| h.node.key != excluded),
            "被排除的位置不应成为邻居：{excluded}"
        );
    }

    // 被排除的根即使本身在索引中也不作为应用位置（否则中心 KMAN 会命中同一应用的 Large）。
    let manual_graph = read_graph(&fx, "V1", "KMAN", &manual_dir);
    assert!(
        manual_graph
            .items
            .iter()
            .all(|h| h.relation_type != "程序归属"),
        "{:?}",
        manual_graph.items
    );

    // 离线应用整体跳过。
    let offline_graph = read_graph(&fx, "V1", "KOFF", &offline_app_dir);
    assert!(offline_graph.items.is_empty(), "{:?}", offline_graph.items);

    // 只有一个可核对位置且不是中心本身时没有同应用连线。
    let solo_graph = read_graph(&fx, "V1", "KSOLO", &solo);
    assert!(solo_graph.items.is_empty(), "{:?}", solo_graph.items);
}

#[test]
fn forward_references_resolve_targets_and_report_missing() {
    let fx = Fixture::new("rel-fwd");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let libs_dir = fx.dir.child("libs");
    let found_path = fx.dir.child("libs\\found.dll");
    let proj_path = fx.dir.child("App.csproj");
    let content = r#"<Project><ItemGroup>
  <Reference Include="Found"><HintPath>libs\found.dll</HintPath></Reference>
  <Reference Include="Gone"><HintPath>libs\gone.dll</HintPath></Reference>
</ItemGroup></Project>"#;
    write_file(&fx.dir, "App.csproj", content);
    let rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        folder_row(3, 2, 2, &libs_dir, "libs", "KLIBS"),
        file_row(4, 3, 3, "found.dll", "KFOUND", 42),
        file_row(5, 2, 2, "App.csproj", "KPROJ", len_of(content)),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    set_bill(&fx.store, 1, 5, 1);
    fx.save_snapshot(vec![volume("V1", &root, true, 1)], Vec::new());

    let graph = read_graph(&fx, "V1", "KPROJ", &proj_path);
    assert_eq!(graph.sources, 1, "中心文档解析成功计 sources");
    assert_eq!(graph.skipped, 0);
    assert!(!graph.limited);
    assert_eq!(graph.missing, 1);
    assert_eq!(graph.unmatched.len(), 1);
    assert!(
        graph.unmatched[0].contains("项目依赖") && graph.unmatched[0].contains("gone.dll"),
        "{:?}",
        graph.unmatched
    );
    assert_eq!(graph.items.len(), 1, "{:?}", graph.items);
    let hit = &graph.items[0];
    assert_eq!(hit.node.volume, "V1");
    assert_eq!(hit.node.key, "KFOUND");
    assert_eq!(hit.node.path, found_path);
    assert_eq!(hit.node.name, "found.dll");
    assert!(!hit.node.folder);
    assert_eq!(hit.node.kind, "DLL");
    assert_eq!(hit.node.bytes, 42);
    assert!(hit.node.online && !hit.node.missing);
    assert_eq!(hit.relation_type, "项目依赖");
    assert_eq!(hit.reason, "MSBuild · HintPath 记录了此引用");
    assert_eq!(hit.source, proj_path);
    assert!(!hit.incoming);
    assert_eq!(hit.action, "automatic");
    assert!(!hit.uncertain && !hit.missing);
    assert!(graph.hidden.is_empty());
}

#[test]
fn forward_directory_reads_supported_direct_children_only() {
    let fx = Fixture::new("rel-dir-fwd");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let proj_dir = fx.dir.child("Proj");
    let shared_dir = fx.dir.child("Shared");
    let lib_path = fx.dir.child("Shared\\lib.dll");
    let a_path = fx.dir.child("Proj\\A.csproj");
    let b_path = fx.dir.child("Proj\\B.csproj");
    let a_content = r#"<Project><ItemGroup>
  <Reference Include="Lib"><HintPath>..\Shared\lib.dll</HintPath></Reference>
  <ProjectReference Include="B.csproj" />
</ItemGroup></Project>"#;
    let b_content = "<Project></Project>";
    write_file(&fx.dir, "Proj\\A.csproj", a_content);
    write_file(&fx.dir, "Proj\\B.csproj", b_content);
    write_file(&fx.dir, "Proj\\notes.txt", "不是受支持的引用文档");
    let rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        folder_row(3, 2, 2, &proj_dir, "Proj", "KPROJ"),
        folder_row(4, 2, 2, &shared_dir, "Shared", "KSHARED"),
        file_row(5, 4, 3, "lib.dll", "KLIB", 128),
        file_row(6, 3, 3, "A.csproj", "KA", len_of(a_content)),
        file_row(7, 3, 3, "B.csproj", "KB", len_of(b_content)),
        file_row(8, 3, 3, "notes.txt", "KTXT", 20),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    set_bill(&fx.store, 1, 6, 1);
    set_bill(&fx.store, 1, 7, 1);
    fx.save_snapshot(vec![volume("V1", &root, true, 1)], Vec::new());

    let graph = read_graph(&fx, "V1", "KPROJ", &proj_dir);
    assert_eq!(graph.sources, 2, "A.csproj 与 B.csproj 均解析成功");
    assert_eq!(graph.skipped, 0);
    assert_eq!(graph.missing, 0);
    assert!(!graph.limited);
    assert!(graph.unmatched.is_empty());
    assert_eq!(graph.items.len(), 2, "{:?}", graph.items);

    let b_hit = graph
        .items
        .iter()
        .find(|h| h.node.key == "KB")
        .expect("A 引用直接子文档 B 应产生命中");
    assert_eq!(b_hit.node.path, b_path);
    assert_eq!(b_hit.node.kind, "CSPROJ");
    assert_eq!(b_hit.node.bytes, len_of(b_content) as u64);
    assert_eq!(b_hit.relation_type, "项目依赖");
    assert_eq!(
        b_hit.reason,
        "MSBuild · ProjectReference.Include 记录了此引用"
    );
    assert_eq!(b_hit.source, a_path);
    assert!(!b_hit.incoming);

    let lib_hit = graph
        .items
        .iter()
        .find(|h| h.node.key == "KLIB")
        .expect("A 引用外部库应产生命中");
    assert_eq!(lib_hit.node.path, lib_path);
    assert_eq!(lib_hit.node.kind, "DLL");
    assert_eq!(lib_hit.node.bytes, 128);
    assert_eq!(lib_hit.relation_type, "项目依赖");
    assert_eq!(lib_hit.reason, "MSBuild · HintPath 记录了此引用");
    assert_eq!(lib_hit.source, a_path);
    assert!(!lib_hit.incoming);
    assert_eq!(lib_hit.action, "automatic");
    // 目录直接子文档不计入邻居本身（不自环）。
    assert!(graph.items.iter().all(|h| h.node.key != "KPROJ"));
}

#[test]
fn forward_directory_caps_direct_documents_and_marks_limited() {
    let fx = Fixture::new("rel-dir-limit");
    let root = drive_root(&fx.dir);
    let many_dir = fx.dir.child("Many");
    let mut rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &many_dir, "Many", "KMANY"),
    ];
    for i in 0..66i64 {
        rows.push(file_row(
            3 + i,
            2,
            2,
            &format!("d{i:02}.csproj"),
            &format!("K{i:02}"),
            10,
        ));
    }
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    for i in 0..66i64 {
        set_bill(&fx.store, 1, 3 + i, 1);
        // 这些合成文档不在磁盘上，且 logical=0 不进入反向候选；只验证正向直接子文档上限。
        set_logical(&fx.store, 1, 3 + i, 0);
    }
    fx.save_snapshot(vec![volume("V1", &root, true, 1)], Vec::new());

    let graph = read_graph(&fx, "V1", "KMANY", &many_dir);
    assert!(graph.limited, "直接子文档超过 64 应标记 limited");
    assert_eq!(graph.sources, 0);
    assert_eq!(graph.skipped, 64, "最多解析 64 个直接子文档");
    assert!(graph.items.is_empty());
    assert_eq!(graph.missing, 0);
}

#[test]
fn reverse_references_for_file_report_incoming_and_skip_invalid_candidates() {
    let fx = Fixture::new("rel-rev-file");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let docs_dir = fx.dir.child("Docs");
    let apps_dir = fx.dir.child("Apps");
    let target_path = fx.dir.child("Apps\\target.txt");
    let a_path = fx.dir.child("Docs\\a.csproj");
    let bad_path = fx.dir.child("Docs\\bad.csproj");
    let a_content = r#"<Project><ItemGroup><Reference Include="T"><HintPath>..\Apps\target.txt</HintPath></Reference></ItemGroup></Project>"#;
    let other_content = r#"<Project><ItemGroup><Reference Include="Z"><HintPath>..\Apps\else.bin</HintPath></Reference></ItemGroup></Project>"#;
    let bad_content = "this is not xml at all <<<";
    let ignored_content = r#"<Project><ItemGroup><Reference Include="T"><HintPath>..\Apps\target.txt</HintPath></Reference></ItemGroup></Project>"#;
    write_file(&fx.dir, "Apps\\target.txt", "target data");
    write_file(&fx.dir, "Docs\\a.csproj", a_content);
    write_file(&fx.dir, "Docs\\bad.csproj", bad_content);
    write_file(&fx.dir, "Docs\\other.csproj", other_content);
    write_file(&fx.dir, "Docs\\ignored.csproj", ignored_content);
    let rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        folder_row(3, 2, 2, &docs_dir, "Docs", "KDOCS"),
        folder_row(4, 2, 2, &apps_dir, "Apps", "KAPPS"),
        file_row(5, 4, 3, "target.txt", "KTARGET", 11),
        file_row(6, 3, 3, "a.csproj", "KA", len_of(a_content)),
        file_row(7, 3, 3, "bad.csproj", "KBAD", len_of(bad_content)),
        file_row(8, 3, 3, "other.csproj", "KOTHER", len_of(other_content)),
        file_row(9, 3, 3, "ignored.csproj", "KIGN", len_of(ignored_content)),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    for entry in [6i64, 7, 8] {
        set_bill(&fx.store, 1, entry, 1);
    }
    // ignored.csproj 保持 bill=0：不是反向候选。
    fx.save_snapshot(vec![volume("V1", &root, true, 1)], Vec::new());

    let graph = read_graph(&fx, "V1", "KTARGET", &target_path);
    assert_eq!(graph.center.key, "KTARGET");
    assert_eq!(graph.sources, 2, "a.csproj 与 other.csproj 解析成功");
    assert_eq!(graph.skipped, 1, "损坏报告计 skipped；bill=0 不是候选");
    assert_eq!(graph.missing, 0);
    assert!(graph.unmatched.is_empty());
    assert!(!graph.limited);
    assert_eq!(graph.items.len(), 1, "{:?}", graph.items);
    let hit = &graph.items[0];
    assert_eq!(hit.node.volume, "V1");
    assert_eq!(hit.node.key, "KA");
    assert_eq!(hit.node.path, a_path);
    assert_eq!(hit.node.name, "a.csproj");
    assert_eq!(hit.node.kind, "CSPROJ");
    assert_eq!(hit.node.bytes, len_of(a_content) as u64);
    assert!(hit.node.online && !hit.node.missing);
    assert_eq!(hit.relation_type, "项目依赖");
    assert_eq!(hit.reason, "MSBuild · HintPath 引用了此文件");
    assert_eq!(hit.source, a_path);
    assert!(hit.incoming, "引用文档 → 中心为入边");
    assert_eq!(hit.action, "automatic");
    assert!(!hit.uncertain && !hit.missing);
    assert!(graph.hidden.is_empty());

    // 损坏与无关文档不是邻居。
    assert!(graph.items.iter().all(|h| h.node.key != "KBAD"));
    assert!(graph.items.iter().all(|h| h.node.key != "KOTHER"));
    assert!(graph.items.iter().all(|h| h.node.key != "KIGN"));

    // 反向扫描失败（文件不在盘上）计入 skipped，不 panic。
    let bad_center = read_graph(&fx, "V1", "KBAD", &bad_path);
    assert_eq!(bad_center.center.key, "KBAD");
    assert!(bad_center.items.iter().all(|h| h.node.key != "KIGN"));
}

#[test]
fn reverse_references_for_directory_match_files_inside_and_merge() {
    let fx = Fixture::new("rel-rev-dir");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let proj_dir = fx.dir.child("Proj");
    let docs_dir = fx.dir.child("Docs");
    let refs_path = fx.dir.child("Docs\\refs.csproj");
    let refs_content = r#"<Project><ItemGroup>
  <Reference Include="Inner"><HintPath>..\Proj\inner.txt</HintPath></Reference>
  <Content Include="..\Proj\src\code.txt" />
  <Content Include="..\Else\out.txt" />
</ItemGroup></Project>"#;
    write_file(&fx.dir, "Docs\\refs.csproj", refs_content);
    let rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        folder_row(3, 2, 2, &proj_dir, "Proj", "KPROJ"),
        folder_row(4, 2, 2, &docs_dir, "Docs", "KDOCS"),
        file_row(5, 3, 3, "inner.txt", "KINNER", 3),
        file_row(6, 3, 3, "code.txt", "KCODE", 3),
        file_row(7, 4, 3, "refs.csproj", "KREFS", len_of(refs_content)),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    set_bill(&fx.store, 1, 7, 1);
    fx.save_snapshot(vec![volume("V1", &root, true, 1)], Vec::new());

    let graph = read_graph(&fx, "V1", "KPROJ", &proj_dir);
    assert_eq!(
        graph.sources, 1,
        "直接子文件是 txt，仅反向解析 docs/refs.csproj"
    );
    assert_eq!(graph.skipped, 0);
    assert_eq!(graph.missing, 0);
    assert!(!graph.limited);
    assert_eq!(graph.items.len(), 1, "{:?}", graph.items);
    let hit = &graph.items[0];
    assert_eq!(hit.node.key, "KREFS");
    assert_eq!(hit.node.path, refs_path);
    assert_eq!(hit.node.kind, "CSPROJ");
    assert!(hit.incoming, "外部引用文档 → 中心目录内文件为入边");
    assert_eq!(hit.relation_type, "项目依赖", "多条证据保留首个类型");
    assert_eq!(
        hit.reason,
        "MSBuild · HintPath 引用了中心中的文件；MSBuild · Content.Include 引用了中心中的文件"
    );
    assert_eq!(hit.source, refs_path);
    assert_eq!(hit.action, "automatic");
    assert!(!hit.uncertain && !hit.missing);
    // 引用中心目录之外路径的线索不产生邻居。
    assert!(graph.items.iter().all(|h| h.node.key != "KINNER"));
    assert!(graph.items.iter().all(|h| h.node.key != "KCODE"));
}

#[test]
fn reverse_scan_caps_candidate_documents_and_marks_limited() {
    let fx = Fixture::new("rel-rev-cap");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let docs_dir = fx.dir.child("Docs");
    let target_path = fx.dir.child("target.txt");
    write_file(&fx.dir, "target.txt", "target content");
    let mut rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        folder_row(3, 2, 2, &docs_dir, "Docs", "KDOCS"),
        file_row(4, 2, 2, "target.txt", "KTARGET", 4),
    ];
    for i in 0..201i64 {
        rows.push(file_row(
            5 + i,
            3,
            3,
            &format!("d{i:03}.csproj"),
            &format!("K{i:03}"),
            10,
        ));
    }
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    // 这些文档都不在临时目录磁盘上：解析返回 None，计 skipped；解析数量被 200 截断。
    for i in 0..201i64 {
        set_bill(&fx.store, 1, 5 + i, 1);
    }
    fx.save_snapshot(vec![volume("V1", &root, true, 1)], Vec::new());

    let graph = read_graph(&fx, "V1", "KTARGET", &target_path);
    assert!(graph.limited, "候选文档超过 200 应标记 limited");
    assert_eq!(graph.skipped, 200, "最多尝试 200 个反向候选文档");
    assert_eq!(graph.sources, 0);
    assert!(graph.items.is_empty());
}

#[test]
fn hint_budget_and_unmatched_cap_are_bounded() {
    let fx = Fixture::new("rel-hint-cap");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let proj_dir = fx.dir.child("Proj");
    let make_content = || {
        let mut content = String::from("<Project><ItemGroup>");
        for i in 0..205 {
            content.push_str(&format!(
                r#"<Reference Include="R{i}"><HintPath>libs\f{i}.dll</HintPath></Reference>"#
            ));
        }
        content.push_str("</ItemGroup></Project>");
        content
    };
    let a_content = make_content();
    let b_content = make_content();
    write_file(&fx.dir, "Proj\\a.csproj", &a_content);
    write_file(&fx.dir, "Proj\\b.csproj", &b_content);
    let rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        folder_row(3, 2, 2, &proj_dir, "Proj", "KPROJ"),
        file_row(4, 3, 3, "a.csproj", "KA", len_of(&a_content)),
        file_row(5, 3, 3, "b.csproj", "KB", len_of(&b_content)),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    set_bill(&fx.store, 1, 4, 1);
    set_bill(&fx.store, 1, 5, 1);
    fx.save_snapshot(vec![volume("V1", &root, true, 1)], Vec::new());

    let graph = read_graph(&fx, "V1", "KPROJ", &proj_dir);
    assert!(graph.limited, "总引用数超过 400 应标记 limited");
    assert_eq!(graph.sources, 2);
    assert_eq!(graph.skipped, 0);
    assert_eq!(graph.missing, 400, "最多处理 400 条引用线索");
    assert_eq!(graph.unmatched.len(), 12, "unmatched 最多保留 12 条");
    assert!(
        graph
            .unmatched
            .iter()
            .all(|message| message.contains("目标未在当前索引中找到")),
        "{:?}",
        graph.unmatched
    );
    assert!(graph.items.is_empty());
}

#[test]
fn manual_rules_override_auto_and_reset_restores() {
    let fx = Fixture::new("rel-manual");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let libs_dir = fx.dir.child("libs");
    let docs_dir = fx.dir.child("Docs");
    let proj_path = fx.dir.child("App.csproj");
    let dll_path = fx.dir.child("libs\\a.dll");
    let note_path = fx.dir.child("Docs\\note.txt");
    let content = r#"<Project><ItemGroup><Reference Include="A"><HintPath>libs\a.dll</HintPath></Reference></ItemGroup></Project>"#;
    write_file(&fx.dir, "App.csproj", content);
    write_file(&fx.dir, "libs\\a.dll", "dll");
    write_file(&fx.dir, "Docs\\note.txt", "note");
    let rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        folder_row(3, 2, 2, &libs_dir, "libs", "KLIBS"),
        folder_row(4, 2, 2, &docs_dir, "Docs", "KDOCS"),
        file_row(5, 3, 3, "a.dll", "KLIB", 3),
        file_row(6, 2, 2, "App.csproj", "KPROJ", len_of(content)),
        file_row(7, 4, 3, "note.txt", "KNOTE", 4),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    set_bill(&fx.store, 1, 6, 1);
    fx.save_snapshot(vec![volume("V1", &root, true, 1)], Vec::new());

    let center = relation_ref("V1", "KPROJ", &proj_path, false);
    let lib = relation_ref("V1", "KLIB", &dll_path, false);
    let note = relation_ref("V1", "KNOTE", &note_path, false);

    let g0 = read_graph(&fx, "V1", "KPROJ", &proj_path);
    assert_eq!(g0.items.len(), 1, "{:?}", g0.items);
    assert_eq!(g0.items[0].node.key, "KLIB");
    assert_eq!(g0.items[0].action, "automatic");
    assert!(g0.hidden.is_empty());

    // manual：写入人工节点并保留自动节点。
    set_relation_link(&fx.store, &center, &note, "manual", "人工核对依据").expect("写入人工关联");
    let g1 = read_graph(&fx, "V1", "KPROJ", &proj_path);
    assert_eq!(g1.items.len(), 2, "{:?}", g1.items);
    assert_eq!(g1.items[0].node.key, "KNOTE", "manual 排在 automatic 前");
    let note_hit = g1
        .items
        .iter()
        .find(|h| h.node.key == "KNOTE")
        .expect("人工节点");
    assert_eq!(note_hit.node.path, note_path);
    assert_eq!(note_hit.node.kind, "TXT");
    assert_eq!(note_hit.action, "manual");
    assert_eq!(note_hit.relation_type, "人工关联");
    assert_eq!(note_hit.reason, "人工核对依据");
    assert_eq!(note_hit.source, "本机人工记录");
    assert!(!note_hit.incoming && !note_hit.uncertain && !note_hit.missing);

    // 数据库：a/b 为排序后的 identity，doc 含 from/to/action/reason/at。
    let (a, b, doc_raw): (String, String, String) = fx
        .store
        .with_conn(|conn| {
            Ok(
                conn.query_row("SELECT a, b, doc FROM link_choices", [], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?,
            )
        })
        .expect("读取规则行");
    let id_proj = "V1|KPROJ";
    let id_note = "V1|KNOTE";
    let (left, right) = if id_proj <= id_note {
        (id_proj, id_note)
    } else {
        (id_note, id_proj)
    };
    assert_eq!((a.as_str(), b.as_str()), (left, right));
    let saved: serde_json::Value = serde_json::from_str(&doc_raw).expect("规则 doc 为 JSON");
    assert_eq!(saved["action"], "manual");
    assert_eq!(saved["from"]["key"], "KPROJ");
    assert_eq!(saved["to"]["key"], "KNOTE");
    assert_eq!(saved["to"]["folder"], false);
    assert_eq!(saved["to"]["kind"], "TXT");
    assert_eq!(saved["reason"], "人工核对依据");
    assert!(saved["at"].as_i64().is_some_and(|at| at > 0));

    // 从 note 视角看同一对对象：同一行规则、不新增。
    let g_note = read_graph(&fx, "V1", "KNOTE", &note_path);
    let back = g_note
        .items
        .iter()
        .find(|h| h.node.key == "KPROJ")
        .expect("规则双向可见");
    assert_eq!(back.action, "manual");
    assert_eq!(back.reason, "人工核对依据");
    assert!(!back.incoming);
    assert_eq!(rule_rows(&fx.store), 1);

    // confirm 覆盖自动命中：保留自动类型/来源/方向并追加原始依据。
    set_relation_link(&fx.store, &center, &lib, "confirm", "我核实过").expect("确认自动关联");
    let g2 = read_graph(&fx, "V1", "KPROJ", &proj_path);
    let lib_hit = g2
        .items
        .iter()
        .find(|h| h.node.key == "KLIB")
        .expect("自动节点仍在");
    assert_eq!(lib_hit.action, "confirm");
    assert_eq!(lib_hit.relation_type, "项目依赖");
    assert_eq!(
        lib_hit.reason,
        "我核实过\n原始依据  MSBuild · HintPath 记录了此引用"
    );
    assert_eq!(lib_hit.source, proj_path);
    assert!(!lib_hit.incoming);
    assert!(!lib_hit.uncertain && !lib_hit.missing);
    assert_eq!(g2.items.iter().filter(|h| h.node.key == "KLIB").count(), 1);

    // confirm 空理由：默认「已核实关联。」并追加原始依据。
    set_relation_link(&fx.store, &center, &lib, "confirm", "   ").expect("空理由确认");
    let g3 = read_graph(&fx, "V1", "KPROJ", &proj_path);
    let lib_hit = g3
        .items
        .iter()
        .find(|h| h.node.key == "KLIB")
        .expect("自动节点仍在");
    assert_eq!(
        lib_hit.reason,
        "已核实关联。\n原始依据  MSBuild · HintPath 记录了此引用"
    );

    // confirm 非自动节点、空理由：默认「已核实关联。」。
    set_relation_link(&fx.store, &center, &note, "confirm", "").expect("确认人工节点");
    let g4 = read_graph(&fx, "V1", "KPROJ", &proj_path);
    let note_hit = g4
        .items
        .iter()
        .find(|h| h.node.key == "KNOTE")
        .expect("节点仍在");
    assert_eq!(note_hit.action, "confirm");
    assert_eq!(note_hit.reason, "已核实关联。");
    assert_eq!(note_hit.relation_type, "人工关联");

    // hide 非自动节点：从 items 移入 hidden。
    set_relation_link(&fx.store, &center, &note, "hide", "").expect("排除节点");
    let g5 = read_graph(&fx, "V1", "KPROJ", &proj_path);
    assert!(g5.items.iter().all(|h| h.node.key != "KNOTE"));
    assert_eq!(g5.hidden.len(), 1);
    let hidden_note = &g5.hidden[0];
    assert_eq!(hidden_note.node.key, "KNOTE");
    assert_eq!(hidden_note.action, "hide");
    assert_eq!(hidden_note.reason, "已由你排除。");
    assert_eq!(hidden_note.relation_type, "人工关联");
    assert_eq!(hidden_note.source, "本机人工记录");
    assert!(!hidden_note.missing && !hidden_note.uncertain);

    // hide 自动命中：保留自动类型/来源并进 hidden。
    set_relation_link(&fx.store, &center, &lib, "hide", "不需要显示").expect("排除自动节点");
    let g6 = read_graph(&fx, "V1", "KPROJ", &proj_path);
    assert!(g6.items.iter().all(|h| h.node.key != "KLIB"));
    assert_eq!(g6.hidden.len(), 2);
    let hidden_lib = g6
        .hidden
        .iter()
        .find(|h| h.node.key == "KLIB")
        .expect("隐藏的自动节点");
    assert_eq!(hidden_lib.action, "hide");
    assert_eq!(hidden_lib.relation_type, "项目依赖");
    assert_eq!(hidden_lib.reason, "不需要显示");
    assert_eq!(hidden_lib.source, proj_path);
    assert!(!hidden_lib.incoming);

    // reset 自动命中 → 恢复自动；reset 人工节点 → 消失；无行 reset 也成功。
    set_relation_link(&fx.store, &center, &lib, "reset", "").expect("恢复自动");
    let g7 = read_graph(&fx, "V1", "KPROJ", &proj_path);
    let lib_hit = g7
        .items
        .iter()
        .find(|h| h.node.key == "KLIB")
        .expect("自动恢复");
    assert_eq!(lib_hit.action, "automatic");
    assert_eq!(lib_hit.reason, "MSBuild · HintPath 记录了此引用");
    assert_eq!(g7.hidden.len(), 1);
    assert_eq!(g7.hidden[0].node.key, "KNOTE");

    set_relation_link(&fx.store, &center, &note, "reset", "").expect("删除人工规则");
    let g8 = read_graph(&fx, "V1", "KPROJ", &proj_path);
    assert_eq!(g8.items.len(), 1);
    assert!(g8.hidden.is_empty());
    set_relation_link(&fx.store, &center, &note, "reset", "").expect("重复 reset 成功");
    assert_eq!(rule_rows(&fx.store), 0);
}

#[test]
fn manual_rule_missing_targets_keep_saved_placeholders_and_corrupt_rules_are_ignored() {
    let fx = Fixture::new("rel-missing");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let docs_dir = fx.dir.child("Docs");
    let center_path = fx.dir.child("Docs\\center.txt");
    let gone_path = fx.dir.child("Docs\\gone.bin");
    let off_path = "D:\\Gone\\off.dat";
    write_file(&fx.dir, "Docs\\center.txt", "center");
    let rows1 = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        folder_row(3, 2, 2, &docs_dir, "Docs", "KDOCS"),
        file_row(4, 3, 3, "center.txt", "KCTR", 6),
        file_row(5, 3, 3, "gone.bin", "KGONE", 5),
    ];
    let rows2 = vec![
        folder_row(1, 0, 0, "D:\\", "D:\\", "ROOTD"),
        folder_row(2, 1, 1, "D:\\Gone", "Gone", "KGOFFD"),
        file_row(3, 2, 2, "off.dat", "KOFF", 6),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows1);
    seed_volume(&fx.store, "V2", "D:\\", 2, &rows2);
    fx.save_snapshot(
        vec![volume("V1", &root, true, 1), volume("V2", "D:\\", true, 2)],
        Vec::new(),
    );

    let center = relation_ref("V1", "KCTR", &center_path, false);
    let gone = relation_ref("V1", "KGONE", &gone_path, false);
    let off = relation_ref("V2", "KOFF", off_path, false);
    set_relation_link(&fx.store, &center, &gone, "manual", "曾经存在").expect("目标存在时写入");
    set_relation_link(&fx.store, &center, &off, "confirm", "离线保留").expect("离线前写入");

    // 模拟索引中已无 gone 条目，且 V2 离线。
    fx.store
        .with_conn(|conn| {
            conn.execute("DELETE FROM entry WHERE g=1 AND n=5", [])?;
            Ok(())
        })
        .expect("删除合成目标");
    fx.save_snapshot(
        vec![volume("V1", &root, true, 1), volume("V2", "D:\\", false, 2)],
        Vec::new(),
    );
    // 损坏/无关/非法 action 的规则记录不参与图，也不 panic。
    fx.store
        .with_conn(|conn| {
            for (a, b, doc) in [
                ("V1|KCTR", "V1|ZZZ", "{not json"),
                (
                    "V1|KCTR",
                    "V1|BBB",
                    r#"{"from":{"volume":"V1","key":"KCTR"},"to":{"volume":"V1","key":"BBB"},"action":"bogus","reason":"x"}"#,
                ),
                (
                    "V1|KCTR",
                    "V1|DDD",
                    r#"{"from":{"volume":"V1","key":"AAA"},"to":{"volume":"V1","key":"DDD"},"action":"manual","reason":"无关"}"#,
                ),
                ("V1|KCTR", "V1|EEE", "{}"),
            ] {
                conn.execute(
                    "INSERT INTO link_choices(a,b,doc) VALUES(?1,?2,?3)",
                    params![a, b, doc],
                )?;
            }
            Ok(())
        })
        .expect("写入损坏的合成规则");

    let graph = read_graph(&fx, "V1", "KCTR", &center_path);
    assert_eq!(graph.sources, 0, "center.txt 不是受支持的引用文档");
    assert_eq!(graph.skipped, 0);
    assert_eq!(graph.missing, 0, "人工目标缺失不计入正向引用 missing");
    assert!(graph.unmatched.is_empty());
    assert_eq!(
        graph.items.len(),
        2,
        "两条有效规则可见，损坏/无关规则忽略：{:?}",
        graph.items
    );

    let gone_hit = graph
        .items
        .iter()
        .find(|h| h.node.key == "KGONE")
        .expect("缺失节点仍在");
    assert_eq!(gone_hit.action, "manual");
    assert!(gone_hit.missing, "目标不在索引 → hit.missing");
    let gone_node = &gone_hit.node;
    assert_eq!(gone_node.volume, "V1");
    assert_eq!(gone_node.path, gone_path, "保留上次路径");
    assert_eq!(gone_node.name, "gone.bin");
    assert!(!gone_node.folder);
    assert_eq!(gone_node.kind, "BIN");
    assert_eq!(gone_node.bytes, 0);
    assert!(gone_node.online, "卷在线但条目缺失");
    assert!(gone_node.missing);
    assert_eq!(gone_hit.reason, "曾经存在");
    assert_eq!(gone_hit.relation_type, "人工关联");
    assert_eq!(gone_hit.source, "本机人工记录");
    assert!(!gone_hit.uncertain && !gone_hit.incoming);

    let off_hit = graph
        .items
        .iter()
        .find(|h| h.node.key == "KOFF")
        .expect("离线节点仍在");
    assert_eq!(off_hit.action, "confirm");
    assert!(off_hit.missing);
    let off_node = &off_hit.node;
    assert_eq!(off_node.volume, "V2");
    assert_eq!(off_node.path, off_path);
    assert_eq!(off_node.name, "off.dat");
    assert_eq!(off_node.kind, "DAT");
    assert_eq!(off_node.bytes, 0);
    assert!(!off_node.online, "卷离线");
    assert!(off_node.missing);
    assert_eq!(off_hit.reason, "离线保留");
    assert_eq!(off_hit.relation_type, "人工关联");
    // 缺失节点都在后；同为缺失时同卷优先（gone 在 V1，off 在 V2）。
    assert_eq!(graph.items[0].node.key, "KGONE");
    assert_eq!(graph.items[1].node.key, "KOFF");
}

#[test]
fn set_relation_link_validates_inputs_and_rolls_back_on_write_failure() {
    let fx = Fixture::new("rel-set");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let proj_dir = fx.dir.child("Proj");
    let a_path = fx.dir.child("Proj\\a.txt");
    let b_path = fx.dir.child("Proj\\b.txt");
    let c_path = fx.dir.child("Proj\\c.txt");
    let rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        folder_row(3, 2, 2, &proj_dir, "Proj", "KPROJ"),
        file_row(4, 3, 3, "a.txt", "KA", 1),
        file_row(5, 3, 3, "b.txt", "KB", 2),
        file_row(6, 3, 3, "c.txt", "KC", 3),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    fx.save_snapshot(
        vec![volume("V1", &root, true, 1), volume("V2", "D:\\", false, 2)],
        Vec::new(),
    );
    let a_ref = relation_ref("V1", "KA", &a_path, false);
    let b_ref = relation_ref("V1", "KB", &b_path, false);
    let c_ref = relation_ref("V1", "KC", &c_path, false);

    let err =
        set_relation_link(&fx.store, &a_ref, &b_ref, "bogus", "x").expect_err("非法操作应拒绝");
    assert!(matches!(err, SpacelumeError::InvalidData(_)), "{err}");
    assert!(err.to_string().contains("不支持的关联操作"), "{err}");

    // 同一身份（volume+key 相同）或同一路径都算同一对象。
    let same_identity = relation_ref("V1", "KA", &b_path, false);
    let err = set_relation_link(&fx.store, &a_ref, &same_identity, "manual", "x")
        .expect_err("同身份应拒绝");
    assert!(err.to_string().contains("请选择两个不同的对象。"), "{err}");
    let same_path = relation_ref("V1", "KX", &a_path, false);
    let err =
        set_relation_link(&fx.store, &a_ref, &same_path, "manual", "x").expect_err("同路径应拒绝");
    assert!(err.to_string().contains("请选择两个不同的对象。"), "{err}");

    for bad in [
        relation_ref("", "KB", &b_path, false),
        relation_ref("V1", " ", &b_path, false),
        relation_ref("V1", "KB", "relative\\b.txt", false),
    ] {
        let err =
            set_relation_link(&fx.store, &a_ref, &bad, "manual", "x").expect_err("非法对象应拒绝");
        assert!(
            err.to_string().contains("请选择两个不同且身份明确的对象。"),
            "{err}"
        );
    }

    // manual 依据必须非空（清理控制字符后）。
    for bad_reason in ["   ", "\n\t", "\u{0007}\u{0001}", "\u{202e}\u{202d}"] {
        let err = set_relation_link(&fx.store, &a_ref, &b_ref, "manual", bad_reason)
            .expect_err("空依据应拒绝");
        assert!(matches!(err, SpacelumeError::InvalidData(_)), "{err}");
        assert!(err.to_string().contains("请填写关联依据。"), "{err}");
    }

    // 超长依据截断到 180 字符；控制字符被去除；保留中文标点。
    let long_reason = format!("开头，\n\t{}\u{0007}结尾。", "字".repeat(200));
    set_relation_link(&fx.store, &a_ref, &b_ref, "manual", &long_reason).expect("截断后写入");
    let g = read_graph(&fx, "V1", "KA", &a_path);
    let expected_reason = g
        .items
        .iter()
        .find(|h| h.node.key == "KB")
        .expect("人工命中")
        .reason
        .clone();
    assert_eq!(expected_reason.chars().count(), 180);
    assert!(!expected_reason.chars().any(char::is_control));
    assert!(
        expected_reason.starts_with("开头，字字"),
        "{expected_reason:?}"
    );
    assert!(
        g.items
            .iter()
            .find(|h| h.node.key == "KB")
            .is_some_and(|h| h.action == "manual")
    );

    // 对象路径与索引不符 / 离线卷对象 → 拒绝，且不改变既有规则。
    let stale = relation_ref("V1", "KC", &fx.dir.child("Proj\\missing.txt"), false);
    let err =
        set_relation_link(&fx.store, &a_ref, &stale, "manual", "替换").expect_err("路径不符应拒绝");
    assert!(
        err.to_string().contains("关联对象已变化，请刷新后重试。"),
        "{err}"
    );
    let offline = relation_ref("V2", "KOFF", "D:\\Gone\\x.bin", false);
    let err =
        set_relation_link(&fx.store, &a_ref, &offline, "manual", "x").expect_err("离线对象应拒绝");
    assert!(
        err.to_string().contains("关联对象已变化，请刷新后重试。"),
        "{err}"
    );
    let g_after = read_graph(&fx, "V1", "KA", &a_path);
    let kept = g_after
        .items
        .iter()
        .find(|h| h.node.key == "KB")
        .expect("原规则仍在");
    assert_eq!(kept.reason, expected_reason);
    assert_eq!(kept.action, "manual");

    // 真正触发写入失败（触发器 ABORT）→ 事务回滚，旧规则仍生效。
    fx.store
        .with_conn(|conn| {
            conn.execute_batch(
                "CREATE TRIGGER abort_link BEFORE INSERT ON link_choices BEGIN SELECT RAISE(ABORT, '测试写入失败'); END;",
            )?;
            Ok(())
        })
        .expect("创建失败触发器");
    let err = set_relation_link(&fx.store, &a_ref, &b_ref, "hide", "应失败")
        .expect_err("触发器应使写入失败");
    assert!(matches!(err, SpacelumeError::Sqlite(_)), "{err}");
    let g_rolled = read_graph(&fx, "V1", "KA", &a_path);
    let rolled = g_rolled
        .items
        .iter()
        .find(|h| h.node.key == "KB")
        .expect("回滚后原规则仍在");
    assert_eq!(rolled.action, "manual");
    assert_eq!(rolled.reason, expected_reason);
    fx.store
        .with_conn(|conn| {
            conn.execute_batch("DROP TRIGGER abort_link;")?;
            Ok(())
        })
        .expect("移除失败触发器");

    // confirm/hide 的空理由默认值。
    set_relation_link(&fx.store, &a_ref, &c_ref, "confirm", "").expect("confirm 默认理由");
    let g_confirm = read_graph(&fx, "V1", "KA", &a_path);
    let c_hit = g_confirm
        .items
        .iter()
        .find(|h| h.node.key == "KC")
        .expect("confirm 节点");
    assert_eq!(c_hit.action, "confirm");
    assert_eq!(c_hit.reason, "已核实关联。");
    assert_eq!(c_hit.relation_type, "人工关联");
    set_relation_link(&fx.store, &a_ref, &c_ref, "hide", "").expect("hide 默认理由");
    let g_hide = read_graph(&fx, "V1", "KA", &a_path);
    assert!(
        g_hide
            .hidden
            .iter()
            .any(|h| h.node.key == "KC" && h.action == "hide" && h.reason == "已由你排除。")
    );

    // reset 不核对当前索引：目标条目已删除也成功；不存在的规则也成功。
    fx.store
        .with_conn(|conn| {
            conn.execute("DELETE FROM entry WHERE g=1 AND n=6", [])?;
            Ok(())
        })
        .expect("删除 c 条目");
    set_relation_link(&fx.store, &a_ref, &c_ref, "reset", "").expect("reset 不核对当前索引");
    set_relation_link(&fx.store, &a_ref, &c_ref, "reset", "").expect("reset 无行成功");
    assert_eq!(rule_rows(&fx.store), 1, "仅剩 a→b 的人工规则");
}

#[test]
fn program_and_reference_evidence_merge_into_one_hit() {
    let fx = Fixture::new("rel-merge");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let main_dir = fx.dir.child("Main");
    let other_dir = fx.dir.child("Other");
    let content = r#"<Project><ItemGroup><Content Include="..\Main" /></ItemGroup></Project>"#;
    write_file(&fx.dir, "Other\\sub.csproj", content);
    let rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        folder_row(3, 2, 2, &main_dir, "Main", "KMAIN"),
        folder_row(4, 2, 2, &other_dir, "Other", "KOTHER"),
        file_row(5, 4, 3, "sub.csproj", "KSUB", len_of(content)),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    set_bill(&fx.store, 1, 5, 1);
    add_roll(&fx.store, 1, 3, 1000);
    add_roll(&fx.store, 1, 4, 500);
    let app = Installed {
        id: "app:merge".into(),
        name: "合并测试".into(),
        roots: vec![
            root_info(&main_dir, "V1", "游戏本体", "索引实测"),
            root_info(&other_dir, "V1", "资料", "待扫描"),
        ],
        ..Installed::default()
    };
    fx.save_snapshot(vec![volume("V1", &root, true, 1)], vec![app]);

    // 中心 Other 是同一应用的非主位置：程序归属为入边（主位置 → 中心）；
    // 直接子文档 sub.csproj 又引用主位置（出边）→ 同一节点合并为一条，类型取程序归属，方向保留先出现者。
    let graph = read_graph(&fx, "V1", "KOTHER", &other_dir);
    assert_eq!(graph.sources, 1);
    assert_eq!(graph.skipped, 0);
    assert_eq!(graph.missing, 0);
    assert!(!graph.limited);
    assert_eq!(graph.items.len(), 1, "{:?}", graph.items);
    let hit = &graph.items[0];
    assert_eq!(hit.node.key, "KMAIN");
    assert_eq!(hit.node.path, main_dir);
    assert!(hit.node.folder);
    assert_eq!(hit.node.bytes, 1000);
    assert_eq!(hit.relation_type, "程序归属", "程序归属优先保留");
    assert!(hit.incoming, "保留先出现的入边方向");
    assert_eq!(
        hit.reason,
        "同一应用“合并测试”的位置；MSBuild · Content.Include 记录了此引用"
    );
    assert_eq!(hit.source, main_dir, "来源保留先出现的程序归属依据");
    assert_eq!(hit.action, "automatic");
    assert!(!hit.uncertain && !hit.missing);
    assert!(hit.reason.chars().count() <= MAX_REASON_CHARS);
}

#[test]
fn items_and_hidden_sort_stably_and_missing_goes_last() {
    let fx = Fixture::new("rel-sort");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let center_dir = fx.dir.child("center");
    let refs_path = fx.dir.child("center\\refs.csproj");
    let alpha_path = fx.dir.child("alpha.dll");
    let zeta_path = fx.dir.child("zeta.dll");
    let gone_path = fx.dir.child("gone.dll");
    let old_path = fx.dir.child("old.dll");
    let beta_path = "D:\\x\\beta.dll";
    let refs_content = format!(
        "<Project><ItemGroup>\
<Reference Include=\"A\"><HintPath>{alpha_path}</HintPath></Reference>\
<Reference Include=\"Z\"><HintPath>{zeta_path}</HintPath></Reference>\
<Reference Include=\"B\"><HintPath>{beta_path}</HintPath></Reference>\
<Reference Include=\"G\"><HintPath>{gone_path}</HintPath></Reference>\
</ItemGroup></Project>"
    );
    write_file(&fx.dir, "center\\refs.csproj", &refs_content);
    let rows1 = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        folder_row(3, 2, 2, &center_dir, "center", "KCENTER"),
        file_row(4, 2, 2, "alpha.dll", "KALPHA", 1),
        file_row(5, 2, 2, "zeta.dll", "KZETA", 1),
        file_row(6, 3, 3, "refs.csproj", "KREFS", len_of(&refs_content)),
        file_row(7, 2, 2, "old.dll", "KOLD", 5),
    ];
    let rows2 = vec![
        folder_row(1, 0, 0, "D:\\", "D:\\", "ROOTD"),
        folder_row(2, 1, 1, "D:\\x", "x", "KX"),
        file_row(3, 2, 2, "beta.dll", "KBETA", 1),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows1);
    seed_volume(&fx.store, "V2", "D:\\", 2, &rows2);
    set_bill(&fx.store, 1, 6, 1);
    fx.save_snapshot(
        vec![volume("V1", &root, true, 1), volume("V2", "D:\\", true, 2)],
        Vec::new(),
    );

    let center = relation_ref("V1", "KCENTER", &center_dir, true);
    let zeta = relation_ref("V1", "KZETA", &zeta_path, false);
    let alpha = relation_ref("V1", "KALPHA", &alpha_path, false);
    let beta = relation_ref("V2", "KBETA", beta_path, false);
    let old = relation_ref("V1", "KOLD", &old_path, false);
    set_relation_link(&fx.store, &center, &zeta, "manual", "手工优先").expect("手工规则");
    set_relation_link(&fx.store, &center, &old, "manual", "旧记录").expect("人工指向旧目标");
    // 人工规则目标随后从索引移除：保留缺失节点，排序时位于可用节点之后。
    fx.store
        .with_conn(|conn| {
            conn.execute("DELETE FROM entry WHERE g=1 AND n=7", [])?;
            Ok(())
        })
        .expect("删除合成旧目标");

    let graph = read_graph(&fx, "V1", "KCENTER", &center_dir);
    assert_eq!(graph.sources, 1);
    assert_eq!(graph.skipped, 0);
    assert_eq!(graph.missing, 1);
    assert_eq!(graph.unmatched.len(), 1);
    assert!(
        graph.unmatched[0].contains("gone.dll"),
        "{:?}",
        graph.unmatched
    );
    assert!(!graph.limited);
    let keys: Vec<&str> = graph.items.iter().map(|h| h.node.key.as_str()).collect();
    assert_eq!(
        keys,
        vec!["KZETA", "KALPHA", "KBETA", "KOLD"],
        "顺序：手动优先 → 自动同卷 → 自动跨卷 → 缺失人工节点后置"
    );
    let zeta_hit = &graph.items[0];
    assert_eq!(zeta_hit.action, "manual");
    assert_eq!(zeta_hit.relation_type, "项目依赖");
    assert_eq!(
        zeta_hit.reason,
        "手工优先\n原始依据  MSBuild · HintPath 记录了此引用"
    );
    assert_eq!(zeta_hit.source, refs_path);
    assert!(!zeta_hit.incoming);
    assert_eq!(graph.items[1].action, "automatic");
    assert_eq!(graph.items[2].action, "automatic");
    assert_eq!(graph.items[2].node.volume, "V2");
    assert!(!graph.items[2].node.missing && !graph.items[2].uncertain);
    // 未定位的自动引用线索不生成节点，只计入 missing/unmatched。
    assert!(graph.items.iter().all(|h| h.node.key != "KGONE"));
    let old_hit = &graph.items[3];
    assert!(old_hit.missing);
    assert_eq!(old_hit.action, "manual");
    assert_eq!(old_hit.node.key, "KOLD");
    assert_eq!(old_hit.node.path, old_path);
    assert!(old_hit.node.missing);
    assert_eq!(old_hit.node.name, "old.dll");
    assert_eq!(old_hit.node.kind, "DLL");
    assert_eq!(old_hit.node.bytes, 0);
    assert!(old_hit.node.online, "卷在线但条目缺失");
    assert_eq!(old_hit.reason, "旧记录");

    // 隐藏自动命中：hidden 同样按缺失/待核实、同卷、路径稳定的顺序。
    set_relation_link(&fx.store, &center, &beta, "hide", "跨卷隐藏").expect("隐藏跨卷节点");
    set_relation_link(&fx.store, &center, &alpha, "hide", "").expect("隐藏同卷节点");
    let g2 = read_graph(&fx, "V1", "KCENTER", &center_dir);
    let visible: Vec<&str> = g2.items.iter().map(|h| h.node.key.as_str()).collect();
    assert_eq!(visible, vec!["KZETA", "KOLD"]);
    let hidden: Vec<&str> = g2.hidden.iter().map(|h| h.node.key.as_str()).collect();
    assert_eq!(hidden, vec!["KALPHA", "KBETA"], "hidden 同卷优先且稳定");
    let hidden_alpha = &g2.hidden[0];
    assert_eq!(hidden_alpha.action, "hide");
    assert_eq!(hidden_alpha.reason, "已由你排除。");
    assert_eq!(hidden_alpha.relation_type, "项目依赖");
    assert_eq!(hidden_alpha.source, refs_path);
    assert!(!hidden_alpha.missing && !hidden_alpha.uncertain);
    assert_eq!(g2.hidden[1].reason, "跨卷隐藏");
}

#[test]
fn unrelated_center_returns_empty_graph() {
    let fx = Fixture::new("rel-empty");
    let root = drive_root(&fx.dir);
    let temp_dir = fx.dir.norm.clone();
    let note_path = fx.dir.child("note.txt");
    let rows = vec![
        folder_row(1, 0, 0, &root, &root, "ROOT"),
        folder_row(2, 1, 1, &temp_dir, paths::file_name(&temp_dir), "KTEMP"),
        file_row(3, 2, 2, "note.txt", "KNOTE", 12),
    ];
    seed_volume(&fx.store, "V1", &root, 1, &rows);
    fx.save_snapshot(vec![volume("V1", &root, true, 1)], Vec::new());

    let graph = read_graph(&fx, "V1", "KNOTE", &note_path);
    assert_eq!(graph.center.key, "KNOTE");
    assert_eq!(graph.center.kind, "TXT");
    assert_eq!(graph.center.bytes, 12);
    assert!(graph.items.is_empty());
    assert!(graph.hidden.is_empty());
    assert_eq!(graph.sources, 0);
    assert_eq!(graph.skipped, 0);
    assert!(!graph.limited);
    assert_eq!(graph.missing, 0);
    assert!(graph.unmatched.is_empty());
}
