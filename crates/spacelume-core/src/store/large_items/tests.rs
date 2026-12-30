//! `crates/spacelume-core/src/store/large_items.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use crate::classify::Ownership;
use crate::store::db::Store;
use crate::store::index_writes::{EntryRow, insert_decision, insert_entry};
use crate::test_support::TempDir;

fn setup() -> (Store, TempDir) {
    let dir = TempDir::new("large");
    let store = Store::open(dir.db_path()).expect("open");
    (store, dir)
}

#[test]
fn candidates_follow_old_sql_filters_and_order() {
    let (store, _dir) = setup();
    store
        .with_conn(|conn| {
            let big = 100 * 1024 * 1024;
            // scan/head: g=1 rev=0
            conn.execute(
                "INSERT INTO scan(g,vol,root,full,rev) VALUES(1,'C:','C:\\',1,0)",
                [],
            )?;
            conn.execute("INSERT INTO head(vol,g) VALUES('C:',1)", [])?;
            let rows = [
                (
                    1i64,
                    0i64,
                    0i64,
                    "C:\\",
                    true,
                    "rootkey",
                    None,
                    None,
                    Some(0i64),
                ),
                (2, 1, 1, "C:\\Docs", true, "foldkey", None, None, Some(0)),
                (
                    3,
                    2,
                    2,
                    "big-video.mkv",
                    false,
                    "k-big-media",
                    Some(big + 10),
                    None,
                    None,
                ),
                (
                    4,
                    2,
                    2,
                    "shared.bin",
                    false,
                    "k-shared",
                    Some(big * 2),
                    None,
                    None,
                ),
                (
                    5,
                    2,
                    2,
                    "link.bin",
                    false,
                    "k-links",
                    Some(big * 3),
                    Some(2i64),
                    None,
                ),
                (
                    6,
                    2,
                    2,
                    "small.bin",
                    false,
                    "k-small",
                    Some(big - 1),
                    None,
                    None,
                ),
                (
                    7,
                    2,
                    2,
                    "system.bin",
                    false,
                    "k-sys",
                    Some(big * 4),
                    None,
                    None,
                ),
            ];
            for (id, parent, depth, name, folder, key, bytes, links, _) in rows {
                let row = EntryRow {
                    id,
                    parent,
                    depth,
                    name: name.to_owned(),
                    key: key.to_owned(),
                    directory: folder.then(|| {
                        if id == 1 {
                            "C:\\".to_owned()
                        } else {
                            "C:\\Docs".to_owned()
                        }
                    }),
                    bytes: if folder { None } else { bytes },
                    logical: if folder { None } else { bytes },
                    changed: 100 + id,
                    links: links.unwrap_or(1),
                    flags: 0,
                    ..EntryRow::default()
                };
                insert_entry(conn, 1, &row)?;
            }
            let media = Ownership {
                category: "视频".into(),
                owner: "media:1".into(),
                title: "视频".into(),
                role: "视频".into(),
                reason: "r".into(),
                related: String::new(),
                origin: "C:\\Docs".into(),
            };
            let shared = Ownership {
                category: "共享占用".into(),
                owner: "share:1".into(),
                title: "共享".into(),
                role: "共享".into(),
                ..media.clone()
            };
            let system = Ownership {
                category: "系统".into(),
                owner: "windows".into(),
                title: "Windows".into(),
                role: "系统".into(),
                ..media.clone()
            };
            let t_media = insert_decision(conn, 1, &media)?;
            let t_shared = insert_decision(conn, 1, &shared)?;
            let t_system = insert_decision(conn, 1, &system)?;
            conn.execute(
                "UPDATE entry SET tag=?1,bill=?1 WHERE g=1 AND n IN (3,5,6)",
                params![t_media],
            )?;
            conn.execute(
                "UPDATE entry SET tag=?1,bill=?1 WHERE g=1 AND n=4",
                params![t_shared],
            )?;
            conn.execute(
                "UPDATE entry SET tag=?1,bill=?1 WHERE g=1 AND n=7",
                params![t_system],
            )?;
            // 根/目录不计费
            conn.execute(
                "UPDATE entry SET tag=?1,bill=?1 WHERE g=1 AND n IN (1,2)",
                params![t_media],
            )?;
            // insert_entry 后目录的 folder/bill 默认 0，修正目录行
            conn.execute(
                "UPDATE entry SET folder=1,bill=0 WHERE g=1 AND n IN (1,2)",
                [],
            )?;
            let list = large_candidates(conn, 1, LARGE_MINIMUM)?;
            // 只剩 big-video.mkv：shared/system 类别被排除、links=2 被排除、small 不满足下限
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].name, "big-video.mkv");
            assert_eq!(list[0].path, "C:\\Docs\\big-video.mkv");
            assert_eq!(list[0].bytes, big + 10);
            assert_eq!(list[0].kind, "视频");
            Ok(())
        })
        .expect("合成大文件行");
}

#[test]
fn current_check_rejects_missing_or_mismatched_files() {
    // 不存在的路径/错误卷/错误身份都不应返回事实（纯防御逻辑，不访问真实用户盘）
    assert!(large_file_current("C:\\__spacelume_no_such_file__\\x.bin", "C:", "k", 1).is_none());
    assert!(large_file_current("relative\\x.bin", "C:", "k", 1).is_none());
}
