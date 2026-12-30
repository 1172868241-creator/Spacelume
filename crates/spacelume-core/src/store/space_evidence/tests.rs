//! `crates/spacelume-core/src/store/space_evidence.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;

#[test]
fn owns_single_database_and_journal_names() {
    let active = "spacelume.db";
    assert_eq!(
        kind_of_data("spacelume.db", active),
        Some(OwnedFileKind::Main)
    );
    assert_eq!(
        kind_of_data("SPACELUME.DB", active),
        Some(OwnedFileKind::Main)
    );
    assert_eq!(
        kind_of_data("spacelume.db-wal", active),
        Some(OwnedFileKind::Journal)
    );
    assert_eq!(
        kind_of_data("spacelume.db-shm", active),
        Some(OwnedFileKind::Journal)
    );
    assert_eq!(
        kind_of_data("spacelume.db-journal", active),
        Some(OwnedFileKind::Journal)
    );
    assert_eq!(
        kind_of_data("before-v4-20261229120000123-abcdef.db", active),
        Some(OwnedFileKind::Archive)
    );
    assert_eq!(
        kind_of_data(
            "before-v4-20261229120000123-0123456789abcdef0123456789abcdef.db",
            active
        ),
        Some(OwnedFileKind::Archive)
    );
    assert_eq!(
        kind_of_data("index.db", active),
        Some(OwnedFileKind::Historical)
    );
    assert_eq!(
        kind_of_data("index-0123456789abcdef0123456789abcdef.db", active),
        Some(OwnedFileKind::Historical)
    );
    assert_eq!(
        kind_of_data("index-0123456789abcdef0123456789abcdef.db-wal", active),
        Some(OwnedFileKind::Journal)
    );
    assert_eq!(
        kind_of_data("space.db-wal", active),
        Some(OwnedFileKind::Journal)
    );
    // 非自有文件不统计
    assert_eq!(kind_of_data("settings.json", active), None);
    assert_eq!(kind_of_data("logs", active), None);
    assert_eq!(kind_of_data("spacelume.db.bak", active), None);
    assert_eq!(kind_of_data("before-vX-1-abcdef.db", active), None);
    assert_eq!(
        kind_of_data("index-0123456789abcdef0123456789abcdef.db-.db", active),
        None
    );
}

#[test]
fn custom_active_database_name_is_recognized() {
    let active = "custom.db";
    assert_eq!(kind_of_data("custom.db", active), Some(OwnedFileKind::Main));
    assert_eq!(
        kind_of_data("custom.db-wal", active),
        Some(OwnedFileKind::Journal)
    );
    assert_eq!(kind_of_data("other.db", active), None);
}

#[test]
fn footprint_outside_index_root_is_none() {
    let store = Store::open_in_memory().expect("内存库");
    let disk = Volume {
        id: "C:".into(),
        root: "C:\\".into(),
        index_root: "C:\\".into(),
        ..Volume::default()
    };
    // 内存库没有数据目录 → None（不访问真实盘）
    assert!(
        measure_self(&store, &disk, &mut CiSet::new(), &CancelToken::new())
            .unwrap()
            .is_none()
    );
}
