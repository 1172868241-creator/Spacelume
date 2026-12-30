//! `crates/spacelume-core/src/store/volume_changes.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use crate::classify::Ownership;
use crate::store::Store;
use crate::store::index_writes::{EntryRow, insert_decision, insert_entry};
use crate::test_support::TempDir;

fn file(id: i64, parent: i64, name: &str, key: &str, bytes: i64) -> EntryRow {
    EntryRow {
        id,
        parent,
        depth: 1,
        name: name.to_owned(),
        key: key.to_owned(),
        bytes: Some(bytes),
        logical: Some(bytes),
        changed: 1,
        links: 1,
        ..EntryRow::default()
    }
}

fn folder(id: i64, parent: i64, name: &str, key: &str, path: &str) -> EntryRow {
    EntryRow {
        id,
        parent,
        depth: 0,
        name: name.to_owned(),
        key: key.to_owned(),
        directory: Some(path.to_owned()),
        changed: 1,
        links: 1,
        ..EntryRow::default()
    }
}

fn volume(generation: i64, measured: i64, files: i64) -> Volume {
    Volume {
        id: "C:".into(),
        root: "C:\\".into(),
        format: "NTFS".into(),
        online: true,
        generation,
        index_root: "C:\\".into(),
        measured,
        files,
        ..Volume::default()
    }
}

fn decision(owner: &str, category: &str, role: &str) -> Ownership {
    Ownership {
        category: category.into(),
        owner: owner.into(),
        title: role.into(),
        role: role.into(),
        reason: "r".into(),
        related: String::new(),
        origin: "C:\\Docs".into(),
    }
}

#[test]
fn incremental_compare_counts_new_gone_resized_moved_and_reassigned() {
    let dir = TempDir::new("vc-inc");
    let store = Store::open(dir.db_path()).expect("open");
    let before = volume(1, 350, 5);
    let after = volume(1, 390, 5);
    let mut t_docs = 0;
    store
        .with_conn(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            insert_entry(conn, 1, &folder(1, 0, "C:\\", "root", "C:\\"))?;
            insert_entry(conn, 1, &folder(2, 1, "Docs", "dir", "C:\\Docs"))?;
            insert_entry(conn, 1, &file(3, 2, "keep.bin", "k-keep", 100))?;
            insert_entry(conn, 1, &file(4, 2, "resize.bin", "k-resize", 100))?;
            insert_entry(conn, 1, &file(5, 2, "gone.bin", "k-gone", 50))?;
            insert_entry(conn, 1, &file(6, 2, "move.bin", "k-move", 70))?;
            insert_entry(conn, 1, &file(7, 2, "reassign.bin", "k-reassign", 30))?;
            let t_media = insert_decision(conn, 1, &decision("media:1", "视频", "视频"))?;
            t_docs = insert_decision(conn, 1, &decision("docs:1", "文档", "文档"))?;
            conn.execute(
                "UPDATE entry SET tag=?1,bill=?1 WHERE g=1 AND n>=3",
                params![t_media],
            )?;
            conn.execute_batch("COMMIT")?;

            // 开始捕获“首次变更前”的计费行（begin 在增量事务开头调用）。
            conn.execute_batch("BEGIN IMMEDIATE")?;
            begin(conn, false)?;
            // 改大小（100 → 150）
            conn.execute(
                "UPDATE entry SET bytes=150,logical=150 WHERE g=1 AND n=4",
                [],
            )?;
            // 消失
            conn.execute("DELETE FROM entry WHERE g=1 AND n=5", [])?;
            // 移动 + 改名：删原行再插新行
            conn.execute("DELETE FROM entry WHERE g=1 AND n=6", [])?;
            let mut moved = file(8, 2, "moved.bin", "k-move", 70);
            moved.changed = 2;
            insert_entry(conn, 1, &moved)?;
            conn.execute(
                "UPDATE entry SET tag=?1,bill=?1 WHERE g=1 AND n=8",
                params![t_media],
            )?;
            // 改归属
            conn.execute(
                "UPDATE entry SET bill=?1 WHERE g=1 AND n=7",
                params![t_docs],
            )?;
            // 新增
            let mut fresh = file(9, 2, "new.bin", "k-new", 40);
            fresh.changed = 3;
            insert_entry(conn, 1, &fresh)?;
            conn.execute(
                "UPDATE entry SET tag=?1,bill=?1 WHERE g=1 AND n=9",
                params![t_media],
            )?;
            let c = compare(conn, &before, &after, false, false)?;
            assert_eq!(c.mode, "增量核对");
            assert!(c.comparable);
            assert_eq!(
                (c.new_files, c.new_bytes, c.covered_files, c.covered_bytes),
                (1, 40, 0, 0)
            );
            assert_eq!((c.gone_files, c.gone_bytes), (1, 50));
            assert_eq!((c.resized, c.resized_bytes), (1, 50));
            assert_eq!(c.moved, 1);
            assert_eq!((c.reassigned, c.reassigned_bytes), (1, 30));
            cleanup(conn)?;
            conn.execute_batch("COMMIT")?;
            // 清理后触发器不再存在：后续普通写入不影响任何临时状态
            insert_entry(conn, 1, &file(10, 2, "late.bin", "k-late", 1))?;
            Ok(())
        })
        .expect("增量对比流程");
    assert!(t_docs > 0);
}

#[test]
fn full_compare_handles_new_covered_gone_and_metadata_mode() {
    let dir = TempDir::new("vc-full");
    let store = Store::open(dir.db_path()).expect("open");
    let before = volume(1, 100, 1);
    let after = volume(2, 160, 2);
    store
        .with_conn(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            insert_entry(conn, 1, &folder(1, 0, "C:\\", "root", "C:\\"))?;
            insert_entry(conn, 1, &folder(2, 1, "Docs", "dir", "C:\\Docs"))?;
            insert_entry(conn, 1, &file(3, 2, "old.bin", "k-old", 100))?;
            let t_media = insert_decision(conn, 1, &decision("media:1", "视频", "视频"))?;
            conn.execute(
                "UPDATE entry SET tag=?1,bill=?1 WHERE g=1 AND n=3",
                params![t_media],
            )?;
            conn.execute_batch("COMMIT")?;

            conn.execute_batch("BEGIN IMMEDIATE")?;
            begin(conn, true)?;
            // 新代 g=2：保留 old.bin，新增 fresh.bin（覆盖），old2.bin 消失
            insert_entry(conn, 2, &folder(1, 0, "C:\\", "root", "C:\\"))?;
            insert_entry(conn, 2, &folder(2, 1, "Docs", "dir", "C:\\Docs"))?;
            insert_entry(conn, 2, &file(3, 2, "old.bin", "k-old", 100))?;
            insert_entry(conn, 2, &file(4, 2, "fresh.bin", "k-fresh", 60))?;
            conn.execute(
                "UPDATE entry SET tag=?1,bill=?1 WHERE g=2 AND n IN (3,4)",
                params![t_media],
            )?;
            covered(conn, 2, 0, 4)?;
            let c = compare(conn, &before, &after, true, false)?;
            assert_eq!(c.mode, "完整核对");
            assert!(c.comparable, "{c:?}");
            assert_eq!((c.new_files, c.new_bytes), (0, 0));
            assert_eq!((c.covered_files, c.covered_bytes), (1, 60));
            assert_eq!((c.gone_files, c.gone_bytes), (0, 0));
            // 元数据模式只改 mode，不变更统计口径
            let m = compare(conn, &before, &after, true, true)?;
            assert_eq!(m.mode, "归属更新");
            cleanup(conn)?;
            conn.execute_batch("COMMIT")?;
            Ok(())
        })
        .expect("完整代对比流程");
}
