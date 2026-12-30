//! `crates/spacelume-core/src/win/backup_files.rs` 的单元测试。

use super::*;
use crate::test_support::TempDir;
use std::fs;

#[test]
fn missing_database_is_new_ok() {
    let dir = TempDir::new("missing");
    let db = dir.child("spacelume.db");
    assert!(!check_database_path(&db).expect("主库不存在且无日志"));
    // 同目录已有的其它文件不影响。
    fs::write(dir.child("other.db"), b"x").expect("写入无关文件");
    assert!(!check_database_path(&db).expect("无关文件不影响"));
}

#[test]
fn existing_database_and_sidecars_are_accepted() {
    let dir = TempDir::new("exists");
    let db = dir.child("spacelume.db");
    fs::write(&db, b"db").expect("写入合成主库");
    assert!(check_database_path(&db).expect("普通文件"));
    for suffix in ["-wal", "-shm", "-journal"] {
        fs::write(format!("{db}{suffix}"), b"log").expect("写入合成日志");
    }
    assert!(check_database_path(&db).expect("主库+日志"));
}

#[test]
fn sidecar_without_main_database_is_rejected() {
    let dir = TempDir::new("orphan");
    let db = dir.child("spacelume.db");
    for suffix in ["-wal", "-shm", "-journal"] {
        let side = format!("{db}{suffix}");
        fs::write(&side, b"log").expect("写入孤立日志");
        let err = check_database_path(&db).expect_err("只有日志必须拒绝");
        assert!(err.to_string().contains("只找到数据库日志"), "{err}");
        fs::remove_file(&side).expect("清理合成日志");
    }
}

#[test]
fn directory_at_database_path_is_rejected() {
    let dir = TempDir::new("dir");
    let db = dir.child("spacelume.db");
    fs::create_dir(&db).expect("创建同名目录");
    let err = check_database_path(&db).expect_err("同名目录必须拒绝");
    assert!(err.to_string().contains("同名目录"), "{err}");
}

#[test]
fn hardlinked_database_is_rejected() {
    let dir = TempDir::new("hardlink");
    let db = dir.child("spacelume.db");
    let other = dir.child("other.bin");
    fs::write(&db, b"db").expect("写入合成主库");
    if fs::hard_link(&db, &other).is_err() {
        return; // 文件系统不支持硬链接 → 条件化跳过
    }
    let err = check_database_path(&db).expect_err("主库是硬链接必须拒绝");
    assert!(err.to_string().contains("已停止打开"), "{err}");
    // 伴随日志是硬链接同样拒绝。
    fs::remove_file(&other).expect("清理硬链接");
    let wal = format!("{db}-wal");
    fs::write(&wal, b"log").expect("写入日志");
    if fs::hard_link(&wal, dir.child("wal-link.bin")).is_ok() {
        let err = check_database_path(&db).expect_err("日志是硬链接必须拒绝");
        assert!(err.to_string().contains("已停止打开"), "{err}");
    }
}

#[test]
fn invalid_paths_and_missing_parents_are_rejected() {
    for bad in [
        "",
        "relative\\spacelume.db",
        "Z:\\no\\such\\spacelume.db",
        "C:\\a?b\\spacelume.db",
    ] {
        let err = check_database_path(bad).expect_err("无效路径必须拒绝");
        assert!(
            err.to_string().contains("无法核实数据库位置"),
            "bad={bad:?} err={err}"
        );
    }
    let dir = TempDir::new("noparent");
    let db = dir.child("missing_parent\\spacelume.db");
    let err = check_database_path(&db).expect_err("父目录不存在必须拒绝");
    assert!(err.to_string().contains("无法核实数据库位置"), "{err}");
}
