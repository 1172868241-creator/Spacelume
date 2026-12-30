//! `crates/spacelume-core/src/scan/refresh_coordinator.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use crate::model::models::Volume;

fn disk(id: &str, root: &str) -> Volume {
    Volume {
        id: id.to_owned(),
        root: root.to_owned(),
        format: "NTFS".to_owned(),
        online: true,
        whole: true,
        generation: 1,
        index_root: root.to_owned(),
        ..Volume::default()
    }
}

#[test]
fn origin_flags_mirror_old_predicates() {
    assert!(RefreshOrigin::USER.manual());
    assert!(RefreshOrigin::FULL_SCAN.manual());
    assert!(RefreshOrigin::FULL_SCAN.full());
    assert!(!RefreshOrigin::USER.full());
    assert!(RefreshOrigin::OPERATION.operation());
    assert!(RefreshOrigin::WATCHER.automatic());
    assert!(RefreshOrigin::RESUME.automatic());
    assert!(!RefreshOrigin::USER.automatic());
    assert!(RefreshOrigin::RESUME.resume());
    assert_eq!(RefreshOrigin::USER.priority(), 0);
    assert_eq!(RefreshOrigin::OPERATION.priority(), 1);
    assert_eq!(RefreshOrigin::WATCHER.priority(), 2);
    let merged = RefreshOrigin::WATCHER | RefreshOrigin::USER;
    assert!(merged.manual() && merged.contains(RefreshOrigin::WATCHER));
    assert!(RefreshOrigin::default().is_empty());
}

#[test]
fn add_merges_same_volume_and_wildcard_absorbs() {
    let mut q = RefreshCoordinator::new();
    let a = q
        .add_volume(
            "VOL-A",
            RefreshOrigin::WATCHER,
            Some(&["C:\\x\\a".to_owned(), "relative\\ignored".to_owned()]),
        )
        .expect("入队");
    let b = q
        .add_volume("vol-a", RefreshOrigin::USER, Some(&["C:\\x\\b".to_owned()]))
        .expect("合并");
    assert!(b > a);
    assert_eq!(q.count(), 1);
    let b2 = q
        .add_volume(
            "VOL-B",
            RefreshOrigin::OPERATION,
            Some(&["C:\\y\\file".to_owned()]),
        )
        .expect("入队 B");
    assert!(b2 > b);
    assert_eq!(q.count(), 2);
    // "*" 吸收所有无 confirmed 的请求
    let star = q
        .add(ScanRequest::all(RefreshOrigin::WATCHER))
        .expect("入队 *");
    assert_eq!(q.count(), 1);
    let taken = q.take().expect("取出");
    assert_eq!(taken.volume, "*");
    assert!(taken.manual());
    assert_eq!(taken.sequence, star);
    assert_eq!(taken.paths.len(), 2);
    assert!(taken.paths.iter().any(|p| p == "C:\\x\\a"));
    assert!(taken.paths.iter().any(|p| p == "C:\\x\\b"));
    // OPERATION 的路径进入 objects
    assert!(taken.objects.iter().any(|p| p == "C:\\y\\file"));
}

#[test]
fn take_prefers_manual_then_operation_then_fifo() {
    let mut q = RefreshCoordinator::new();
    q.add_volume("A", RefreshOrigin::WATCHER, None).expect("A");
    q.add_volume("B", RefreshOrigin::WATCHER, None).expect("B");
    q.add_volume("C", RefreshOrigin::OPERATION, None)
        .expect("C");
    q.add_volume("D", RefreshOrigin::USER, None).expect("D");
    assert_eq!(q.take().map(|r| r.volume), Some("D".to_owned()));
    assert_eq!(q.take().map(|r| r.volume), Some("C".to_owned()));
    assert_eq!(q.take().map(|r| r.volume), Some("A".to_owned()));
    assert_eq!(q.take().map(|r| r.volume), Some("B".to_owned()));
    assert!(q.take().is_none());
}

#[test]
fn confirmed_requests_are_separate_and_dedupe_ranges() {
    let mut q = RefreshCoordinator::new();
    let mut roots: CiMap<String> = CiMap::new();
    roots.insert("vol-a", "C:\\".to_owned());
    let first = q.add_confirmed(&roots, false).expect("确认");
    let again = q.add_confirmed(&roots, true).expect("合并确认");
    assert_eq!(first, again);
    assert_eq!(q.count(), 1);
    let taken = q.take().expect("取出");
    assert_eq!(taken.origin, RefreshOrigin::FULL_SCAN);
    assert!(taken.confirmed_roots.is_some());
    assert!(q.add_confirmed(&CiMap::new(), true).is_err());
    assert!(
        q.add(ScanRequest::for_volume("  ", RefreshOrigin::USER))
            .is_err()
    );
}

#[test]
fn covers_checks_supported_drive_roots_and_confirmed_scope() {
    let a = disk("VOL-A", "F:\\");
    let b = disk("VOL-B", "G:\\");
    let req = ScanRequest::all(RefreshOrigin::USER);
    assert!(req.covers(&a) && req.covers(&b));
    let req = ScanRequest::for_drive("f", RefreshOrigin::USER);
    assert!(req.covers(&a));
    assert!(!req.covers(&b));
    let mut roots: CiMap<String> = CiMap::new();
    roots.insert("VOL-B", "G:\\".to_owned());
    let confirmed = ScanRequest {
        confirmed_roots: Some(roots),
        ..ScanRequest::default()
    };
    assert!(!confirmed.covers(&a));
    assert!(confirmed.covers(&b));
    let offline = Volume {
        online: false,
        ..a.clone()
    };
    assert!(!req.covers(&offline));
}

#[test]
fn for_volume_and_preserve_keep_published_roots() {
    let a = disk("VOL-A", "F:\\");
    let b = disk("VOL-B", "G:\\");
    let mut committed = Snapshot {
        volumes: vec![a.clone(), b.clone()],
        ..Snapshot::default()
    };
    committed.apps.push(crate::model::models::Installed {
        id: "app:b".into(),
        name: "B 应用".into(),
        roots: vec![RootInfo {
            path: "G:\\B".into(),
            vol_id: "VOL-B".into(),
            ..RootInfo::default()
        }],
        ..crate::model::models::Installed::default()
    });
    let discovered = Snapshot {
        volumes: vec![a.clone(), b.clone()],
        apps: vec![crate::model::models::Installed {
            id: "app:b".into(),
            name: "B 应用".into(),
            roots: vec![RootInfo {
                path: "G:\\NewRoot".into(),
                vol_id: "VOL-B".into(),
                ..RootInfo::default()
            }],
            ..crate::model::models::Installed::default()
        }],
        ..Snapshot::default()
    };
    let merged = RefreshCoordinator::for_volume(&committed, &discovered, "VOL-A");
    let app = merged
        .apps
        .iter()
        .find(|x| x.id == "app:b")
        .expect("应用保留");
    assert!(app.roots.iter().any(|r| r.path == "G:\\B"));
    assert!(!app.roots.iter().any(|r| r.path == "G:\\NewRoot"));
    // active 卷的已发布根不保留（下一轮会重新发现/提交）
    let merged_b = RefreshCoordinator::for_volume(&committed, &discovered, "VOL-B");
    let app_b = merged_b
        .apps
        .iter()
        .find(|x| x.id == "app:b")
        .expect("应用保留");
    assert!(app_b.roots.iter().any(|r| r.path == "G:\\NewRoot"));
    assert!(!app_b.roots.iter().any(|r| r.path == "G:\\B"));
}

#[test]
fn complete_missing_only_accepts_matching_online_root() {
    // 需要补齐的卷：supported()（在线 NTFS）且 generation == 0 或 index_error 非空。
    let missing = Volume {
        online: true,
        ..disk("VOL-A", "F:\\")
    };
    let missing = Volume {
        generation: 0,
        ..missing
    };
    let start = Snapshot {
        volumes: vec![missing.clone()],
        ..Snapshot::default()
    };
    // 当前已读不到该卷（断开）→ Offline
    let outcome =
        RefreshCoordinator::complete_missing(&start, &|_| None, &mut |_| RefreshOutcome::Completed);
    assert_eq!(outcome, RefreshOutcome::Offline);
    // 当前读到但已离线 → 不算受支持 → Offline
    let offline_now = Volume {
        online: false,
        ..missing.clone()
    };
    let outcome =
        RefreshCoordinator::complete_missing(&start, &|_| Some(offline_now.clone()), &mut |_| {
            RefreshOutcome::Completed
        });
    assert_eq!(outcome, RefreshOutcome::Offline);
    // 同盘符但换了根/卷 → Offline
    let other_root = Volume {
        root: "G:\\".into(),
        ..missing.clone()
    };
    let outcome =
        RefreshCoordinator::complete_missing(&start, &|_| Some(other_root.clone()), &mut |_| {
            RefreshOutcome::Completed
        });
    assert_eq!(outcome, RefreshOutcome::Offline);
    // 只挑受支持的在线卷；快照里已离线的卷不参与补齐 → 视为完成。
    let start_offline = Snapshot {
        volumes: vec![offline_now],
        ..Snapshot::default()
    };
    let outcome = RefreshCoordinator::complete_missing(&start_offline, &|_| None, &mut |_| {
        RefreshOutcome::Completed
    });
    assert_eq!(outcome, RefreshOutcome::Completed);
    // 对得上：按本次 dispatch 的结果
    let outcome = RefreshCoordinator::complete_missing(
        &start,
        &|id| (id == "VOL-A").then(|| missing.clone()),
        &mut |_| RefreshOutcome::Completed,
    );
    assert_eq!(outcome, RefreshOutcome::Completed);
    let failed = RefreshCoordinator::complete_missing(
        &start,
        &|id| (id == "VOL-A").then(|| missing.clone()),
        &mut |_| RefreshOutcome::Cancelled,
    );
    assert_eq!(failed, RefreshOutcome::Cancelled);
    // 已完整索引（generation > 0 且无 index_error）的卷不是补齐目标 → 不派发、返回 Completed
    let complete = disk("VOL-A", "F:\\");
    let outcome = RefreshCoordinator::complete_missing(
        &Snapshot {
            volumes: vec![complete],
            ..Snapshot::default()
        },
        &|_| None,
        &mut |_| panic!("不应派发已完整索引的卷"),
    );
    assert_eq!(outcome, RefreshOutcome::Completed);
}
