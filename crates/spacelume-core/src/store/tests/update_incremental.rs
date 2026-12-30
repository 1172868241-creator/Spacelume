//! 增量 Update 核对与代际变化、主快照落后时从 publication 副本恢复与启动顺序、
//! 以及 StartupChanges 在真实临时目录树上的抽查。

use rusqlite::params;

use crate::model::index_pages::NavFrame;
use crate::model::models::{Preference, Snapshot, Volume};
use crate::model::paths;
use crate::test_support::TempDir;
use crate::win::CancelToken;
use crate::win::ntfs;

use super::common::*;
use crate::store::UpdateRequest;
use crate::store::db::{ReadStore, Store};
use crate::store::index_queries::{FileQuery, FileSort};
use crate::store::index_writes::{self, EntryRow};

// ---------------------------------------------------------------------------
// 增量 Update：reconcile + assign(all=false) + resolve_links + summarize + changes
// ---------------------------------------------------------------------------

#[test]
fn incremental_update_reconciles_and_compares() {
    let dir = TempDir::new("incremental");
    // 数据目录与扫描根分开（数据目录不在被测卷索引范围内 → footprint 为 None）
    let data_dir = dir.path().join("data");
    let scan_dir = dir.path().join("tree");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&scan_dir).unwrap();
    let root = paths::normalize(&scan_dir.to_string_lossy());
    let data = data_dir.to_string_lossy().into_owned();
    let store = Store::open(data_dir.join("spacelume.db")).expect("open");
    let disk = base_volume(&root);
    let mut tree = build_tree(&root, &disk, &data);
    let prefs = crate::model::ci::CiMap::new();
    let token = CancelToken::new();
    let source0 = Snapshot {
        volumes: vec![disk.clone()],
        ..Snapshot::default()
    };
    let first = {
        let mut req = UpdateRequest::new("C:", &prefs, &token);
        req.test_root = Some(&root);
        store.update(&source0, &mut tree, &req).expect("首次全量")
    };
    assert_eq!(first.volumes[0].measured, EXPECTED_V1_MEASURED);
    assert!(
        first.volumes[0].footprint.is_none(),
        "数据目录不在被测卷索引范围内时不统计自身占用"
    );
    assert_eq!(first.volumes[0].index_root, root);

    // 合成变化：Docs 下删除 report.pdf、新增 new-note.txt(300B)、link2.txt 属性时间更新为 20
    let docs = paths::combine(&root, "Docs");
    tree.set_children(
        5,
        vec![
            FakeChild::file(7, "link1.txt", "k-link", 800, 13, 2),
            FakeChild::file(8, "link2.txt", "k-link", 800, 20, 2),
            FakeChild::file(12, "new-note.txt", "k-new", 300, 30, 1),
            FakeChild::file(11, "écran.txt", "k-ecran", 100, 16, 1),
        ],
    );
    let changes_req = vec![docs.clone()];
    let mut req = UpdateRequest::new("C:", &prefs, &token);
    req.test_root = Some(&root);
    req.changed = &changes_req;
    let second = store.update(&first, &mut tree, &req).expect("增量更新");
    let v2 = &second.volumes[0];
    let expected_measured = EXPECTED_V1_MEASURED - 500 + 300;
    assert_eq!(v2.generation, 1);
    assert_eq!(v2.revision, 2, "同代修订 +1");
    assert_eq!(v2.measured, expected_measured);
    assert_eq!(v2.files, EXPECTED_V1_FILES, "删 1 增 1，硬链接仍只计一次");
    assert!(v2.sweep_time >= first.volumes[0].sweep_time);
    let kinds: Vec<(&str, i64, i64)> = v2
        .breakdown
        .iter()
        .map(|p| (p.kind.as_str(), p.bytes, p.files))
        .collect();
    assert_eq!(
        kinds,
        vec![("待确认", BIG, 1), ("待确认", 4000, 2), ("待确认", 1200, 3),],
        "breakdown={:?}",
        v2.breakdown
    );
    assert_eq!(v2.pending_bytes, expected_measured);
    assert_eq!(v2.shared, 0);
    let changes = v2.changes.as_ref().expect("changes");
    assert!(
        changes.comparable,
        "changed stats should be consistent: {changes:?}"
    );
    assert_eq!(changes.mode, "增量核对");
    assert_eq!((changes.from_generation, changes.from_revision), (1, 1));
    assert_eq!((changes.new_files, changes.new_bytes), (1, 300));
    assert_eq!((changes.gone_files, changes.gone_bytes), (1, 500));
    assert_eq!(
        changes.used_change,
        Some(0),
        "两代的整卷已用读数相同（合成卷总容量/剩余未变）"
    );
    assert_eq!(changes.reserved_change, None, "未提供容量保留量证据");
    // 既有快照与同代条目仍在（同代增量直接改路径表），确认报告行已删除、新行已计费
    store
        .with_conn(|conn| {
            let report: i64 = conn.query_row(
                "SELECT count(*) FROM entry WHERE g=1 AND k='k-report'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(report, 0);
            let new_row: (i64, i64, i64) = conn.query_row(
                "SELECT bytes,bill,folder FROM entry WHERE g=1 AND k='k-new'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            assert_eq!(new_row.0, 300);
            assert!(new_row.1 > 0);
            assert_eq!(new_row.2, 0);
            // 硬链接同步：先写入的 link1 与新写入的 link2 都以最新时间 20 为准，仍只有首个路径计费
            let mut stmt = conn.prepare(
                "SELECT n,name,bill,bytes,changed FROM entry WHERE g=1 AND k='k-link' ORDER BY n",
            )?;
            let rows: Vec<(i64, String, i64, i64, i64)> = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(rows.len(), 2, "{rows:?}");
            assert_eq!(rows[0].1, "link1.txt");
            assert!(rows[0].2 > 0);
            assert_eq!(rows[1].1, "link2.txt");
            assert_eq!(rows[1].2, 0);
            assert_eq!(rows[0].4, 20);
            assert_eq!(rows[1].4, 20);
            // 原代的 roll 已被重算
            let docs_roll: i64 = conn.query_row(
                "SELECT coalesce(sum(r.bytes),0) FROM roll r JOIN entry e ON e.g=r.g AND e.n=r.n WHERE r.g=1 AND e.dir=?1 COLLATE NOCASE AND e.folder=1",
                params![docs],
                |r| r.get(0),
            )?;
            assert_eq!(docs_roll, 1200);
            Ok(())
        })
        .expect("增量后结构核对");
    assert_eq!(store.read_snapshot().expect("增量快照"), second);
    // 只读连接看到新的汇总
    {
        let reader = ReadStore::open(data_dir.join("spacelume.db")).expect("只读打开");
        let snap = reader.read_snapshot().unwrap();
        assert_eq!(snap.volumes[0].measured, expected_measured);
        let totals = reader.category_totals(Some("C:")).unwrap();
        let total_bytes: i64 = totals.iter().map(|t| t.bytes).sum();
        assert_eq!(total_bytes, expected_measured);
        let docs_q = reader
            .charged_files(&FileQuery {
                root: Some(&docs),
                min_bytes: 0,
                sort: FileSort::Size,
                limit: 10,
                offset: 0,
                volumes: None,
            })
            .unwrap();
        // Docs 下计费文件：link1(800) + new-note(300) + Écran(100) = 1200，3 个
        assert_eq!(docs_q.total, 3);
        assert_eq!(docs_q.items.iter().map(|f| f.bytes).sum::<i64>(), 1200);
        let mut frame = NavFrame {
            size: 10,
            page: 0,
            mode: "search".into(),
            query: "new-note".into(),
            ..NavFrame::default()
        };
        let page = reader.search(&frame, &second, &prefs, &token).unwrap();
        assert!(page.items.iter().any(|r| r.name == "new-note.txt"));
        frame.query = "report".into();
        let gone = reader.search(&frame, &second, &prefs, &token).unwrap();
        assert!(!gone.items.iter().any(|r| r.name == "report.pdf"));
    }
    // 再次增量且无变化（相同 changed 路径但 DB 与磁盘一致：children 不变 → reconcile 无改动）
    let mut stable = tree
        .nodes
        .iter()
        .find(|n| n.id == 5)
        .unwrap()
        .children
        .clone();
    // 硬链接两个名字共享同一文件记录；增量 resolve_links 已把 link1 的属性同步为最新 changed=20。
    for child in &mut stable {
        if child.name == "link1.txt" {
            child.changed = 20;
        }
    }
    tree.set_children(5, stable);
    let req2 = {
        let mut r = UpdateRequest::new("C:", &prefs, &token);
        r.test_root = Some(&root);
        r.changed = &changes_req;
        r
    };
    let third = store.update(&second, &mut tree, &req2).expect("第三次增量");
    assert_eq!(third.volumes[0].revision, 3);
    assert_eq!(third.volumes[0].measured, expected_measured);
    let c3 = third.volumes[0].changes.as_ref().unwrap();
    assert!(c3.comparable, "{c3:?}");
    assert_eq!(
        (
            c3.new_files,
            c3.gone_files,
            c3.resized,
            c3.reassigned,
            c3.moved
        ),
        (0, 0, 0, 0, 0),
        "无真实变化：{c3:?}"
    );
}

// ---------------------------------------------------------------------------
// 恢复：主快照落后 → publication 副本；启动顺序；索引校正
// ---------------------------------------------------------------------------

#[test]
fn restore_uses_publication_copy_and_load_startup() {
    let dir = TempDir::new("restore");
    let root = root_of(&dir);
    let data = dir.path().to_string_lossy().into_owned();
    let store = Store::open(dir.db_path()).expect("open");
    let disk = base_volume(&root);
    let mut tree = build_tree(&root, &disk, &data);
    let token = CancelToken::new();
    let mut prefs = crate::model::ci::CiMap::new();
    let pref = Preference {
        id: "App.One".into(),
        tags: "工作".into(),
        ..Preference::default()
    };
    let mut pref = pref;
    store.save_preference(&mut pref).expect("保存偏好");
    prefs.insert("App.One", pref);
    let source = Snapshot {
        volumes: vec![disk.clone()],
        ..Snapshot::default()
    };
    let result = {
        let mut req = UpdateRequest::new("C:", &prefs, &token);
        req.test_root = Some(&root);
        store.update(&source, &mut tree, &req).expect("全量更新")
    };
    // 把主快照改成落后内容（rev=0, saved=0）
    let mut stale = result.clone();
    stale.volumes[0].revision = 0;
    stale.saved = 0;
    stale.apps.clear();
    store
        .save_snapshot_json(&crate::model::models::Info::json(&stale).unwrap(), &token)
        .expect("写入落后主快照");
    assert_eq!(store.read_snapshot().unwrap().saved, 0);

    let mut data = store.read_snapshot().unwrap();
    store.restore(&mut data);
    assert_eq!(
        data.saved, result.saved,
        "应使用与 head 同代同修订的 publication 副本"
    );
    assert_eq!(data.volumes[0].revision, 1);
    assert!(data.volumes[0].needs_check, "恢复后需要补充核对");
    assert_eq!(data.volumes[0].check_note, "需要补充核对");
    assert!(data.volumes[0].index_error.is_none());
    assert_eq!(data.volumes[0].change_count, 0);

    // Startup 全流程：读快照 → 恢复 → 读偏好 → unresolved_jobs=false
    let state = store.load_startup().expect("load_startup");
    assert_eq!(state.data.saved, result.saved);
    assert!(state.data.volumes[0].needs_check);
    assert_eq!(state.preferences.len(), 1);
    assert_eq!(
        state.preferences.get("app.one").map(|p| p.tags.as_str()),
        Some("工作")
    );
    assert!(!state.unresolved_jobs);

    // 主快照 generation 与索引 head 不一致时：按 scan 记录校正该卷并重算账目
    let mut older = result.clone();
    older.volumes[0].generation = 0;
    older.volumes[0].revision = 0;
    older.volumes[0].measured = 0;
    older.volumes[0].files = 0;
    older.volumes[0].breakdown.clear();
    store.save_snapshot(&older, &token).unwrap();
    // 清掉 publication 以免它先替换掉受测的“落后主快照”场景
    store
        .with_conn(|conn| {
            conn.execute("DELETE FROM publication", [])?;
            Ok(())
        })
        .unwrap();
    let mut corrected = store.read_snapshot().unwrap();
    assert_eq!(corrected.volumes[0].generation, 0);
    store.restore(&mut corrected);
    let cv = &corrected.volumes[0];
    assert_eq!(cv.generation, 1, "应被 scan 记录校正到 head 代");
    assert_eq!(cv.revision, 1);
    assert_eq!(cv.measured, EXPECTED_V1_MEASURED);
    assert_eq!(cv.files, EXPECTED_V1_FILES);
    assert!(cv.needs_check);
    assert!(cv.index_error.is_none());
    // 保存修正后的快照，后续只读也能看到完整数据
    store.save_snapshot(&corrected, &token).unwrap();
    let reader = ReadStore::open(dir.db_path()).unwrap();
    assert_eq!(
        reader.read_snapshot().unwrap().volumes[0].measured,
        EXPECTED_V1_MEASURED
    );
}

// ---------------------------------------------------------------------------
// spot_changes：真实临时目录树上的抽查
// ---------------------------------------------------------------------------

#[test]
fn spot_changes_detects_modified_directory_without_members() {
    let dir = TempDir::new("spot");
    // 数据目录与扫描根分开，否则抽查会把扫描根下的目录当作本程序数据目录跳过。
    let data_dir = dir.path().join("data");
    let scan_dir = dir.path().join("scan");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&scan_dir).unwrap();
    let root = paths::normalize(&scan_dir.to_string_lossy());
    let sub = paths::combine(&root, "sub");
    std::fs::create_dir_all(&sub).unwrap();
    let vol_info = ntfs::volume_at(&root).expect("合成目录所在卷");
    let root_tag = ntfs::fact(&root).unwrap().tag_key();
    let sub_tag = ntfs::fact(&sub).unwrap().tag_key();
    let root_changed = ntfs::fact(&root).unwrap().changed;
    let sub_changed = ntfs::fact(&sub).unwrap().changed;
    let disk = Volume {
        id: vol_info.id.clone(),
        root: paths::root_of(&root),
        label: "SYNTH".into(),
        format: "NTFS".into(),
        online: true,
        generation: 1,
        revision: 0,
        index_root: root.clone(),
        ..Volume::default()
    };
    let store = Store::open(data_dir.join("spacelume.db")).expect("open");
    store
        .with_conn(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            conn.execute(
                "INSERT INTO scan(g,vol,root,full,rev) VALUES(1,?1,?2,100,0)",
                params![disk.id, root],
            )?;
            conn.execute("INSERT INTO head(vol,g) VALUES(?1,1)", params![disk.id])?;
            for (id, parent, depth, path, key, changed) in [
                (
                    1i64,
                    0i64,
                    0i64,
                    root.as_str(),
                    root_tag.as_str(),
                    root_changed,
                ),
                (2, 1, 1, sub.as_str(), sub_tag.as_str(), sub_changed),
            ] {
                let row = EntryRow {
                    id,
                    parent,
                    depth,
                    name: paths::file_name(path).to_owned(),
                    key: key.to_owned(),
                    directory: Some(path.to_owned()),
                    changed,
                    links: 1,
                    flags: i64::from(ntfs::DIRECTORY_FLAG),
                    ..EntryRow::default()
                };
                index_writes::insert_entry(conn, 1, &row)?;
            }
            conn.execute_batch("COMMIT")?;
            Ok(())
        })
        .expect("seed spot rows");

    let token = CancelToken::new();
    // 无变化：空结果；游标被记录
    let none = store
        .spot_changes(&disk, &token, None)
        .expect("spot no change");
    assert!(none.is_empty(), "unexpected={none:?}");
    assert_eq!(
        store.get(&format!("auditCursor.{}", disk.id), "").unwrap(),
        "0"
    );
    assert!(
        !store
            .flag(&format!("auditCursor.{}.resume", disk.id), false)
            .unwrap()
    );

    // 让 sub 的 changed 变化：新建一个子文件（真实目录时间由文件系统更新）
    std::thread::sleep(std::time::Duration::from_millis(30));
    std::fs::write(sub.clone() + "\\new.txt", b"hello").unwrap();
    let now_changed = ntfs::fact(&sub).unwrap().changed;
    assert_ne!(now_changed, sub_changed, "创建文件后目录 changed 应更新");
    let changed = store
        .spot_changes(&disk, &token, None)
        .expect("spot changed");
    assert!(
        changed.iter().any(|p| paths::same(p, &sub)),
        "应报告 sub 目录变化：{changed:?}"
    );
    // 写入 dirty 待核对
    let dirty = store.pending_dirty(&disk.id).expect("dirty");
    assert!(
        dirty.iter().any(|p| paths::same(p, &sub)),
        "dirty={dirty:?}"
    );

    // 身份变化：把 DB 中 sub 的 key 改成另一个值 → 报告其父目录（root）
    store
        .with_conn(|conn| {
            conn.execute("UPDATE entry SET k='WRONG-KEY' WHERE g=1 AND n=2", [])?;
            Ok(())
        })
        .unwrap();
    let reparented = store
        .spot_changes(&disk, &token, None)
        .expect("spot identity");
    assert!(
        reparented.iter().any(|p| paths::same(p, &root)),
        "身份变化应报告父目录：{reparented:?}"
    );

    // 预算耗尽（elapsedMs 回调恒返回 1000）→ 直接停止，不报告
    let stop = store
        .spot_changes(&disk, &token, Some(&|| 1000))
        .expect("spot budget");
    assert!(stop.is_empty());

    // 非在线/代数 0 的卷直接返回空
    let offline = Volume {
        online: false,
        ..disk.clone()
    };
    assert!(
        store
            .spot_changes(&offline, &token, None)
            .unwrap()
            .is_empty()
    );
    let zero = Volume {
        generation: 0,
        ..disk.clone()
    };
    assert!(store.spot_changes(&zero, &token, None).unwrap().is_empty());
}
