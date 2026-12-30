//! meta / preferences、快照保存/回退、`package_root` 覆盖汇总、大文件策略与
//! `ReviewRule` 存储往返契约。

use rusqlite::params;

use crate::classify::ReviewRule;
use crate::model::models::{PackageCoverage, Preference, Snapshot};
use crate::model::paths;
use crate::test_support::TempDir;
use crate::win::CancelToken;
use crate::win::ntfs;

use super::common::*;
use crate::store::db::{ReadStore, Store};
use crate::store::index_writes::{self, EntryRow};
use crate::store::package_index;
use crate::store::{LargeItemPolicy, LargePage, decode_snapshot, valid_volume};

// ---------------------------------------------------------------------------
// meta / preferences / 快照
// ---------------------------------------------------------------------------

#[test]
fn meta_and_preferences_round_trip_and_damage_isolation() {
    let dir = TempDir::new("prefs");
    let store = Store::open(dir.db_path()).expect("open");
    store.set("a", "1").unwrap();
    assert_eq!(store.get("a", "fallback").unwrap(), "1");
    assert_eq!(store.get("missing", "fallback").unwrap(), "fallback");
    assert!(store.flag("absent", true).unwrap());
    assert!(!store.flag("absent", false).unwrap());
    store.toggle("serialScan", true).unwrap();
    assert!(store.flag("serialScan", false).unwrap());
    store.set("num", "not-a-number").unwrap();
    assert_eq!(store.number("num", 42).unwrap(), 42);
    store.set("num", "7").unwrap();
    assert_eq!(store.number("num", 42).unwrap(), 7);

    // 正常保存：tags 规整为「工作，应用」，folders 为空无需捕获锚点
    let mut p = Preference {
        id: "App.One".into(),
        tags: " 工作，应用;工作；  ".into(),
        keep: true,
        ..Preference::default()
    };
    store.save_preference(&mut p).expect("保存偏好");
    assert_eq!(p.tags, "工作，应用");
    let all = store.preferences().expect("读取偏好");
    assert_eq!(all.len(), 1);
    let back = all.get("app.one").expect("CI 读取");
    assert_eq!(back.tags, "工作，应用");
    assert!(back.keep);
    assert!(!store.preference_damaged("app.one").unwrap());
    assert!(!store.has_damaged_preferences());

    // 真实临时子目录锚点捕获（bind_added 路径）
    let sub = dir.path().join("anchor-target");
    std::fs::create_dir_all(&sub).unwrap();
    let sub_str = paths::normalize(&sub.to_string_lossy());
    let mut with_folder = Preference {
        id: "App.Two".into(),
        folders: vec![sub_str.clone()],
        ..Preference::default()
    };
    store.save_preference(&mut with_folder).expect("带目录偏好");
    assert_eq!(with_folder.anchors.len(), 1);
    assert_eq!(with_folder.anchors[0].path, sub_str);
    assert!(!with_folder.anchors[0].entity.is_empty());
    assert!(!with_folder.anchors[0].volume.is_empty());
    let back2 = store.preferences().unwrap();
    assert_eq!(back2.get("App.Two").map(|p| p.anchors.len()), Some(1));
    // 移除
    store.remove_preference("App.Two").expect("删除偏好");
    assert!(store.preferences().unwrap().get("App.Two").is_none());
    assert!(store.save_preference(&mut Preference::default()).is_err());
    assert!(store.remove_preference("   ").is_err());

    // 损坏记录 + 未知归属（NULL/二进制主键）隔离、不覆盖
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT OR REPLACE INTO preferences(app,doc) VALUES(?1,?2)",
                params!["bad.app", "{not valid json"],
            )?;
            conn.execute(
                "INSERT OR REPLACE INTO preferences(app,doc) VALUES(?1,?2)",
                params![
                    "mismatch.app",
                    crate::model::models::Info::json(&Preference {
                        id: "other".into(),
                        ..Preference::default()
                    })?
                ],
            )?;
            conn.execute("INSERT INTO preferences(app,doc) VALUES(NULL,'{}')", [])?;
            conn.execute(
                "INSERT INTO preferences(app,doc) VALUES(?1,?2)",
                params![123i64, "{}"],
            )?;
            Ok(())
        })
        .unwrap();
    let with_bad = store.preferences().expect("带损坏记录读取");
    let bad = with_bad.get("bad.app").expect("损坏记录占位");
    assert!(bad.excluded);
    assert_eq!(bad.id, "bad.app");
    assert!(store.preference_damaged("BAD.APP").unwrap());
    assert!(store.has_damaged_preferences());
    assert!(store.has_unknown_preference_owner());
    assert!(with_bad.get("mismatch.app").is_some_and(|p| p.excluded));
    // 损坏记录拒绝覆盖/删除
    let mut fix = Preference {
        id: "bad.app".into(),
        ..Preference::default()
    };
    let err = store.save_preference(&mut fix).unwrap_err();
    assert!(err.to_string().contains("偏好异常"), "{err}");
    assert!(store.remove_preference("bad.app").is_err());

    // 只读连接也能读偏好
    let reader = ReadStore::open(dir.db_path()).expect("只读打开");
    let ro_prefs = reader.preferences().expect("只读偏好");
    assert!(ro_prefs.get("bad.app").is_some_and(|p| p.excluded));
    assert_eq!(reader.get("a", "").unwrap(), "1");
    assert_eq!(reader.number("num", 0).unwrap(), 7);
}

#[test]
fn snapshot_save_previous_and_fallback_semantics() {
    let dir = TempDir::new("snap");
    let store = Store::open(dir.db_path()).expect("open");
    let token = CancelToken::new();
    let mk = |saved: i64| Snapshot {
        saved,
        warnings: vec!["原警告".into()],
        volumes: vec![base_volume("C:\\Synth")],
        ..Snapshot::default()
    };
    let first = mk(11);
    store.save_snapshot(&first, &token).expect("保存第一份");
    assert_eq!(store.read_snapshot().expect("读第一份"), first);
    let second = mk(22);
    store.save_snapshot(&second, &token).expect("保存第二份");
    assert_eq!(store.read_snapshot().expect("读第二份"), second);
    let doc1: String = store
        .with_conn(|conn| {
            Ok(
                conn.query_row("SELECT v FROM meta WHERE k='previousSnapshot'", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(decode_snapshot(&doc1).unwrap(), first);

    // 主快照损坏 → 回退 previousSnapshot 并插入警告
    store
        .with_conn(|conn| {
            conn.execute("UPDATE meta SET v='{broken' WHERE k='snapshot'", [])?;
            Ok(())
        })
        .unwrap();
    let restored = store.read_snapshot().expect("回退上一份");
    assert_eq!(restored.saved, 11);
    assert_eq!(
        restored.warnings.first().map(String::as_str),
        Some("本次快照不可读，已恢复上一份完整结果。建议重新扫描。")
    );
    assert_eq!(restored.warnings.len(), 2);
    // 回退后第一次保存不再用损坏的 snapshot 覆盖 previousSnapshot（fallbackSnapshot 标志）
    let third = mk(33);
    store.save_snapshot(&third, &token).expect("保存第三份");
    assert_eq!(store.read_snapshot().expect("读第三份"), third);
    let prev: String = store
        .with_conn(|conn| {
            Ok(
                conn.query_row("SELECT v FROM meta WHERE k='previousSnapshot'", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(decode_snapshot(&prev).unwrap().saved, 11);
    // 下一次正常保存才滚动 previous
    let fourth = mk(44);
    store.save_snapshot(&fourth, &token).expect("保存第四份");
    let prev2: String = store
        .with_conn(|conn| {
            Ok(
                conn.query_row("SELECT v FROM meta WHERE k='previousSnapshot'", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(decode_snapshot(&prev2).unwrap().saved, 33);

    // 主快照格式异常且没有可恢复副本 → 错误提示
    store
        .with_conn(|conn| {
            conn.execute("UPDATE meta SET v='{bad' WHERE k='snapshot'", [])?;
            conn.execute("DELETE FROM meta WHERE k='previousSnapshot'", [])?;
            Ok(())
        })
        .unwrap();
    let err = store.read_snapshot().unwrap_err();
    assert!(err.to_string().contains("本机快照格式异常"), "{err}");
    // 主快照为空白/NULL 但存在 previousSnapshot → 回退（raw 非文本走可恢复分支）
    store
        .with_conn(|conn| {
            conn.execute("UPDATE meta SET v='   ' WHERE k='snapshot'", [])?;
            conn.execute(
                "INSERT OR REPLACE INTO meta(k,v) VALUES('previousSnapshot',?1)",
                params![crate::model::models::Info::json(&mk(55))?],
            )?;
            Ok(())
        })
        .unwrap();
    let recovered = store.read_snapshot().expect("空白主快照回退");
    assert_eq!(recovered.saved, 55);
    assert!(
        recovered
            .warnings
            .first()
            .is_some_and(|w| w.contains("已恢复上一份"))
    );

    // 取消令牌：已取消时 SaveSnapshot 拒绝且不落库
    let cancelled = CancelToken::new();
    cancelled.cancel();
    assert!(store.save_snapshot(&mk(66), &cancelled).is_err());
    assert_eq!(store.read_snapshot().unwrap().saved, 55);

    // 解码校验（合法/损坏）由 snapshot_json 单测覆盖；这里再验证 decode_snapshot 入口与 valid_volume
    let mut bad = base_volume("C:\\Synth");
    bad.id.clear();
    assert!(!valid_volume(&bad));
    let mut ok = base_volume("C:\\Synth");
    ok.generation = 0;
    assert!(valid_volume(&ok));
    assert!(decode_snapshot("{").is_err());
}

// ---------------------------------------------------------------------------
// package_root / publication / LargeItems 策略与 SpaceEvidence 补充
// ---------------------------------------------------------------------------

#[test]
fn package_root_schema_and_coverage_totals() {
    let store = Store::open_in_memory().expect("内存库");
    store
        .with_conn(|conn| {
            // package_root 表与列存在
            let cols: Vec<String> = {
                let mut stmt =
                    conn.prepare("SELECT name FROM pragma_table_info('package_root') ORDER BY cid")?;
                let rows = stmt.query_map([], |r| r.get(0))?;
                let mut out = Vec::new();
                for row in rows {
                    out.push(row?);
                }
                out
            };
            assert_eq!(
                cols,
                vec!["g", "n", "family", "fullname", "title", "role", "attached"]
            );
            // 合成一个包目录行 + 包登记 + roll，验证 package_totals 汇总
            conn.execute_batch("BEGIN IMMEDIATE")?;
            let folder = EntryRow {
                id: 1,
                parent: 0,
                depth: 0,
                name: "Pkg".into(),
                key: "PKG-K".into(),
                directory: Some("C:\\Program Files\\WindowsApps\\Pkg_1.0".into()),
                flags: i64::from(ntfs::DIRECTORY_FLAG),
                ..EntryRow::default()
            };
            index_writes::insert_entry(conn, 1, &folder)?;
            conn.execute(
                "INSERT INTO package_root(g,n,family,fullname,title,role,attached) VALUES(1,1,'Fam','Pkg_1.0','示例包','应用包',1)",
                [],
            )?;
            conn.execute(
                "INSERT INTO decision(t,g,kind,owner,title,role,why,related,origin) VALUES(9,1,'应用','msix:Fam','示例包','应用包','r','','C:\\P')",
                [],
            )?;
            conn.execute(
                "INSERT INTO roll(g,n,t,bytes,logical,files) VALUES(1,1,9,4096,5000,2)",
                [],
            )?;
            conn.execute_batch("COMMIT")?;
            Ok(())
        })
        .expect("seed package rows");
    let mut volume = base_volume("C:\\Synth");
    volume.packages = Some(PackageCoverage::default());
    store
        .with_conn(|conn| package_index::package_totals(conn, 1, &mut volume))
        .expect("package_totals");
    let p = volume.packages.expect("packages");
    assert_eq!(p.covered, 1);
    assert_eq!(p.supplemental, 1);
    assert_eq!(p.bytes, 4096);
    assert_eq!(p.files, 2);
    // package_evidence_rows SQL：JOIN entry，skip IS NULL（entry.skip 默认 NULL）
    let rows = store
        .with_conn(|conn| package_index::package_evidence_rows(conn, 1))
        .expect("package evidence rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].family, "Fam");
    assert_eq!(rows[0].role, "应用包");
    assert!(rows[0].dir.starts_with("C:\\Program Files"));
    // rail / platform 查询在空库上返回空
    let rail = store
        .with_conn(|conn| package_index::rail_evidence_rows(conn, 1))
        .unwrap();
    assert!(rail.is_empty());
    let locs = store
        .with_conn(|conn| package_index::platform_locations(conn, 1))
        .unwrap();
    assert!(locs.is_empty());
    let members = store
        .with_conn(|conn| package_index::platform_members(conn, 1, 1))
        .unwrap();
    assert!(members.is_empty());
}

#[test]
fn large_item_policy_and_page_defaults() {
    // () 策略不屏蔽任何路径；LargePage 默认空
    let policy: &dyn LargeItemPolicy = &();
    assert!(!policy.blocked("C:\\anything"));
    let page = LargePage::default();
    assert!(page.items.is_empty() && page.skipped == 0 && !page.has_more);
    struct Block;
    impl LargeItemPolicy for Block {
        fn blocked(&self, path: &str) -> bool {
            path.ends_with("secret.bin")
        }
    }
    let block: &dyn LargeItemPolicy = &Block;
    assert!(block.blocked("C:\\x\\secret.bin"));
    assert!(!block.blocked("C:\\x\\public.bin"));
    assert!(page.items.is_empty());
}

#[test]
fn review_rule_round_trip_through_store_and_classify_type() {
    // ReviewRule 复用 classify 的类型（字段 snake_case），store 不重复定义
    let dir = TempDir::new("review-type");
    let store = Store::open(dir.db_path()).unwrap();
    let mut rule = ReviewRule {
        volume: "C:".into(),
        key: "K".into(),
        kind: "文档".into(),
        owner: "o".into(),
        title: "t".into(),
        role: "r".into(),
        association: "a".into(),
        batch: "b".into(),
        origin: "人工".into(),
        subtree: true,
        disabled: false,
        ..ReviewRule::default()
    };
    store.save_reviews(std::slice::from_mut(&mut rule)).unwrap();
    let loaded = store.reviews(Some("C:")).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].volume, "C:");
    assert_eq!(loaded[0].key, "K");
    assert!(loaded[0].subtree);
    assert_eq!(loaded[0].origin, "人工");
}
