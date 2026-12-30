//! `crates/spacelume-core/src/win/ntfs.rs` 的单元测试。

use super::*;
use crate::error::SpacelumeError;
use crate::test_support::TempDir;
use std::fs;
use std::path::Path;

fn write(path: &str, bytes: &[u8]) {
    fs::write(Path::new(path), bytes).expect("写入合成测试文件");
}

#[test]
fn normalize_and_path_helpers() {
    assert_eq!(normalize(""), "");
    assert_eq!(normalize("   "), "");
    assert_eq!(normalize("relative\\path"), "");
    assert_eq!(normalize("C:"), "");
    assert_eq!(normalize("C:foo"), "");
    assert_eq!(normalize("C:\\a\\b:stream"), "");
    assert_eq!(normalize("C:\\a\\b?c"), "");
    assert_eq!(normalize("C:\\a\\b*"), "");
    assert_eq!(
        normalize("  \"c:/Windows/System32/\"  "),
        "C:\\Windows\\System32"
    );
    assert_eq!(normalize("c:\\"), "C:\\");
    assert_eq!(normalize("C:\\a\\..\\b"), "C:\\b");
    assert_eq!(root("c:\\abc"), "C:\\");
    assert_eq!(root("abc"), "");
    assert!(is_drive_path("C:\\x"));
    assert!(!is_drive_path("C:"));
    assert!(!is_drive_path("1:\\x"));
    assert!(same("C:\\A\\", "c:\\a"));
    assert!(!same("", ""));
    assert!(under("C:\\A\\B\\c", "c:\\a"));
    assert!(!under("C:\\A", "C:\\A"));
    assert!(inside("C:\\A", "c:\\a\\"));
    assert!(!under("C:\\AB\\c", "C:\\A"));
    assert_eq!(extended("C:\\x"), "\\\\?\\C:\\x");
    assert_eq!(combine("C:\\x", "y"), "C:\\x\\y");
    assert_eq!(combine("C:\\", "y"), "C:\\y");
}

#[test]
fn message_known_codes_and_fallback() {
    assert_eq!(message(2), "文件不存在");
    assert_eq!(message(3), "路径不存在");
    assert_eq!(message(5), "访问受限");
    assert_eq!(message(32), "文件正被使用");
    assert_eq!(message(995), "操作已取消");
    // 未知码回退系统消息或兜底文本，必须非空。
    assert!(!message(0x7FFF_FFFE).is_empty());
}

#[test]
fn indirect_masks() {
    assert!(indirect(REPARSE));
    assert!(indirect(OFFLINE));
    assert!(indirect(0x0004_0000));
    assert!(indirect(0x0040_0000));
    assert!(indirect(0x0010_0000));
    assert!(!indirect(
        READ_ONLY | HIDDEN | SYSTEM_ATTR | DIRECTORY_FLAG | 0x20 | 0x2000
    ));
    assert_eq!(SPARSE, 0x200);
    assert_eq!(COMPRESSED, 0x800);
    assert_eq!(ENCRYPTED, 0x4000);
}

#[test]
fn enumerate_and_fact_on_synthetic_tree() {
    let tree = TempDir::new("enum");
    let hello = tree.child("hello.txt");
    let sub = tree.child("sub");
    let nested = combine(&sub, "nested.bin");
    write(&hello, b"hello");
    fs::create_dir(&sub).expect("创建子目录");
    write(&nested, &[7u8; 10]);

    // enumerate：路径、大小、mtime、属性都来自 FindFirstFileExW。
    let items = enumerate(&tree.norm).expect("枚举合成目录");
    let by_name = |n: &str| items.iter().find(|i| i.name == n).expect("应有该目录项");
    let h = by_name("hello.txt");
    assert_eq!(h.path, hello);
    assert_eq!(h.length, 5);
    assert!(h.modified > 0);
    assert!(!h.directory());
    assert!(!h.indirect());
    assert!(!indirect(h.flags));
    assert!(h.batch_fact.is_none());
    let s = by_name("sub");
    assert!(s.directory());
    assert_eq!(s.path, sub);
    assert!(items.iter().all(|i| i.name != "." && i.name != ".."));

    // fact：文件 ID（低/高 64 位）、属性、时间、硬链接数。
    let f = fact(&hello).expect("读取合成文件事实");
    assert_eq!(f.size, 5);
    assert!(f.allocated >= 5);
    assert!(f.key.volume != 0);
    assert!(f.key.low != 0);
    assert_eq!(f.links, 1);
    assert!(!f.folder());
    assert_eq!(f.flags, h.flags);
    assert_eq!(f.modified, h.modified);
    assert!(f.created > 0 && f.changed > 0);
    let tag = f.tag_key();
    assert_eq!(tag.len(), 66);
    assert_eq!(&tag[16..17], "-");
    assert_eq!(&tag[49..50], "-");
    assert_eq!(try_tag(&hello), tag);
    assert_eq!(try_tag(&tree.child("missing.txt")), "");
    assert_eq!(f.key.to_string().len(), 49);

    // 子目录也是合法事实；枚举不会递归（只看到一层）。
    let sf = fact(&sub).expect("读取子目录事实");
    assert!(sf.folder());
    assert!(items.iter().all(|i| i.name != "nested.bin"));
    assert_eq!(enumerate(&sub).expect("枚举子目录").len(), 1);

    // FinalName 与规范化路径一致（大小写不敏感比较，避免盘符大小写差异）。
    let handle = open(&hello).expect("打开合成文件");
    let fin = final_name(&handle).expect("读取最终路径");
    assert!(same(&fin, &hello), "{fin} vs {hello}");

    // 不存在的目录：FindFirstFileExW 只把 ERROR_FILE_NOT_FOUND(2) 当空表，
    // 不存在路径通常得到 ERROR_PATH_NOT_FOUND(3) 并返回 Win32 错误。
    assert!(matches!(
        enumerate(&tree.child("no_such_dir")),
        Err(SpacelumeError::Win32 { code: 2 | 3, .. })
    ));
    assert!(matches!(enumerate("relative"), Err(SpacelumeError::Io(_))));
    assert!(matches!(open("relative"), Err(SpacelumeError::Io(_))));
}

#[test]
fn hardlink_shares_identity_and_reports_links() {
    let tree = TempDir::new("link");
    let a = tree.child("a.txt");
    let b = tree.child("b.txt");
    write(&a, b"hardlink-payload");
    if let Err(_e) = fs::hard_link(&a, &b) {
        // 临时目录所在文件系统不支持硬链接（如某些 FAT/exFAT 挂载）→ 条件化跳过。
        return;
    }
    let fa = fact(&a).expect("读取硬链接原件事实");
    let fb = fact(&b).expect("读取硬链接副本事实");
    assert_eq!(fa.key, fb.key, "硬链接必须共享文件 ID");
    assert_eq!(fa.links, 2);
    assert_eq!(fb.links, 2);
    assert_eq!(fa.size, fb.size);
    let items = enumerate(&tree.norm).expect("枚举含硬链接的目录");
    assert_eq!(items.iter().filter(|i| i.length == 16).count(), 2);
    assert!(items.iter().all(|i| !i.indirect()));
}

#[test]
fn reparse_junction_is_indirect_and_rejected_by_fact() {
    let tree = TempDir::new("junction");
    let target = tree.child("target");
    let link = tree.child("junction");
    fs::create_dir(&target).expect("创建联接目标目录");
    write(&combine(&target, "inside.txt"), b"x");

    // 目录联接不需要管理员权限；创建失败（受限环境）则条件化跳过。
    let created = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J", &link, &target])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !created {
        return;
    }
    let items = enumerate(&tree.norm).expect("枚举含联接的目录");
    let junction = items
        .iter()
        .find(|i| i.name == "junction")
        .expect("应看到联接目录项");
    assert!(junction.directory());
    assert!((junction.flags & REPARSE) != 0, "联接必须带重解析点属性");
    assert!(junction.indirect());
    // Fact 的 Open 带 OPEN_REPARSE_POINT、不跟随联接；Indirect 检查会拒绝它。
    let err = fact(&link).expect_err("联接必须被 Fact 拒绝");
    assert!(matches!(err, SpacelumeError::Io(_)));
    // 枚举不跟随联接进入目标（目标内容 inside.txt 只在 target 下，不会以 junction 前缀出现）。
    assert!(items.iter().all(|i| i.path != combine(&link, "inside.txt")));
    // 清理联接自身（remove_dir 对目录重解析点只删链接本身，不跟随目标）。
    let _ = fs::remove_dir(&link);
    assert!(Path::new(&target).is_dir(), "联接目标必须保留");
}

#[test]
fn alternate_data_stream_detected_when_supported() {
    let tree = TempDir::new("ads");
    let file = tree.child("plain.txt");
    write(&file, b"base");
    assert!(!other_streams(&file).expect("查询默认文件流"));
    let ads = format!("{file}:extra");
    if fs::write(&ads, b"hidden").is_err() {
        return; // 文件系统不支持 ADS → 跳过
    }
    // 注意：其他流挂在同一普通文件上；默认流不受影响。
    assert!(other_streams(&file).expect("查询 ADS"));
}

#[test]
fn safe_parents_checks_tree_and_rejects_bad_names() {
    let tree = TempDir::new("safe");
    let sub = tree.child("a");
    fs::create_dir_all(combine(&sub, "b")).expect("创建嵌套目录");
    let file = combine(&combine(&sub, "b"), "c.txt");
    write(&file, b"ok");
    assert!(safe_parents(&tree.norm, true).is_ok());
    assert!(safe_parents(&file, true).is_ok());
    assert!(safe_parents(&file, false).is_ok());
    // 尾部点/空格的段被拒绝（即使盘上不一定存在）。
    let bad = format!("{}\\bad.\\x", tree.norm);
    assert!(matches!(
        safe_parents(&bad, true),
        Err(SpacelumeError::InvalidData(_))
    ));
    let bad_space = format!("{}\\bad \\x", tree.norm);
    assert!(matches!(
        safe_parents(&bad_space, true),
        Err(SpacelumeError::InvalidData(_))
    ));
    // 相对路径 / 非盘符路径被拒绝。
    assert!(safe_parents("relative\\x", true).is_err());
    // 不存在的父级：GetFileAttributesW 失败 → Win32。
    let missing = combine(&tree.child("missing_dir"), "x.txt");
    assert!(matches!(
        safe_parents(&missing, true),
        Err(SpacelumeError::Win32 { .. })
    ));
    // 父级是文件（非目录）→ InvalidData("父级不是目录")。
    let under_file = combine(&file, "child.txt");
    assert!(matches!(
        safe_parents(&under_file, true),
        Err(SpacelumeError::InvalidData(msg)) if msg.contains("父级不是目录")
    ));
    // include_file = false 只看父级链，不要求末尾文件存在（由数据库检查自己读属性）。
    let ghost = combine(&sub, "ghost.db");
    assert!(safe_parents(&ghost, false).is_ok());
}

#[test]
fn volume_read_is_read_only_and_plausible() {
    let tree = TempDir::new("vol");
    let v = volume_at(&tree.norm).expect("读取卷信息");
    assert!(!v.id.is_empty());
    assert!(v.root.len() == 3 && v.root.ends_with(":\\"));
    assert!(v.online);
    assert!(!v.format.is_empty());
    assert!(v.total > 0);
    assert!(v.free >= 0 && v.free <= v.total);
    assert!(v.available >= 0 && v.available <= v.total);
    assert!(v.cluster >= 0);
    assert!(v.last_seen > 0);
    let cap = v.capacity.as_ref().expect("Refresh 必须写入容量证据");
    eprintln!(
        "[win-test] volume root={} fs={} total={} free={} available={} cluster={} native_capacity={} caller_only={}",
        v.root, v.format, v.total, v.free, v.available, v.cluster, cap.native, cap.caller_only
    );
    assert_eq!(cap.caller_only, !cap.native);
    if cap.native {
        assert!(cap.caller_total > 0);
    } else {
        assert!(cap.note.contains("总量仅反映当前账户"));
    }
    let label = v.label.clone();
    assert_eq!(label, clean_text(&label));
    // 驱动器列表包含当前卷（只读查询）。
    let all = drives();
    assert!(all.iter().any(|d| d.id == v.id), "Drives 应包含当前测试卷");
    assert!(all.iter().all(|d| d.online && d.last_seen > 0));
    // 不存在的盘符或不合法路径 → Io 错误。
    assert!(matches!(volume_at("relative"), Err(SpacelumeError::Io(_))));
}
