//! 合集后端单元测试：全部使用合成临时目录与合成索引数据，不读取真实用户盘或真实数据库。

use super::*;
use crate::model::models::{Snapshot, Volume};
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

    fn save_snapshot(&self, volumes: Vec<Volume>) {
        let snapshot = Snapshot {
            volumes,
            saved: 1,
            ..Snapshot::default()
        };
        self.store
            .save_snapshot(&snapshot, &CancelToken::new())
            .expect("保存合成快照");
    }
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

fn file_row(
    id: i64,
    parent: i64,
    depth: i64,
    name: &str,
    key: &str,
    bytes: Option<i64>,
) -> EntryRow {
    EntryRow {
        id,
        parent,
        depth,
        name: name.to_owned(),
        key: key.to_owned(),
        bytes,
        logical: bytes,
        links: 1,
        ..EntryRow::default()
    }
}

fn seed_volume_index(store: &Store, vol: &str, root: &str, generation: i64, rows: &[EntryRow]) {
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO scan(g, vol, root, full) VALUES(?1, ?2, ?3, 1)",
                params![generation, vol, root],
            )?;
            conn.execute(
                "INSERT INTO head(vol, g) VALUES(?1, ?2)",
                params![vol, generation],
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

fn add_decision(store: &Store, generation: i64, kind: &str, bill: i64) {
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO decision(t, g, kind, owner, title, role, why, related, origin) \
                 VALUES(?1, ?2, ?3, 'owner', 'title', 'role', 'why', 'related', 'origin')",
                params![bill, generation, kind],
            )?;
            Ok(())
        })
        .expect("写入归属决策");
}

fn add_roll(store: &Store, generation: i64, entry: i64, t: i64, bytes: i64) {
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO roll(g, n, t, bytes, logical, files) VALUES(?1, ?2, ?3, ?4, ?4, 1)",
                params![generation, entry, t, bytes],
            )?;
            Ok(())
        })
        .expect("写入目录汇总行");
}

fn candidate(volume: &str, key: &str, path: &str, folder: bool) -> CollectionCandidate {
    CollectionCandidate {
        volume: volume.to_owned(),
        key: key.to_owned(),
        path: path.to_owned(),
        name: paths::file_name(path).to_owned(),
        folder,
        kind: String::new(),
        bytes: 0,
    }
}

type RawMember<'a> = (&'a str, &'a str, &'a str, bool, &'a str, i64);

fn insert_member_raw(store: &Store, shelf: &str, member: RawMember<'_>) {
    let (volume, key, path, folder, kind, added) = member;
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO members(shelf, vol, entity, path, folder, kind, added) \
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![shelf, volume, key, path, i64::from(folder), kind, added],
            )?;
            Ok(())
        })
        .expect("直接写入合成成员");
}

fn listed_names(reader: &ReadStore) -> Vec<String> {
    list_collections(reader)
        .expect("列出合集")
        .into_iter()
        .map(|item| item.name)
        .collect()
}

#[test]
fn name_validation_create_rename_duplicate_and_list_order() {
    let fx = Fixture::new("coll-names");
    let err = create_collection(&fx.store, "   ").expect_err("空名称应拒绝");
    assert!(matches!(err, SpacelumeError::InvalidData(_)));
    assert!(err.to_string().contains("请输入合集名称。"), "{err}");

    let long = "字".repeat(81);
    let err = create_collection(&fx.store, &long).expect_err("超长名称应拒绝");
    assert!(matches!(err, SpacelumeError::InvalidData(_)));
    assert!(
        err.to_string().contains("合集名称需为 1 至 80 个字符。"),
        "{err}"
    );

    let err = create_collection(&fx.store, "换\n行").expect_err("控制字符应拒绝");
    assert!(matches!(err, SpacelumeError::InvalidData(_)));
    assert!(
        err.to_string().contains("合集名称需为 1 至 80 个字符。"),
        "{err}"
    );

    let first = create_collection(&fx.store, "  我的合集  ").expect("创建中文名合集");
    assert_eq!(first.name, "我的合集", "名称应去除首尾空白");
    assert_eq!(first.count, 0);
    assert_eq!(first.volumes, 0);
    assert!(!first.id.is_empty());

    let eighty = "a".repeat(80);
    let boundary = create_collection(&fx.store, &eighty).expect("80 字符名称可以创建");
    assert_eq!(boundary.name.chars().count(), 80);

    let latin = create_collection(&fx.store, "My Collection").expect("创建英文名合集");
    assert_eq!(latin.name, "My Collection");

    let err = create_collection(&fx.store, "my collection").expect_err("大小写不同也算重名");
    assert!(matches!(err, SpacelumeError::InvalidData(_)));
    assert!(
        err.to_string().contains("已有同名合集，请换一个名称。"),
        "{err}"
    );

    assert_eq!(
        listed_names(&fx.reader()),
        vec![latin.name.clone(), eighty.clone(), first.name.clone()],
        "列表按修改时间倒序"
    );

    let renamed = rename_collection(&fx.store, &first.id, "  书签  ").expect("重命名合集");
    assert_eq!(renamed.id, first.id);
    assert_eq!(renamed.name, "书签");
    assert_eq!(renamed.count, 0);
    assert_eq!(renamed.volumes, 0);
    assert_eq!(
        listed_names(&fx.reader()),
        vec![renamed.name.clone(), latin.name.clone(), eighty.clone()]
    );

    let self_renamed = rename_collection(&fx.store, &latin.id, "  My Collection  ")
        .expect("同名（仅大小写或空白差异）重命名自己应允许");
    assert_eq!(self_renamed.name, "My Collection");
    assert_eq!(
        listed_names(&fx.reader()),
        vec![latin.name.clone(), renamed.name.clone(), eighty.clone()]
    );

    let err = rename_collection(&fx.store, &latin.id, "书签").expect_err("重命名撞名应拒绝");
    assert!(matches!(err, SpacelumeError::InvalidData(_)));
    assert!(
        err.to_string().contains("已有同名合集，请换一个名称。"),
        "{err}"
    );

    let err = rename_collection(&fx.store, "missing-id", "新名字").expect_err("重命名不存在的合集");
    assert!(matches!(err, SpacelumeError::NotFound(_)));
    assert!(
        err.to_string().contains("找不到这个合集，请刷新。"),
        "{err}"
    );

    let err = rename_collection(&fx.store, &first.id, "   ").expect_err("重命名空名称应拒绝");
    assert!(matches!(err, SpacelumeError::InvalidData(_)));
    assert!(err.to_string().contains("请输入合集名称。"), "{err}");

    let err = get_collection(&fx.reader(), "missing-id").expect_err("读取不存在的合集");
    assert!(matches!(err, SpacelumeError::NotFound(_)));
    assert!(
        err.to_string().contains("找不到这个合集，请刷新。"),
        "{err}"
    );
}

#[test]
fn dissolve_cascades_members_and_is_idempotent() {
    let fx = Fixture::new("coll-dissolve");
    fx.save_snapshot(vec![volume("VOL-A", "C:\\", true, 1)]);
    seed_volume_index(
        &fx.store,
        "VOL-A",
        "C:\\",
        1,
        &[
            folder_row(1, 0, 0, "C:\\", "C:", "root-a"),
            file_row(2, 1, 1, "keep.txt", "k-keep", Some(10)),
        ],
    );
    let keep = create_collection(&fx.store, "保留合集").expect("创建保留合集");
    let gone = create_collection(&fx.store, "解散合集").expect("创建待解散合集");
    let items = vec![candidate("VOL-A", "k-keep", "C:\\keep.txt", false)];
    assert_eq!(
        add_collection_members(&fx.store, &keep.id, &items).expect("向保留合集加成员"),
        1
    );
    assert_eq!(
        add_collection_members(&fx.store, &gone.id, &items).expect("向待解散合集加成员"),
        1
    );

    dissolve_collection(&fx.store, &gone.id).expect("解散合集");
    let err = get_collection(&fx.reader(), &gone.id).expect_err("解散后读取应 NotFound");
    assert!(matches!(err, SpacelumeError::NotFound(_)));
    assert!(
        err.to_string().contains("找不到这个合集，请刷新。"),
        "{err}"
    );

    let (collections_left, gone_members, keep_members, entries_left) = fx
        .store
        .with_conn(|conn| {
            let collections: i64 = conn.query_row(
                "SELECT count(*) FROM collections WHERE id=?1",
                params![gone.id],
                |r| r.get(0),
            )?;
            let gone_members: i64 = conn.query_row(
                "SELECT count(*) FROM members WHERE shelf=?1",
                params![gone.id],
                |r| r.get(0),
            )?;
            let keep_members: i64 = conn.query_row(
                "SELECT count(*) FROM members WHERE shelf=?1",
                params![keep.id],
                |r| r.get(0),
            )?;
            let entries: i64 = conn.query_row("SELECT count(*) FROM entry", [], |r| r.get(0))?;
            Ok((collections, gone_members, keep_members, entries))
        })
        .expect("核对解散后的记录");
    assert_eq!(collections_left, 0);
    assert_eq!(gone_members, 0);
    assert_eq!(keep_members, 1, "其它合集的成员不受影响");
    assert_eq!(entries_left, 2, "索引表不受影响");

    dissolve_collection(&fx.store, &gone.id).expect("重复解散应幂等成功");
    assert_eq!(
        get_collection(&fx.reader(), &keep.id)
            .expect("保留合集详情")
            .count,
        1
    );
}

#[test]
fn add_members_verifies_path_and_skips_invalid_items() {
    let fx = Fixture::new("coll-add");
    fx.save_snapshot(vec![
        volume("VOL-A", "C:\\", true, 1),
        volume("VOL-B", "D:\\", false, 1),
    ]);
    seed_volume_index(
        &fx.store,
        "VOL-A",
        "C:\\",
        1,
        &[
            folder_row(1, 0, 0, "C:\\", "C:", "root-a"),
            folder_row(2, 1, 1, "C:\\Data", "Data", "k-data"),
            folder_row(3, 2, 2, "C:\\Data\\Docs", "Docs", "k-docs"),
            file_row(4, 3, 3, "report.txt", "k-report", Some(42)),
            folder_row(5, 2, 2, "C:\\Data\\Media", "Media", "k-media"),
            file_row(6, 2, 2, "other.bin", "k-other", Some(7)),
            file_row(7, 3, 3, "Note.md", "k-note", Some(9)),
        ],
    );
    set_bill(&fx.store, 1, 4, 101);
    add_decision(&fx.store, 1, "文档", 101);
    seed_volume_index(
        &fx.store,
        "VOL-B",
        "D:\\",
        2,
        &[
            folder_row(1, 0, 0, "D:\\", "D:", "root-b"),
            folder_row(2, 1, 1, "D:\\OfflineDir", "OfflineDir", "k-offline"),
        ],
    );

    let coll = create_collection(&fx.store, "合集A").expect("创建合集A");
    let other = create_collection(&fx.store, "合集B").expect("创建合集B");
    assert_eq!(
        listed_names(&fx.reader()),
        vec![other.name.clone(), coll.name.clone()],
        "新建的合集排在前面"
    );

    assert_eq!(
        add_collection_members(&fx.store, &coll.id, &[]).expect("空成员列表返回 0"),
        0
    );
    assert_eq!(
        listed_names(&fx.reader()),
        vec![other.name.clone(), coll.name.clone()],
        "空成员列表不更新修改时间"
    );

    let mut report = candidate("VOL-A", "k-report", "C:\\Data\\Docs\\report.txt", false);
    report.kind = "候选类型".to_owned();
    let mut note = candidate("VOL-A", "k-note", "c:\\data\\docs\\NOTE.MD", false);
    note.kind = "自定义类型".to_owned();
    let mut media = candidate("VOL-A", "k-media", "C:\\Data\\Media", true);
    media.kind = "目录类型".to_owned();
    let wrong_path = candidate("VOL-A", "k-other", "C:\\Data\\Wrong\\other.bin", false);
    let wrong_folder = candidate("VOL-A", "k-report", "C:\\Data\\Docs\\report.txt", true);
    let offline = candidate("VOL-B", "k-offline", "D:\\OfflineDir", true);
    let relative = candidate("VOL-A", "k-other", "relative\\other.bin", false);
    let empty_key = candidate("VOL-A", "", "C:\\Data\\other.bin", false);
    let empty_volume = candidate("", "k-other", "C:\\Data\\other.bin", false);
    let unknown_key = candidate("VOL-A", "k-unknown", "C:\\Data\\other.bin", false);
    let items = vec![
        report.clone(),
        report.clone(),
        note.clone(),
        media.clone(),
        wrong_path,
        wrong_folder,
        offline,
        relative,
        empty_key,
        empty_volume,
        unknown_key,
    ];
    assert_eq!(
        add_collection_members(&fx.store, &coll.id, &items).expect("添加成员"),
        3,
        "只写入核对通过且去重后的 3 项"
    );
    assert_eq!(
        listed_names(&fx.reader()),
        vec![coll.name.clone(), other.name.clone()],
        "添加成员后修改时间更新"
    );

    let third = create_collection(&fx.store, "合集C").expect("创建合集C");
    assert_eq!(
        add_collection_members(&fx.store, &coll.id, &items).expect("重复添加全部跳过"),
        0
    );
    assert_eq!(
        listed_names(&fx.reader()),
        vec![third.name.clone(), coll.name.clone(), other.name.clone()],
        "没有新增成员时不更新修改时间"
    );

    let err = add_collection_members(&fx.store, "missing-id", &[]).expect_err("合集不存在应先报错");
    assert!(matches!(err, SpacelumeError::NotFound(_)));
    assert!(
        err.to_string().contains("找不到这个合集，请刷新。"),
        "{err}"
    );
    assert!(add_collection_members(&fx.store, "missing-id", &items).is_err());

    let reader = fx.reader();
    let detail = get_collection(&reader, &coll.id).expect("读取合集详情");
    assert_eq!(detail.name, "合集A");
    assert_eq!(detail.count, 3);
    assert_eq!(detail.volumes, 1);
    let keys: Vec<&str> = detail.members.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(keys, vec!["k-media", "k-note", "k-report"]);

    let media_member = detail
        .members
        .iter()
        .find(|m| m.key == "k-media")
        .expect("应有目录成员");
    assert_eq!(media_member.volume, "VOL-A");
    assert_eq!(media_member.path, "C:\\Data\\Media");
    assert_eq!(media_member.name, "Media");
    assert!(media_member.folder);
    assert_eq!(media_member.kind, "目录类型");
    assert_eq!(media_member.bytes, 0);
    assert_eq!(media_member.state, "present");
    assert_eq!(media_member.state_label, "");
    assert!(media_member.ready);

    let note_member = detail
        .members
        .iter()
        .find(|m| m.key == "k-note")
        .expect("应有文件成员 Note.md");
    assert_eq!(note_member.path, "C:\\Data\\Docs\\Note.md");
    assert_eq!(note_member.name, "Note.md");
    assert!(!note_member.folder);
    assert_eq!(note_member.kind, "自定义类型");
    assert_eq!(note_member.bytes, 9);

    let report_member = detail
        .members
        .iter()
        .find(|m| m.key == "k-report")
        .expect("应有文件成员 report.txt");
    assert_eq!(report_member.path, "C:\\Data\\Docs\\report.txt");
    assert_eq!(report_member.kind, "文档");
    assert_eq!(report_member.bytes, 42);

    let listed = list_collections(&reader).expect("列出合集摘要");
    let summary = listed
        .iter()
        .find(|item| item.id == coll.id)
        .expect("摘要应包含合集A");
    assert_eq!(summary.count, detail.count);
    assert_eq!(summary.volumes, detail.volumes);
}

#[test]
fn detail_resolution_states_bytes_and_ordering() {
    let fx = Fixture::new("coll-detail");
    fx.save_snapshot(vec![
        volume("VOL-P", "C:\\", true, 1),
        volume("VOL-M", "D:\\", true, 1),
        volume("VOL-O", "E:\\", false, 1),
        volume("VOL-U", "F:\\", true, 0),
        volume("VOL-H", "G:\\", true, 1),
    ]);
    seed_volume_index(
        &fx.store,
        "VOL-P",
        "C:\\",
        1,
        &[
            folder_row(1, 0, 0, "C:\\", "C:", "root-p"),
            folder_row(2, 1, 1, "C:\\Pack", "Pack", "k-pack"),
            file_row(3, 2, 2, "app.bin", "k-app", Some(111)),
            file_row(4, 2, 2, "null.bin", "k-null", None),
            file_row(5, 2, 2, "neg.bin", "k-neg", Some(-5)),
            folder_row(6, 2, 2, "C:\\Pack\\EmptyDir", "EmptyDir", "k-emptydir"),
            file_row(7, 2, 2, "second.bin", "k-file2", Some(1)),
        ],
    );
    set_bill(&fx.store, 1, 3, 201);
    add_decision(&fx.store, 1, "应用", 201);
    add_roll(&fx.store, 1, 2, 201, 500);
    add_roll(&fx.store, 1, 2, 202, 250);
    seed_volume_index(
        &fx.store,
        "VOL-M",
        "D:\\",
        2,
        &[
            folder_row(1, 0, 0, "D:\\", "D:", "root-m"),
            file_row(2, 1, 1, "moved.txt", "k-moved", Some(321)),
        ],
    );

    let coll = create_collection(&fx.store, "状态合集").expect("创建状态合集");
    let rows: [(&str, &str, &str, bool, &str, i64); 11] = [
        ("VOL-P", "k-pack", "C:\\Pack", true, "自定义分类", 110),
        (
            "VOL-P",
            "k-app",
            "C:\\Pack\\app.bin",
            false,
            "保存类型",
            100,
        ),
        (
            "VOL-M",
            "k-moved",
            "D:\\Old\\moved.txt",
            false,
            "保存文档",
            90,
        ),
        (
            "VOL-O",
            "k-off",
            "E:\\Offline\\gone.txt",
            false,
            "保存类型",
            80,
        ),
        (
            "VOL-U",
            "k-wait",
            "F:\\Pending\\wait.bin",
            false,
            "保存类型",
            80,
        ),
        (
            "VOL-H",
            "k-later",
            "G:\\Waiting\\later.bin",
            true,
            "保存类型",
            70,
        ),
        ("VOL-P", "k-gone", "C:\\Pack\\gone.dat", false, "归档", 60),
        (
            "VOL-P",
            "k-file2",
            "C:\\Pack\\second.bin",
            true,
            "错位目录",
            50,
        ),
        (
            "VOL-P",
            "k-emptydir",
            "C:\\Pack\\EmptyDir",
            true,
            "空目录",
            40,
        ),
        (
            "VOL-P",
            "k-null",
            "C:\\Pack\\null.bin",
            false,
            "保存类型",
            30,
        ),
        ("VOL-P", "k-neg", "C:\\Pack\\neg.bin", false, "保存类型", 20),
    ];
    for row in rows {
        insert_member_raw(&fx.store, &coll.id, row);
    }

    let reader = fx.reader();
    let detail = get_collection(&reader, &coll.id).expect("读取状态合集");
    assert_eq!(detail.id, coll.id);
    assert_eq!(detail.name, "状态合集");
    assert_eq!(detail.count, 11);
    assert_eq!(detail.volumes, 5);
    let keys: Vec<&str> = detail.members.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "k-pack",
            "k-app",
            "k-moved",
            "k-off",
            "k-wait",
            "k-later",
            "k-gone",
            "k-file2",
            "k-emptydir",
            "k-null",
            "k-neg"
        ],
        "成员按加入时间倒序、同时间按路径排序"
    );

    let member = |key: &str| {
        detail
            .members
            .iter()
            .find(|m| m.key == key)
            .expect("成员应存在")
    };

    let pack = member("k-pack");
    assert_eq!(pack.volume, "VOL-P");
    assert_eq!(pack.path, "C:\\Pack");
    assert_eq!(pack.name, "Pack");
    assert!(pack.folder);
    assert_eq!(pack.kind, "自定义分类");
    assert_eq!(pack.bytes, 750, "目录大小取 roll 汇总");
    assert_eq!(pack.state, "present");
    assert_eq!(pack.state_label, "");
    assert!(pack.ready);

    let app = member("k-app");
    assert_eq!(app.path, "C:\\Pack\\app.bin");
    assert_eq!(app.name, "app.bin");
    assert!(!app.folder);
    assert_eq!(app.kind, "应用");
    assert_eq!(app.bytes, 111);
    assert_eq!(app.state, "present");
    assert_eq!(app.state_label, "");
    assert!(app.ready);

    let moved = member("k-moved");
    assert_eq!(moved.volume, "VOL-M");
    assert_eq!(moved.path, "D:\\moved.txt");
    assert_eq!(moved.name, "moved.txt");
    assert_eq!(moved.kind, "保存文档");
    assert_eq!(moved.bytes, 321);
    assert_eq!(moved.state, "moved");
    assert_eq!(moved.state_label, "位置已更新");
    assert!(moved.ready);

    let offline = member("k-off");
    assert_eq!(offline.volume, "VOL-O");
    assert_eq!(offline.path, "E:\\Offline\\gone.txt");
    assert_eq!(offline.name, "gone.txt");
    assert_eq!(offline.kind, "保存类型");
    assert_eq!(offline.bytes, 0);
    assert_eq!(offline.state, "offline");
    assert_eq!(offline.state_label, "磁盘离线");
    assert!(!offline.ready);

    let waiting = member("k-wait");
    assert_eq!(waiting.volume, "VOL-U");
    assert_eq!(waiting.path, "F:\\Pending\\wait.bin");
    assert_eq!(waiting.name, "wait.bin");
    assert_eq!(waiting.bytes, 0);
    assert_eq!(waiting.state, "unindexed");
    assert_eq!(waiting.state_label, "等待核对磁盘");
    assert!(!waiting.ready);

    let no_head = member("k-later");
    assert_eq!(no_head.volume, "VOL-H");
    assert_eq!(no_head.path, "G:\\Waiting\\later.bin");
    assert_eq!(no_head.name, "later.bin");
    assert!(no_head.folder);
    assert_eq!(no_head.bytes, 0);
    assert_eq!(no_head.state, "unindexed");
    assert_eq!(no_head.state_label, "等待核对磁盘");
    assert!(!no_head.ready);

    let missing = member("k-gone");
    assert_eq!(missing.path, "C:\\Pack\\gone.dat");
    assert_eq!(missing.name, "gone.dat");
    assert_eq!(missing.kind, "归档");
    assert_eq!(missing.bytes, 0);
    assert_eq!(missing.state, "missing");
    assert_eq!(missing.state_label, "未找到原件");
    assert!(!missing.ready);

    let mismatched = member("k-file2");
    assert_eq!(mismatched.path, "C:\\Pack\\second.bin");
    assert_eq!(mismatched.name, "second.bin");
    assert!(mismatched.folder);
    assert_eq!(mismatched.kind, "错位目录");
    assert_eq!(mismatched.bytes, 0);
    assert_eq!(
        mismatched.state, "missing",
        "保存为目录但索引里是文件不能算找到"
    );
    assert_eq!(mismatched.state_label, "未找到原件");
    assert!(!mismatched.ready);

    let empty_dir = member("k-emptydir");
    assert_eq!(empty_dir.path, "C:\\Pack\\EmptyDir");
    assert_eq!(empty_dir.name, "EmptyDir");
    assert!(empty_dir.folder);
    assert_eq!(empty_dir.kind, "空目录");
    assert_eq!(empty_dir.bytes, 0, "无 roll 记录的目录大小为 0");
    assert_eq!(empty_dir.state, "present");
    assert!(empty_dir.ready);

    let null_bytes = member("k-null");
    assert_eq!(null_bytes.bytes, 0, "NULL 字节数按 0 返回");
    assert_eq!(null_bytes.kind, "保存类型");
    assert_eq!(null_bytes.state, "present");
    assert!(null_bytes.ready);

    let negative_bytes = member("k-neg");
    assert_eq!(negative_bytes.bytes, 0, "负字节数按 0 返回");
    assert_eq!(negative_bytes.state, "present");
    assert!(negative_bytes.ready);

    let listed = list_collections(&reader).expect("列出合集摘要");
    let summary = listed
        .iter()
        .find(|item| item.id == coll.id)
        .expect("摘要应包含状态合集");
    assert_eq!(summary.count, 11);
    assert_eq!(summary.volumes, 5);
}

#[test]
fn hard_link_rows_prefer_saved_path_then_first_row() {
    let fx = Fixture::new("coll-hardlink");
    fx.save_snapshot(vec![volume("VOL-HL", "C:\\", true, 1)]);
    seed_volume_index(
        &fx.store,
        "VOL-HL",
        "C:\\",
        1,
        &[
            folder_row(1, 0, 0, "C:\\", "C:", "root-hl"),
            folder_row(2, 1, 1, "C:\\Links", "Links", "k-links"),
            file_row(3, 2, 2, "LinkA.txt", "k-link", Some(50)),
            file_row(4, 2, 2, "LinkB.txt", "k-link", Some(50)),
        ],
    );
    let prefer = create_collection(&fx.store, "优先保存路径").expect("创建优先合集");
    let fallback = create_collection(&fx.store, "回退首个路径").expect("创建回退合集");
    insert_member_raw(
        &fx.store,
        &prefer.id,
        (
            "VOL-HL",
            "k-link",
            "c:\\links\\linkb.TXT",
            false,
            "文档",
            10,
        ),
    );
    insert_member_raw(
        &fx.store,
        &fallback.id,
        (
            "VOL-HL",
            "k-link",
            "C:\\Links\\LinkZ.txt",
            false,
            "文档",
            10,
        ),
    );

    let reader = fx.reader();
    let preferred = get_collection(&reader, &prefer.id).expect("读取优先合集");
    let first = preferred.members.first().expect("应有一个成员");
    assert_eq!(first.state, "present", "保存路径（忽略大小写）命中第二行");
    assert_eq!(first.state_label, "");
    assert!(first.ready);
    assert_eq!(first.path, "C:\\Links\\LinkB.txt");
    assert_eq!(first.name, "LinkB.txt");
    assert_eq!(first.kind, "文档");
    assert_eq!(first.bytes, 50);

    let fell_back = get_collection(&reader, &fallback.id).expect("读取回退合集");
    let second = fell_back.members.first().expect("应有一个成员");
    assert_eq!(second.state, "moved", "没有路径匹配时取首行");
    assert_eq!(second.state_label, "位置已更新");
    assert!(second.ready);
    assert_eq!(second.path, "C:\\Links\\LinkA.txt");
    assert_eq!(second.name, "LinkA.txt");
    assert_eq!(second.bytes, 50);
}

#[test]
fn remove_member_updates_count_and_modified() {
    let fx = Fixture::new("coll-remove");
    fx.save_snapshot(vec![volume("VOL-A", "C:\\", true, 1)]);
    seed_volume_index(
        &fx.store,
        "VOL-A",
        "C:\\",
        1,
        &[
            folder_row(1, 0, 0, "C:\\", "C:", "root-a"),
            file_row(2, 1, 1, "a.txt", "k-a", Some(1)),
            file_row(3, 1, 1, "b.txt", "k-b", Some(2)),
        ],
    );
    let first = create_collection(&fx.store, "合集一").expect("创建合集一");
    let items = vec![
        candidate("VOL-A", "k-a", "C:\\a.txt", false),
        candidate("VOL-A", "k-b", "C:\\b.txt", false),
    ];
    assert_eq!(
        add_collection_members(&fx.store, &first.id, &items).expect("添加两个成员"),
        2
    );
    let second = create_collection(&fx.store, "合集二").expect("创建合集二");
    assert_eq!(
        listed_names(&fx.reader()),
        vec![second.name.clone(), first.name.clone()]
    );

    assert!(remove_collection_member(&fx.store, &first.id, "VOL-A", "k-a").expect("移除成员 k-a"));
    let reader = fx.reader();
    let detail = get_collection(&reader, &first.id).expect("移除后读取详情");
    assert_eq!(detail.count, 1);
    assert_eq!(detail.volumes, 1);
    let keys: Vec<&str> = detail.members.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(keys, vec!["k-b"]);
    assert_eq!(
        listed_names(&fx.reader()),
        vec![first.name.clone(), second.name.clone()],
        "移除成员后修改时间更新"
    );

    let third = create_collection(&fx.store, "合集三").expect("创建合集三");
    assert_eq!(
        listed_names(&fx.reader()),
        vec![third.name.clone(), first.name.clone(), second.name.clone()]
    );
    assert!(
        !remove_collection_member(&fx.store, &first.id, "VOL-A", "k-a")
            .expect("再次移除同一成员返回 false")
    );
    assert!(
        !remove_collection_member(&fx.store, &first.id, "VOL-OTHER", "k-b")
            .expect("移除不存在的卷成员返回 false")
    );
    assert_eq!(
        listed_names(&fx.reader()),
        vec![third.name.clone(), first.name.clone(), second.name.clone()],
        "没有实际删除时不更新修改时间"
    );
    let err = remove_collection_member(&fx.store, "missing-id", "VOL-A", "k-b")
        .expect_err("不存在的合集应返回 NotFound");
    assert!(matches!(err, SpacelumeError::NotFound(_)));
    assert!(
        err.to_string().contains("找不到这个合集，请刷新。"),
        "{err}"
    );
    assert_eq!(
        get_collection(&fx.reader(), &first.id)
            .expect("最终详情")
            .count,
        1
    );
}

#[test]
fn candidate_search_filters_visibility_and_matches_names_and_paths() {
    let fx = Fixture::new("coll-search");
    fx.save_snapshot(vec![
        volume("VOL-A", "C:\\", true, 1),
        volume("VOL-B", "D:\\", true, 1),
        volume("VOL-OFF", "E:\\", false, 1),
        volume("VOL-U", "F:\\", true, 0),
        volume("VOL-E", "G:\\", true, 1),
    ]);
    seed_volume_index(
        &fx.store,
        "VOL-A",
        "C:\\",
        1,
        &[
            folder_row(1, 0, 0, "C:\\", "C:", "root-a"),
            folder_row(2, 1, 1, "C:\\Projects", "Projects", "k-proj"),
            folder_row(3, 1, 1, "C:\\SkipFolder", "SkipFolder", "k-skipdir"),
            folder_row(4, 1, 1, "C:\\NoKeyFolder", "NoKeyFolder", ""),
            folder_row(5, 2, 2, "C:\\Projects\\Alpha", "Alpha", "k-alpha"),
            file_row(6, 2, 2, "alpha-report.pdf", "k-report", Some(1200)),
            file_row(7, 2, 2, "uncharged.txt", "k-uncharged", Some(10)),
            file_row(8, 2, 2, "skipped.txt", "k-skipfile", Some(5)),
            file_row(9, 2, 2, "empty-key.txt", "", Some(4)),
            file_row(10, 2, 2, "50%off.txt", "k-percent", Some(7)),
            file_row(11, 2, 2, "a_b.txt", "k-under", Some(8)),
            file_row(12, 2, 2, "500off.txt", "k-decoy1", Some(9)),
            file_row(13, 2, 2, "axb.txt", "k-decoy2", Some(10)),
            file_row(14, 1, 1, "rootfile.log", "k-rootfile", Some(3)),
            file_row(15, 2, 2, "alpha-empty.bin", "k-alpha-empty", None),
            file_row(16, 1, 1, "AlphaReport-2.txt", "k-alpha-upper", Some(4)),
        ],
    );
    seed_volume_index(
        &fx.store,
        "VOL-B",
        "D:\\",
        2,
        &[
            folder_row(1, 0, 0, "D:\\", "D:", "root-b"),
            folder_row(2, 1, 1, "D:\\Beta", "Beta", "k-beta"),
            file_row(3, 2, 2, "alpha-cross.txt", "k-cross", Some(60)),
            file_row(4, 2, 2, "alpha-b.txt", "k-alpha-b", Some(70)),
        ],
    );
    // 跳过项与无身份条目：即使名称匹配也不能成为候选。
    fx.store
        .with_conn(|conn| {
            conn.execute(
                "UPDATE entry SET skip='没有访问权限' WHERE g=1 AND n IN (3, 8)",
                [],
            )?;
            Ok(())
        })
        .expect("标记跳过条目");
    for entry in [6, 8, 9, 10, 11, 12, 13, 14, 15, 16] {
        set_bill(&fx.store, 1, entry, 101);
    }
    add_decision(&fx.store, 1, "文档", 101);
    set_bill(&fx.store, 2, 3, 201);
    add_decision(&fx.store, 2, "其他", 201);
    set_bill(&fx.store, 2, 4, 202);
    // 离线卷、未索引卷与无 head 卷都放了匹配项，用来验证过滤。
    seed_volume_index(
        &fx.store,
        "VOL-OFF",
        "E:\\",
        3,
        &[
            folder_row(1, 0, 0, "E:\\", "E:", "root-off"),
            file_row(2, 1, 1, "alpha-offline.txt", "k-offline", Some(5)),
        ],
    );
    set_bill(&fx.store, 3, 2, 301);
    seed_volume_index(
        &fx.store,
        "VOL-U",
        "F:\\",
        4,
        &[
            folder_row(1, 0, 0, "F:\\", "F:", "root-u"),
            file_row(2, 1, 1, "alpha-unindexed.txt", "k-unindexed", Some(5)),
        ],
    );
    set_bill(&fx.store, 4, 2, 401);
    fx.store
        .with_conn(|conn| {
            insert_entry(conn, 5, &folder_row(1, 0, 0, "G:\\", "G:", "root-e"))?;
            insert_entry(
                conn,
                5,
                &file_row(2, 1, 1, "alpha-nohead.txt", "k-nohead", Some(5)),
            )?;
            conn.execute("UPDATE entry SET bill=501 WHERE g=5 AND n=2", [])?;
            Ok(())
        })
        .expect("写入无 head 卷的合成条目");

    let reader = fx.reader();
    assert!(
        search_collection_candidates(&reader, "   ", None)
            .expect("空白查询")
            .is_empty()
    );
    let long_query = "x".repeat(201);
    let err = search_collection_candidates(&reader, &long_query, None)
        .expect_err("超过 200 字符的查询应报错");
    assert!(matches!(err, SpacelumeError::InvalidData(_)));
    assert!(err.to_string().contains("搜索内容过长"), "{err}");
    assert!(
        search_collection_candidates(&reader, &"x".repeat(200), None)
            .expect("恰好 200 字符可以查询")
            .is_empty()
    );

    let alpha = search_collection_candidates(&reader, "alpha", None).expect("按名称搜索 alpha");
    let names: Vec<&str> = alpha.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "Alpha",
            "alpha-b.txt",
            "alpha-cross.txt",
            "alpha-empty.bin",
            "alpha-report.pdf",
            "AlphaReport-2.txt"
        ],
        "目录在前，其余按名称不区分大小写、行号排序"
    );
    for item in &alpha {
        assert!(
            item.volume == "VOL-A" || item.volume == "VOL-B",
            "只能来自在线且已索引的卷：{}",
            item.volume
        );
    }
    let alpha_folder = alpha.first().expect("应有目录候选");
    assert_eq!(alpha_folder.volume, "VOL-A");
    assert_eq!(alpha_folder.key, "k-alpha");
    assert_eq!(alpha_folder.path, "C:\\Projects\\Alpha");
    assert!(alpha_folder.folder);
    assert_eq!(alpha_folder.kind, "文件夹");
    assert_eq!(alpha_folder.bytes, 0);

    let cross = alpha
        .iter()
        .find(|c| c.key == "k-cross")
        .expect("应有跨卷文件候选 alpha-cross.txt");
    assert_eq!(cross.volume, "VOL-B");
    assert_eq!(cross.path, "D:\\Beta\\alpha-cross.txt");
    assert!(!cross.folder);
    assert_eq!(cross.kind, "其他");
    assert_eq!(cross.bytes, 60);

    let without_decision = alpha
        .iter()
        .find(|c| c.key == "k-alpha-b")
        .expect("应有未分类文件候选 alpha-b.txt");
    assert_eq!(without_decision.kind, "", "无归属决策的文件类型为空");
    assert_eq!(without_decision.bytes, 70);

    let report = alpha
        .iter()
        .find(|c| c.key == "k-report")
        .expect("应有 alpha-report.pdf");
    assert_eq!(report.volume, "VOL-A");
    assert_eq!(report.path, "C:\\Projects\\alpha-report.pdf");
    assert_eq!(report.kind, "文档");
    assert_eq!(report.bytes, 1200);

    let empty_bytes = search_collection_candidates(&reader, "alpha-empty", None)
        .expect("按名称搜索 alpha-empty.bin");
    assert_eq!(empty_bytes.len(), 1);
    assert_eq!(empty_bytes[0].bytes, 0, "字节数为空按 0 返回");
    assert_eq!(empty_bytes[0].kind, "文档");

    let projects =
        search_collection_candidates(&reader, "Projects", None).expect("按父目录路径搜索");
    let project_names: Vec<&str> = projects.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        project_names,
        vec![
            "Alpha",
            "Projects",
            "50%off.txt",
            "500off.txt",
            "a_b.txt",
            "alpha-empty.bin",
            "alpha-report.pdf",
            "axb.txt"
        ],
        "路径匹配目录与文件，排除跳过、未计费与无身份条目"
    );
    let projects_folder = projects
        .iter()
        .find(|c| c.key == "k-proj")
        .expect("应包含 Projects 目录本身");
    assert!(projects_folder.folder);
    assert_eq!(projects_folder.path, "C:\\Projects");

    let by_full_path =
        search_collection_candidates(&reader, "C:\\Projects\\alpha-report.pdf", None)
            .expect("按完整路径搜索");
    assert_eq!(by_full_path.len(), 1);
    assert_eq!(by_full_path[0].key, "k-report");

    let percent = search_collection_candidates(&reader, "50%o", None).expect("搜索字面量百分号");
    let percent_names: Vec<&str> = percent.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(percent_names, vec!["50%off.txt"], "百分号应按字面量匹配");

    let underscore = search_collection_candidates(&reader, "a_b", None).expect("搜索字面量下划线");
    let underscore_names: Vec<&str> = underscore.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(underscore_names, vec!["a_b.txt"], "下划线应按字面量匹配");

    let only_percent = search_collection_candidates(&reader, "%", None).expect("仅搜索百分号字符");
    assert_eq!(only_percent.len(), 1);
    assert_eq!(only_percent[0].key, "k-percent");

    for query in [
        "alpha-offline",
        "alpha-unindexed",
        "alpha-nohead",
        "uncharged",
        "skipped",
        "empty-key",
        "SkipFolder",
        "NoKeyFolder",
        "k-rootfile",
    ] {
        let result = search_collection_candidates(&reader, query, None).expect("过滤项搜索");
        assert!(result.is_empty(), "不应返回不可见条目：{query}");
    }
}

#[test]
fn candidate_search_limit_boundaries_and_default() {
    let fx = Fixture::new("coll-limit");
    fx.save_snapshot(vec![volume("VOL-B", "D:\\", true, 1)]);
    let mut rows = vec![
        folder_row(1, 0, 0, "D:\\", "D:", "root-b"),
        folder_row(2, 1, 1, "D:\\Bulk", "Bulk", "k-bulk"),
    ];
    for i in 1..=110i64 {
        rows.push(file_row(
            2 + i,
            2,
            2,
            &format!("bulk-{i:03}.txt"),
            &format!("k-bulk-{i:03}"),
            Some(i),
        ));
    }
    seed_volume_index(&fx.store, "VOL-B", "D:\\", 1, &rows);
    fx.store
        .with_conn(|conn| {
            conn.execute("UPDATE entry SET bill=1 WHERE g=1 AND folder=0", [])?;
            Ok(())
        })
        .expect("为批量文件设置计费索引");

    let reader = fx.reader();
    let default_page =
        search_collection_candidates(&reader, "bulk-", None).expect("默认 limit 搜索");
    assert_eq!(default_page.len(), 60, "默认返回 60 项");
    assert_eq!(
        default_page.first().map(|c| c.name.as_str()),
        Some("bulk-001.txt")
    );
    assert_eq!(
        default_page.last().map(|c| c.name.as_str()),
        Some("bulk-060.txt")
    );
    for (index, item) in default_page.iter().enumerate() {
        assert_eq!(item.name, format!("bulk-{:03}.txt", index + 1));
        assert_eq!(item.bytes, (index + 1) as u64);
    }

    let zero = search_collection_candidates(&reader, "bulk-", Some(0)).expect("limit=0 收敛为 1");
    assert_eq!(zero.len(), 1);
    assert_eq!(zero[0].name, "bulk-001.txt");

    let five = search_collection_candidates(&reader, "bulk-", Some(5)).expect("limit=5");
    assert_eq!(five.len(), 5);
    let five_names: Vec<&str> = five.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        five_names,
        vec![
            "bulk-001.txt",
            "bulk-002.txt",
            "bulk-003.txt",
            "bulk-004.txt",
            "bulk-005.txt"
        ]
    );

    let maxed = search_collection_candidates(&reader, "bulk-", Some(500)).expect("limit 上限 100");
    assert_eq!(maxed.len(), 100);
    assert_eq!(maxed.last().map(|c| c.name.as_str()), Some("bulk-100.txt"));

    let middle = search_collection_candidates(&reader, "bulk-", Some(37)).expect("limit=37");
    assert_eq!(middle.len(), 37);
}

#[test]
fn candidate_search_merges_volumes_in_folder_then_name_order() {
    let fx = Fixture::new("coll-merge");
    fx.save_snapshot(vec![
        volume("VOL-A", "C:\\", true, 1),
        volume("VOL-B", "D:\\", true, 1),
    ]);
    let a_rows = vec![
        folder_row(1, 0, 0, "C:\\", "C:", "root-a"),
        folder_row(2, 1, 1, "C:\\Shared", "Shared", "k-shared-a"),
        file_row(3, 2, 2, "a.txt", "k-a", Some(10)),
        file_row(4, 2, 2, "c.txt", "k-c", Some(30)),
        file_row(5, 2, 2, "e.txt", "k-e", Some(50)),
    ];
    seed_volume_index(&fx.store, "VOL-A", "C:\\", 1, &a_rows);
    let b_rows = vec![
        folder_row(1, 0, 0, "D:\\", "D:", "root-b"),
        folder_row(2, 1, 1, "D:\\Shared", "Shared", "k-shared-b"),
        file_row(3, 2, 2, "b.txt", "k-b", Some(20)),
        file_row(4, 2, 2, "d.txt", "k-d", Some(40)),
        file_row(5, 2, 2, "f.txt", "k-f", Some(60)),
    ];
    seed_volume_index(&fx.store, "VOL-B", "D:\\", 2, &b_rows);
    fx.store
        .with_conn(|conn| {
            conn.execute("UPDATE entry SET bill=1 WHERE folder=0", [])?;
            Ok(())
        })
        .expect("设置计费索引");

    let reader = fx.reader();
    let top_two =
        search_collection_candidates(&reader, "txt", Some(2)).expect("跨卷合并后截断为 2 项");
    let names: Vec<&str> = top_two.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["a.txt", "b.txt"]);
    let volumes: Vec<&str> = top_two.iter().map(|c| c.volume.as_str()).collect();
    assert_eq!(volumes, vec!["VOL-A", "VOL-B"]);
    assert_eq!(top_two[0].path, "C:\\Shared\\a.txt");
    assert_eq!(top_two[0].bytes, 10);
    assert_eq!(top_two[1].path, "D:\\Shared\\b.txt");
    assert_eq!(top_two[1].bytes, 20);

    let all = search_collection_candidates(&reader, "txt", Some(10)).expect("全部跨卷文件");
    let all_names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        all_names,
        vec!["a.txt", "b.txt", "c.txt", "d.txt", "e.txt", "f.txt"]
    );

    let shared = search_collection_candidates(&reader, "Shared", None).expect("目录优先排序");
    let shared_names: Vec<&str> = shared.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        shared_names,
        vec![
            "Shared", "Shared", "a.txt", "b.txt", "c.txt", "d.txt", "e.txt", "f.txt"
        ]
    );
    assert!(shared[0].folder && shared[1].folder);
    assert_eq!(shared[0].volume, "VOL-A");
    assert_eq!(shared[0].path, "C:\\Shared");
    assert_eq!(shared[0].kind, "文件夹");
    assert_eq!(shared[1].volume, "VOL-B");
    assert_eq!(shared[1].path, "D:\\Shared");
    assert!(shared[2..].iter().all(|c| !c.folder));
}

type CollectionDump = (String, String, String, i64, i64);
type MemberDump = (String, String, String, String, i64, String, i64);

fn dump_collections(store: &Store) -> Vec<CollectionDump> {
    store
        .with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, name, folded, created, modified FROM collections ORDER BY id",
            )?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ));
            }
            Ok(out)
        })
        .expect("导出合集表内容")
}

fn dump_members(store: &Store) -> Vec<MemberDump> {
    store
        .with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT shelf, vol, entity, path, folder, kind, added FROM members ORDER BY shelf, vol, entity",
            )?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ));
            }
            Ok(out)
        })
        .expect("导出成员表内容")
}

#[test]
fn read_only_apis_leave_database_unchanged() {
    let fx = Fixture::new("coll-readonly");
    fx.save_snapshot(vec![volume("VOL-A", "C:\\", true, 1)]);
    seed_volume_index(
        &fx.store,
        "VOL-A",
        "C:\\",
        1,
        &[
            folder_row(1, 0, 0, "C:\\", "C:", "root-a"),
            folder_row(2, 1, 1, "C:\\Docs", "Docs", "k-docs"),
            file_row(3, 2, 2, "doc.txt", "k-doc", Some(12)),
        ],
    );
    set_bill(&fx.store, 1, 3, 101);
    add_decision(&fx.store, 1, "文档", 101);
    let coll = create_collection(&fx.store, "只读合集").expect("创建合集");
    assert_eq!(
        add_collection_members(
            &fx.store,
            &coll.id,
            &[candidate("VOL-A", "k-doc", "C:\\Docs\\doc.txt", false)],
        )
        .expect("添加成员"),
        1
    );

    let collections_before = dump_collections(&fx.store);
    let members_before = dump_members(&fx.store);
    let snapshot_before = fx.store.get("snapshot", "").expect("读取快照文本");

    {
        let reader = fx.reader();
        assert_eq!(list_collections(&reader).expect("只读列出合集").len(), 1);
        let detail = get_collection(&reader, &coll.id).expect("只读读取合集详情");
        assert_eq!(detail.members.len(), 1);
        assert_eq!(detail.members[0].state, "present");
        let found = search_collection_candidates(&reader, "doc.txt", None).expect("只读搜索候选");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].key, "k-doc");
        assert!(
            search_collection_candidates(&reader, "只读不存在", None)
                .expect("只读搜索无结果")
                .is_empty()
        );
    }

    assert_eq!(
        dump_collections(&fx.store),
        collections_before,
        "合集表不应被读接口修改"
    );
    assert_eq!(
        dump_members(&fx.store),
        members_before,
        "成员表不应被读接口修改"
    );
    assert_eq!(
        fx.store.get("snapshot", "").expect("再次读取快照文本"),
        snapshot_before
    );
    assert_eq!(fx.store.integrity().expect("完整性检查"), "ok");
}

#[test]
fn read_only_apis_tolerate_legacy_database_without_collection_tables() {
    let fx = Fixture::new("coll-legacy");
    fx.store
        .with_conn(|conn| {
            conn.execute_batch("DROP TABLE members; DROP TABLE collections;")?;
            Ok(())
        })
        .expect("移除合集辅助表模拟旧库");
    let reader = fx.reader();
    assert_eq!(
        list_collections(&reader).expect("旧库列出合集应为空"),
        Vec::<CollectionSummary>::new()
    );
    let err = get_collection(&reader, "missing").expect_err("旧库读取单个合集应返回 NotFound");
    assert!(matches!(err, SpacelumeError::NotFound(_)));
    assert!(
        err.to_string().contains("找不到这个合集，请刷新。"),
        "{err}"
    );
    assert_eq!(
        search_collection_candidates(&reader, "abc", None).expect("旧库候选搜索仍可用"),
        Vec::<CollectionCandidate>::new()
    );
}
