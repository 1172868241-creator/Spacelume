//! `crates/spacelume-core/src/store/snapshot_json.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use crate::model::models::{Installed, RootInfo};

fn sample() -> Snapshot {
    Snapshot {
        volumes: vec![Volume {
            id: "C:".into(),
            root: "C:\\".into(),
            sweep_time: 10,
            last_incremental: 5,
            ..Volume::default()
        }],
        apps: vec![Installed {
            id: "app-1".into(),
            name: "示例应用".into(),
            roots: vec![RootInfo {
                path: "C:\\Apps\\Demo".into(),
                vol_id: "C:".into(),
                bytes: Some(42),
                scanned: 10,
                ..RootInfo::default()
            }],
            keys: vec!["k".into()],
            ..Installed::default()
        }],
        saved: 123,
        ..Snapshot::default()
    }
}

#[test]
fn round_trip_valid_snapshot() {
    let snap = sample();
    let json = write_snapshot(&snap).expect("写入快照");
    let back = decode_snapshot(&json).expect("读取快照");
    assert_eq!(back, snap);
    // 单卷序列化也能解码并返回 Volume
    let vjson = write_volume(&snap.volumes[0]).expect("写入卷");
    let v: Volume = Info::read(&vjson).expect("读取卷");
    assert_eq!(v, snap.volumes[0]);
}

#[test]
fn rejects_corrupt_and_invalid_documents() {
    assert!(decode_snapshot("{not json").is_err());
    assert!(decode_snapshot("{}").is_err());
    assert!(decode_snapshot("[]").is_err());
    assert!(decode_snapshot("{\"volumes\":[]}").is_ok());
    // 重复应用 Id（大小写不敏感）
    let mut snap = sample();
    let mut dup = snap.apps[0].clone();
    dup.id = "APP-1".into();
    snap.apps.push(dup);
    let json = serde_json::to_string(&snap).expect("序列化");
    assert!(decode_snapshot(&json).is_err());
    // 负 Saving / 越界 ticks
    let mut bad = sample();
    bad.saved = -1;
    assert!(decode_snapshot(&serde_json::to_string(&bad).unwrap()).is_err());
    bad.saved = MAX_TICKS + 1;
    assert!(decode_snapshot(&serde_json::to_string(&bad).unwrap()).is_err());
    // 非法根路径 / 负字节 / 空名称
    let mut bad = sample();
    bad.apps[0].roots[0].path = "relative".into();
    assert!(decode_snapshot(&serde_json::to_string(&bad).unwrap()).is_err());
    let mut bad = sample();
    bad.apps[0].roots[0].bytes = Some(-5);
    assert!(decode_snapshot(&serde_json::to_string(&bad).unwrap()).is_err());
    let mut bad = sample();
    bad.apps[0].name.clear();
    assert!(decode_snapshot(&serde_json::to_string(&bad).unwrap()).is_err());
    // 卷：重复 Id / 非盘符根
    let mut bad = sample();
    let mut dup = bad.volumes[0].clone();
    dup.id = "c:".into();
    bad.volumes.push(dup);
    assert!(decode_snapshot(&serde_json::to_string(&bad).unwrap()).is_err());
    let mut bad = sample();
    bad.volumes[0].root = "not-a-drive".into();
    assert!(decode_snapshot(&serde_json::to_string(&bad).unwrap()).is_err());
    // 缺少 roots 键
    let json = r#"{"volumes":[],"apps":[{"id":"a","name":"A","keys":[]}],"saved":1}"#;
    assert!(decode_snapshot(json).is_err());
    // 缺少 volumes 键但带 saved 之外的默认值 → 视为空壳文档
    assert!(decode_snapshot(r#"{"saved":0,"apps":[],"warnings":[]}"#).is_err());
}
