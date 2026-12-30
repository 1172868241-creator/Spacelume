//! `JournalIndex` 契约：head 校验与按卷目录遍历（`Store` 写连接与 `ReadStore` 只读连接）。

use crate::error::Result;
use crate::test_support::TempDir;
use crate::win::{CancelToken, JournalIndex};

use crate::store::db::{ReadStore, Store};
use crate::store::index_writes::{self, EntryRow};

// ---------------------------------------------------------------------------
// JournalIndex：head_matches + visit_folders（ReadStore 与 Store）
// ---------------------------------------------------------------------------

fn seed_journal_rows(store: &Store) {
    store
        .with_conn(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            conn.execute(
                "INSERT INTO scan(g,vol,root,full,rev) VALUES(1,'C:','C:\\',100,1),(2,'D:','D:\\',200,1)",
                [],
            )?;
            conn.execute("INSERT INTO head(vol,g) VALUES('C:',1),('D:',2)", [])?;
            for (g, id, parent, name, dir, key, skip) in [
                (1i64, 1i64, 0i64, "C:\\", Some("C:\\"), "ROOT-K", None),
                (1, 2, 1, "Docs", Some("C:\\Docs"), "DOCS-K", None),
                (1, 3, 1, "Locked", Some("C:\\Locked"), "", Some("没有访问权限")),
                (1, 4, 2, "a.txt", None, "FILE-K", None),
                (2, 1, 0, "D:\\", Some("D:\\"), "DROOT-K", None),
            ] {
                let row = EntryRow {
                    id,
                    parent,
                    depth: 0,
                    name: name.to_owned(),
                    key: key.to_owned(),
                    directory: dir.map(str::to_owned),
                    skip: skip.map(str::to_owned),
                    ..EntryRow::default()
                };
                index_writes::insert_entry(conn, g, &row)?;
            }
            conn.execute_batch("COMMIT")?;
            Ok(())
        })
        .expect("seed journal rows");
}

fn collect_folders<I: JournalIndex>(
    index: &I,
    vol: &str,
    generation: i64,
) -> Result<(bool, Vec<String>)> {
    let mut seen: Vec<String> = Vec::new();
    let token = CancelToken::new();
    let ok = index.visit_folders(vol, generation, &token, &mut |key, dir, skip| {
        seen.push(format!("{key}|{dir}|{}", skip.unwrap_or("")));
    })?;
    Ok((ok, seen))
}

#[test]
fn journal_index_head_checks_and_folder_visit() {
    let dir = TempDir::new("journal");
    let store = Store::open(dir.db_path()).expect("open");
    seed_journal_rows(&store);

    // Store 实现（写连接）
    assert!(JournalIndex::exists(&store));
    assert!(store.head_matches("C:", 1).unwrap());
    assert!(!store.head_matches("C:", 2).unwrap());
    assert!(!store.head_matches("Z:", 0).unwrap(), "无 head 行不算匹配");
    let (ok, rows) = collect_folders(&store, "C:", 1).unwrap();
    assert!(ok);
    let mut sorted = rows.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        vec![
            "DOCS-K|C:\\Docs|".to_owned(),
            "ROOT-K|C:\\|".to_owned(),
            "|C:\\Locked|没有访问权限".to_owned(),
        ]
    );

    // 只读连接实现
    {
        let reader = ReadStore::open(dir.db_path()).expect("只读打开");
        assert!(JournalIndex::exists(&reader));
        assert!(reader.head_matches("C:", 1).unwrap());
        assert!(!reader.head_matches("C:", 2).unwrap());
        assert!(!reader.head_matches("missing:", 1).unwrap());
        let (ok, mut ro_rows) = collect_folders(&reader, "C:", 1).unwrap();
        assert!(ok);
        ro_rows.sort();
        assert_eq!(ro_rows, sorted);
        // 世代不符：不遍历、不调用回调
        let (ok, none) = collect_folders(&reader, "C:", 99).unwrap();
        assert!(!ok);
        assert!(none.is_empty());
        // 取消：已取消的 token 立即返回中断错误
        let cancelled = CancelToken::new();
        cancelled.cancel();
        let mut visits = 0usize;
        let err = reader
            .visit_folders("C:", 1, &cancelled, &mut |_, _, _| visits += 1)
            .unwrap_err();
        assert!(crate::win::is_cancelled_error(&err));
        assert_eq!(visits, 0);
        // D: head=2 的目录
        let (ok, d_rows) = collect_folders(&reader, "D:", 2).unwrap();
        assert!(ok);
        assert_eq!(d_rows, vec!["DROOT-K|D:\\|".to_owned()]);
        // 遍历中取消：在回调里取消，下一次迭代返回中断错误
        let during = CancelToken::new();
        let mut count = 0usize;
        let err = reader
            .visit_folders("C:", 1, &during, &mut |_, _, _| {
                count += 1;
                during.cancel();
            })
            .unwrap_err();
        assert!(crate::win::is_cancelled_error(&err));
        assert!(count >= 1);
    }

    // 关闭写连接后仍可只读打开（WAL 已 checkpoint/清理）
    drop(store);
    let reader = ReadStore::open(dir.db_path()).expect("关闭写连接后只读打开");
    assert_eq!(reader.head("C:").unwrap(), 1);
    assert!(reader.integrity().unwrap() == "ok");
}
