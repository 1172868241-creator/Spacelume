//! `crates/spacelume-core/src/win/change_feed.rs` 的单元测试。

use super::*;
use crate::win::cancel::is_cancelled_error;
use crate::win::util::ci_eq;
use std::sync::atomic::AtomicI64;

#[derive(Clone)]
struct FakeClock(Arc<AtomicI64>);

impl FakeClock {
    fn new(v: i64) -> Self {
        Self(Arc::new(AtomicI64::new(v)))
    }
    fn set(&self, v: i64) {
        self.0.store(v, Ordering::SeqCst);
    }
    fn clock(&self) -> Clock {
        let inner = self.clone();
        Box::new(move || inner.0.load(Ordering::SeqCst))
    }
}

/// 不支持（FAT32）的合成卷：ChangeFeed 构造器不会触碰真实磁盘/watcher，仅测试合并队列逻辑。
fn fake_volume() -> VolumeInfo {
    VolumeInfo {
        id: "FAKE-VOL".into(),
        root: "C:\\SpacelumeFakeRoot".into(),
        label: String::new(),
        format: "FAT32".into(),
        online: true,
        removable: false,
        total: 0,
        free: 0,
        available: 0,
        cluster: 0,
        last_seen: 0,
        capacity: None,
        journal: 0,
        cursor: 0,
        generation: 0,
    }
}

const IGNORE: &str = "C:\\SpacelumeFakeRoot\\ignored";

fn feed(clock: &FakeClock) -> ChangeFeed {
    ChangeFeed::new(&fake_volume(), IGNORE, None, Some(clock.clock()))
}

fn dir_path(name: &str) -> String {
    format!("C:\\SpacelumeFakeRoot\\{name}")
}

#[test]
fn queue_filters_by_root_and_ignore_and_folds_to_parent_directory() {
    let clock = FakeClock::new(1_000);
    let f = feed(&clock);
    assert!(!f.listening());
    assert_eq!(f.root(), "C:\\SpacelumeFakeRoot");
    assert_eq!(f.volume(), "FAKE-VOL");

    f.queue("C:\\SpacelumeFakeRoot\\dir\\file.txt");
    assert_eq!(f.count(), 1);
    assert!(f.has_pending());
    assert_eq!(
        f.take(true, false),
        vec!["C:\\SpacelumeFakeRoot\\dir".to_string()]
    );

    // 被忽略的目录（含其自身与子项）、根外路径、空路径、根自身都不入队。
    f.queue("");
    f.queue("C:\\SpacelumeFakeRoot\\ignored\\x.txt");
    f.queue("C:\\SpacelumeFakeRoot\\ignored");
    f.queue("D:\\Elsewhere\\x.txt");
    f.queue("C:\\SpacelumeFakeRoot");
    f.queue("C:\\SpacelumeFakeRooted\\x.txt"); // 前缀相似但不是子目录（Under 要带反斜杠）
    assert_eq!(f.count(), 1, "之前未 consume 的项仍在");

    // 同一父目录大小写不同 → 合并为同一项，返回首次插入的原始写法。
    f.queue("c:\\spacelumefakeroot\\DIR\\other.txt");
    assert_eq!(f.count(), 1);
    assert_eq!(
        f.take(true, true),
        vec!["C:\\SpacelumeFakeRoot\\dir".to_string()]
    );
    assert_eq!(f.count(), 0);
    assert!(!f.has_pending());
}

#[test]
fn take_waits_for_quiet_period_and_consume_flag() {
    let clock = FakeClock::new(1_000);
    let f = feed(&clock);
    f.queue("C:\\SpacelumeFakeRoot\\a\\f1");
    // t=1399：距最后事件 399ms，未安静。
    clock.set(1_399);
    assert!(f.take(false, true).is_empty());
    // 不消费的 take 在到期后返回但不移除。
    clock.set(1_400);
    assert_eq!(f.take(false, false), vec![dir_path("a")]);
    assert_eq!(f.count(), 1);
    assert_eq!(f.take(false, true), vec![dir_path("a")]);
    assert_eq!(f.count(), 0);
    // 立即取（immediate=true）不受 QuietMs 限制。
    clock.set(2_000);
    f.queue("C:\\SpacelumeFakeRoot\\b\\f2");
    assert_eq!(f.take(true, true), vec![dir_path("b")]);
}

#[test]
fn repeated_events_refresh_last_but_keep_first_so_quiet_window_restarts() {
    let clock = FakeClock::new(1_000);
    let f = feed(&clock);
    f.queue("C:\\SpacelumeFakeRoot\\hot\\f");
    clock.set(1_300);
    f.queue("C:\\SpacelumeFakeRoot\\HOT\\g"); // 同目录（大小写不敏感）再来一次
    clock.set(1_650);
    // 距最后事件 350ms：仍然安静不足。
    assert!(f.take(false, true).is_empty());
    clock.set(1_700);
    assert_eq!(f.take(false, true), vec![dir_path("hot")]);
}

#[test]
fn continuous_writes_hit_max_wait_limit() {
    let clock = FakeClock::new(0);
    let f = feed(&clock);
    f.queue("C:\\SpacelumeFakeRoot\\busy\\f");
    // 持续写入：每 300ms 一次，直到首次事件满 30s。
    let mut t = 0i64;
    while t < MAX_WAIT_MS - 300 {
        t += 300;
        clock.set(t);
        f.queue("C:\\SpacelumeFakeRoot\\busy\\f");
        assert!(f.take(false, true).is_empty(), "t={t} 未满 30s 且未安静");
    }
    // 最后一次更新在 t=29700（last），首次在 0；t=29999 仍未满 MaxWait。
    clock.set(MAX_WAIT_MS - 1);
    assert!(f.take(false, true).is_empty());
    // t=30000：自首次已满 30 秒 → 即使未安静也到期。
    clock.set(MAX_WAIT_MS);
    assert_eq!(f.take(false, true), vec![dir_path("busy")]);
}

#[test]
fn capture_and_confirm_only_clear_unchanged_versions() {
    let clock = FakeClock::new(0);
    let f = feed(&clock);
    f.queue("C:\\SpacelumeFakeRoot\\x\\f1");
    let first = f.capture();
    assert_eq!(first, vec![(dir_path("x"), 1)]);
    // 捕获后又来事件：版本递增，先前的快照的 confirm 不能清除它（相同毫秒也可能再次写入）。
    clock.set(0);
    f.queue("C:\\SpacelumeFakeRoot\\x\\f2");
    f.confirm(&first);
    assert_eq!(f.count(), 1, "版本变化后旧快照不得确认");
    let second = f.capture();
    assert_eq!(second, vec![(dir_path("x"), 2)]);
    // 未知路径的 confirm 是 no-op。
    f.confirm(&[("C:\\SpacelumeFakeRoot\\nope".to_string(), 1)]);
    assert_eq!(f.count(), 1);
    f.confirm(&second);
    assert_eq!(f.count(), 0);
    assert!(f.capture().is_empty());
}

#[test]
fn requeue_applies_exponential_backoff_and_completed_resets_it() {
    let clock = FakeClock::new(0);
    let f = feed(&clock);
    // 第 1 次失败：15000 << 0 = 15000ms（immediate 不受退避限制，这里只测非 immediate）。
    f.requeue(&[dir_path("d1")]);
    assert_eq!(f.count(), 1);
    clock.set(14_999);
    assert!(f.take(false, true).is_empty(), "退避期内非 immediate 不取");
    // immediate=true 无视退避。
    assert_eq!(f.take(true, false), vec![dir_path("d1")]);
    assert_eq!(f.count(), 1, "consume=false 不移除");
    clock.set(15_000);
    assert_eq!(f.take(false, true), vec![dir_path("d1")]);

    // 第 2 次失败：15000 << 1 = 30000ms。
    f.requeue(&[dir_path("d2")]);
    clock.set(44_999);
    assert!(f.take(false, true).is_empty());
    clock.set(45_000);
    assert_eq!(f.take(false, true), vec![dir_path("d2")]);

    // 第 3 次失败：15000 << 2 = 60000ms（45_000 + 60_000 = 105_000）。
    f.requeue(&[dir_path("d3")]);
    clock.set(104_999);
    assert!(f.take(false, true).is_empty());
    // Completed 清零失败计数与退避：不再等到 105_000 之后；d3 首次在 45_000，安静条件已满足。
    f.completed();
    clock.set(104_999);
    assert_eq!(f.take(false, true), vec![dir_path("d3")]);

    // 退避上限：failures 封顶 5 → 15000 << 4 = 240000（< 300000 上限）。
    f.requeue(&[dir_path("d4")]); // 1 → 15000（首次 104999）
    f.requeue(&[]); // 2 → 30000
    f.requeue(&[]); // 3 → 60000
    f.requeue(&[]); // 4 → 120000
    f.requeue(&[]); // 5 → 240000
    f.requeue(&[]); // min(6,5)=5 → 仍 240000
    clock.set(104_999 + 240_000 - 1);
    assert!(f.take(false, true).is_empty());
    clock.set(104_999 + 240_000);
    assert_eq!(f.take(false, true), vec![dir_path("d4")]);
}

#[test]
fn acknowledge_only_resets_backoff_and_enables_continuous_for_matching_epoch() {
    let clock = FakeClock::new(50_000);
    let f = feed(&clock);
    f.requeue(&["C:\\SpacelumeFakeRoot\\d4".to_string()]); // failures=1 retry=65000
    f.acknowledge(12_345); // epoch 不匹配
    // epoch 不匹配时不得清退避：安静 400ms 后仍在 retryAt(65000) 之前，不可取。
    clock.set(50_400);
    assert!(f.take(false, true).is_empty());
    // 匹配当前世代（0）后清零退避并置 continuous：此时可取到已安静 400ms 的目录。
    f.acknowledge(0);
    assert_eq!(f.take(false, true), vec![dir_path("d4")]);

    // epoch 匹配后 continuous=true：继续测试 Lost 与 Acknowledge。
    f.lost();
    assert_eq!(f.epoch(), 1);
    f.acknowledge(1);
    f.queue("C:\\SpacelumeFakeRoot\\e\\f");
    assert_eq!(f.count(), 1);

    // requeue 只接受根内、非忽略、且不重复的目录。
    f.requeue(&[
        "D:\\Outside".to_string(),
        "C:\\SpacelumeFakeRoot\\ignored\\sub".to_string(),
        "C:\\SpacelumeFakeRoot\\e".to_string(), // 已存在 → 跳过
        "C:\\SpacelumeFakeRoot\\newdir".to_string(),
    ]);
    let mut dirs: Vec<String> = f.capture().into_iter().map(|(p, _)| p).collect();
    dirs.sort();
    assert_eq!(dirs, vec![dir_path("e"), dir_path("newdir")]);
    let _ = is_cancelled_error;
}

#[test]
fn take_for_publication_batches_and_lets_hot_dirs_bypass_interval() {
    let clock = FakeClock::new(0);
    let f = feed(&clock);
    f.queue("C:\\SpacelumeFakeRoot\\a\\f");
    // 未安静，不取。
    assert!(f.take_for_publication(true).is_empty());
    clock.set(400);
    assert_eq!(f.take_for_publication(true), vec![dir_path("a")]);
    // next_batch = 400 + 900 = 1300。
    clock.set(500);
    f.queue("C:\\SpacelumeFakeRoot\\b\\f");
    clock.set(1_299);
    assert!(f.take_for_publication(true).is_empty(), "批量间隔未到");
    clock.set(1_300);
    assert_eq!(f.take_for_publication(true), vec![dir_path("b")]);

    // 热点目录（自首次事件满 30 秒）可绕过批量间隔。
    let clock = FakeClock::new(0);
    let f = feed(&clock);
    f.queue("C:\\SpacelumeFakeRoot\\old\\f"); // first=0
    clock.set(500);
    f.queue("C:\\SpacelumeFakeRoot\\hot\\f"); // first=500
    clock.set(30_050);
    f.queue("C:\\SpacelumeFakeRoot\\hot\\f2"); // last=30050, first=500
    // 此时 next_batch=0；old 已满 30 秒 → 到期；hot 未满足 quiet/first。消费掉 old。
    assert_eq!(f.take_for_publication(true), vec![dir_path("old")]);
    // next_batch = 30050 + 900 = 30950；hot 自首次已 30550-500=30050 >= 30000 → 绕过间隔。
    clock.set(30_550);
    assert_eq!(f.take_for_publication(true), vec![dir_path("hot")]);
    // 刚消费过 → next_batch = 30550 + 900 = 31450；新安静目录即使到期也要等到间隔结束。
    f.queue("C:\\SpacelumeFakeRoot\\next\\f");
    clock.set(31_449);
    assert!(f.take_for_publication(false).is_empty());
    clock.set(31_450);
    assert_eq!(f.take_for_publication(true), vec![dir_path("next")]);
}

#[test]
fn folder_capacity_overflow_marks_lost_and_stop_clears_pending() {
    let clock = FakeClock::new(0);
    let mut f = feed(&clock);
    for i in 0..MAX_FOLDERS {
        f.queue(&format!("C:\\SpacelumeFakeRoot\\d{i}\\f"));
    }
    assert_eq!(f.count(), MAX_FOLDERS);
    assert_eq!(f.epoch(), 0);
    // 队列满且 continuous=false（尚未确认）→ 只增加 lost，不丢已入队项。
    f.queue("C:\\SpacelumeFakeRoot\\overflow\\f");
    assert_eq!(f.count(), MAX_FOLDERS);
    assert_eq!(f.epoch(), 1);

    // 确认当前世代 → continuous=true；再超限 → Lost()（continuous=false 且 epoch+1）。
    f.acknowledge(1);
    f.queue("C:\\SpacelumeFakeRoot\\overflow2\\f");
    assert_eq!(f.count(), MAX_FOLDERS);
    assert_eq!(f.epoch(), 2);

    // requeue 在队列已满时也走 Lost 并停止后续添加。
    f.requeue(&["C:\\SpacelumeFakeRoot\\more".to_string()]);
    assert_eq!(f.count(), MAX_FOLDERS);
    assert_eq!(f.epoch(), 3); // 新增前因队列满调用一次 Lost (+1)

    let mut paths = f.stop_and_capture();
    assert_eq!(paths.len(), MAX_FOLDERS);
    // stop_and_capture 第二次为空；之后所有操作都是 no-op。
    assert!(f.stop_and_capture().is_empty());
    f.queue("C:\\SpacelumeFakeRoot\\after\\f");
    assert_eq!(f.count(), 0);
    assert!(f.take(true, false).is_empty());
    assert!(f.capture().is_empty());
    assert!(!f.has_pending());
    paths.sort();
    assert!(paths.contains(&dir_path("d0")));
    let _ = is_cancelled_error;
}

#[test]
fn lost_and_epoch_increment() {
    let clock = FakeClock::new(0);
    let f = feed(&clock);
    assert_eq!(f.epoch(), 0);
    assert!(!f.reliable());
    f.lost();
    f.lost();
    assert_eq!(f.epoch(), 2);
    // ack 当前 epoch 后 continuous=true，但 listening=false（无 watcher）所以 reliable 仍为 false。
    f.acknowledge(2);
    assert!(!f.reliable());
    // Acknowledge：epoch 不匹配不会把 continuous 设为 true（也不清退避）。
}

#[test]
fn real_watcher_on_synthetic_temp_directory() {
    use std::fs;
    use std::sync::atomic::AtomicU64;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "spacelume-win-feed-test-{}-{}",
        std::process::id(),
        seq
    ));
    fs::create_dir_all(&path).expect("创建临时合成目录");
    let norm_root = ntfs::normalize(&path.to_string_lossy());
    // 返回 None 表示环境不支持监听（已条件化跳过）；Some((observed, matched, dirs)) 为实际结果。
    let outcome = (|| -> Option<(bool, bool, Vec<String>)> {
        let vol = ntfs::volume_at(&norm_root).ok()?;
        if !vol.supported() || ntfs::safe_parents(&norm_root, true).is_err() {
            return None;
        }
        let mut f = ChangeFeed::new(&vol, "", Some(&norm_root), None);
        if !f.listening() {
            return None; // 监听不可用（环境受限）→ 条件化跳过
        }
        eprintln!(
            "[win-test] ChangeFeed: listening=true（合成临时目录，ReadDirectoryChangesW 异步）"
        );
        let file = path.join("synthetic-new.txt");
        fs::write(&file, b"created by win test").expect("写入合成文件");
        // 轮询等待事件（最多约 4 秒）。
        let mut observed = false;
        for _ in 0..200 {
            if f.has_pending() {
                observed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let dirs = if observed {
            f.take(true, true)
        } else {
            Vec::new()
        };
        let matched = dirs.iter().any(|d| ci_eq(d, &norm_root));
        let _stopped = f.stop_and_capture();
        Some((observed, matched, dirs))
    })();
    let _ = fs::remove_dir_all(&path);
    if let Some((observed, matched, dirs)) = outcome {
        assert!(observed, "监听可用时应在 4 秒内收到合成目录的事件");
        assert!(
            matched,
            "事件应折叠到监听根目录 [{norm_root}]，实际: {dirs:?}"
        );
    }
}

// ---------------- ChangeJournal tests ----------------

struct FakeIndex {
    exists: bool,
    head: i64,
    rows: Vec<(String, String, Option<String>)>,
}

impl JournalIndex for FakeIndex {
    fn exists(&self) -> bool {
        self.exists
    }

    fn head_matches(&self, _volume_id: &str, generation: i64) -> Result<bool> {
        Ok(self.head == generation)
    }

    fn visit_folders(
        &self,
        _volume_id: &str,
        generation: i64,
        cancel: &CancelToken,
        visit: &mut dyn FnMut(&str, &str, Option<&str>),
    ) -> Result<bool> {
        cancel.check()?;
        if self.head != generation {
            return Ok(false);
        }
        for (key, dir, skip) in &self.rows {
            cancel.check()?;
            visit(key, dir, skip.as_deref());
        }
        Ok(true)
    }
}

fn tag_for(volume: u64, low: u64, high: u64, created: i64) -> String {
    ntfs::FileFact {
        key: ntfs::FileKey { volume, low, high },
        size: 0,
        allocated: 0,
        created,
        modified: 0,
        changed: 0,
        flags: 0,
        links: 1,
    }
    .tag_key()
}

#[test]
fn folder_frn_is_read_from_tag_middle_low_hex() {
    let tag = tag_for(0x1122_3344_5566_7788, 0x0000_0000_0001_ABCD, 0, 123);
    assert_eq!(tag.len(), 66);
    assert_eq!(folder_frn_from_tag(&tag), Some(0x0001_ABCD));
    assert_eq!(folder_frn_from_tag("short"), None);
    assert_eq!(folder_frn_from_tag(&"Z".repeat(66)), None);
    // 高位部分不影响 FRN。
    let tag2 = tag_for(1, 0xABCD, 0xDEAD_BEEF, 1);
    assert_eq!(folder_frn_from_tag(&tag2), Some(0xABCD));
}

#[test]
fn merge_index_row_reconciles_folders_by_skip_reason() {
    let mut folders: HashSet<u64> = [1u64, 2, 3, 4].into_iter().collect();
    let mut parents = HashSet::new();
    let mut checked = Vec::new();
    let mut seen = HashSet::new();
    let row = |frn: u64| tag_for(9, frn, 0, 1);

    // 不在 USN 父目录集合中的行 → 忽略。
    merge_index_row(
        &mut folders,
        &mut parents,
        &mut checked,
        &mut seen,
        &row(99),
        "D:\\x",
        None,
    );
    assert_eq!(folders.len(), 4);
    assert!(parents.is_empty());

    // skip=NULL：已存在且未跳过的目录 → 加入 parents 与 checked，并从 folders 移除。
    merge_index_row(
        &mut folders,
        &mut parents,
        &mut checked,
        &mut seen,
        &row(1),
        "C:\\Data\\One",
        None,
    );
    assert!(!folders.contains(&1));
    assert!(parents.contains(&1));
    assert_eq!(checked, vec!["C:\\Data\\One".to_string()]);
    // 同目录大小写不同再来一行 → 已被移除，不再处理（CI 去重也保证）。
    merge_index_row(
        &mut folders,
        &mut parents,
        &mut checked,
        &mut seen,
        &row(1),
        "c:\\data\\one",
        None,
    );
    assert_eq!(checked.len(), 1);

    // 三种已知跳过原因 → 放回 folders（无需 MFT 核实的新目录）。
    for (frn, reason) in [
        (2u64, "系统保留或回收站"),
        (3, "本程序数据库"),
        (4, "链接、脱机文件或云占位"),
    ] {
        merge_index_row(
            &mut folders,
            &mut parents,
            &mut checked,
            &mut seen,
            &row(frn),
            "C:\\skip",
            Some(reason),
        );
        assert!(folders.contains(&frn), "reason={reason} 应放回");
    }
    assert!(!checked.iter().any(|p| p == "C:\\skip"));

    // 其它跳过原因 → 不放回（按缺失目录处理，需要 MFT 核实）。
    let mut folders2: HashSet<u64> = [7u64].into_iter().collect();
    merge_index_row(
        &mut folders2,
        &mut parents,
        &mut checked,
        &mut seen,
        &row(7),
        "C:\\Data\\Seven",
        Some("无法读取或正在变化"),
    );
    assert!(!folders2.contains(&7));
    assert!(!parents.contains(&7));

    // 非法 key 忽略。
    let mut folders3: HashSet<u64> = [8u64].into_iter().collect();
    merge_index_row(
        &mut folders3,
        &mut parents,
        &mut checked,
        &mut seen,
        "bad",
        "C:\\x",
        None,
    );
    assert!(folders3.contains(&8));

    // checked 按大小写不敏感去重（CI HashSet）。
    let mut folders4: HashSet<u64> = [11u64, 12].into_iter().collect();
    let mut checked4 = Vec::new();
    let mut seen4 = HashSet::new();
    let mut parents4 = HashSet::new();
    merge_index_row(
        &mut folders4,
        &mut parents4,
        &mut checked4,
        &mut seen4,
        &row(11),
        "C:\\Dir",
        None,
    );
    merge_index_row(
        &mut folders4,
        &mut parents4,
        &mut checked4,
        &mut seen4,
        &row(12),
        "c:\\dir",
        None,
    );
    assert_eq!(checked4.len(), 1);
    assert_eq!(parents4.len(), 2, "parents 是 FRN 集合，不去重大小写");
}

#[test]
fn journal_preconditions_fall_back_without_touching_volume() {
    let index = FakeIndex {
        exists: true,
        head: 1,
        rows: Vec::new(),
    };
    let token = CancelToken::new();
    let mut output = HashSet::new();
    let base = VolumeInfo {
        id: "FAKE".into(),
        root: "C:\\SpacelumeFakeRoot".into(),
        label: String::new(),
        format: "NTFS".into(),
        online: true,
        removable: false,
        total: 0,
        free: 0,
        available: 0,
        cluster: 0,
        last_seen: 0,
        capacity: None,
        journal: 7,
        cursor: 123,
        generation: 3,
    };
    // journal == 0 / cursor <= 0 / generation == 0 / 不支持 / 索引不存在 → 均 Ok(None)（不打开卷）。
    let mut cases = Vec::new();
    let mut v = base.clone();
    v.journal = 0;
    cases.push(v);
    let mut v = base.clone();
    v.cursor = 0;
    cases.push(v);
    let mut v = base.clone();
    v.cursor = -1;
    cases.push(v);
    let mut v = base.clone();
    v.generation = 0;
    cases.push(v);
    let mut v = base.clone();
    v.online = false;
    cases.push(v);
    let mut v = base.clone();
    v.format = "FAT32".into();
    cases.push(v);
    for v in &cases {
        let got = ChangeJournal::replay(v, &index, &mut output, &token)
            .expect("前置条件不满足不应打开卷");
        assert!(got.is_none());
    }
    let missing_index = FakeIndex {
        exists: false,
        head: 1,
        rows: Vec::new(),
    };
    assert!(
        ChangeJournal::replay(&base, &missing_index, &mut output, &token)
            .expect("ok")
            .is_none()
    );
    assert!(output.is_empty());

    // 不支持的卷读 Current → Err(Unsupported)，调用方据此走目录 mtime 剪枝。
    let mut fat = base.clone();
    fat.format = "FAT32".into();
    assert!(matches!(
        ChangeJournal::current(&fat),
        Err(SpacelumeError::Unsupported(_))
    ));
    let offline = {
        let mut x = base.clone();
        x.online = false;
        x
    };
    assert!(matches!(
        ChangeJournal::current(&offline),
        Err(SpacelumeError::Unsupported(_))
    ));
    // 根路径畸形（不足盘符）同样 Unsupported，不触碰设备。
    let mut bad_root = base.clone();
    bad_root.root = "X".into();
    assert!(matches!(
        ChangeJournal::current(&bad_root),
        Err(SpacelumeError::Unsupported(_))
    ));
}

#[test]
fn current_and_replay_on_real_volume_are_conditional_on_permissions() {
    // 只读查询当前临时目录所在卷的 USN 状态；非管理员通常打不开卷句柄 → Err(Unsupported) 即跳过。
    let norm = ntfs::normalize(&std::env::temp_dir().to_string_lossy());
    if !ntfs::is_drive_path(&norm) {
        return;
    }
    let Ok(mut v) = ntfs::volume_at(&norm) else {
        return;
    };
    if !v.supported() {
        return;
    }
    match ChangeJournal::current(&v) {
        Ok(cursor) => {
            eprintln!(
                "[win-test] ChangeJournal::current Ok(id={}, next={}) → 走游标在末尾的重放分支",
                cursor.id, cursor.next
            );
            assert!(cursor.id != 0);
            assert!(cursor.next >= 0);
            // 把假快照推进到当前游标末尾：replay 应立即成功且无需读记录/索引（只读）。
            v.journal = cursor.id;
            v.cursor = cursor.next;
            v.generation = 1;
            let index = FakeIndex {
                exists: true,
                head: 1,
                rows: Vec::new(),
            };
            let mut out = HashSet::new();
            let got = ChangeJournal::replay(&v, &index, &mut out, &CancelToken::new())
                .expect("有权限时游标在末尾的重放不应失败");
            assert_eq!(
                got,
                Some(JournalCursor {
                    id: cursor.id,
                    next: cursor.next
                })
            );
            assert!(out.is_empty());
        }
        Err(SpacelumeError::Unsupported(_)) => {
            eprintln!(
                "[win-test] ChangeJournal::current 返回 Err(Unsupported) → 按验收走回退（集成测试跳过）"
            );
            // 无权限/日志停用：验收要求返回 Unsupported 并走回退；集成测试在此跳过。
        }
        Err(other) => panic!("未预期的 USN 查询错误: {other}"),
    }
}

#[test]
fn replay_rejects_stale_generation_before_opening_volume_or_fast_path() {
    // 构造满足前置条件（journal/cursor/generation 非零、NTFS 在线）的假卷；head 不一致时 replay
    // 必须在打开卷句柄与 cursor == end 快路径之前回退 Ok(None)，因此本测试不依赖 USN 权限。
    let v = VolumeInfo {
        id: "FAKE".into(),
        root: "C:\\SpacelumeFakeRoot".into(),
        label: String::new(),
        format: "NTFS".into(),
        online: true,
        removable: false,
        total: 0,
        free: 0,
        available: 0,
        cluster: 0,
        last_seen: 0,
        capacity: None,
        journal: 7,
        cursor: 123,
        generation: 3,
    };
    let stale = FakeIndex {
        exists: true,
        head: 2,
        rows: Vec::new(),
    };
    let mut output = HashSet::new();
    let got = ChangeJournal::replay(&v, &stale, &mut output, &CancelToken::new())
        .expect("世代不一致应直接回退，不应打开卷句柄");
    assert!(got.is_none());
    assert!(output.is_empty());

    // head 匹配时才会继续打开卷：无权限时得到 Unsupported，有权限时进入重放/快路径；都不应误报 None。
    let current = FakeIndex {
        exists: true,
        head: 3,
        rows: Vec::new(),
    };
    let outcome = ChangeJournal::replay(&v, &current, &mut output, &CancelToken::new());
    match outcome {
        Ok(_) | Err(SpacelumeError::Unsupported(_)) => {}
        Err(other) => panic!("head 匹配后的意外结果: {other}"),
    }
}

#[test]
fn replay_returns_unsupported_when_volume_handle_is_not_readable() {
    // 真实卷但非法世代/游标通过前置判断后需要打开卷句柄；当前测试进程通常无管理员权限：
    // 期望 Err(Unsupported)；若进程有权限则结果可能是 Ok(None)/Ok(Some)，同样合法。
    let norm = ntfs::normalize(&std::env::temp_dir().to_string_lossy());
    if !ntfs::is_drive_path(&norm) {
        return;
    }
    let Ok(v0) = ntfs::volume_at(&norm) else {
        return;
    };
    if !v0.supported() {
        return;
    }
    let mut v = v0;
    v.journal = 1;
    v.cursor = 1;
    v.generation = 1;
    let index = FakeIndex {
        exists: true,
        head: 1,
        rows: Vec::new(),
    };
    let mut out = HashSet::new();
    match ChangeJournal::replay(&v, &index, &mut out, &CancelToken::new()) {
        Err(SpacelumeError::Unsupported(_)) => {} // 无权限：按设计回退（集成测试跳过）
        Ok(_) => {} // 有权限：日志 ID/游标不匹配或成功均为合法只读结果
        Err(other) => panic!("replay 只应返回 Unsupported 或 Ok: {other}"),
    }
    assert!(out.is_empty());
}

#[test]
fn decode_notify_parses_file_notify_information_chain() {
    // 构造两条 FILE_NOTIFY_INFORMATION：相对名 "a.txt" + 下一个偏移；
    fn fni(name: &str, action: u32, next: u32) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut v = Vec::new();
        v.extend_from_slice(&next.to_le_bytes());
        v.extend_from_slice(&action.to_le_bytes());
        v.extend_from_slice(&((units.len() * 2) as u32).to_le_bytes());
        for u in &units {
            v.extend_from_slice(&u.to_le_bytes());
        }
        while v.len() % 4 != 0 {
            v.push(0);
        }
        v
    }
    let first = fni("a.txt", 1, 0); // 占位，下面修正 next
    let next_off = first.len() as u32;
    let mut buffer = fni("a.txt", 1, next_off);
    buffer.extend_from_slice(&fni("sub\\b.txt", 5, 0));
    let parsed = decode_notify(&buffer);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0], (1, "a.txt".to_string()));
    assert_eq!(parsed[1], (5, "sub\\b.txt".to_string()));
    // 畸形输入不 panic。
    assert!(decode_notify(&[]).is_empty());
    assert!(decode_notify(&[0u8; 11]).is_empty());
    let mut odd = fni("x", 1, 0);
    odd[8..12].copy_from_slice(&3u32.to_le_bytes()); // 文件名字节数非偶数
    assert!(decode_notify(&odd).is_empty());
    let mut over = fni("x", 1, 0);
    over[8..12].copy_from_slice(&999u32.to_le_bytes());
    assert!(decode_notify(&over).is_empty());
    let mut self_ref = fni("x", 1, 1); // NextEntryOffset < 12 → 截断
    let got = decode_notify(&self_ref);
    assert_eq!(got.len(), 1);
    self_ref.clear();
}

#[test]
fn cancelled_fake_index_is_propagated() {
    let index = FakeIndex {
        exists: true,
        head: 1,
        rows: vec![("k".into(), "d".into(), None)],
    };
    let token = CancelToken::new();
    token.cancel();
    // 直接调用端口，验证取消错误类型可被识别。
    let err = index
        .visit_folders("v", 1, &token, &mut |_, _, _| {})
        .expect_err("已取消应 Err");
    assert!(is_cancelled_error(&err));
}
