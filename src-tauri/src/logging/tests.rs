//! `src-tauri/src/logging.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

static SERIAL: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "spacelume-logging-{label}-{}-{serial}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("创建合成日志测试目录");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.path) {
            eprintln!("清理日志测试目录失败：{error}");
        }
    }
}

#[test]
fn backup_name_appends_point_one() {
    assert_eq!(
        backup_path(Path::new("C:\\logs\\spacelume.log")),
        PathBuf::from("C:\\logs\\spacelume.log.1")
    );
}

#[test]
fn opens_creates_dirs_and_appends_existing_content() {
    let dir = TempDir::new("open");
    let path = dir.path.join("nested").join("logs").join("spacelume.log");
    fs::create_dir_all(path.parent().expect("日志路径应有父目录")).expect("建目录");
    fs::write(&path, b"old\n").expect("预置旧日志");
    let writer = RollingMakeWriter::open(&path, 1024).expect("打开滚动日志");
    {
        let mut guard = writer.make_writer();
        guard.write_all(b"new\n").expect("追加日志");
    }
    assert_eq!(fs::read(&path).expect("读日志"), b"old\nnew\n");
    assert!(!backup_path(&path).exists());
}

#[test]
fn rotates_when_exceeding_limit_and_keeps_single_backup() {
    let dir = TempDir::new("rotate");
    let path = dir.path.join("spacelume.log");
    let backup = backup_path(&path);
    let writer = RollingMakeWriter::open(&path, 16).expect("打开滚动日志");

    writer
        .make_writer()
        .write_all(b"first-record")
        .expect("写第一条");
    writer
        .make_writer()
        .write_all(b"second-record!")
        .expect("写第二条");
    // 1111111111+22222222222 = 21 > 16：第二条开始时滚动，first 进备份，当前只有 second。
    assert_eq!(fs::read(&backup).expect("读备份"), b"first-record");
    assert_eq!(fs::read(&path).expect("读当前"), b"second-record!");

    writer.make_writer().write_all(b"third").expect("写第三条");
    // 14 + 5 = 19 > 16：再次滚动；旧备份被新的当前（second）替换，当前只剩 third。
    assert_eq!(fs::read(&backup).expect("读新备份"), b"second-record!");
    assert_eq!(fs::read(&path).expect("读新当前"), b"third");
}

#[test]
fn a_single_oversized_record_is_written_whole_without_looping() {
    let dir = TempDir::new("oversized");
    let path = dir.path.join("spacelume.log");
    let writer = RollingMakeWriter::open(&path, 4).expect("打开滚动日志");
    writer
        .make_writer()
        .write_all(b"0123456789")
        .expect("写超限记录");
    assert_eq!(fs::read(&path).expect("读当前"), b"0123456789");
    assert!(!backup_path(&path).exists());
}
