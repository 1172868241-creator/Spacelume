//! `crates/spacelume-core/src/model/models.rs` 的单元测试。

use super::*;

#[test]
fn info_id_is_sha256_prefix_lowercase() {
    // SHA256(UTF8("SPACELUME")) 的前 16 字节小写 hex
    let id = Info::id("Spacelume");
    assert_eq!(id, Info::id("SPACELUME"));
    assert_eq!(id, Info::id("spacelume"));
    assert_eq!(id.len(), 32);
    assert!(
        id.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    // 用独立计算的 SHA256 前 16 字节核对
    let mut h = Sha256::new();
    h.update(b"SPACELUME");
    let d = h.finalize();
    let expected: String = d.iter().take(16).map(|b| format!("{b:02x}")).collect();
    assert_eq!(id, expected);
}

#[test]
fn info_bytes_and_duration() {
    assert_eq!(Info::bytes(None, 1), "未核实");
    assert_eq!(Info::bytes(Some(0), 1), "0 B");
    assert_eq!(Info::bytes(Some(1023), 1), "1,023 B");
    assert_eq!(Info::bytes(Some(1024), 1), "1 KiB");
    assert_eq!(Info::bytes(Some(1536), 1), "1.5 KiB");
    assert_eq!(Info::bytes(Some(1024 * 1024), 1), "1 MiB");
    assert_eq!(Info::bytes(Some(1_572_864), 2), "1.5 MiB");
    // 1.009765625 MiB：1 位小数 "1.0" 去尾零 → "1"
    assert_eq!(Info::bytes(Some(1024 * 1024 + 1024 * 10), 1), "1 MiB");
    // 1.099609375 MiB：2 位小数 "1.10" 去尾零 → "1.1"
    assert_eq!(Info::bytes(Some(1024 * 1024 + 1024 * 102), 2), "1.1 MiB");
    assert_eq!(Info::bytes(Some(1 << 30), 1), "1 GiB");
    assert_eq!(Info::bytes(Some(1i64 << 40), 1), "1 TiB");
    assert_eq!(Info::signed(2048), "+2 KiB");
    assert_eq!(Info::signed(-2048), "-2 KiB");

    assert_eq!(Info::duration(0), "0 秒");
    assert_eq!(Info::duration(-5), "0 秒");
    assert_eq!(Info::duration(999), "不到 1 秒");
    assert_eq!(Info::duration(1000), "1 秒");
    assert_eq!(Info::duration(59_000), "59 秒");
    assert_eq!(Info::duration(60_000), "1 分");
    assert_eq!(Info::duration(61_000), "1 分 1 秒");
    assert_eq!(Info::duration(3_600_000), "1 时");
    assert_eq!(Info::duration(3_660_000), "1 时 1 分");
    assert_eq!(Info::duration(7_320_000), "2 时 2 分");
}

#[test]
fn info_clean_filters_controls_and_limits() {
    assert_eq!(Info::clean("  ", 10), "");
    assert_eq!(Info::clean("\u{202e}\u{202d}名称\n", 10), "名称");
    assert_eq!(Info::clean("a\u{0}b\u{1f}c", 10), "abc");
    assert_eq!(Info::clean("abcdef", 3), "abc");
    // 标量截断不会拆开代理对
    assert_eq!(Info::clean("😀😀😀", 2), "😀😀");
    assert_eq!(Info::clean("  前后空白\t", 20), "前后空白");
}

#[test]
fn json_round_trip_and_errors() {
    let pref = Preference {
        id: "app1".into(),
        tags: "工作,应用".into(),
        ..Preference::default()
    };
    let json = Info::json(&pref).expect("序列化成功");
    // 中文不转义；snake_case 字段
    assert!(json.contains("工作,应用"));
    assert!(json.contains("\"manual_exe\":\"\""));
    let back: Preference = Info::read(&json).expect("反序列化成功");
    assert_eq!(back, pref);
    assert_eq!(
        Info::read::<Preference>("   ").unwrap_err().to_string(),
        "数据无效：JSON 内容为空。"
    );
    assert_eq!(
        Info::read::<Preference>("{bad").unwrap_err().to_string(),
        "数据无效：JSON 内容无法读取。"
    );
}

#[test]
fn volume_helpers() {
    let mut v = Volume {
        id: "c:".into(),
        root: "C:\\".into(),
        format: "NTFS".into(),
        online: true,
        total: 1000,
        free: 400,
        available: 380,
        generation: 2,
        measured: 500,
        ..Volume::default()
    };
    assert_eq!(v.name(), "C:");
    assert_eq!(v.used(), 600);
    assert_eq!(v.text(), "C:  380 B 可用");
    assert!(v.supported() && v.can_change());
    assert_eq!(v.difference(), Some(100));
    let cap = DiskCapacity {
        caller_only: true,
        ..DiskCapacity::default()
    };
    v.capacity = Some(cap);
    assert!(!v.whole_volume_known());
    assert_eq!(v.used(), 620);
    assert_eq!(v.difference(), None);

    // AdoptSpace 只取空间字段，不改代/规则/错误
    let now = Volume {
        root: "D:\\".into(),
        format: "FAT32".into(),
        online: true,
        total: 2000,
        free: 100,
        available: 100,
        last_seen: 7,
        index_error: Some("x".into()),
        ..Volume::default()
    };
    v.adopt_space(&now);
    assert_eq!(v.root, "D:\\");
    assert_eq!(v.total, 2000);
    assert_eq!(v.format, "FAT32");
    assert_eq!(v.generation, 2);
    assert_eq!(v.last_seen, 7);

    let offline = Volume {
        root: "E:\\".into(),
        online: false,
        ..Volume::default()
    };
    assert_eq!(offline.text(), "E:  已离线");
    assert!(!offline.supported());
    assert_eq!(Volume::default().name(), "?");
}

#[test]
fn root_info_and_installed_helpers() {
    let mut r = RootInfo {
        path: "C:\\Apps\\Foo".into(),
        vol_id: "C:".into(),
        bytes: Some(4096),
        skip: 1,
        ..RootInfo::default()
    };
    assert_eq!(r.role, "应用本体");
    assert_eq!(r.size(), "4 KiB");
    assert_eq!(r.drive(), "C:");
    assert_eq!(RootInfo::default().drive(), "位置未知");
    r.reset();
    assert_eq!(r.bytes, None);
    assert_eq!(r.status, "待扫描");
    assert_eq!(r.size(), "未核实");

    let a = Installed {
        id: "app1".into(),
        name: "demo工具".into(),
        roots: vec![
            RootInfo {
                path: "C:\\Demo\\a".into(),
                vol_id: "C:".into(),
                role: "应用本体".into(),
                bytes: Some(100),
                ..RootInfo::default()
            },
            RootInfo {
                path: "D:\\Demo\\b".into(),
                vol_id: "d:".into(),
                role: "应用本体".into(),
                bytes: Some(50),
                historical: true,
                ..RootInfo::default()
            },
            RootInfo {
                path: "C:\\Demo\\c".into(),
                vol_id: "C:".into(),
                role: "已知主程序".into(),
                ..RootInfo::default()
            },
        ],
        ..Installed::default()
    };
    assert_eq!(a.kind, "桌面应用");
    assert_eq!(a.badge(), "D");
    assert_eq!(Installed::default().badge(), "?");
    assert_eq!(a.size_on(None, false), Some(100));
    // 历史位置只在 history=true 时计入；否则该卷没有可选位置 → None
    assert_eq!(a.size_on(Some("d:"), false), None);
    assert_eq!(a.size_on(Some("D:"), true), Some(50));
    // 无字节的位置不计入 SizeOn（第三根无字节）
    assert_eq!(a.size_on(Some("C:"), true), Some(100));
    assert!(a.has_gap(None));
    assert!(a.has_gap(Some("D:")));
    assert!(a.on(""));
    assert!(a.on("d:"));
    assert!(!a.on("E:"));
    let keys: Vec<String> = a
        .selected(Some("C:"), false)
        .map(|r| r.path.clone())
        .collect();
    assert_eq!(keys, vec!["C:\\Demo\\a", "C:\\Demo\\c"]);
    assert_eq!(a.copy(), a);
}

#[test]
fn preference_tag_list_follows_old_split_and_dedupe() {
    let mut p = Preference {
        tags: " 工作，应用;工作；  ;、游戏\r\n ".into(),
        ..Preference::default()
    };
    assert_eq!(p.tag_list(), vec!["工作", "应用", "游戏"]);
    // Clean 去控制字符、长度 35 截断
    let long = "a".repeat(50);
    let p2 = Preference {
        tags: long.to_string(),
        ..Preference::default()
    };
    assert_eq!(p2.tag_list(), vec!["a".repeat(35)]);
    // 最多 20 个
    let many: Vec<String> = (0..30).map(|i| format!("t{i}")).collect();
    let p3 = Preference {
        tags: many.join(","),
        ..Preference::default()
    };
    assert_eq!(p3.tag_list().len(), 20);
    assert_eq!(Preference::default().tag_list(), Vec::<String>::new());

    // bind_added：移除已脱离 Folders 的锚点，保留/新增与 Folders 对应的锚点
    p.folders = vec!["C:\\a".into(), "C:\\b".into()];
    p.anchors = vec![
        FolderAnchor {
            path: "C:\\a".into(),
            volume: "C:".into(),
            entity: "old-a".into(),
        },
        FolderAnchor {
            path: "C:\\gone".into(),
            volume: "C:".into(),
            entity: "gone".into(),
        },
    ];
    let mut calls = Vec::new();
    p.bind_added(|f| {
        calls.push(f.to_owned());
        Ok(FolderAnchor {
            path: f.to_owned(),
            volume: "C:".into(),
            entity: format!("new:{f}"),
        })
    })
    .unwrap();
    assert_eq!(calls, vec!["C:\\b"]);
    assert_eq!(p.anchors.len(), 2);
    assert_eq!(p.anchors[0].path, "C:\\a");
    assert_eq!(p.anchors[1].entity, "new:C:\\b");
}

#[test]
fn folder_anchor_mapped_uses_online_volume_root() {
    let volumes = vec![
        Volume {
            id: "c:".into(),
            root: "C:\\".into(),
            online: true,
            ..Volume::default()
        },
        Volume {
            id: "D:".into(),
            root: "D:\\".into(),
            online: false,
            ..Volume::default()
        },
    ];
    let a = FolderAnchor {
        path: "C:\\Tools\\app".into(),
        volume: "C:".into(),
        entity: "k".into(),
    };
    assert_eq!(a.mapped(&volumes).as_deref(), Some("C:\\Tools\\app"));
    let off = FolderAnchor {
        path: "D:\\Tools\\app".into(),
        volume: "D:".into(),
        entity: "k".into(),
    };
    assert_eq!(off.mapped(&volumes), None);
    let rel = FolderAnchor {
        path: "Tools\\app".into(),
        volume: "C:".into(),
        entity: "k".into(),
    };
    assert_eq!(rel.mapped(&volumes), None);
}

#[test]
fn snapshot_refresh_online_and_gap_history() {
    let mut snapshot = Snapshot {
        volumes: vec![Volume {
            id: "C:".into(),
            root: "C:\\".into(),
            online: false,
            generation: 3,
            index_root: "C:\\".into(),
            total: 100,
            free: 40,
            ..Volume::default()
        }],
        apps: vec![Installed {
            id: "a".into(),
            name: "App".into(),
            roots: vec![RootInfo {
                path: "C:\\Apps\\App".into(),
                vol_id: "C:".into(),
                ..RootInfo::default()
            }],
            ..Installed::default()
        }],
        ..Snapshot::default()
    };
    // 未连接：标离线、位置历史化
    snapshot.refresh_online(&[]);
    assert!(!snapshot.volumes[0].online);
    assert!(snapshot.apps[0].roots[0].historical);

    // 重新连接（同根）：恢复在线、取空间读数、NeedsCheck + 提示，历史标记保持
    let now = Volume {
        id: "c:".into(),
        root: "D:\\".into(), // 同 Id 但根不同 → IndexError
        online: true,
        total: 200,
        free: 50,
        available: 50,
        generation: 99,
        ..Volume::default()
    };
    snapshot.refresh_online(&[now]);
    let d = snapshot.drive("C:").unwrap();
    assert!(d.online);
    assert_eq!(d.total, 200);
    assert_eq!(d.generation, 3, "AdoptSpace 不覆盖索引代");
    assert_eq!(d.index_error.as_deref(), Some("盘符已变更，请重新核对"));
    assert!(d.needs_check);
    assert!(!d.connection_pending);

    // 新增卷被追加，在线卷排前，根路径按大小写不敏感排序
    let extra = Volume {
        id: "E:".into(),
        root: "E:\\".into(),
        online: true,
        ..Volume::default()
    };
    snapshot.refresh_online(&[
        Volume {
            id: "C:".into(),
            root: "C:\\".into(),
            online: true,
            generation: 4,
            index_root: "C:\\".into(),
            ..Volume::default()
        },
        extra,
    ]);
    let roots: Vec<&str> = snapshot.volumes.iter().map(|v| v.root.as_str()).collect();
    assert_eq!(roots, vec!["C:\\", "E:\\"]);
    // 这次根一致且在线：不再报错，既有 index_error 字段保持不变（不清除）
    let d = snapshot.drive("C:").unwrap();
    assert_eq!(d.index_error.as_deref(), Some("盘符已变更，请重新核对"));
    assert!(!d.connection_pending);

    // 根目录前缀不匹配 → 位置历史化
    let mut s2 = Snapshot {
        volumes: vec![Volume {
            id: "C:".into(),
            root: "C:\\".into(),
            online: true,
            ..Volume::default()
        }],
        apps: vec![Installed {
            id: "a".into(),
            name: "App".into(),
            roots: vec![RootInfo {
                path: "D:\\Elsewhere\\App".into(),
                vol_id: "C:".into(),
                ..RootInfo::default()
            }],
            ..Installed::default()
        }],
        ..Snapshot::default()
    };
    s2.refresh_online(&s2.volumes.clone());
    assert!(s2.apps[0].roots[0].historical);
    assert_eq!(s2.get("A").map(|a| a.id.as_str()), Some("a"));
    assert!(s2.stamp().is_none());
    let mut s3 = Snapshot {
        saved: 123,
        ..Snapshot::default()
    };
    s3 = s3.copy();
    assert_eq!(s3.stamp(), Some(123));
}

#[test]
fn snapshot_refresh_online_keeps_swapped_volumes_cached_separately() {
    let drive_a = Volume {
        id: "GUID-A".into(),
        root: "G:\\".into(),
        label: "移动硬盘 A".into(),
        online: true,
        generation: 5,
        revision: 3,
        index_root: "G:\\".into(),
        journal: 11,
        cursor: 222,
        total: 1000,
        free: 400,
        ..Volume::default()
    };
    let system = Volume {
        id: "SYS-GUID-0001".into(),
        root: "C:\\".into(),
        label: "系统盘".into(),
        online: true,
        generation: 3,
        index_root: "C:\\".into(),
        total: 500,
        free: 100,
        ..Volume::default()
    };
    let mut snapshot = Snapshot {
        volumes: vec![drive_a.clone(), system.clone()],
        apps: vec![Installed {
            id: "old-app".into(),
            name: "A 盘应用".into(),
            roots: vec![RootInfo {
                path: "G:\\Apps\\Old".into(),
                vol_id: drive_a.id.clone(),
                ..RootInfo::default()
            }],
            ..Installed::default()
        }],
        ..Snapshot::default()
    };

    // 换成 B 盘（不同卷 Id 但同样挂载到 G:）：A 保留离线缓存，不清空、不丢索引代与游标。
    let drive_b = Volume {
        id: "GUID-B".into(),
        root: "G:\\".into(),
        label: "移动硬盘 B".into(),
        online: true,
        generation: 0,
        total: 4000,
        free: 1500,
        ..Volume::default()
    };
    snapshot.refresh_online(&[system.clone(), drive_b]);
    assert_eq!(
        snapshot.volumes.len(),
        3,
        "A/B 两条同盘符缓存 + 系统盘都应保留"
    );
    let a_off = snapshot.drive("GUID-A").expect("A 离线缓存保留");
    assert!(!a_off.online);
    assert_eq!(a_off.generation, 5, "离线缓存不得丢失索引代");
    assert_eq!(a_off.journal, 11);
    assert_eq!(a_off.cursor, 222);
    assert_eq!(a_off.label, "移动硬盘 A");
    assert!(
        snapshot.apps[0].roots[0].historical,
        "A 离线时其应用位置标历史"
    );
    let b_on = snapshot.drive("GUID-B").expect("B 作为新卷加入");
    assert!(b_on.online);
    assert_eq!(b_on.generation, 0, "B 首次出现无旧索引代，需全量");
    assert_eq!(b_on.total, 4000);
    assert_eq!(b_on.label, "移动硬盘 B");
    assert!(snapshot.volumes[0].online, "排序在线优先");

    // B 扫描过一轮后，再把 A 插回 G:：A 复用原代与游标（增量），B 保留自己的离线缓存。
    {
        let b_mut = snapshot
            .volumes
            .iter_mut()
            .find(|v| ci_eq(&v.id, "GUID-B"))
            .expect("B 记录");
        b_mut.generation = 7;
        b_mut.revision = 2;
        b_mut.index_root = "G:\\".into();
        b_mut.journal = 77;
        b_mut.cursor = 888;
    }
    let mut drive_a_again = drive_a.clone();
    drive_a_again.online = true;
    snapshot.refresh_online(&[system, drive_a_again]);
    let a_back = snapshot.drive("GUID-A").expect("A 回到在线");
    assert!(a_back.online);
    assert_eq!(a_back.generation, 5, "A 的旧索引代保留 → 走增量而非全量");
    assert_eq!(a_back.journal, 11);
    assert_eq!(a_back.cursor, 222);
    assert!(a_back.needs_check, "重新连接沿用旧核对提示");
    assert_eq!(a_back.check_note, "磁盘重新连接，显示上次结果");
    let b_off = snapshot.drive("GUID-B").expect("B 离线缓存保留");
    assert!(!b_off.online);
    assert_eq!(b_off.generation, 7, "B 的索引代与缓存同样保留");
    assert_eq!(b_off.journal, 77);
    assert_eq!(b_off.cursor, 888);
    assert_eq!(
        snapshot
            .volumes
            .iter()
            .filter(|v| ci_eq(&v.root, "G:\\") && v.online)
            .count(),
        1,
        "同一盘符同一时刻最多一个在线卷"
    );
}
#[test]
fn info_short_error_and_support_types() {
    let e = SpacelumeError::InvalidData("清单结构无效".into());
    assert_eq!(Info::short_error(&e), "清单结构无效");
    let io = SpacelumeError::Io(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "denied",
    ));
    assert_eq!(Info::short_error(&io), "没有访问权限");
    let missing = SpacelumeError::Io(std::io::Error::new(std::io::ErrorKind::NotFound, "nope"));
    assert_eq!(Info::short_error(&missing), "找不到该文件");

    let fp = ManagerFootprint {
        main: 10,
        index: 20,
        journals: 1,
        archives: 2,
        historical: 3,
        already_counted: 4,
        ..ManagerFootprint::default()
    };
    assert_eq!(fp.additional(), Some(32));
    assert_eq!(fp.copy(), fp);
    let bad = ManagerFootprint {
        main: 1,
        already_counted: 5,
        ..ManagerFootprint::default()
    };
    assert_eq!(bad.additional(), None);
    let overflow = ManagerFootprint {
        main: i64::MAX,
        index: 1,
        ..ManagerFootprint::default()
    };
    assert_eq!(overflow.additional(), None);

    let changes = VolumeChanges {
        new_files: 3,
        ..VolumeChanges::default()
    };
    assert_eq!(changes.copy().new_files, 3);
    let pkg = PackageCoverage {
        registered: 2,
        ..PackageCoverage::default()
    };
    assert_eq!(pkg.copy().registered, 2);
    let cap = DiskCapacity {
        note: "n".into(),
        ..DiskCapacity::default()
    };
    assert_eq!(cap.copy().note, "n");
}
