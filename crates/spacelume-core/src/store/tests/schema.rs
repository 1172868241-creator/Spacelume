//! schema / PRAGMA / 版本校验、打开拒绝（版本不符、损坏、孤立日志）、默认路径、
//! 只读连接（查询可用、写入被拒）与内存库不落盘契约。

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;

use crate::error::SpacelumeError;
use crate::model::models::Snapshot;
use crate::test_support::TempDir;

use super::common::*;
use crate::store::db::{
    ReadStore, Store, default_data_directory, default_database_path, is_busy_error,
    resolve_data_directory,
};

// ---------------------------------------------------------------------------
// schema / PRAGMA / 打开校验
// ---------------------------------------------------------------------------

#[test]
fn schema_tables_indexes_pragmas_and_version() {
    let dir = TempDir::new("schema");
    let store = Store::open(dir.db_path()).expect("新建数据库");
    let (tables, indexes, version, quick, journal, checks) = store
        .with_conn(|conn| {
            let mut tables: Vec<String> = Vec::new();
            {
                let mut stmt = conn.prepare(
                    "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
                )?;
                let mut rows = stmt.query([])?;
                while let Some(r) = rows.next()? {
                    tables.push(r.get(0)?);
                }
            }
            let mut indexes: Vec<String> = Vec::new();
            {
                let mut stmt = conn.prepare(
                    "SELECT name FROM sqlite_master WHERE type='index' AND name NOT LIKE 'sqlite_%' ORDER BY name",
                )?;
                let mut rows = stmt.query([])?;
                while let Some(r) = rows.next()? {
                    indexes.push(r.get(0)?);
                }
            }
            let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            let quick: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            let journal: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
            let pragma = |name: &str| -> rusqlite::Result<i64> {
                conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0))
            };
            let checks = [
                ("foreign_keys", pragma("foreign_keys")?),
                ("trusted_schema", pragma("trusted_schema")?),
                ("synchronous", pragma("synchronous")?),
                ("secure_delete", pragma("secure_delete")?),
                ("cache_size", pragma("cache_size")?),
                ("temp_store", pragma("temp_store")?),
                ("wal_autocheckpoint", pragma("wal_autocheckpoint")?),
                ("journal_size_limit", pragma("journal_size_limit")?),
                ("busy_timeout", pragma("busy_timeout")?),
            ];
            Ok((tables, indexes, version, quick, journal, checks))
        })
        .expect("查询 schema/PRAGMA");
    assert_eq!(
        tables,
        vec![
            "category_rules",
            "collections",
            "decision",
            "dirty",
            "entry",
            "head",
            "link_choices",
            "members",
            "meta",
            "package_root",
            "preferences",
            "publication",
            "review_log",
            "roll",
            "scan",
            "space_history",
            "space_history_dim"
        ]
    );
    // 不在范围内的表（用量/搬移/旧版空间历史明细等）一律不存在
    for cut in [
        "ai_cache",
        "relations",
        "usage",
        "jobs",
        "jobparts",
        "counts",
        "cover",
        "gaps",
        "filetags",
        "history",
    ] {
        assert!(!tables.iter().any(|t| t == cut), "不应建表 {cut}");
    }
    for idx in [
        "review_identity",
        "skipped",
        "markers",
        "by_directory",
        "by_level",
        "by_link_end",
        "by_owner",
        "by_parent",
        "by_identity",
        "by_platform",
        "by_reference_doc",
        "by_search_size",
        "by_large",
        "by_size",
        "by_empty_charge",
        "by_member",
    ] {
        assert!(indexes.iter().any(|i| i == idx), "缺少旧索引 {idx}");
    }
    assert_eq!(
        indexes,
        vec![
            "by_directory",
            "by_empty_charge",
            "by_identity",
            "by_large",
            "by_level",
            "by_link_end",
            "by_member",
            "by_owner",
            "by_parent",
            "by_platform",
            "by_reference_doc",
            "by_search_size",
            "by_size",
            "markers",
            "review_identity",
            "skipped",
        ]
    );
    assert_eq!(version, 1);
    assert_eq!(quick, "ok");
    assert_eq!(journal.to_ascii_lowercase(), "wal");
    let map: HashMap<&str, i64> = checks.into_iter().collect();
    assert_eq!(map["foreign_keys"], 1);
    assert_eq!(map["trusted_schema"], 0);
    assert_eq!(map["synchronous"], 2); // FULL
    assert_eq!(map["secure_delete"], 1);
    assert_eq!(map["cache_size"], -32768);
    assert_eq!(map["temp_store"], 1); // FILE
    assert_eq!(map["wal_autocheckpoint"], 2048);
    assert_eq!(map["journal_size_limit"], 16 * 1024 * 1024);
    assert_eq!(map["busy_timeout"], 6000);
    assert_eq!(store.integrity().expect("integrity"), "ok");
}

#[test]
fn open_rejects_version_mismatch_corrupt_and_orphan_journal() {
    let dir = TempDir::new("opencheck");
    // 既有库可重开并保留数据
    {
        let store = Store::open(dir.db_path()).expect("新建");
        store.set("hello", "世界").expect("写入 meta");
        assert!(store.path().is_some_and(|p| p.is_file()));
    }
    {
        let store = Store::open(dir.db_path()).expect("重开");
        assert_eq!(store.get("hello", "").expect("读 meta"), "世界");
    }
    // 版本不符（例如其他程序写入的版本 / 未来版本）：拒绝打开且不改写文件
    let versioned = dir.path().join("mismatch.db");
    {
        let conn = rusqlite::Connection::open(&versioned).expect("raw open");
        conn.execute_batch(
            "CREATE TABLE meta(k TEXT PRIMARY KEY, v TEXT NOT NULL); PRAGMA user_version=4;",
        )
        .expect("写入旧版本库");
    }
    let before = std::fs::read(&versioned).expect("读文件");
    let err = Store::open(&versioned)
        .err()
        .expect("应拒绝 user_version=4");
    assert!(err.to_string().contains("版本不符"), "{err}");
    assert_eq!(std::fs::read(&versioned).expect("再次读"), before);
    let conn = rusqlite::Connection::open(&versioned).unwrap();
    let v: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, 4);
    let tables: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tables, 1, "拒绝打开不能补建表");
    drop(conn);
    // 损坏文件
    let corrupt = dir.path().join("corrupt.db");
    std::fs::write(&corrupt, b"this is definitely not a sqlite database file").unwrap();
    assert!(Store::open(&corrupt).is_err());
    // 只有伴随日志没有主库：check_database_path 拒绝
    let orphan = dir.path().join("orphan.db");
    std::fs::write(dir.path().join("orphan.db-wal"), b"wal").unwrap();
    let err = Store::open(&orphan).err().expect("日志孤立应拒绝");
    assert!(err.to_string().contains("只找到数据库日志"), "{err}");
    assert!(!orphan.exists());
    // 同名目录：check_database_path 拒绝
    let as_dir = dir.path().join("isdir.db");
    std::fs::create_dir_all(&as_dir).unwrap();
    assert!(Store::open(&as_dir).is_err());
}

#[test]
fn default_paths_point_into_project_date_directory() {
    // 仅验证路径形状，不创建/写入真实数据目录。
    if let Some(data_dir) = default_data_directory() {
        assert_eq!(data_dir.file_name().and_then(|s| s.to_str()), Some("date"));
        let db = default_database_path().expect("有数据目录时应有默认库路径");
        assert_eq!(
            db.file_name().and_then(|s| s.to_str()),
            Some("spacelume.db")
        );
        assert_eq!(db.parent(), Some(data_dir.as_path()));
    } else {
        assert!(default_database_path().is_none());
    }
    // 内存库不触碰磁盘；空库读回空快照（两条 meta 都不存在）
    let mem = Store::open_in_memory().expect("内存库");
    assert!(mem.path().is_none());
    let snap = mem.read_snapshot().expect("空库读快照");
    assert_eq!(snap, Snapshot::default());
    assert_eq!(mem.integrity().unwrap(), "ok");
}

#[test]
fn data_directory_resolution_prefers_env_then_project_root_then_exe_dir() {
    let temp = TempDir::new("date-dir");
    let root = temp.path();
    std::fs::create_dir_all(root.join("crates").join("spacelume-core")).unwrap();
    std::fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
    std::fs::write(
        root.join("crates")
            .join("spacelume-core")
            .join("Cargo.toml"),
        "[package]\n",
    )
    .unwrap();
    let exe_dir = root.join("target").join("debug");
    std::fs::create_dir_all(&exe_dir).unwrap();
    let exe = exe_dir.join("spacelume.exe");

    // 可执行文件位于工程 target 下 → 工程根下的 date。
    assert_eq!(
        resolve_data_directory(None, Some(&exe), None),
        Some(root.join("date"))
    );
    // 环境变量优先于工程根。
    assert_eq!(
        resolve_data_directory(Some(OsString::from("Z:\\custom-data")), Some(&exe), None),
        Some(PathBuf::from("Z:\\custom-data"))
    );
    // 可执行文件被复制到工程外时，退回当前工作目录向上找到的工程根。
    let outside = TempDir::new("date-outside");
    let outside_exe = outside.path().join("spacelume.exe");
    assert_eq!(
        resolve_data_directory(None, Some(&outside_exe), Some(&exe_dir)),
        Some(root.join("date"))
    );
    // exe 与 cwd 都不在工程内 → 兜底为可执行文件所在目录下的 date。
    assert_eq!(
        resolve_data_directory(None, Some(&outside_exe), Some(outside.path())),
        Some(outside.path().join("date"))
    );
}

// ---------------------------------------------------------------------------
// 只读连接：可查询、写被拒、缺库报「尚未扫描」、不合法版本拒绝
// ---------------------------------------------------------------------------

#[test]
fn read_only_connection_is_query_only_and_rejects_writes() {
    let dir = TempDir::new("readonly");
    let missing = ReadStore::open(dir.path().join("nope.db"))
        .err()
        .expect("缺库应报错");
    assert!(matches!(missing, SpacelumeError::NotFound(_)));
    assert!(missing.to_string().contains("尚未扫描"), "{missing}");
    // 父目录链也不存在（首次运行、从未扫描）：同样 NotFound 而非 Io，且只读打开不得创建目录。
    let absent_parent = dir.path().join("not_created").join("sub").join("nope.db");
    let missing_parent = ReadStore::open(&absent_parent)
        .err()
        .expect("父目录不存在时缺库也应报错");
    assert!(matches!(missing_parent, SpacelumeError::NotFound(_)));
    assert!(
        missing_parent.to_string().contains("尚未扫描"),
        "{missing_parent}"
    );
    assert!(!absent_parent.parent().expect("缺库路径应有父目录").exists());

    let store = Store::open(dir.db_path()).expect("open");
    store.set("k", "v").unwrap();
    let reader = ReadStore::open(dir.db_path()).expect("只读打开");
    let (query_only, foreign, trusted): (i64, i64, i64) = reader
        .with_conn(|conn| {
            Ok((
                conn.query_row("PRAGMA query_only", [], |r| r.get(0))?,
                conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?,
                conn.query_row("PRAGMA trusted_schema", [], |r| r.get(0))?,
            ))
        })
        .unwrap();
    assert_eq!(query_only, 1);
    assert_eq!(foreign, 1);
    assert_eq!(trusted, 0);
    // 读允许
    assert_eq!(reader.get("k", "").unwrap(), "v");
    // 写被拒（query_only + READ_ONLY 双重保证）
    let write_err = reader
        .with_conn(|conn| {
            conn.execute("INSERT INTO meta(k,v) VALUES('x','y')", [])?;
            Ok(())
        })
        .unwrap_err();
    let msg = write_err.to_string().to_ascii_lowercase();
    assert!(
        msg.contains("readonly")
            || msg.contains("read-only")
            || msg.contains("query_only")
            || msg.contains("read only"),
        "unexpected write error: {msg}"
    );
    let write_err2 = reader
        .with_conn(|conn| {
            conn.execute("CREATE TABLE evil(x)", [])?;
            Ok(())
        })
        .unwrap_err();
    assert!(matches!(write_err2, SpacelumeError::Sqlite(_)));
    // Store 侧数据未受污染
    assert_eq!(store.get("x", "absent").unwrap(), "absent");
    // has_alias/has_search_index 契约
    assert!(reader.has_alias());
    assert!(reader.has_search_index().unwrap());

    // 版本不符的库拒绝只读打开
    drop(reader);
    let versioned = dir.path().join("ro-version.db");
    {
        let conn = rusqlite::Connection::open(&versioned).unwrap();
        conn.execute_batch("CREATE TABLE t(x); PRAGMA user_version=2;")
            .unwrap();
    }
    assert!(ReadStore::open(&versioned).is_err());

    // busy 错误识别辅助
    let busy = SpacelumeError::Sqlite("database is locked".into());
    assert!(is_busy_error(&busy));
    assert!(!is_busy_error(&SpacelumeError::Sqlite(
        "syntax error".into()
    )));
}

#[test]
fn memory_store_update_does_not_touch_real_disk() {
    // 内存库上做轻量 schema/设置操作，确认不依赖路径
    let store = Store::open_in_memory().unwrap();
    store.set("disableMotion", "1").unwrap();
    assert!(store.flag("disableMotion", false).unwrap());
    assert!(store.preferences().unwrap().is_empty());
    // 合成卷默认构造不触碰磁盘
    let v = base_volume("C:\\Synth");
    assert!(v.online);
    assert!(v.supported());
    assert_eq!(v.root, "C:\\");
}
