//! 文件日志初始化（docs/architecture.md §5.1/§10）：项目根 `date\logs\spacelume.log`。
//!
//! - `tracing` 事件写入 `spacelume.log`（纯文本、无 ANSI、含级别/目标/时间），按文件大小滚动：
//!   当前文件超过 5 MiB 时把旧文件改名为 `spacelume.log.1`（保留一个备份，新事件写新文件）。
//! - 日志只应包含卷/数量/耗时/错误码/方法名等脱敏信息；本模块自身不把完整路径写进日志或 stderr。
//! - 初始化失败不影响应用启动：退回 stderr 一行提示，之后 tracing 事件成为 no-op。
//!
//! 只写产品自己的 `date\logs\` 数据目录；测试只用 `%TEMP%` 下自建目录。

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tracing::Level;
use tracing_subscriber::fmt::MakeWriter;

/// 单个日志文件的最大字节数（超过后滚动到 `spacelume.log.1`）。
pub const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

/// 在 `main` 最开始调用一次：创建日志目录并安装全局 tracing subscriber。
pub fn init() {
    let Some(dir) = default_log_dir() else {
        return;
    };
    let path = dir.join("spacelume.log");
    let writer = match RollingMakeWriter::open(&path, MAX_LOG_BYTES) {
        Ok(writer) => writer,
        Err(error) => {
            eprintln!("初始化日志文件失败：{error}");
            return;
        }
    };
    let result = tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(false)
        .with_max_level(Level::INFO)
        .try_init();
    if let Err(error) = result {
        eprintln!("初始化日志订阅失败：{error}");
    }
}

/// `<数据目录>\logs`（默认项目根 `date\logs`）；无法确定数据目录时返回 `None`（不写其它目录）。
fn default_log_dir() -> Option<PathBuf> {
    spacelume_core::store::default_data_directory().map(|dir| dir.join("logs"))
}

/// 备份文件名：`<name>.1`（如 `spacelume.log.1`）。
fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(OsString::from).unwrap_or_default();
    name.push(".1");
    path.with_file_name(name)
}

struct RollingState {
    path: PathBuf,
    backup: PathBuf,
    max_bytes: u64,
    file: Option<File>,
    size: u64,
}

impl RollingState {
    fn open(path: &Path, max_bytes: u64) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let size = file.metadata()?.len();
        Ok(Self {
            path: path.to_path_buf(),
            backup: backup_path(path),
            max_bytes: max_bytes.max(1),
            file: Some(file),
            size,
        })
    }

    /// 按大小滚动：先关闭当前句柄（Windows 上改名打开中的文件可能失败）→ 删除旧备份 →
    /// 当前文件改名 `.1` → 新建追加文件。改名失败时尽量重新打开原文件继续追加，不 panic。
    fn rotate(&mut self) {
        self.file = None;

        let rotated = (|| -> io::Result<()> {
            if self.backup.exists() {
                fs::remove_file(&self.backup)?;
            }
            fs::rename(&self.path, &self.backup)?;
            Ok(())
        })();

        match OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            Ok(file) => {
                // 成功改名后新文件从 0 开始；改名失败时可能仍在追加原文件，重新取长度。
                self.size = file
                    .metadata()
                    .map(|meta| meta.len())
                    .unwrap_or_else(|_| if rotated.is_ok() { 0 } else { self.size });
                self.file = Some(file);
            }
            Err(_) => {
                // 无法重新打开当前日志：后续写入返回错误（不 panic）；保留原大小仅作状态记录。
                self.file = None;
            }
        }
    }

    fn write_bytes(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.size > 0
            && self
                .size
                .saturating_add(u64::try_from(buf.len()).unwrap_or(u64::MAX))
                > self.max_bytes
        {
            self.rotate();
        }
        let written = match self.file.as_mut() {
            Some(file) => file.write(buf)?,
            None => return Err(io::Error::other("日志文件当前不可写")),
        };
        self.size = self
            .size
            .saturating_add(u64::try_from(written).unwrap_or(u64::MAX));
        Ok(written)
    }
}

/// `tracing_subscriber::fmt` 使用的写入器：每次 `make_writer` 共享同一个滚动文件状态。
#[derive(Clone)]
pub struct RollingMakeWriter {
    inner: Arc<Mutex<RollingState>>,
}

impl RollingMakeWriter {
    /// 打开（必要时创建目录与文件）给定路径；`max_bytes` 为单文件字节上限。
    pub fn open(path: &Path, max_bytes: u64) -> io::Result<Self> {
        Ok(Self {
            inner: Arc::new(Mutex::new(RollingState::open(path, max_bytes)?)),
        })
    }
}

impl<'a> MakeWriter<'a> for RollingMakeWriter {
    type Writer = RollingGuard<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        RollingGuard { inner: &self.inner }
    }
}

/// 单次事件写入用守卫（持锁期间写字节；锁中毒时返回 `io::Error`，不 panic）。
pub struct RollingGuard<'a> {
    inner: &'a Mutex<RollingState>,
}

impl Write for RollingGuard<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| io::Error::other("日志文件锁已失效"))?;
        guard.write_bytes(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| io::Error::other("日志文件锁已失效"))?;
        match guard.file.as_mut() {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
