//! `scan/` 合成测试：真实 `TreeReader` + `Store::update` + `query` 汇总、增量（目录
//! mtime/size 剪枝回退）、进度节流、队列/取消/单写者、失败隔离、发现夹具。
//!
//! 全部使用 `std::env::temp_dir()` 下自建随机目录与临时数据库；**不扫描真实盘**（合成根是
//! 临时子目录，`test_root` 限定范围；`env.drives` 注入的卷对象只借用当前卷的只读读数做身份
//! 核对，根路径被替换成临时目录）。`TempDir` 的 `Drop` 只清理自己创建的目录。

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::discovery::{self, DiscoveryEnv};
use super::engine::{
    BUSY_MESSAGE, ProgressThrottle, ScanEngine, ScanEngineConfig, ScanEvent, ScanObserver,
    is_scanning_error,
};
use super::refresh_coordinator::{RefreshOrigin, ScanRequest};
use super::tree_reader::volume_from_info;
use crate::ipc::{ScanProgressEvent, ScanState};
use crate::model::ci::CiMap;
use crate::model::models::{Preference, Snapshot, Volume};
use crate::model::paths;
use crate::query;
use crate::store::{ReadStore, Store};
use crate::test_support::TempDir;
use crate::win::{CancelToken, PackageCatalog, ntfs};

fn write_file(path: &PathBuf, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("创建父目录");
    }
    fs::write(path, bytes).expect("写测试文件");
}

/// 用合成扫描根所在卷的只读读数构造合成卷（只读容量/卷身份；扫描根仍是临时目录）。
fn synthetic_volume(scan_root: &str) -> Volume {
    let info = ntfs::volume_at(scan_root).expect("读取合成根所在卷只读身份");
    volume_from_info(&info)
}

/// 不触碰真实用户目录的发现环境：环境路径全部指向测试根下的不存在的目录；包目录/Steam
/// 根/卷列表都由注入提供。
fn synthetic_env(scan_root: &str, drives: Vec<Volume>) -> DiscoveryEnv {
    let env_root = paths::combine(scan_root, "__env_not_created__");
    DiscoveryEnv {
        local: paths::combine(&env_root, "Local"),
        roaming: paths::combine(&env_root, "Roaming"),
        profile: paths::combine(&env_root, "User"),
        windows: paths::combine(&env_root, "Windows"),
        program_files: paths::combine(&env_root, "Program Files"),
        program_files_x86: paths::combine(&env_root, "Program Files (x86)"),
        common: paths::combine(&env_root, "ProgramData"),
        programs: paths::combine(&paths::combine(&env_root, "Local"), "Programs"),
        downloads: paths::combine(&paths::combine(&env_root, "User"), "Downloads"),
        system_directory: paths::combine(&paths::combine(&env_root, "Windows"), "System32"),
        general: Vec::new(),
        temp: paths::combine(&env_root, "Temp"),
        registry: Some(crate::win::RegistrySnapshot::default()),
        file_version: Some(CiMap::new()),
        env_vars: Some(CiMap::new()),
        steam_registry_candidates: Vec::new(),
        steam_roots: Some(Vec::new()),
        packages: Some(PackageCatalog::default()),
        drives: Some(drives),
    }
}

fn observer_pair() -> (ScanObserver, Arc<Mutex<Vec<ScanEvent>>>) {
    let events: Arc<Mutex<Vec<ScanEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let observer: ScanObserver = Arc::new(move |event| {
        sink.lock().expect("事件列表锁").push(event);
    });
    (observer, events)
}

#[derive(Clone)]
struct FakeClock(Arc<AtomicI64>);

impl FakeClock {
    fn new(value: i64) -> Self {
        Self(Arc::new(AtomicI64::new(value)))
    }

    fn set(&self, value: i64) {
        self.0.store(value, Ordering::SeqCst);
    }

    fn backend(&self) -> super::engine::ScanClock {
        let inner = self.0.clone();
        Arc::new(move || inner.load(Ordering::SeqCst))
    }
}

/// 一个完整的合成扫描现场：DB 在扫描根内的 `spacelume-data`（同时验证「本程序数据库」跳过）。
///
/// 字段顺序有意义：`root` 放在最后声明，使测试结束时 `Drop` 先释放写连接/观察者等字段，
/// 再清理临时目录（字段按声明顺序析构；否则 SQLite 文件句柄仍被占用，导致目录删不掉）。
struct Fixture {
    db_path: PathBuf,
    store: Store,
    volume: Volume,
    env: DiscoveryEnv,
    clock: FakeClock,
    observer: ScanObserver,
    events: Arc<Mutex<Vec<ScanEvent>>>,
    root: TempDir,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = TempDir::new(tag);
        let data_dir = root.path().join("spacelume-data");
        fs::create_dir_all(&data_dir).expect("建数据目录");
        let db_path = data_dir.join("spacelume.db");
        let store = Store::open(&db_path).expect("打开合成数据库");
        let volume = synthetic_volume(&root.norm);
        let env = synthetic_env(&root.norm, vec![volume.clone()]);
        let (observer, events) = observer_pair();
        let clock = FakeClock::new(1000);
        Self {
            db_path,
            store,
            volume,
            env,
            clock,
            observer,
            events,
            root,
        }
    }

    fn engine(&self) -> ScanEngine {
        let config = ScanEngineConfig::new(self.env.clone())
            .with_observer(self.observer.clone())
            .with_clock(self.clock.backend());
        ScanEngine::new(self.store.clone(), config)
    }

    fn full_request(&self) -> ScanRequest {
        ScanRequest::rescan(true).with_test_root(&self.volume.id, &self.root.norm)
    }

    fn incremental_request(&self) -> ScanRequest {
        ScanRequest::rescan(false).with_test_root(&self.volume.id, &self.root.norm)
    }

    fn read(&self) -> ReadStore {
        ReadStore::open(&self.db_path).expect("打开只读连接")
    }
}

fn build_main_tree(root: &TempDir) -> bool {
    write_file(&root.path().join("docs\\readme.txt"), b"hello world");
    write_file(
        &root.path().join("docs\\sub\\note.md"),
        b"# note\nline one\nline two\n",
    );
    write_file(&root.path().join("media\\照片 测试.png"), &[7u8; 256]);
    write_file(
        &root.path().join("video\\大文件.bin"),
        &vec![3u8; 2 * 1024 * 1024],
    );
    fs::create_dir_all(root.path().join("docs\\empty")).expect("建空目录");
    write_file(
        &root
            .path()
            .join(".WSM-0123456789abcdef0123456789abcdef.part"),
        b"staging",
    );
    // 硬链接：同一文件身份、两个目录项；只计费一次。
    let hardlink_ok = fs::hard_link(
        root.path().join("media\\照片 测试.png"),
        root.path().join("media\\hardlink.png"),
    )
    .is_ok();
    // 目录联接（重解析点）：指向树内的 docs；扫描必须跳过该条目且不跟随。
    let junction_ok = std::process::Command::new("cmd")
        .args([
            "/C",
            "mklink",
            "/J",
            &root.path().join("link-docs").to_string_lossy(),
            &root.path().join("docs").to_string_lossy(),
        ])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    hardlink_ok && junction_ok
}

#[test]
fn full_scan_of_synthetic_tree_populates_index_and_query_aggregates() {
    let fx = Fixture::new("full");
    let _all_constructed = build_main_tree(&fx.root);
    let engine = fx.engine();
    let outcome = engine
        .scan_blocking(fx.full_request())
        .expect("全量扫描合成目录成功");
    assert!(!outcome.cancelled);
    assert!(
        outcome.done.failed.is_empty(),
        "意外失败：{:?}",
        outcome.done.failed
    );

    // ---- 事件：进度按卷、结束 done 必发且在最后 ----
    let events = fx.events.lock().expect("事件锁").clone();
    assert!(
        matches!(events.last(), Some(ScanEvent::Done(done)) if *done == outcome.done),
        "最后一条事件必须是本次 done"
    );
    let done_count = events
        .iter()
        .filter(|e| matches!(e, ScanEvent::Done(_)))
        .count();
    assert_eq!(done_count, 1);
    let scanning: Vec<&ScanProgressEvent> = events
        .iter()
        .filter_map(|e| match e {
            ScanEvent::Progress(p) if p.state == ScanState::Scanning => Some(p),
            _ => None,
        })
        .collect();
    // 假时钟冻结：首次 Scanning 立即发；后续同窗口被合并；只有一个卷 → 仅 1 条 Scanning。
    assert_eq!(scanning.len(), 1, "冻结时钟下同卷 Scanning 应被合并");
    assert!(scanning[0].drive.ends_with(':'));
    let done_progress: Vec<&ScanProgressEvent> = events
        .iter()
        .filter_map(|e| match e {
            ScanEvent::Progress(p) if p.state == ScanState::Done => Some(p),
            _ => None,
        })
        .collect();
    assert_eq!(done_progress.len(), 1);
    assert!(done_progress[0].error.is_none());
    assert!(done_progress[0].drive.ends_with(':'));

    // ---- 只读查询 ----
    let read = fx.read();
    let snapshot = read.read_snapshot().expect("读取快照");
    let volume = snapshot
        .volumes
        .iter()
        .find(|v| v.id == fx.volume.id)
        .expect("快照含合成卷");
    assert!(volume.generation > 0);
    assert!(volume.whole);
    assert_eq!(volume.index_root, fx.root.norm, "index_root 应为 test_root");
    assert!(
        outcome.done.scanned == u64::try_from(volume.files.max(0)).unwrap_or(0),
        "scanned 应等于成功更新卷的 files（{} vs {}）",
        outcome.done.scanned,
        volume.files
    );
    assert!(
        volume.measured >= 2 * 1024 * 1024,
        "大文件应计入 measured：{}",
        volume.measured
    );

    // 磁盘
    let disks = query::list_disks(&read).expect("list_disks");
    let disk = disks
        .iter()
        .find(|d| d.drive == query_drive_for(&fx.volume))
        .expect("含合成卷盘符");
    assert_eq!(disk.drive.len(), 2);
    assert!(disk.drive.ends_with(':'));
    assert_eq!(disk.fs, "NTFS");
    assert_eq!(disk.state, "online");
    assert!(disk.used_bytes <= disk.total_bytes);
    assert_eq!(disk.free_bytes, disk.total_bytes - disk.used_bytes);
    assert!((0.0..=100.0).contains(&disk.pct));

    // 总览/分类
    let overview = query::get_overview(&read).expect("get_overview");
    assert_eq!(overview.drives_online, 1);
    assert!(
        overview
            .scanned_at
            .as_deref()
            .is_some_and(|s| s.len() == 20 && s.ends_with('Z')),
        "scanned_at ISO：{:?}",
        overview.scanned_at
    );
    assert!(overview.used_bytes > 0 && overview.total_bytes >= overview.used_bytes);
    assert_eq!(
        overview.free_bytes,
        overview.total_bytes - overview.used_bytes
    );
    assert_eq!(overview.categories.len(), 13);
    for category in &overview.categories {
        assert!((0.0..=100.0).contains(&category.pct), "{category:?}");
        assert!(category.color.starts_with('#') && category.color.len() == 7);
    }
    let cats_bytes: u64 = overview.categories.iter().map(|c| c.bytes).sum();
    assert_eq!(
        cats_bytes,
        u64::try_from(volume.measured.max(0)).unwrap_or(0),
        "固定分类字节合计应等于卷 measured（全量文件索引）"
    );
    let categories = query::list_categories(&read).expect("list_categories");
    assert_eq!(categories.len(), 13);
    for pair in categories.windows(2) {
        assert!(pair[0].bytes >= pair[1].bytes, "分类应按字节降序");
    }
    // 磁盘分类
    let disk_categories =
        query::get_disk_categories(&read, &disk.drive).expect("get_disk_categories");
    assert!(disk_categories.iter().all(|c| c.bytes > 0));
    for pair in disk_categories.windows(2) {
        assert!(pair[0].bytes >= pair[1].bytes);
    }
    let detail = query::get_disk(&read, &disk.drive).expect("get_disk");
    assert_eq!(detail.disk.drive, disk.drive);
    assert_eq!(detail.categories, disk_categories);
    assert_eq!(
        detail.categories.iter().map(|c| c.bytes).sum::<u64>(),
        u64::try_from(volume.measured.max(0)).unwrap_or(0)
    );
    assert!(matches!(
        query::get_disk(&read, "Q:"),
        Err(crate::error::SpacelumeError::NotFound(_))
    ));

    // 文件列表（已计费普通文件：readme/note/png 或 hardlink 之一/大文件 = 4）
    let files = query::list_files(
        &read,
        Some(&fx.root.norm),
        None,
        Some("size"),
        Some(100),
        Some(0),
    )
    .expect("list_files");
    assert_eq!(
        files.total,
        4,
        "期望 4 个计费文件（暂存/联接/数据库目录/硬链接重复账已排除），实际：{:?}",
        files.items.iter().map(|f| &f.path).collect::<Vec<_>>()
    );
    assert_eq!(files.items[0].bytes, 2 * 1024 * 1024);
    assert_eq!(files.items[0].path, fx.root.child("video\\大文件.bin"));
    assert!(
        files
            .items
            .iter()
            .any(|f| f.path.ends_with("docs\\readme.txt") && f.bytes >= 11),
        "readme 应被计费（内容至少 11 字节）"
    );
    assert!(
        files
            .items
            .iter()
            .any(|f| f.path.contains("照片 测试.png") || f.path.contains("hardlink.png")),
        "硬链接实体应有且仅有一个目录项被计费"
    );
    assert!(!files.items.iter().any(|f| f.path.contains(".WSM-")));
    assert!(!files.items.iter().any(|f| f.path.contains("link-docs")));
    assert!(
        !files
            .items
            .iter()
            .any(|f| f.path.contains("spacelume-data"))
    );
    assert!(
        files.items.iter().all(|f| f.mtime > 0),
        "mtime 应为 Unix 秒"
    );

    // 过滤/排序/分页
    let big =
        query::list_files(&read, None, Some(1024 * 1024), None, None, None).expect("min_bytes");
    assert_eq!(big.total, 1);
    assert_eq!(big.items.len(), 1);
    let paged = query::list_files(
        &read,
        Some(&fx.root.norm),
        None,
        Some("path"),
        Some(2),
        Some(0),
    )
    .expect("分页 1");
    assert_eq!(paged.total, 4);
    assert_eq!(paged.items.len(), 2);
    let paged2 = query::list_files(
        &read,
        Some(&fx.root.norm),
        None,
        Some("path"),
        Some(2),
        Some(2),
    )
    .expect("分页 2");
    assert_eq!(paged2.total, 4);
    assert_eq!(paged2.items.len(), 2);
    assert_ne!(paged.items[0].path, paged2.items[0].path);
    let empty = query::list_files(
        &read,
        Some(&fx.root.norm),
        None,
        Some("path"),
        Some(10),
        Some(10),
    )
    .expect("越界 offset 空页");
    assert_eq!(empty.total, 4);
    assert!(empty.items.is_empty());
    let mtime = query::list_files(&read, None, None, Some("mtime"), Some(2), None).expect("mtime");
    assert_eq!(mtime.items.len(), 2);
    assert!(mtime.items[0].mtime >= mtime.items[1].mtime);
    assert!(matches!(
        query::list_files(&read, None, None, Some("bogus"), None, None),
        Err(crate::error::SpacelumeError::InvalidData(_))
    ));
    assert!(matches!(
        query::list_files(&read, None, None, None, Some(0), None),
        Err(crate::error::SpacelumeError::InvalidData(_))
    ));
    assert!(matches!(
        query::list_files(&read, Some("relative\\path"), None, None, None, None),
        Err(crate::error::SpacelumeError::InvalidData(_))
    ));

    // 应用与清理名单：真实索引下也必须能正常返回（本临时树不保证有应用实体）。
    let apps = query::list_apps(&read, None, None).expect("list_apps");
    assert_eq!(overview.apps_count, apps.len());
    assert_eq!(
        overview.locations_count,
        apps.iter().map(|a| a.locations.len()).sum::<usize>()
    );
    let clean = query::list_clean_candidates(&read).expect("list_clean_candidates");
    assert!(
        clean.iter().all(|c| c.path.starts_with(&fx.root.norm)),
        "清理候选只能来自本次合成根"
    );
    assert!(
        query::list_apps(&read, None, Some("不存在类型")).is_err(),
        "非法 kind 过滤应报错"
    );
}

fn query_drive_for(volume: &Volume) -> String {
    volume.root[..2].to_ascii_uppercase()
}

#[test]
fn incremental_refresh_detects_modified_added_and_deleted_files() {
    let fx = Fixture::new("incremental");
    let _tree_built = build_main_tree(&fx.root);
    let engine = fx.engine();
    let first = engine
        .scan_blocking(fx.full_request())
        .expect("首次全量扫描");
    assert!(!first.cancelled && first.done.failed.is_empty());
    let before = {
        let read = fx.read();
        let snap = read.read_snapshot().expect("快照");
        let volume = snap
            .volumes
            .iter()
            .find(|v| v.id == fx.volume.id)
            .expect("卷");
        let files = query::list_files(
            &read,
            Some(&fx.root.norm),
            None,
            Some("path"),
            Some(100),
            Some(0),
        )
        .expect("首次文件列表");
        (
            volume.generation,
            volume.revision,
            files.total,
            volume.measured,
        )
    };
    assert_eq!(before.2, 4);

    // 改 / 增 / 删：内容大小变化 + 新文件 + 新目录 + 删除（触达目录 changed/size 签名）
    write_file(
        &fx.root.path().join("docs\\sub\\note.md"),
        b"# note\nline one\nline two\nline three is longer now\n",
    );
    write_file(
        &fx.root.path().join("docs\\sub\\added.txt"),
        b"added file body",
    );
    write_file(
        &fx.root.path().join("docs\\new file.txt"),
        b"brand new content",
    );
    write_file(&fx.root.path().join("extra\\data.bin"), &[9u8; 4096]);
    fs::remove_file(fx.root.path().join("docs\\readme.txt")).expect("删除测试文件");
    write_file(&fx.root.path().join("top.txt"), b"top-level new file");

    // 增量（手动 rescan(false)）：合成根不走 USN，回退 spot_changes + 根级 reconcile 剪枝。
    let second = engine
        .scan_blocking(fx.incremental_request())
        .expect("增量刷新成功");
    assert!(!second.cancelled);
    assert!(
        second.done.failed.is_empty(),
        "增量失败：{:?}",
        second.done.failed
    );

    let read = fx.read();
    let snap = read.read_snapshot().expect("快照");
    let volume = snap
        .volumes
        .iter()
        .find(|v| v.id == fx.volume.id)
        .expect("卷");
    assert_eq!(volume.generation, before.0, "增量刷新不应产生新索引代");
    assert!(volume.revision > before.1, "增量应推进修订号");
    let files = query::list_files(
        &read,
        Some(&fx.root.norm),
        None,
        Some("size"),
        Some(100),
        Some(0),
    )
    .expect("增量后文件列表");
    let paths_list: Vec<&str> = files.items.iter().map(|f| f.path.as_str()).collect();
    assert!(
        paths_list.iter().any(|p| p.ends_with("docs\\new file.txt")),
        "新增文件应被索引：{paths_list:?}"
    );
    assert!(
        paths_list
            .iter()
            .any(|p| p.ends_with("docs\\sub\\added.txt")),
        "子目录新增文件应被索引：{paths_list:?}"
    );
    assert!(
        paths_list.iter().any(|p| p.ends_with("extra\\data.bin")),
        "新目录文件应被索引：{paths_list:?}"
    );
    assert!(
        paths_list.iter().any(|p| p.ends_with("top.txt")),
        "顶层新文件应被索引：{paths_list:?}"
    );
    assert!(
        !paths_list.iter().any(|p| p.ends_with("docs\\readme.txt")),
        "已删除文件不应仍在索引：{paths_list:?}"
    );
    let note = files
        .items
        .iter()
        .find(|f| f.path.ends_with("docs\\sub\\note.md"))
        .expect("修改后的 note.md 仍在");
    // entry.bytes 为分配大小（不小于内容长度；本机 NTFS 对小文件按 8 字节粒度取整）。
    let note_len = fs::metadata(fx.root.path().join("docs\\sub\\note.md"))
        .expect("note.md 元数据")
        .len();
    assert!(
        note.bytes >= note_len && note.bytes > 25,
        "note.md 占用应随内容增大：bytes={} len={}",
        note.bytes,
        note_len
    );
    assert_eq!(
        files.total, 7,
        "原 4（readme/note/png 或 hardlink/大文件） - 1(删) + 4(增: 新文件/子目录文件/新目录/顶层) = 7，实际：{paths_list:?}"
    );
    assert!(
        files
            .items
            .iter()
            .all(|f| !f.path.contains("link-docs") && !f.path.contains(".WSM-")),
        "跳过项在增量后仍不应出现"
    );
    // 查询汇总随增量变化：总览分类字节合计 == measured
    let overview = query::get_overview(&read).expect("overview");
    let cats_bytes: u64 = overview.categories.iter().map(|c| c.bytes).sum();
    assert_eq!(
        cats_bytes,
        u64::try_from(volume.measured.max(0)).unwrap_or(0)
    );

    // 显式 paths 的自动（非手动）目录刷新：只核对给定目录。
    let extra_dir = fx.root.child("extra");
    write_file(&fx.root.path().join("extra\\second.txt"), b"second extra");
    let auto = engine
        .scan_blocking(
            ScanRequest::for_volume(&fx.volume.id, RefreshOrigin::DIRECTORY)
                .with_paths(&[extra_dir])
                .with_test_root(&fx.volume.id, &fx.root.norm),
        )
        .expect("目录刷新成功");
    assert!(!auto.cancelled && auto.done.failed.is_empty());
    let read2 = fx.read();
    let files2 = query::list_files(
        &read2,
        Some(&fx.root.child("extra")),
        None,
        Some("path"),
        Some(100),
        Some(0),
    )
    .expect("目录刷新后列表");
    assert!(
        files2
            .items
            .iter()
            .any(|f| f.path.ends_with("extra\\second.txt"))
    );
}

#[test]
fn progress_throttle_merges_per_drive_and_flushes_terminal_events() {
    let clock = FakeClock::new(0);
    let mut throttle = ProgressThrottle::new(clock.backend(), 200);
    let event = |drive: &str, files: u64, state: ScanState| ScanProgressEvent {
        drive: drive.to_owned(),
        state,
        files_seen: files,
        bytes_seen: files * 10,
        error: None,
    };

    let out = throttle.offer(event("F:", 1, ScanState::Scanning));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].files_seen, 1);

    clock.set(50);
    assert!(
        throttle
            .offer(event("F:", 2, ScanState::Scanning))
            .is_empty()
    );
    clock.set(80);
    assert!(
        throttle
            .offer(event("F:", 3, ScanState::Scanning))
            .is_empty()
    );
    // 另一个盘不受 F 的窗口影响
    let other = throttle.offer(event("G:", 10, ScanState::Scanning));
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].drive, "G:");

    // F 到期：发出窗口内最新的合并值（files=3）
    clock.set(200);
    let due = throttle.tick();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].drive, "F:");
    assert_eq!(due[0].files_seen, 3);
    assert_eq!(due[0].bytes_seen, 30);

    // 新窗口内再次被合并；终态 Done 立即发并清除待发
    clock.set(210);
    assert!(
        throttle
            .offer(event("F:", 4, ScanState::Scanning))
            .is_empty()
    );
    let done = throttle.offer(event("F:", 4, ScanState::Done));
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].state, ScanState::Done);
    assert!(throttle.flush().is_empty());

    // G 的窗口到期
    clock.set(250);
    assert!(
        throttle
            .offer(event("G:", 11, ScanState::Scanning))
            .is_empty()
    );
    clock.set(300);
    let due_g = throttle.tick();
    assert_eq!(due_g.len(), 1);
    assert_eq!(due_g[0].drive, "G:");
    assert_eq!(due_g[0].files_seen, 11);

    // Failed 立即发，带错误
    clock.set(310);
    assert!(
        throttle
            .offer(event("F:", 5, ScanState::Scanning))
            .is_empty()
    );
    let failed = throttle.offer(ScanProgressEvent {
        drive: "F:".to_owned(),
        state: ScanState::Failed,
        files_seen: 5,
        bytes_seen: 50,
        error: Some("错误".to_owned()),
    });
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].state, ScanState::Failed);
    assert_eq!(failed[0].error.as_deref(), Some("错误"));
    assert!(throttle.flush().is_empty());
}

#[test]
fn scan_blocking_reentry_reports_scanning_in_progress() {
    let fx = Fixture::new("reentry");
    let _ = build_main_tree(&fx.root);
    let gate = Arc::new((Mutex::new((false, false)), std::sync::Condvar::new()));
    let gate_obs = gate.clone();
    let armed = Arc::new(AtomicBool::new(true));
    let armed_obs = armed.clone();
    let observer: ScanObserver = Arc::new(move |event| {
        if let ScanEvent::Progress(p) = &event
            && p.state == ScanState::Scanning
            && armed_obs.swap(false, Ordering::SeqCst)
        {
            let (lock, cv) = &*gate_obs;
            let mut st = lock.lock().expect("门锁");
            st.0 = true;
            cv.notify_all();
            while !st.1 {
                st = cv.wait(st).expect("门等待");
            }
        }
    });
    let config = ScanEngineConfig::new(fx.env.clone()).with_observer(observer);
    let engine = ScanEngine::new(fx.store.clone(), config);
    let engine_for_thread = engine.clone();
    let request = fx.full_request();
    let handle = std::thread::spawn(move || engine_for_thread.scan_blocking(request));
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().expect("门锁");
        while !st.0 {
            let (g, _) = cv
                .wait_timeout(st, Duration::from_secs(10))
                .expect("等待扫描开始");
            st = g;
        }
    }
    // 同引擎重入（另一线程）→ 立即「正在扫描中」
    let busy = engine
        .scan_blocking(fx.full_request())
        .expect_err("重入必须失败");
    assert!(is_scanning_error(&busy), "{busy}");
    assert!(busy.to_string().contains(BUSY_MESSAGE), "{busy}");
    // 释放门，首次扫描正常完成
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().expect("门锁");
        st.1 = true;
        cv.notify_all();
    }
    let outcome = handle
        .join()
        .expect("扫描线程")
        .expect("首次扫描应正常完成");
    assert!(!outcome.cancelled && outcome.done.failed.is_empty());
}

#[test]
fn rescan_background_cancels_running_batch_and_finishes_queue() {
    let fx = Fixture::new("cancel");
    let _ = build_main_tree(&fx.root);
    let gate = Arc::new((Mutex::new((false, false)), std::sync::Condvar::new()));
    let gate_obs = gate.clone();
    let armed = Arc::new(AtomicBool::new(true));
    let armed_obs = armed.clone();
    let events: Arc<Mutex<Vec<ScanEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let events_sink = events.clone();
    let observer: ScanObserver = Arc::new(move |event| {
        events_sink.lock().expect("事件锁").push(event.clone());
        if let ScanEvent::Progress(p) = &event
            && p.state == ScanState::Scanning
            && armed_obs.swap(false, Ordering::SeqCst)
        {
            let (lock, cv) = &*gate_obs;
            let mut st = lock.lock().expect("门锁");
            st.0 = true;
            cv.notify_all();
            while !st.1 {
                st = cv.wait(st).expect("门等待");
            }
        }
    });
    let config = ScanEngineConfig::new(fx.env.clone()).with_observer(observer);
    let engine = ScanEngine::new(fx.store.clone(), config);
    engine.rescan(fx.full_request()).expect("后台首次全量");
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().expect("门锁");
        while !st.0 {
            let (g, _) = cv
                .wait_timeout(st, Duration::from_secs(10))
                .expect("等后台进入扫描");
            st = g;
        }
    }
    // 扫描进行中来了新的后台请求：合并入队 + 取消正在执行的任务。
    let second =
        ScanRequest::all(RefreshOrigin::FULL_SCAN).with_test_root(&fx.volume.id, &fx.root.norm);
    engine.rescan(second).expect("后台第二次请求");
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().expect("门锁");
        st.1 = true;
        cv.notify_all();
    }
    assert!(
        engine.wait_idle_timeout(Duration::from_secs(20)),
        "后台队列应在超时前完成"
    );
    let evs = events.lock().expect("事件锁").clone();
    let dones: Vec<_> = evs
        .iter()
        .filter_map(|e| match e {
            ScanEvent::Done(done) => Some(done.clone()),
            _ => None,
        })
        .collect();
    assert!(
        dones.len() >= 2,
        "被取消的旧批次与新批次都应发出 done，实际 {} 条",
        dones.len()
    );
    let last = dones.last().expect("最后一次 done");
    assert!(last.failed.is_empty(), "{:?}", last.failed);
    assert!(
        last.scanned > 0,
        "合并后的新批次应正常完成扫描（scanned={}）",
        last.scanned
    );
    // 最终数据可用
    let read = fx.read();
    let snap = read.read_snapshot().expect("快照");
    assert!(
        snap.volumes
            .iter()
            .any(|v| v.id == fx.volume.id && v.generation > 0)
    );
}

#[test]
fn failure_of_one_volume_is_isolated_and_done_reports_it() {
    let fx = Fixture::new("isolate");
    let _ = build_main_tree(&fx.root);
    let mut env = fx.env.clone();
    let fake = Volume {
        id: "SPACELUME-FAKE-VOL".to_owned(),
        root: "Z:\\".to_owned(),
        label: "假卷".to_owned(),
        format: "NTFS".to_owned(),
        online: true,
        total: 1 << 40,
        free: 1 << 39,
        available: 1 << 39,
        ..Volume::default()
    };
    env.drives = Some(vec![fake, fx.volume.clone()]);
    let (observer, events) = observer_pair();
    let config = ScanEngineConfig::new(env).with_observer(observer);
    let engine = ScanEngine::new(fx.store.clone(), config);
    let outcome = engine
        .scan_blocking(ScanRequest::rescan(true).with_test_root(&fx.volume.id, &fx.root.norm))
        .expect("单卷失败不应让整体调用失败");
    assert!(!outcome.cancelled);
    assert_eq!(outcome.done.failed.len(), 1, "{:?}", outcome.done.failed);
    let failure = &outcome.done.failed[0];
    assert!(
        failure.drive.starts_with('Z') || failure.drive == "Z:",
        "失败应记在假卷上：{failure:?}"
    );
    assert!(!failure.error.is_empty());
    assert!(outcome.done.scanned > 0, "合成卷应扫描成功");
    // 成功卷的数据可用
    let read = fx.read();
    let files = query::list_files(&read, Some(&fx.root.norm), None, None, Some(100), Some(0))
        .expect("成功卷文件列表");
    assert_eq!(files.total, 4);
    // 事件里该卷 Failed、有 error；整体 Done 是最后一条
    let evs = events.lock().expect("事件锁").clone();
    assert!(evs.iter().any(
        |e| matches!(e, ScanEvent::Progress(p) if p.state == ScanState::Failed && p.error.is_some())
    ));
    assert!(matches!(evs.last(), Some(ScanEvent::Done(d)) if !d.failed.is_empty()));
}

#[test]
fn swapped_volumes_on_same_drive_keep_cache_without_mixing_live_views() {
    let fx = Fixture::new("swap-cache");
    let _ = build_main_tree(&fx.root);
    let first = fx
        .engine()
        .scan_blocking(fx.full_request())
        .expect("A 盘首次全量扫描");
    assert!(first.done.failed.is_empty(), "{:?}", first.done.failed);
    let real_id = fx.volume.id.clone();
    let real_label = fx.volume.label.clone();
    let base = fx.store.read_snapshot().expect("A 盘快照");
    let cached_head = fx.store.head(&real_id).expect("A head");
    assert!(cached_head > 0);
    assert_eq!(base.volumes.len(), 1);
    let drive_query = fx.volume.root.clone();
    let original_files = query::list_files(
        &fx.read(),
        Some(&fx.root.norm),
        None,
        None,
        Some(100),
        Some(0),
    )
    .expect("A 文件列表");
    assert!(original_files.total > 0);
    let token = CancelToken::new();

    // 1) A 拔掉、没有新盘：离线缓存仍可作为磁盘占位/详情查看；但文件/应用/清理候选只认在线卷 → 全空。
    let mut a_offline = base.clone();
    a_offline.volumes[0].online = false;
    fx.store
        .save_snapshot(&a_offline, &token)
        .expect("保存 A 离线快照");
    let read = fx.read();
    let disks = query::list_disks(&read).expect("磁盘列表");
    assert_eq!(disks.len(), 1);
    assert_eq!(disks[0].state, "offline");
    let files = query::list_files(&read, Some(&fx.root.norm), None, None, Some(100), Some(0))
        .expect("离线文件列表");
    assert_eq!(files.total, 0, "离线 A 的缓存文件不应出现在实时文件列表");
    assert!(
        query::list_apps(&read, None, None)
            .expect("应用")
            .is_empty(),
        "离线 A 的缓存应用不应出现在应用列表"
    );
    let overview = query::get_overview(&read).expect("总览");
    assert_eq!(overview.drives_online, 0);
    assert_eq!(overview.apps_count, 0);
    assert_eq!(overview.locations_count, 0);
    assert!(
        overview.categories.iter().all(|c| c.bytes == 0),
        "离线 A 不应贡献分类字节"
    );
    assert!(
        query::list_clean_candidates(&read)
            .expect("清理候选")
            .is_empty(),
        "离线 A 不应贡献清理候选"
    );

    // 2) 换上 B（不同卷 Id、同样挂载到 A 的盘符，尚未扫描）：磁盘页只显示 B 一张在线盘，
    //    A 的离线缓存被遮蔽；所有实时查询只认 B（无数据 → 空），绝不混入 A 的缓存。
    let b = Volume {
        id: "SPACELUME-SECOND-DISK-TEST".to_owned(),
        root: fx.volume.root.clone(),
        label: "第二块移动硬盘".to_owned(),
        format: "NTFS".to_owned(),
        online: true,
        generation: 0,
        total: 1 << 40,
        free: 1 << 39,
        available: 1 << 39,
        ..Volume::default()
    };
    let mut with_b = base.clone();
    with_b.volumes[0].online = false;
    with_b.volumes.push(b.clone());
    with_b.apps.clear();
    fx.store
        .save_snapshot(&with_b, &token)
        .expect("保存 B 在线快照");
    let read = fx.read();
    let disks = query::list_disks(&read).expect("磁盘列表");
    assert_eq!(
        disks.len(),
        1,
        "同盘符只显示当前在线 B，不出现重复盘符：{disks:?}"
    );
    assert_eq!(disks[0].state, "online");
    assert_eq!(disks[0].name, "第二块移动硬盘");
    let detail = query::get_disk(&read, &drive_query).expect("按盘符查详情应选中在线 B");
    assert_eq!(detail.disk.name, "第二块移动硬盘");
    assert!(
        detail.categories.is_empty(),
        "B 尚无索引，不能显示 A 的分类"
    );
    let files = query::list_files(&read, Some(&fx.root.norm), None, None, Some(100), Some(0))
        .expect("B 文件列表");
    assert_eq!(files.total, 0, "A 离线缓存的文件不能混入在线 B 视图");
    assert!(
        query::list_apps(&read, None, None)
            .expect("应用")
            .is_empty(),
        "A 离线缓存的应用不能混入在线 B 视图"
    );
    let overview = query::get_overview(&read).expect("总览");
    assert_eq!(overview.drives_online, 1);
    assert_eq!(overview.apps_count, 0);
    assert_eq!(overview.locations_count, 0);
    assert_eq!(overview.total_bytes, 1 << 40, "容量只算在线 B");
    assert!(overview.categories.iter().all(|c| c.bytes == 0));
    let clean = query::list_clean_candidates(&read).expect("清理候选");
    assert!(
        clean.is_empty(),
        "A 离线缓存的清理候选不能混入 B 的清理名单"
    );
    assert_eq!(
        fx.store.head(&real_id).expect("A head"),
        cached_head,
        "A 的索引缓存必须保留（供重插复用）"
    );

    // 3) A 插回来（B 变离线）：A 的既有缓存/游标原样可用，不重扫即可看到 A 的文件；只显示在线 A。
    let mut b_off = b.clone();
    b_off.online = false;
    b_off.generation = 6;
    b_off.index_root = fx.volume.root.clone();
    b_off.journal = 55;
    b_off.cursor = 777;
    let mut back_a = base.clone();
    back_a.volumes.push(b_off);
    fx.store
        .save_snapshot(&back_a, &token)
        .expect("保存 A 插回快照");
    let read = fx.read();
    let disks = query::list_disks(&read).expect("磁盘列表");
    assert_eq!(
        disks.len(),
        1,
        "A 插回后只显示在线 A，隐藏 B 的离线缓存占位：{disks:?}"
    );
    assert_eq!(disks[0].state, "online");
    assert_eq!(disks[0].name, real_label);
    let detail = query::get_disk(&read, &drive_query).expect("按盘符查详情应选回在线 A");
    assert_eq!(detail.disk.name, real_label);
    assert!(!detail.categories.is_empty(), "A 的旧分类缓存仍可用");
    let files = query::list_files(&read, Some(&fx.root.norm), None, None, Some(100), Some(0))
        .expect("A 插回文件列表");
    assert_eq!(
        files.total, original_files.total,
        "A 的缓存文件无需重扫即可见"
    );
    assert_eq!(fx.store.head(&real_id).expect("A head"), cached_head);
    let snap = read.read_snapshot().expect("读回快照");
    let cached_b = snap
        .drive("SPACELUME-SECOND-DISK-TEST")
        .expect("B 离线缓存保留");
    assert!(!cached_b.online);
    assert_eq!(cached_b.generation, 6);
    assert_eq!(cached_b.journal, 55);
    assert_eq!(cached_b.cursor, 777);
}
#[test]
fn successful_scan_keeps_offline_cached_volume_rows_for_alternating_disks() {
    let fx = Fixture::new("swap-keep-cache");
    let _ = build_main_tree(&fx.root);
    let first = fx
        .engine()
        .scan_blocking(fx.full_request())
        .expect("A 盘全量扫描");
    assert!(first.done.failed.is_empty(), "{:?}", first.done.failed);
    let real_id = fx.volume.id.clone();
    let cached_id = "SPACELUME-CACHED-SECOND-DISK";
    let token = CancelToken::new();

    // 把第二块盘 B 作为离线缓存加进快照（同盘符、不同卷 Id、已有索引代与游标），并写入它的索引行。
    let mut snapshot = fx.store.read_snapshot().expect("A 盘快照");
    snapshot.volumes.push(Volume {
        id: cached_id.to_owned(),
        root: fx.volume.root.clone(),
        label: "缓存的第二块盘".to_owned(),
        format: "NTFS".to_owned(),
        online: false,
        generation: 4,
        index_root: fx.volume.root.clone(),
        journal: 55,
        cursor: 777,
        ..Volume::default()
    });
    fx.store
        .save_snapshot(&snapshot, &token)
        .expect("保存含 B 离线缓存的快照");
    fx.store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO scan(g,vol,root,full) VALUES(900050,?1,'G:\\',1)",
                rusqlite::params![cached_id],
            )?;
            conn.execute(
                "INSERT INTO head(vol,g) VALUES(?1,900050)",
                rusqlite::params![cached_id],
            )?;
            conn.execute(
                "INSERT INTO dirty(vol,path,seq) VALUES(?1,'G:\\pending',1)",
                rusqlite::params![cached_id],
            )?;
            conn.execute(
                "INSERT INTO review_log(vol,entity,doc) VALUES(?1,'E','{}')",
                rusqlite::params![cached_id],
            )?;
            conn.execute(
                "INSERT INTO entry(g,n,p,depth,name,k,folder) VALUES(900050,1,0,0,'root','cached-root',1)",
                [],
            )?;
            Ok(())
        })
        .expect("写入 B 的缓存索引行");

    // A 再次扫描成功：B 仍在快照（离线缓存），其 head/entry/dirty/review_log 与代/游标必须保留。
    let second = fx
        .engine()
        .scan_blocking(fx.incremental_request())
        .expect("A 盘增量扫描成功");
    assert!(second.done.failed.is_empty(), "{:?}", second.done.failed);
    assert!(fx.store.head(&real_id).expect("A head") > 0);
    assert_eq!(
        fx.store.head(cached_id).expect("B head"),
        900050,
        "离线缓存卷的 head 不应被清理"
    );
    let kept = fx
        .store
        .with_conn(|conn| {
            Ok([
                conn.query_row("SELECT COUNT(*) FROM entry WHERE g=900050", [], |row| {
                    row.get::<_, i64>(0)
                })?,
                conn.query_row(
                    "SELECT COUNT(*) FROM dirty WHERE vol=?1",
                    rusqlite::params![cached_id],
                    |row| row.get::<_, i64>(0),
                )?,
                conn.query_row(
                    "SELECT COUNT(*) FROM review_log WHERE vol=?1",
                    rusqlite::params![cached_id],
                    |row| row.get::<_, i64>(0),
                )?,
                conn.query_row(
                    "SELECT COUNT(*) FROM scan WHERE vol=?1",
                    rusqlite::params![cached_id],
                    |row| row.get::<_, i64>(0),
                )?,
            ])
        })
        .expect("统计 B 缓存");
    assert_eq!(
        kept,
        [1, 1, 1, 1],
        "同盘符另一块盘的离线缓存不得被当成孤儿清除"
    );
    let after = fx.store.read_snapshot().expect("扫描后的快照");
    let cached = after.drive(cached_id).expect("B 仍在快照");
    assert!(!cached.online);
    assert_eq!(cached.generation, 4);
    assert_eq!(cached.journal, 55);
    assert_eq!(cached.cursor, 777);
    assert_eq!(cached.label, "缓存的第二块盘");
}

#[test]
fn successful_scan_purges_orphan_volume_rows_no_longer_in_snapshot() {
    let fx = Fixture::new("purge-orphan");
    let _ = build_main_tree(&fx.root);
    let first = fx
        .engine()
        .scan_blocking(fx.full_request())
        .expect("首次全量扫描");
    assert!(first.done.failed.is_empty(), "{:?}", first.done.failed);
    let real_id = fx.volume.id.clone();

    // 模拟上次换盘清理被取消/中断遗留的无快照孤儿卷（不参与快照/查询，但仍占着 head/scan/entry 等）。
    let orphan = "SPACELUME-ORPHAN-TEST";
    fx.store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO scan(g,vol,root,full) VALUES(900001,?1,'Z:\\',1)",
                rusqlite::params![orphan],
            )?;
            conn.execute(
                "INSERT INTO head(vol,g) VALUES(?1,900001)",
                rusqlite::params![orphan],
            )?;
            conn.execute(
                "INSERT INTO dirty(vol,path,seq) VALUES(?1,'Z:\\x',1)",
                rusqlite::params![orphan],
            )?;
            conn.execute(
                "INSERT INTO review_log(vol,entity,doc) VALUES(?1,'E','{}')",
                rusqlite::params![orphan],
            )?;
            conn.execute(
                "INSERT INTO entry(g,n,p,depth,name,k,folder) VALUES(900001,1,0,0,'root','orphan-root',1)",
                [],
            )?;
            Ok(())
        })
        .expect("注入孤儿卷数据");

    let second = fx
        .engine()
        .scan_blocking(fx.incremental_request())
        .expect("再次扫描成功");
    assert!(second.done.failed.is_empty(), "{:?}", second.done.failed);
    assert!(fx.store.head(&real_id).expect("当前卷 head") > 0);
    let orphan_rows = fx
        .store
        .with_conn(|conn| {
            Ok([
                conn.query_row(
                    "SELECT COUNT(*) FROM scan WHERE vol=?1",
                    rusqlite::params![orphan],
                    |row| row.get::<_, i64>(0),
                )?,
                conn.query_row(
                    "SELECT COUNT(*) FROM head WHERE vol=?1",
                    rusqlite::params![orphan],
                    |row| row.get::<_, i64>(0),
                )?,
                conn.query_row("SELECT COUNT(*) FROM entry WHERE g=900001", [], |row| {
                    row.get::<_, i64>(0)
                })?,
                conn.query_row(
                    "SELECT COUNT(*) FROM dirty WHERE vol=?1",
                    rusqlite::params![orphan],
                    |row| row.get::<_, i64>(0),
                )?,
                conn.query_row(
                    "SELECT COUNT(*) FROM review_log WHERE vol=?1",
                    rusqlite::params![orphan],
                    |row| row.get::<_, i64>(0),
                )?,
            ])
        })
        .expect("统计孤儿卷残留");
    assert_eq!(orphan_rows, [0, 0, 0, 0, 0], "成功发布快照后应清掉无主旧卷");
    let snap = fx.store.read_snapshot().expect("读取当前快照");
    assert_eq!(snap.volumes.len(), 1, "清理孤儿不应动当前快照卷");
    assert_eq!(snap.volumes[0].id, real_id);
}

#[test]
fn global_failure_still_emits_done_with_star_failure() {
    let fx = Fixture::new("global-fail");
    let mut env = fx.env.clone();
    env.drives = Some(Vec::new());
    let (observer, events) = observer_pair();
    let config = ScanEngineConfig::new(env).with_observer(observer);
    let engine = ScanEngine::new(fx.store.clone(), config);
    let err = engine
        .scan_blocking(ScanRequest::rescan(true))
        .expect_err("没有在线卷应失败");
    assert!(!err.to_string().is_empty());
    let evs = events.lock().expect("事件锁").clone();
    let done = match evs.last() {
        Some(ScanEvent::Done(done)) => done.clone(),
        other => panic!("失败时也必须发出 Done：{other:?}"),
    };
    assert_eq!(done.failed.len(), 1);
    assert_eq!(done.failed[0].drive, "*");
    assert!(!done.failed[0].error.is_empty());
}

#[test]
fn cross_connection_write_lock_maps_to_scanning_in_progress() {
    let fx = Fixture::new("busy");
    let _ = build_main_tree(&fx.root);
    let engine = fx.engine();
    let first = engine.scan_blocking(fx.full_request()).expect("首次全量");
    assert!(!first.cancelled && first.done.failed.is_empty());
    // 另一个连接持有 SQLite 写锁（BEGIN IMMEDIATE）→ 模拟其他进程正在扫描。
    let other = Store::open(&fx.db_path).expect("打开第二个连接");
    other
        .with_conn(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            Ok(())
        })
        .expect("第二连接取得写锁");
    let err = engine
        .scan_blocking(fx.full_request())
        .expect_err("写锁被占必须失败");
    assert!(
        is_scanning_error(&err),
        "跨连接写锁应映射为正在扫描中：{err}"
    );
    assert!(err.to_string().contains(BUSY_MESSAGE), "{err}");
    other
        .with_conn(|conn| {
            conn.execute_batch("ROLLBACK")?;
            Ok(())
        })
        .expect("释放写锁");
    // 释放后可再次刷新
    let again = engine
        .scan_blocking(fx.incremental_request())
        .expect("释放后增量");
    assert!(!again.cancelled && again.done.failed.is_empty());
}

#[test]
fn query_reports_not_scanned_for_empty_database() {
    let dir = TempDir::new("q-empty");
    let db_path = dir.path().join("spacelume.db");
    let store = Store::open(&db_path).expect("建空库");
    drop(store);
    let read = ReadStore::open(&db_path).expect("只读打开空库");
    for err in [
        query::get_overview(&read).err(),
        query::list_disks(&read).err(),
        query::list_categories(&read).err(),
        query::get_disk(&read, "C:").err(),
        query::get_disk_categories(&read, "C:").err(),
        query::list_apps(&read, None, None).err(),
        query::get_app(&read, "x").err(),
        query::list_files(&read, None, None, None, None, None).err(),
        query::list_clean_candidates(&read).err(),
    ] {
        let err = err.expect("空库应返回错误");
        assert!(
            matches!(err, crate::error::SpacelumeError::NotFound(_)),
            "{err}"
        );
        assert!(err.to_string().contains("尚未扫描"), "{err}");
    }
    // 缺库：ReadStore::open 的既有 NotFound 口径
    let missing = ReadStore::open(dir.path().join("nope.db"))
        .err()
        .expect("缺库报错");
    assert!(matches!(missing, crate::error::SpacelumeError::NotFound(_)));
    assert!(missing.to_string().contains("尚未扫描"), "{missing}");
}

#[test]
fn tree_reader_reads_rail_marker_only_for_wellformed_identity_json() {
    let fx = Fixture::new("rail-marker");
    write_file(
        &fx.root
            .path()
            .join("game\\rail_files\\rail_game_identify.json"),
        br#"{"game_id":12345}"#,
    );
    write_file(
        &fx.root
            .path()
            .join("bad\\rail_files\\rail_game_identify.json"),
        b"not-json",
    );
    write_file(
        &fx.root.path().join("game\\rail_files\\other.json"),
        br#"{"game_id":12345}"#,
    );
    let engine = fx.engine();
    let outcome = engine
        .scan_blocking(fx.full_request())
        .expect("扫描含 marker 的树");
    assert!(!outcome.cancelled && outcome.done.failed.is_empty());
    let read = fx.read();
    read.with_conn(|conn| {
        let generation: i64 = conn.query_row(
            "SELECT g FROM head WHERE vol=?1",
            rusqlite::params![fx.volume.id],
            |r| r.get(0),
        )?;
        let mut stmt = conn.prepare(
            "SELECT p.dir, e.marker FROM entry e JOIN entry p ON p.g=e.g AND p.n=e.p WHERE e.g=?1 AND e.folder=0 AND e.name='rail_game_identify.json' ORDER BY p.dir",
        )?;
        let rows = stmt.query_map(rusqlite::params![generation], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?))
        })?;
        let mut found = Vec::new();
        for row in rows {
            found.push(row?);
        }
        let good = found
            .iter()
            .find(|(dir, _)| dir.as_deref().is_some_and(|d| d.ends_with("game\\rail_files")))
            .expect("游戏 rail_files 目录");
        assert_eq!(good.1.as_deref(), Some("rail:12345"));
        let bad = found
            .iter()
            .find(|(dir, _)| dir.as_deref().is_some_and(|d| d.ends_with("bad\\rail_files")))
            .expect("坏 rail_files 目录");
        assert_eq!(bad.1, None, "非 JSON 内容不应产生 marker");
        let other: Option<String> = conn.query_row(
            "SELECT marker FROM entry WHERE g=?1 AND name='other.json'",
            rusqlite::params![generation],
            |r| r.get(0),
        )?;
        assert_eq!(other, None, "非固定文件名的 JSON 不读正文");
        Ok(())
    })
    .expect("读取 marker 断言");
}

#[test]
fn discovery_steam_fixture_is_injected_without_real_disk_scan() {
    let root = TempDir::new("steam");
    let env_root = root.child("env");
    let steam = paths::combine(&env_root, "Steam");
    let steamapps = paths::combine(&steam, "steamapps");
    let game_dir = paths::combine(&paths::combine(&steamapps, "common"), "TestGame");
    fs::create_dir_all(&game_dir).expect("建游戏目录");
    write_file(
        &PathBuf::from(steamapps.clone()).join("libraryfolders.vdf"),
        b"\"libraryfolders\"\n{\n \"0\"\n {\n  \"path\" \"unused\"\n }\n}\n",
    );
    write_file(
        &PathBuf::from(steamapps.clone()).join("appmanifest_730.acf"),
        b"\"AppState\"\n{\n \"appid\" \"730\"\n \"name\" \"Test Game\"\n \"installdir\" \"TestGame\"\n}\n",
    );
    let mut env = synthetic_env(&root.norm, Vec::new());
    env.steam_roots = Some(vec![steam.clone()]);
    let prefs: CiMap<Preference> = CiMap::new();
    let token = CancelToken::new();
    let snapshot = discovery::discover(&Snapshot::default(), &prefs, &env, &token, None, false)
        .expect("发现成功");
    let app = snapshot
        .apps
        .iter()
        .find(|a| a.id == "steam:730")
        .expect("应发现 Steam 游戏 steam:730");
    assert_eq!(app.name, "Test Game");
    assert_eq!(app.kind, "Steam 游戏");
    assert_eq!(app.steam_id, "730");
    assert!(
        app.roots.iter().any(|r| paths::same(&r.path, &game_dir)),
        "应添加游戏本体根：{:?}",
        app.roots
    );
    // 手动偏好（便携）也进入发现结果，only_manual=true
    let mut prefs2: CiMap<Preference> = CiMap::new();
    prefs2.insert(
        "portable:myapp",
        Preference {
            id: "portable:myapp".into(),
            portable: true,
            manual_name: "我的便携软件".into(),
            ..Preference::default()
        },
    );
    let snapshot2 = discovery::discover(&Snapshot::default(), &prefs2, &env, &token, None, false)
        .expect("带偏好的发现");
    let manual = snapshot2
        .apps
        .iter()
        .find(|a| a.id == "portable:myapp")
        .expect("手动偏好应进入发现结果");
    assert!(manual.only_manual);
    assert_eq!(manual.name, "我的便携软件");
}
