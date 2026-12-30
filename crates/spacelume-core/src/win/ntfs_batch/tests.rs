//! `crates/spacelume-core/src/win/ntfs_batch.rs` 的单元测试。

use super::*;
use crate::win::cancel::is_cancelled_error;
use crate::win::ntfs::{self, DIRECTORY_FLAG};
use std::fs;

/// 合成一条 `FILE_ID_EXTD_DIR_INFO` 记录（88 字节头 + UTF-16 文件名，补齐到 8 字节）。
///
/// 参数逐一对应记录字段（显式写出便于核对布局），测试构造器允许超过 clippy 的参数数阈值。
#[allow(clippy::too_many_arguments)]
fn entry_bytes(
    name: &str,
    file_low: u64,
    file_high: u64,
    flags: u32,
    reparse_tag: u32,
    length: i64,
    allocated: i64,
    modified: i64,
    next: u32,
) -> Vec<u8> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let name_len = units.len() * 2;
    let mut v = vec![0u8; 88];
    v[0..4].copy_from_slice(&next.to_le_bytes());
    v[8..16].copy_from_slice(&111i64.to_le_bytes()); // CreationTime
    v[24..32].copy_from_slice(&modified.to_le_bytes()); // LastWriteTime
    v[32..40].copy_from_slice(&222i64.to_le_bytes()); // ChangeTime
    v[40..48].copy_from_slice(&length.to_le_bytes()); // EndOfFile
    v[48..56].copy_from_slice(&allocated.to_le_bytes()); // AllocationSize
    v[56..60].copy_from_slice(&flags.to_le_bytes()); // FileAttributes
    v[60..64].copy_from_slice(&(name_len as u32).to_le_bytes()); // FileNameLength
    v[68..72].copy_from_slice(&reparse_tag.to_le_bytes()); // ReparsePointTag
    v[72..80].copy_from_slice(&file_low.to_le_bytes());
    v[80..88].copy_from_slice(&file_high.to_le_bytes());
    for u in &units {
        v.extend_from_slice(&u.to_le_bytes());
    }
    while v.len() % 8 != 0 {
        v.push(0);
    }
    v
}

/// 组装两条记录：`first` 的 next 指向 `second` 起始，`second` 的 next=0。
fn two_entries(first_name: &str, second_name: &str) -> Vec<u8> {
    let first_len_guess = {
        let mut n = 88 + first_name.encode_utf16().count() * 2;
        while n % 8 != 0 {
            n += 1;
        }
        n
    };
    let mut block = entry_bytes(
        first_name,
        0x1234,
        0,
        0x20,
        0,
        100,
        4096,
        333,
        first_len_guess as u32,
    );
    assert_eq!(block.len(), first_len_guess);
    block.extend_from_slice(&entry_bytes(
        second_name,
        0x5678,
        0,
        0x10 | 0x20,
        0,
        0,
        0,
        444,
        0,
    ));
    block
}

#[test]
fn decode_reads_names_sizes_times_flags_and_batch_facts() {
    let block = two_entries("alpha.txt", "sub");
    let mut rows = Vec::new();
    let ok = NtfsBatch::decode(
        &block,
        "C:\\Test",
        0x99,
        &mut rows,
        &CancelToken::new(),
        MAX_ITEMS,
    )
    .expect("不取消不应 Err");
    assert!(ok);
    assert_eq!(rows.len(), 2);
    let a = &rows[0];
    assert_eq!(a.name, "alpha.txt");
    assert_eq!(a.path, "C:\\Test\\alpha.txt");
    assert_eq!(a.flags, 0x20);
    assert_eq!(a.length, 100);
    assert_eq!(a.modified, 333);
    assert!(!a.directory());
    assert!(!a.indirect());
    let fa = a.batch_fact.as_ref().expect("常规单链接文件应可走快速路径");
    assert_eq!(
        fa.key,
        FileKey {
            volume: 0x99,
            low: 0x1234,
            high: 0
        }
    );
    assert_eq!(fa.size, 100);
    assert_eq!(fa.allocated, 4096);
    assert_eq!(fa.created, 111);
    assert_eq!(fa.changed, 222);
    assert_eq!(fa.modified, 333);
    assert_eq!(fa.links, 1);

    let d = &rows[1];
    assert_eq!(d.name, "sub");
    assert!(d.directory());
    assert_eq!(d.length, 0);
    // `eligible` 的 flags 白名单不含 DIRECTORY_FLAG(0x10)：目录不走批读事实，
    // 调用方对目录走完整句柄 `fact`。
    assert!(d.batch_fact.is_none());
}

#[test]
fn decode_skips_dot_names_and_drops_eligibility_for_special_entries() {
    // "." 与 ".." 被跳过（不产生行）；畸形名字由结构校验拒绝。
    let mut block = entry_bytes(".", 1, 0, DIRECTORY_FLAG, 0, 0, 0, 10, 0);
    // 仅一条 "." → 返回 true 且 0 行。
    let mut rows = Vec::new();
    assert!(
        NtfsBatch::decode(
            &block,
            "C:\\T",
            1,
            &mut rows,
            &CancelToken::new(),
            MAX_ITEMS
        )
        .expect("ok")
    );
    assert!(rows.is_empty());

    // 不可走快速路径但仍产生行的情况：名字以空格/点结尾、重解析标签非 0、
    // 高 64 位 ID 非 0、非常规属性、时间戳为 0 等。
    let cases: Vec<(&str, u64, u64, u32, u32)> = vec![
        ("trail-dot.", 0x10, 0, 0x20, 0),
        ("trail-space ", 0x10, 0, 0x20, 0),
        ("reparse-tag", 0x10, 0, 0x20, 0x8000_0001),
        ("high-id", 0x10, 1, 0x20, 0),
        ("system-attr", 0x10, 0, 0x4, 0),
        ("no-id", 0, 0, 0x20, 0),
    ];
    for (name, low, high, flags, tag) in cases {
        block = entry_bytes(name, low, high, flags, tag, 1, 8, 7, 0);
        let mut r = Vec::new();
        let ok = NtfsBatch::decode(&block, "C:\\T", 1, &mut r, &CancelToken::new(), MAX_ITEMS)
            .expect("ok");
        assert!(ok, "name={name}");
        assert_eq!(r.len(), 1);
        assert!(r[0].batch_fact.is_none(), "name={name} 不应可走快速路径");
    }
    // ".." 同样被跳过。
    let dots = entry_bytes("..", 2, 0, DIRECTORY_FLAG, 0, 0, 0, 10, 0);
    let mut r = Vec::new();
    assert!(
        NtfsBatch::decode(&dots, "C:\\T", 1, &mut r, &CancelToken::new(), MAX_ITEMS).expect("ok")
    );
    assert!(r.is_empty());
}

#[test]
fn decode_rejects_limit_exceeded_and_malformed_records() {
    let block = two_entries("a.txt", "b.txt");
    let mut rows = Vec::new();
    // limit=1：第二条记录触发 `rows.Count >= limit` → false。
    assert!(!NtfsBatch::decode(&block, "C:\\T", 1, &mut rows, &CancelToken::new(), 1).expect("ok"));
    assert_eq!(rows.len(), 1);
    // 取消：已取消令牌立即 Err。
    let token = CancelToken::new();
    token.cancel();
    let err = NtfsBatch::decode(&block, "C:\\T", 1, &mut rows, &token, MAX_ITEMS)
        .expect_err("已取消必须 Err");
    assert!(is_cancelled_error(&err));

    let one = entry_bytes("a.txt", 0x10, 0, 0x20, 0, 1, 8, 7, 0);
    let check = |data: &[u8]| {
        let mut r = Vec::new();
        NtfsBatch::decode(data, "C:\\T", 1, &mut r, &CancelToken::new(), MAX_ITEMS).expect("ok")
    };
    assert!(check(&one));
    // 块太短（< 88 字节头）。
    assert!(!check(&one[..87]));
    // 文件名长度 0 / 511（>510 且奇数）/ 奇数 / 超过本块剩余。
    for bad_len in [0i32, 511, 3, 512, -2] {
        let mut bad = one.clone();
        bad[60..64].copy_from_slice(&bad_len.to_le_bytes());
        assert!(!check(&bad), "name_len={bad_len}");
    }
    // next 指针非法：非 8 对齐、负数、小于 88+size、越过本块尾部。
    for bad_next in [1i32, -8, 80, 4096] {
        let mut bad = one.clone();
        bad[0..4].copy_from_slice(&bad_next.to_le_bytes());
        assert!(!check(&bad), "next={bad_next}");
    }
    // 名字含非法字符 → 拒绝整块：反斜杠/斜杠/冒号/NUL。
    for bad_name in ["a\\b", "a/b", "a:b", "a\0b"] {
        let bad = entry_bytes(bad_name, 0x10, 0, 0x20, 0, 1, 8, 7, 0);
        assert!(!check(&bad), "name={bad_name:?}");
    }
    // 单条记录、next=0 的普通块必须返回 true。
    let mut r = Vec::new();
    assert!(
        NtfsBatch::decode(&one, "C:\\T", 1, &mut r, &CancelToken::new(), MAX_ITEMS).expect("ok")
    );
    assert_eq!(r.len(), 1);
}

#[test]
fn eligible_and_matches_rules() {
    let base = FileFact {
        key: FileKey {
            volume: 7,
            low: 0x10,
            high: 0,
        },
        size: 100,
        allocated: 4096,
        created: 1,
        modified: 2,
        changed: 3,
        flags: 0x20,
        links: 1,
    };
    let stat_of = |f: &FileFact| Stat {
        id: f.key.low,
        created: f.created,
        accessed: 0,
        modified: f.modified,
        changed: f.changed,
        allocated: f.allocated,
        length: f.size,
        flags: f.flags,
        reparse_tag: 0,
        links: 1,
        effective_access: ntfs::READ_ATTRIBUTES,
    };
    assert!(NtfsBatch::eligible(&base));
    assert!(NtfsBatch::matches(&base, &stat_of(&base)));

    // 允许的属性组合：只读/隐藏/归档/普通/非内容索引及其组合。
    for flags in [
        0u32,
        0x1,
        0x2,
        0x20,
        0x80,
        0x2000,
        0x1 | 0x2 | 0x20 | 0x80 | 0x2000,
    ] {
        let mut f = base.clone();
        f.flags = flags;
        assert!(NtfsBatch::eligible(&f), "flags={flags:#x} 应允许");
        assert!(NtfsBatch::matches(&f, &stat_of(&f)));
    }
    // 不允许的属性（系统/重解析/脱机/压缩等）与字段异常。
    for bad_flags in [0x4u32, 0x400, 0x1000, 0x800, 0x200, 0x4000] {
        let mut f = base.clone();
        f.flags = bad_flags;
        assert!(!NtfsBatch::eligible(&f), "flags={bad_flags:#x}");
        assert!(!NtfsBatch::matches(&f, &stat_of(&base)));
    }
    let mut f = base.clone();
    f.links = 2;
    assert!(!NtfsBatch::eligible(&f));
    let mut f = base.clone();
    f.key.high = 1;
    assert!(!NtfsBatch::eligible(&f));
    let mut f = base.clone();
    f.key.low = 0;
    assert!(!NtfsBatch::eligible(&f));
    let mut f = base.clone();
    f.key.volume = 0;
    assert!(!NtfsBatch::eligible(&f));
    let mut f = base.clone();
    f.size = -1;
    assert!(!NtfsBatch::eligible(&f));
    let mut f = base.clone();
    f.allocated = -1;
    assert!(!NtfsBatch::eligible(&f));
    for field in 0..3 {
        let mut f = base.clone();
        match field {
            0 => f.created = 0,
            1 => f.modified = 0,
            _ => f.changed = 0,
        }
        assert!(!NtfsBatch::eligible(&f), "time field {field}");
    }

    // Stat 侧任一不一致都返回 false（matches 用于确认此前批读结果仍然有效）。
    type StatMutation = Box<dyn Fn(&mut Stat)>;
    let mutations: Vec<StatMutation> = vec![
        Box::new(|s| s.id ^= 1),
        Box::new(|s| s.flags ^= 1),
        Box::new(|s| s.created += 1),
        Box::new(|s| s.modified += 1),
        Box::new(|s| s.changed += 1),
        Box::new(|s| s.length += 1),
        Box::new(|s| s.allocated += 1),
        Box::new(|s| s.reparse_tag = 1),
        Box::new(|s| s.links = 2),
        Box::new(|s| s.effective_access = 0),
    ];
    for (idx, mutate) in mutations.iter().enumerate() {
        let mut s = stat_of(&base);
        mutate(&mut s);
        assert!(!NtfsBatch::matches(&base, &s), "mutation {idx}");
    }
    // 即使 Stat 全部一致，candidate 本身不合格也不能通过。
    let mut ineligible = base.clone();
    ineligible.links = 2;
    assert!(!NtfsBatch::matches(&ineligible, &stat_of(&base)));
}

#[test]
fn try_read_and_confirm_on_synthetic_directory() {
    use std::sync::atomic::{AtomicU64, Ordering as AOrd};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, AOrd::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "spacelume-win-batch-test-{}-{}",
        std::process::id(),
        seq
    ));
    fs::create_dir_all(&dir).expect("创建临时目录");
    let norm = ntfs::normalize(&dir.to_string_lossy());
    fs::write(dir.join("hello.txt"), b"hello").expect("写入合成文件");
    fs::create_dir(dir.join("sub")).expect("创建子目录");
    let ran = (|| -> bool {
        let folder = ntfs::fact(&norm).expect("目录事实");
        if !folder.folder() || folder.key.high != 0 {
            return true; // 非 64 位文件 ID 的卷（如 ReFS）不适用批读 → 条件化跳过
        }
        let key = folder.tag_key();
        let mut batch = NtfsBatch::new();
        let stop = CancelToken::new();
        // 坏 key / 非目录路径 / 不存在路径 → 不适用（Ok(None)）。
        assert!(
            batch
                .try_read(&norm, "bad-key", &stop)
                .expect("ok")
                .is_none()
        );
        let file = ntfs::combine(&norm, "hello.txt");
        assert!(batch.try_read(&file, &key, &stop).expect("ok").is_none());
        assert!(
            batch
                .try_read(&ntfs::combine(&norm, "nope"), &key, &stop)
                .expect("ok")
                .is_none()
        );

        let items = batch
            .try_read(&norm, &key, &stop)
            .expect("ok")
            .expect("小目录应走批读");
        assert_eq!(items.len(), 2);
        let hello = items
            .iter()
            .find(|i| i.name == "hello.txt")
            .expect("hello 项");
        let sub = items.iter().find(|i| i.name == "sub").expect("sub 项");
        assert!(sub.directory());
        assert_eq!(hello.path, file);
        assert_eq!(hello.length, 5);
        if let Some(candidate) = hello.batch_fact.clone() {
            // 相对父句柄的 FileStatInformation 核对：真实文件应一致。
            assert!(
                batch.confirm("hello.txt", &candidate),
                "常规文件应通过 NtfsBatch::confirm"
            );
            // 改动任一字段则不一致。
            let mut wrong = candidate.clone();
            wrong.size += 1;
            assert!(!batch.confirm("hello.txt", &wrong));
            let mut wrong = candidate.clone();
            wrong.key.low ^= 1;
            assert!(!batch.confirm("hello.txt", &wrong));
            // 非法名称 / 空名 / 超长名 → false。
            assert!(!batch.confirm("", &candidate));
            let long = "a".repeat(256);
            assert!(!batch.confirm(&long, &candidate));
            // 文件名不存在 → 查询失败 → false。
            assert!(!batch.confirm("missing-xyz.txt", &candidate));
        }
        // 保留的父目录句柄可直接复核目录身份，无需重新按路径打开。
        assert_eq!(batch.parent_matches_key(&key), Some(true));
        assert_eq!(batch.parent_matches_key("bad-key"), Some(false));
        // dispose 之后 confirm 不可用；再次 try_read 也仍然可用（句柄重新打开）。
        batch.dispose();
        assert_eq!(batch.parent_matches_key(&key), None);
        if let Some(candidate) = items.iter().find_map(|i| i.batch_fact.clone()) {
            assert!(!batch.confirm("hello.txt", &candidate));
        }
        let items2 = batch
            .try_read(&norm, &key, &stop)
            .expect("ok")
            .expect("再次批读");
        assert_eq!(items2.len(), 2);
        // refresh=true 同样可用（上限 8192）。
        batch.refresh = true;
        assert!(batch.try_read(&norm, &key, &stop).expect("ok").is_some());
        true
    })();
    let _ = fs::remove_dir_all(&dir);
    assert!(ran);
}
