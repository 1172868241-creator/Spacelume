//! `crates/spacelume-core/src/win/disk_capacity.rs` 的单元测试。

use super::*;

fn vol() -> VolumeInfo {
    VolumeInfo {
        id: "\\\\?\\Volume{test}-00000000".into(),
        root: "C:\\".into(),
        label: "测试卷".into(),
        format: "NTFS".into(),
        online: true,
        removable: false,
        total: 1234,
        free: 500,
        available: 400,
        cluster: 0,
        last_seen: 1,
        capacity: None,
        journal: 0,
        cursor: 0,
        generation: 0,
    }
}

fn valid_units() -> DiskSpaceInformation {
    DiskSpaceInformation {
        total: 1000,
        free: 400,
        pool_unavailable: 0,
        caller_total: 800,
        available: 300,
        caller_pool_unavailable: 0,
        used: 550,
        reserved: 50,
        storage_reserve: 20,
        available_committed: 300,
        pool_available: 0,
        sectors_per_unit: 8,
        bytes_per_sector: 512,
    }
}

#[test]
fn apply_accepts_consistent_readings_and_verifies_reserve() {
    let mut v = vol();
    let s = valid_units();
    assert!(DiskReading::apply(&mut v, &s));
    let cluster = 8i64 * 512;
    assert_eq!(cluster, 4096);
    assert_eq!(v.total, 1000 * cluster);
    assert_eq!(v.free, 400 * cluster);
    assert_eq!(v.available, 300 * cluster);
    assert_eq!(v.cluster, cluster);
    let cap = v.capacity.expect("capacity evidence");
    assert!(cap.native);
    assert!(!cap.caller_only);
    assert_eq!(cap.caller_total, 800 * cluster);
    assert_eq!(cap.reserved, Some(50 * cluster));
    assert_eq!(cap.storage_reserve, Some(20 * cluster));
    assert_eq!(cap.file_system_used, Some(550 * cluster));
    assert_eq!(cap.note, "");
}

#[test]
fn apply_keeps_readings_but_skips_reserve_when_parts_do_not_reconcile() {
    let mut v = vol();
    let mut s = valid_units();
    s.used = 540; // 不等于 total - free - reserved
    assert!(DiskReading::apply(&mut v, &s));
    let cap = v.capacity.expect("capacity evidence");
    assert!(cap.native);
    assert_eq!(cap.reserved, None);
    assert_eq!(cap.storage_reserve, None);
    assert_eq!(cap.file_system_used, None);
    assert!(cap.note.contains("未能互相核验"));
    // 主读数仍写回。
    assert_eq!(v.total, 1000 * 4096);

    // storageReserve > reserved 也视为无法核验。
    let mut v2 = vol();
    let mut s2 = valid_units();
    s2.storage_reserve = 51;
    assert!(DiskReading::apply(&mut v2, &s2));
    assert_eq!(v2.capacity.expect("cap").reserved, None);

    // poolUnavailable != 0 同样不核验。
    let mut v3 = vol();
    let mut s3 = valid_units();
    s3.pool_unavailable = 1;
    assert!(DiskReading::apply(&mut v3, &s3));
    let cap3 = v3.capacity.as_ref().expect("cap");
    assert_eq!(cap3.reserved, None);
    assert_eq!(cap3.note, "系统分项与卷总量未能互相核验，暂不扣减保留量。");
}

#[test]
fn apply_rejects_invalid_or_overflowing_readings_without_mutation() {
    let bad_cases: Vec<DiskSpaceInformation> = vec![
        DiskSpaceInformation {
            total: 0,
            ..valid_units()
        },
        DiskSpaceInformation {
            free: 1001,
            ..valid_units()
        },
        DiskSpaceInformation {
            available: 801,
            ..valid_units()
        },
        DiskSpaceInformation {
            caller_total: 1001,
            free: 1200,
            available: 700,
            ..valid_units()
        },
        DiskSpaceInformation {
            available: 401,
            ..valid_units()
        },
        DiskSpaceInformation {
            sectors_per_unit: 0,
            ..valid_units()
        },
        DiskSpaceInformation {
            sectors_per_unit: 3,
            bytes_per_sector: 512,
            ..valid_units()
        }, // 1536 非 2 的幂
        DiskSpaceInformation {
            sectors_per_unit: 8192,
            bytes_per_sector: 512,
            total: 1,
            ..valid_units()
        }, // 4 MiB > 2 MiB 上限
        DiskSpaceInformation {
            total: u64::MAX,
            ..valid_units()
        }, // checked 乘法溢出
        DiskSpaceInformation {
            sectors_per_unit: u32::MAX,
            bytes_per_sector: u32::MAX,
            ..valid_units()
        },
    ];
    for (idx, s) in bad_cases.iter().enumerate() {
        let mut v = vol();
        let before = v.clone();
        assert!(!DiskReading::apply(&mut v, s), "case {idx} 应被拒绝");
        assert_eq!(v, before, "case {idx} 失败时不应修改卷");
    }
    // 边界：簇大小正好 512 与 2097152 可接受。
    let mut v = vol();
    let mut s = valid_units();
    s.sectors_per_unit = 1;
    s.bytes_per_sector = 512;
    assert!(DiskReading::apply(&mut v, &s));
    assert_eq!(v.cluster, 512);
    let mut v = vol();
    let mut s = valid_units();
    s.sectors_per_unit = 4096;
    s.bytes_per_sector = 512; // 2 MiB
    assert!(DiskReading::apply(&mut v, &s));
    assert_eq!(v.cluster, 2_097_152);
}

#[test]
fn fallback_only_exposes_caller_total() {
    let mut v = vol();
    DiskReading::fallback(&mut v, "扩展读数不可用（0x80070057）");
    let cap = v.capacity.expect("fallback capacity");
    assert!(cap.caller_only);
    assert!(!cap.native);
    assert_eq!(cap.caller_total, 1234);
    assert_eq!(cap.reserved, None);
    assert_eq!(cap.storage_reserve, None);
    assert_eq!(cap.file_system_used, None);
    assert_eq!(
        cap.note,
        "扩展读数不可用（0x80070057）。总量仅反映当前账户，整卷已用量及保留量未核实。"
    );
    // Fallback 不改动 GetDiskFreeSpaceExW 已有读数。
    assert_eq!(v.total, 1234);
    assert_eq!(v.free, 500);
}

#[test]
fn refresh_on_real_volume_yields_some_evidence() {
    // 只读遍历当前测试临时目录所在卷（不写盘）。
    let root = crate::win::ntfs::normalize(&std::env::temp_dir().to_string_lossy());
    if !crate::win::ntfs::is_drive_path(&root) {
        return;
    }
    let Ok(mut v) = crate::win::ntfs::volume_at(&root) else {
        return;
    };
    DiskReading::refresh(&mut v);
    let cap = v.capacity.expect("刷新后必须有容量证据");
    if cap.native {
        assert!(!cap.caller_only);
        assert!(v.cluster >= 512);
        assert_eq!(cap.caller_total, v.total.min(cap.caller_total));
    } else {
        assert!(cap.caller_only);
        assert!(cap.note.contains("总量仅反映当前账户"));
        assert_eq!(cap.caller_total, v.total);
    }
}
