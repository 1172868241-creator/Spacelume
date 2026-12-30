//! `crates/spacelume-core/src/model/startup_state.rs` 的单元测试。

use super::*;

fn disk(id: &str, root: &str, online: bool) -> Volume {
    Volume {
        id: id.to_owned(),
        root: root.to_owned(),
        online,
        ..Volume::default()
    }
}

#[test]
fn startup_state_holds_snapshot_preferences_and_flag() {
    let mut prefs = CiMap::new();
    prefs.insert(
        "App1",
        Preference {
            id: "App1".into(),
            tags: "应用".into(),
            ..Preference::default()
        },
    );
    let state = StartupState::new(Snapshot::default(), prefs, false);
    assert!(state.preferences.get("app1").is_some());
    assert!(!state.unresolved_jobs);
}

#[test]
fn startup_volumes_defers_until_reader_finishes_then_applies() {
    let snapshot = Snapshot {
        volumes: vec![disk("C:", "C:\\", false)],
        ..Snapshot::default()
    };
    let mut startup = StartupVolumes::new(move || {
        std::thread::sleep(std::time::Duration::from_millis(40));
        vec![disk("C:", "C:\\", true)]
    });
    let mut snap = snapshot;
    // 刚启动几乎必然还没跑完 → 置 pending、返回 false
    let first = startup.apply_or_defer(&mut snap);
    if !first {
        assert!(snap.volumes[0].connection_pending);
        let mut done = false;
        for _ in 0..2000 {
            if startup.apply_or_defer(&mut snap) {
                done = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(done, "后台读完卷后应成功合并");
    }
    assert!(snap.volumes[0].online);
    assert!(!snap.volumes[0].connection_pending);
    assert!(startup.reading().is_none());
}

#[test]
fn panicking_reader_never_completes() {
    let mut snap = Snapshot {
        volumes: vec![disk("C:", "C:\\", true)],
        ..Snapshot::default()
    };
    let mut startup = StartupVolumes::new(|| panic!("模拟读取卷失败"));
    let mut applied = false;
    for _ in 0..2000 {
        if startup.apply_or_defer(&mut snap) {
            applied = true;
            break;
        }
        if startup.reading().is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(!applied, "线程 panic 不能当作读取完成");
    assert!(snap.volumes[0].connection_pending);
}
