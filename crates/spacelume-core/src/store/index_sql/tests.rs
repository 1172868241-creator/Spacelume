//! `crates/spacelume-core/src/store/index_sql.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use crate::model::models::Snapshot;
use crate::store::index_writes::{EntryRow, insert_entry};
use crate::test_support::TempDir;

fn seeded_store() -> Store {
    let store = Store::open_in_memory().expect("内存库");
    let snap = Snapshot {
        saved: 1,
        ..Snapshot::default()
    };
    let token = crate::win::CancelToken::new();
    store.save_snapshot(&snap, &token).expect("保存快照");
    store
}

#[test]
fn required_schema_lists_all_v1_tables() {
    let mut names: Vec<&str> = REQUIRED_SCHEMA.iter().map(|(t, _)| *t).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec![
            "decision",
            "dirty",
            "entry",
            "head",
            "meta",
            "package_root",
            "preferences",
            "publication",
            "review_log",
            "roll",
            "scan"
        ]
    );
}

#[test]
fn decision_repository_semantics_on_synthetic_rows() {
    let store = seeded_store();
    store
        .with_conn(|conn| {
            // 根行 + 两个子项（子目录 + 文件），用于 EvidenceSource 验证
            for (id, parent, depth, name, folder, key) in [
                (1i64, 0i64, 0i64, "C:\\", true, "ROOTKEY"),
                (2, 1, 1, "Apps", true, "APP-DIR-KEY"),
                (3, 2, 2, "Foo.exe", false, "app-file-key"),
            ] {
                let row = EntryRow {
                    id,
                    parent,
                    depth,
                    name: name.to_owned(),
                    key: key.to_owned(),
                    directory: folder.then(|| if id == 1 { "C:\\" } else { "C:\\Apps" }.to_owned()),
                    bytes: (!folder).then_some(10),
                    logical: (!folder).then_some(10),
                    changed: 1,
                    links: 1,
                    ..EntryRow::default()
                };
                insert_entry(conn, 1, &row)?;
            }
            conn.execute(
                "INSERT INTO scan(g,vol,root,full) VALUES(1,'C:','C:\\',1)",
                [],
            )?;
            conn.execute("INSERT INTO head(vol,g) VALUES('C:',1)", [])?;

            let o1 = Ownership {
                category: "应用".into(),
                owner: "app:1".into(),
                title: "示例".into(),
                role: "应用本体".into(),
                reason: "r".into(),
                related: "rel".into(),
                origin: "C:\\Apps\\Foo".into(),
            };
            let o2 = Ownership {
                owner: "app:2".into(),
                ..o1.clone()
            };
            let t1 = <Connection as DecisionRepository>::insert_decision(conn, 1, &o1)?;
            let t2 = <Connection as DecisionRepository>::insert_decision(conn, 1, &o2)?;
            assert!(t1 > 0 && t2 > t1);
            let all = <Connection as DecisionRepository>::load_all_decisions(conn, 1)?;
            assert_eq!(all.len(), 2);
            assert_eq!(all[0].0, t1);
            assert_eq!(all[0].1, o1);
            let one = <Connection as DecisionRepository>::load_decision(conn, 1, t2)?;
            assert_eq!(one.map(|x| x.1.owner).as_deref(), Some("app:2"));
            assert!(<Connection as DecisionRepository>::load_decision(conn, 1, 999)?.is_none());
            let by_owner =
                <Connection as DecisionRepository>::load_decisions_by_owner(conn, 1, "app:2")?;
            assert_eq!(by_owner.len(), 1);
            assert_eq!(by_owner[0].0, t2);
            assert!(!<Connection as DecisionRepository>::has_decisions_beyond(
                conn, 1, 2048
            )?);
            assert!(<Connection as DecisionRepository>::has_decisions_beyond(
                conn, 1, 1
            )?);

            // EvidenceSource：目录链与叶子文件
            assert!(evidence_below_conn(conn, 1, 1, &["Apps", "Foo.exe"])?);
            assert!(!evidence_below_conn(conn, 1, 1, &["Apps", "Bar.exe"])?);
            // 非末项要求目录：Foo.exe 是文件，不能做中间目录
            assert!(!evidence_below_conn(conn, 1, 1, &["Apps", "Foo.exe", "x"])?);
            // 大小写不敏感
            assert!(evidence_below_conn(conn, 1, 1, &["apps", "foo.EXE"])?);
            Ok(())
        })
        .expect("合成行写入与查询");

    // Store 级 trait 实现
    let mut repo = store.clone();
    let all = repo.load_all_decisions(1).expect("load_all");
    assert_eq!(all.len(), 2);
    let q = EvidenceQuery::new(store.clone(), 1);
    assert!(q.evidence_below(1, &["Apps", "Foo.exe"]));
    assert!(!q.evidence_below(1, &["Apps", "Missing.exe"]));
    assert_eq!(
        repo.load_all_decisions(1).expect("再次读取全部决策").len(),
        2
    );
}

#[test]
fn mark_dirty_normalizes_dedupes_and_pending_reads_back() {
    let store = seeded_store();
    store
        .with_conn(|conn| {
            mark_dirty(
                conn,
                "C:",
                &[
                    "c:/a/b/".to_owned(),
                    "C:\\A\\b".to_owned(),
                    "C:\\a\\..\\c".to_owned(),
                    "relative".to_owned(),
                ],
                77,
            )?;
            let mut paths = pending(conn, "C:")?;
            paths.sort();
            // 规范化保留原有大小写；CI 去重保留先到的那份写法
            assert_eq!(paths, vec!["C:\\a\\b".to_owned(), "C:\\c".to_owned()]);
            let seq: i64 = conn.query_row(
                "SELECT seq FROM dirty WHERE vol='C:' AND path='C:\\c'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(seq, 77);
            // 写锁被占检测辅助存在且普通错误不误判
            Ok(())
        })
        .expect("mark_dirty");
}

#[test]
fn issues_format_like_old() {
    let store = seeded_store();
    store
        .with_conn(|conn| {
            for i in 2..=5i64 {
                let folder = i <= 4;
                let row = EntryRow {
                    id: i,
                    parent: 1,
                    depth: 1,
                    name: format!("item{i}"),
                    key: if folder {
                        format!("k{i}")
                    } else {
                        String::new()
                    },
                    directory: folder.then(|| format!("C:\\d{i}")),
                    skip: Some(if i <= 3 {
                        "没有访问权限".into()
                    } else {
                        "路径过长".into()
                    }),
                    ..EntryRow::default()
                };
                insert_entry(conn, 1, &row)?;
            }
            let list = issues(conn, 1)?;
            assert_eq!(list, vec!["没有访问权限  ·  2 项", "路径过长  ·  2 项"]);
            Ok(())
        })
        .expect("issues");
}

#[test]
fn collections_schema_present_and_ensure_is_idempotent() {
    let store = seeded_store();
    store
        .with_conn(|conn| {
            for table in [
                "category_rules",
                "collections",
                "members",
                "link_choices",
                "space_history",
                "space_history_dim",
            ] {
                let found: Option<i64> = conn
                    .query_row(
                        "SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1",
                        params![table],
                        |r| r.get(0),
                    )
                    .optional()?;
                assert!(found.is_some(), "新库应包含辅助表 {table}");
            }
            for (index, table) in [
                ("by_member", "members"),
                ("by_link_end", "link_choices"),
                ("by_reference_doc", "entry"),
            ] {
                let found: Option<i64> = conn
                    .query_row(
                        "SELECT 1 FROM sqlite_schema WHERE type='index' AND name=?1 AND tbl_name=?2",
                        params![index, table],
                        |r| r.get(0),
                    )
                    .optional()?;
                assert!(found.is_some(), "新库应包含 {index} 索引");
            }
            ensure_schema_objects(conn)?;
            ensure_schema_objects(conn)?;
            let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            assert_eq!(version, SCHEMA_VERSION);
            let foreign_keys: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
            assert_eq!(foreign_keys, 1);
            Ok(())
        })
        .expect("辅助表与幂等补齐");
}

#[test]
fn existing_database_without_collection_tables_is_upgraded_on_open() {
    let dir = TempDir::new("legacy-schema");
    let path = dir.db_path();
    {
        let store = Store::open(&path).expect("新建合成库");
        // 模拟不含合集与人工关联辅助表的既有库：只移除辅助表，11 张核心表保持完整。
        store
            .with_conn(|conn| {
                conn.execute_batch(
    "DROP INDEX by_reference_doc; DROP INDEX by_member; DROP INDEX by_link_end; DROP TABLE members; DROP TABLE collections; DROP TABLE link_choices; DROP TABLE category_rules; DROP TABLE space_history_dim; DROP TABLE space_history;",
                )?;
                Ok(())
            })
            .expect("移除辅助表模拟旧库");
    }
    {
        let conn = Connection::open(&path).expect("直接打开旧结构库");
        let tables: i64 = conn
            .query_row(
    "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN ('category_rules','collections','members','link_choices','space_history','space_history_dim')",
                [],
                |r| r.get(0),
            )
            .expect("统计辅助表");
        assert_eq!(tables, 0, "旧结构库应不含辅助表");
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .expect("读旧库版本");
        assert_eq!(version, SCHEMA_VERSION);
    }
    {
        let store = Store::open(&path).expect("旧库打开应通过核心校验并补齐辅助表");
        store
            .with_conn(|conn| {
                for table in [
                    "category_rules",
                    "collections",
                    "members",
                    "link_choices",
                    "space_history",
                    "space_history_dim",
                ] {
                    let found: Option<i64> = conn
                        .query_row(
                            "SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1",
                            params![table],
                            |r| r.get(0),
                        )
                        .optional()?;
                    assert!(found.is_some(), "打开旧库后应补齐 {table}");
                }
                for (index, table) in [
                    ("by_member", "members"),
                    ("by_link_end", "link_choices"),
                    ("by_reference_doc", "entry"),
                ] {
                    let found: Option<i64> = conn
                        .query_row(
                            "SELECT 1 FROM sqlite_schema WHERE type='index' AND name=?1 AND tbl_name=?2",
                            params![index, table],
                            |r| r.get(0),
                        )
                        .optional()?;
                    assert!(found.is_some(), "打开旧库后应补齐 {index} 索引");
                }
                ensure_schema_objects(conn)?;
                ensure_schema_objects(conn)?;
                let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
                assert_eq!(version, SCHEMA_VERSION);
                Ok(())
            })
            .expect("旧库补齐辅助表且幂等");
    }
}
