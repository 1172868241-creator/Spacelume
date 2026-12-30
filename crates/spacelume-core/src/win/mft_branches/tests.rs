//! `crates/spacelume-core/src/win/mft_branches.rs` 的单元测试。

use super::*;
use crate::win::cancel::is_cancelled_error;

/// 在 `USN_RECORD_V2` 流尾部追加一条 64 字节合成记录（Header 8 字节在测试 helper 外层）。
fn push_record(buf: &mut Vec<u8>, file: u64, parent: u64, usn: i64, flags: u32, major: u16) {
    let start = buf.len();
    buf.extend_from_slice(&64i32.to_le_bytes()); // +0 RecordLength
    buf.extend_from_slice(&major.to_le_bytes()); // +4 MajorVersion
    buf.extend_from_slice(&0u16.to_le_bytes()); // +6 MinorVersion
    buf.extend_from_slice(&file.to_le_bytes()); // +8 FileReferenceNumber
    buf.extend_from_slice(&parent.to_le_bytes()); // +16 ParentFileReferenceNumber
    buf.extend_from_slice(&usn.to_le_bytes()); // +24 Usn
    buf.extend_from_slice(&0i64.to_le_bytes()); // +32 TimeStamp
    buf.extend_from_slice(&0u32.to_le_bytes()); // +40 Reason
    buf.extend_from_slice(&0u32.to_le_bytes()); // +44 SourceInfo
    buf.extend_from_slice(&0u32.to_le_bytes()); // +48 SecurityId
    buf.extend_from_slice(&flags.to_le_bytes()); // +52 FileAttributes
    buf.extend_from_slice(&0u16.to_le_bytes()); // +56 FileNameLength
    buf.extend_from_slice(&60u16.to_le_bytes()); // +58 FileNameOffset
    buf.extend_from_slice(&[0u8; 4]); // padding 到 64（8 字节对齐）
    debug_assert_eq!(buf.len() - start, 64);
}

fn set_i32(buf: &mut [u8], off: usize, value: i32) {
    buf[off..off + 4].copy_from_slice(&value.to_le_bytes());
}

fn stream(records: &[(u64, u64, i64, u32)]) -> Vec<u8> {
    let mut buf = vec![0u8; 8]; // 下一页游标（DecodeParents 不解析）
    for &(file, parent, usn, flags) in records {
        push_record(&mut buf, file, parent, usn, flags, 2);
    }
    buf
}

#[test]
fn decode_collects_direct_parent_of_wanted_directory() {
    let data = stream(&[
        (10, 5, 100, ntfs::DIRECTORY_FLAG),
        (11, 6, 101, ntfs::DIRECTORY_FLAG | 0x20),
        (12, 7, 102, 0x20), // 普通文件（非 wanted）
    ]);
    let wanted: HashSet<u64> = [10u64, 11].into_iter().collect();
    let mut links = HashMap::new();
    let ok = MftBranches::decode_parents(
        &data,
        data.len(),
        &wanted,
        &mut links,
        0,
        200,
        &CancelToken::new(),
    )
    .expect("不取消不应 Err");
    assert!(ok);
    assert_eq!(links.len(), 2);
    assert_eq!(links.get(&10), Some(&5));
    assert_eq!(links.get(&11), Some(&6));

    // wanted 中没有的记录被忽略；没有任何命中也是合法结果。
    let mut none = HashMap::new();
    let wanted_other: HashSet<u64> = [99u64].into_iter().collect();
    assert!(
        MftBranches::decode_parents(
            &data,
            data.len(),
            &wanted_other,
            &mut none,
            0,
            200,
            &CancelToken::new()
        )
        .expect("ok")
    );
    assert!(none.is_empty());
    // 仅 8 字节游标、没有记录：合法空页。
    let header = vec![0u8; 8];
    assert!(
        MftBranches::decode_parents(
            &header,
            8,
            &wanted,
            &mut HashMap::new(),
            0,
            200,
            &CancelToken::new()
        )
        .expect("ok")
    );
}

#[test]
fn decode_accepts_usn_bounds_inclusive_start_exclusive_end() {
    let data = stream(&[(10, 5, 200, ntfs::DIRECTORY_FLAG)]);
    let wanted: HashSet<u64> = [10u64].into_iter().collect();
    let mut links = HashMap::new();
    // usn == start 合法。
    assert!(
        MftBranches::decode_parents(
            &data,
            data.len(),
            &wanted,
            &mut links,
            200,
            201,
            &CancelToken::new()
        )
        .expect("ok")
    );
    assert_eq!(links.get(&10), Some(&5));
}

#[test]
fn decode_rejects_record_outside_usn_window_and_invalid_wanted_attributes() {
    let base = stream(&[(10, 5, 100, ntfs::DIRECTORY_FLAG)]);
    let wanted: HashSet<u64> = [10u64].into_iter().collect();
    let check = |data: &[u8], wanted: &HashSet<u64>, start: i64, end: i64| {
        let mut links = HashMap::new();
        MftBranches::decode_parents(
            data,
            data.len(),
            wanted,
            &mut links,
            start,
            end,
            &CancelToken::new(),
        )
        .expect("不取消不应 Err")
    };
    // usn == end 被拒绝（右开）。
    assert!(!check(&base, &wanted, 0, 100));
    // usn < start 被拒绝。
    assert!(!check(&base, &wanted, 101, 200));
    // 合法窗口通过。
    assert!(check(&base, &wanted, 0, 101));

    // wanted 记录不是目录 → 拒绝。
    let not_dir = stream(&[(10, 5, 100, 0x20)]);
    assert!(!check(&not_dir, &wanted, 0, 200));
    // wanted 记录带重解析点（间接）→ 拒绝。
    let reparse = stream(&[(10, 5, 100, ntfs::DIRECTORY_FLAG | ntfs::REPARSE)]);
    assert!(!check(&reparse, &wanted, 0, 200));
    // wanted 记录带脱机属性（间接）→ 拒绝。
    let offline = stream(&[(10, 5, 100, ntfs::DIRECTORY_FLAG | ntfs::OFFLINE)]);
    assert!(!check(&offline, &wanted, 0, 200));
    // 非 wanted 记录即使属性怪异也只看格式。
    let non_wanted_weird = stream(&[(10, 0, 999, 0)]);
    let other: HashSet<u64> = [11u64].into_iter().collect();
    assert!(check(&non_wanted_weird, &other, 0, 50));

    // 父等于自身 → 拒绝。
    let self_parent = stream(&[(10, 10, 100, ntfs::DIRECTORY_FLAG)]);
    assert!(!check(&self_parent, &wanted, 0, 200));
    // 父为 0 → 拒绝。
    let zero_parent = stream(&[(10, 0, 100, ntfs::DIRECTORY_FLAG)]);
    assert!(!check(&zero_parent, &wanted, 0, 200));
    // 同一个 wanted 文件出现两次 → 拒绝。
    let duplicate = stream(&[
        (10, 5, 100, ntfs::DIRECTORY_FLAG),
        (10, 6, 110, ntfs::DIRECTORY_FLAG),
    ]);
    assert!(!check(&duplicate, &wanted, 0, 200));
}

#[test]
fn decode_rejects_malformed_framing() {
    let wanted: HashSet<u64> = [10u64].into_iter().collect();
    let ok = |data: &[u8], length: usize| {
        let mut links = HashMap::new();
        MftBranches::decode_parents(
            data,
            length,
            &wanted,
            &mut links,
            0,
            200,
            &CancelToken::new(),
        )
        .expect("不取消不应 Err")
    };

    let good = stream(&[(10, 5, 100, ntfs::DIRECTORY_FLAG)]);
    assert!(ok(&good, good.len()));
    // length < 8 或 length > bytes.Length → 拒绝（且不越界 panic）。
    assert!(!ok(&good, 7));
    assert!(!ok(&good, good.len() + 1));
    assert!(!ok(&good, usize::MAX));
    // 尾部残留不足 60 字节的片段 → 拒绝。
    assert!(!ok(&good, good.len() - 1));
    // 记录版本不是 2 → 拒绝。
    let mut bad_major = good.clone();
    bad_major[8 + 4] = 3;
    assert!(!ok(&bad_major, bad_major.len()));
    // 记录长度 < 60 → 拒绝。
    let mut too_short = good.clone();
    set_i32(&mut too_short, 8, 56);
    assert!(!ok(&too_short, too_short.len()));
    // 记录长度不是 8 的倍数 → 拒绝。
    let mut unaligned = good.clone();
    set_i32(&mut unaligned, 8, 65);
    assert!(!ok(&unaligned, unaligned.len()));
    // 记录长度越过本页 `length`（这里把 length 缩到不够整条记录）→ 拒绝。
    let mut overrun = good.clone();
    set_i32(&mut overrun, 8, 128);
    assert!(!ok(&overrun, overrun.len()));
    // 负数/零长度 → 拒绝。
    let mut negative = good.clone();
    set_i32(&mut negative, 8, -64);
    assert!(!ok(&negative, negative.len()));
    // 第二条记录格式坏（MajorVersion）→ 拒绝整页。
    let mut two = vec![0u8; 8];
    push_record(&mut two, 10, 5, 100, ntfs::DIRECTORY_FLAG, 2);
    push_record(&mut two, 11, 6, 101, ntfs::DIRECTORY_FLAG, 1);
    let wanted2: HashSet<u64> = [10u64, 11].into_iter().collect();
    let mut links = HashMap::new();
    assert!(
        !MftBranches::decode_parents(
            &two,
            two.len(),
            &wanted2,
            &mut links,
            0,
            200,
            &CancelToken::new()
        )
        .expect("ok")
    );
    // 第一条已解析的结果保留（函数直接返回 false，调用方丢弃整个 links）。
    assert_eq!(links.get(&10), Some(&5));
}

#[test]
fn linked_to_known_walks_parent_chain_with_256_step_limit() {
    let known: HashSet<u64> = [5u64].into_iter().collect();
    // 直接父是已知目录。
    let links: HashMap<u64, u64> = [(10, 5)].into_iter().collect();
    assert!(MftBranches::linked_to_known(&links, &known));
    // 多层链最终到达已知目录。
    let chain: HashMap<u64, u64> = [(10, 20), (20, 30), (30, 5)].into_iter().collect();
    assert!(MftBranches::linked_to_known(&chain, &known));
    // 直接就是已知目录。
    let self_known: HashMap<u64, u64> = [(5, 99)].into_iter().collect();
    assert!(MftBranches::linked_to_known(&self_known, &known));
    // 链断（父不在 links 也不在 known）。
    let broken: HashMap<u64, u64> = [(10, 20)].into_iter().collect();
    assert!(!MftBranches::linked_to_known(&broken, &known));
    // 成环（10→20→10）。
    let cycle: HashMap<u64, u64> = [(10, 20), (20, 10)].into_iter().collect();
    assert!(!MftBranches::linked_to_known(&cycle, &known));
    // 自环。
    let self_loop: HashMap<u64, u64> = [(10, 10)].into_iter().collect();
    assert!(!MftBranches::linked_to_known(&self_loop, &known));
    // 空集合。
    assert!(MftBranches::linked_to_known(&HashMap::new(), &known));
}

#[test]
fn linked_to_known_depth_limit_is_exactly_256_edges() {
    // 构造 f0 -> f1 -> ... -> f257。
    let mut chain: HashMap<u64, u64> = HashMap::new();
    for i in 0..257u64 {
        chain.insert(i, i + 1);
    }
    // f0 到 f256 已知：恰好 256 步，允许。
    let known256: HashSet<u64> = [256u64].into_iter().collect();
    assert!(MftBranches::linked_to_known(&chain, &known256));
    // f0 到 f257 已知：需 257 步，超限拒绝。
    let known257: HashSet<u64> = [257u64].into_iter().collect();
    assert!(!MftBranches::linked_to_known(&chain, &known257));
}

#[test]
fn decode_and_confirm_observe_cancellation() {
    let data = stream(&[(10, 5, 100, ntfs::DIRECTORY_FLAG)]);
    let wanted: HashSet<u64> = [10u64].into_iter().collect();
    let token = CancelToken::new();
    token.cancel();
    let err = MftBranches::decode_parents(
        &data,
        data.len(),
        &wanted,
        &mut HashMap::new(),
        0,
        200,
        &token,
    )
    .expect_err("已取消必须返回 Err");
    assert!(is_cancelled_error(&err));

    // ConfirmNewBranches 的取消在发起任何设备调用前就返回 Err（不需要管理员/卷句柄）。
    let tmp = std::env::temp_dir();
    let norm = ntfs::normalize(&tmp.to_string_lossy());
    if let Ok(handle) = ntfs::open(&norm) {
        let missing: HashSet<u64> = [10u64].into_iter().collect();
        let known: HashSet<u64> = [5u64].into_iter().collect();
        let err = MftBranches::confirm_new_branches(&handle, &missing, &known, 0, 10, &token)
            .expect_err("已取消必须返回 Err");
        assert!(is_cancelled_error(&err));
    }
}

#[test]
fn confirm_new_branches_rejects_trivial_inputs_and_non_volume_handle() {
    let tmp = std::env::temp_dir();
    let norm = ntfs::normalize(&tmp.to_string_lossy());
    let Ok(handle) = ntfs::open(&norm) else {
        return;
    };
    let missing: HashSet<u64> = [10u64].into_iter().collect();
    let token = CancelToken::new();
    // known 为空 / start>=end → 直接 Ok(false)，不触碰卷。
    assert!(
        !MftBranches::confirm_new_branches(&handle, &missing, &HashSet::new(), 0, 10, &token)
            .expect("ok")
    );
    let known: HashSet<u64> = [5u64].into_iter().collect();
    assert!(
        !MftBranches::confirm_new_branches(&handle, &missing, &known, 10, 10, &token).expect("ok")
    );
    assert!(
        !MftBranches::confirm_new_branches(&handle, &missing, &known, 11, 10, &token).expect("ok")
    );
    // 普通目录句柄不是卷句柄 → DeviceIoControl 失败 → 保守 Ok(false)。
    assert!(
        !MftBranches::confirm_new_branches(&handle, &missing, &known, 0, 10, &token).expect("ok")
    );
}
