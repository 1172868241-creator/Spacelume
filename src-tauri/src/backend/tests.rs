//! `src-tauri/src/backend.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use spacelume_core::query;
use spacelume_core::scan::busy_error;
use spacelume_core::scan::clean::{export_csv, list_candidates};

/// 合成临时目录：只在 `std::env::temp_dir()` 下自建子目录，绝不触碰真实
/// 真实 `date` 数据目录，也不触发任何真实扫描。
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "spacelume-backend-test-{tag}-{}-{nanos}-{serial}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("创建临时测试目录");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn db_path(&self) -> PathBuf {
        self.path.join("spacelume.db")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // 只清理本测试在系统临时目录里自建的合成目录；清理失败只报告原因。
        if let Err(error) = fs::remove_dir_all(&self.path) {
            eprintln!("清理临时测试目录失败：{error}");
        }
    }
}

/// 建一个只含 schema、没有任何扫描数据的合成空库（打开后立即关闭写连接）。
fn empty_database(temp: &TempDir) -> PathBuf {
    let db = temp.db_path();
    let store = Store::open(&db).expect("新建合成空库");
    drop(store);
    db
}

#[test]
fn invalid_data_message_is_passed_through_without_prefix() {
    let error = command_error(SpacelumeError::InvalidData(
        "不支持该格式（支持 JPG/PNG/WebP/BMP/GIF）".to_owned(),
    ));
    assert_eq!(error, "不支持该格式（支持 JPG/PNG/WebP/BMP/GIF）");
    assert!(!error.contains("数据无效："), "toast 不应带内部前缀");

    let error = command_error(SpacelumeError::InvalidData(
        "保存路径必须是绝对路径。".to_owned(),
    ));
    assert_eq!(error, "保存路径必须是绝对路径。");
}

#[test]
fn scanning_errors_map_to_the_exact_busy_message() {
    let busy = busy_error();
    assert!(is_scanning_error(&busy), "构造的扫描中错误应被 core 识别");
    assert_eq!(command_error(busy), BUSY_MESSAGE);
    assert_eq!(command_error(busy_error()), "正在扫描中");
    assert!(!command_error(busy_error()).contains("文件读写失败"));

    for sqlite_message in [
        "database is locked",
        "database table is locked",
        "database is busy",
        "schema is locked",
    ] {
        let error = SpacelumeError::Sqlite(sqlite_message.to_owned());
        assert!(
            is_scanning_error(&error),
            "{sqlite_message} 应识别为写锁占用"
        );
        assert_eq!(command_error(error), "正在扫描中", "{sqlite_message}");
    }
}

#[test]
fn other_errors_keep_their_chinese_prefix() {
    assert_eq!(
        command_error(SpacelumeError::Unsupported("AVIF".to_owned())),
        "暂不支持：AVIF"
    );
    let io = SpacelumeError::Io(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "文件不存在",
    ));
    assert_eq!(command_error(io), "文件读写失败：文件不存在");

    // 一般的 WouldBlock 不是「扫描中」，不应被误判成 BUSY_MESSAGE。
    let would_block = SpacelumeError::Io(std::io::Error::new(
        std::io::ErrorKind::WouldBlock,
        "资源暂时不可用",
    ));
    assert!(!is_scanning_error(&would_block));
    assert_eq!(command_error(would_block), "文件读写失败：资源暂时不可用");

    // 一般的 SQLite 错误保留原文前缀。
    assert_eq!(
        command_error(SpacelumeError::Sqlite("no such table: entry".to_owned())),
        "数据库错误：no such table: entry"
    );

    // NotFound 的「尚未扫描…」保留（统一中文前缀下内容不变）。
    let not_scanned = command_error(SpacelumeError::NotFound(
        "尚未扫描：请先执行一次磁盘扫描。".to_owned(),
    ));
    assert!(
        not_scanned.contains("尚未扫描：请先执行一次磁盘扫描。"),
        "{not_scanned}"
    );
    assert_eq!(not_scanned, "未找到：尚未扫描：请先执行一次磁盘扫描。");
    assert!(!not_scanned.contains("数据无效："));

    assert_eq!(
        command_error(SpacelumeError::NotFound("找不到应用：不存在".to_owned())),
        "未找到：找不到应用：不存在"
    );
}

#[test]
fn read_store_helper_reports_not_scanned_when_database_is_missing() {
    let temp = TempDir::new("missing");
    let db = temp.db_path();
    assert!(!db.exists());

    let error = with_read_store(&db, query::get_overview).expect_err("缺库应返回错误");
    assert!(
        error.contains("尚未扫描"),
        "缺库提示应保留「尚未扫描」：{error}"
    );
    assert_eq!(error, "未找到：尚未扫描：本机数据库不存在。");
    assert!(!db.exists(), "只读查询不得创建数据库文件");
}

#[test]
fn read_store_helper_reads_from_a_fresh_connection_per_call() {
    let temp = TempDir::new("fresh-read");
    let db = empty_database(&temp);

    // 空库（未扫描）：快照查询返回「尚未扫描」。
    let error = with_read_store(&db, query::get_overview).expect_err("空库应返回尚未扫描");
    assert_eq!(error, "未找到：尚未扫描：请先执行一次磁盘扫描。");

    // 同一路径只读连接能执行不依赖快照的查询（证明打开的是合成空库且每次调用都重新打开）。
    for _ in 0..3 {
        let candidates = with_read_store(&db, list_candidates).expect("空库清理候选为空列表");
        assert!(candidates.is_empty());
    }
}

#[test]
fn export_validation_errors_pass_through_without_internal_prefix() {
    let temp = TempDir::new("export");
    let db = empty_database(&temp);
    let target = temp.path().join("clean.csv");
    let selected = vec!["C:\\SpacelumeTest\\Temp".to_owned()];

    // 空选择：即使保存路径合法也不写文件。
    let error = export_clean_list(&db, &[], &target).expect_err("空选择应被拒绝");
    assert_eq!(error, "请先选择要导出的清理项。");
    assert!(!target.exists(), "校验失败不得创建导出文件");

    // 相对保存路径 → 原文直通（不带「数据无效：」前缀）。
    let relative = Path::new("relative-clean.csv");
    let error = export_clean_list(&db, &selected, relative).expect_err("相对保存路径应被拒绝");
    assert_eq!(error, "保存路径必须是绝对路径。");
    assert!(!relative.exists(), "校验失败不得创建相对路径文件");

    // 已存在的文件夹不能作为保存路径。
    let folder = temp.path().join("folder-target");
    fs::create_dir_all(&folder).expect("建合成目录");
    let error = export_clean_list(&db, &selected, &folder).expect_err("文件夹应被拒绝");
    assert_eq!(error, "保存路径不能是文件夹。");
    assert!(folder.is_dir(), "不得破坏已存在的文件夹");

    // 父目录不存在 → 原文直通，且不创建父目录。
    let missing_parent = temp.path().join("missing-parent").join("clean.csv");
    let error =
        export_clean_list(&db, &selected, &missing_parent).expect_err("父目录不存在应被拒绝");
    assert_eq!(error, "保存路径的父目录不存在。");
    assert!(!missing_parent.parent().expect("父目录").exists());

    // 空库里没有候选：所选清理项不在当前候选 → 原文直通，不创建目标文件。
    let error = export_clean_list(&db, &selected, &target).expect_err("不在候选内应被拒绝");
    assert_eq!(
        error,
        "所选清理项不在当前清理名单中：C:\\SpacelumeTest\\Temp"
    );
    assert!(!target.exists(), "校验失败不得创建导出文件");

    // 缺库同样在打开只读连接时以「尚未扫描」拒绝。
    let missing_db = temp.path().join("absent.db");
    let error = export_clean_list(&missing_db, &selected, &target).expect_err("缺库应返回错误");
    assert!(error.contains("尚未扫描"), "{error}");
    assert!(!target.exists());

    // 底层 export_csv 直调同样得到原文提示（确认 helper 未额外包前缀）。
    let store = ReadStore::open(&db).expect("打开合成空库只读连接");
    let error = export_csv(&store, &[], &target).expect_err("空选择应被拒绝");
    assert_eq!(command_error(error), "请先选择要导出的清理项。");
}
