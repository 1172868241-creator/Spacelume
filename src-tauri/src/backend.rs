//! 应用后端状态：本地数据库路径、常驻扫描引擎、只读访问 helper 与错误映射。
//!
//! - 启动时 [`BackendState::initialize`] **立即返回**：解析数据库路径后在后台线程执行
//!   `Store::open`（含 `user_version`/`quick_check`/结构校验与辅助表补齐，847 MB 大库实测约 1.2s）
//!   并用 `ScanEngineConfig::real().with_observer(...)` 构造常驻 [`ScanEngine`]；observer 经
//!   [`crate::events::emit_scan_event`] 把扫描事件发给前端。打开数据库的阻塞工作不占窗口主线程，
//!   WebView 得以立刻加载并绘制首屏。
//! - [`BackendState::database_path`] / [`BackendState::engine`] 在结果就绪前用条件变量等待
//!   （最长 60 秒，超时返回中文错误）；初始化失败（无法确定数据目录、数据库无法打开等）不 panic：
//!   原因记日志（不写完整路径）并以 [`Backend::Unavailable`] 保存中文错误，由命令原样返回。
//!   调用这两个方法的 Tauri 命令都是 `#[tauri::command(async)]`，在异步线程池等待而不阻塞主线程。
//! - 查询不长期持有 [`ReadStore`]：每次调用经 [`with_read_store`] 新开一个只读连接
//!   （`SQLITE_OPEN_READ_ONLY`，打开即 `BEGIN DEFERRED`），读到扫描后的最新快照，读完即释放。
//! - `rescan` 把请求交给常驻引擎：后台合并 / 取消旧任务并立即返回，进度 / 完成由
//!   `scan://progress` / `scan://done` 事件送达。首次启动的自动刷新由前端在**注册好事件监听之后**
//!   调 `rescan(false)` 触发（Tauri emit 不排队；若在 Rust `setup` 里直接开扫，首轮 done 可能在
//!   WebView 完成订阅前发出而丢失）。退出时 [`BackendState::shutdown`] 置位取消标志、取消进行中的
//!   批次、清空排队并拒绝新请求；若引擎尚在初始化，后台线程完成打开后会立即补调取消。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use spacelume_core::SpacelumeError;
use spacelume_core::scan::{
    BUSY_MESSAGE, ScanEngine, ScanEngineConfig, ScanObserver, is_scanning_error,
};
use spacelume_core::store::{ReadStore, Store, default_database_path};
use tauri::AppHandle;

use crate::events::emit_scan_event;

/// 无法确定应用数据目录（项目内 `date`）时返回给前端的中文错误。
const MISSING_DATA_DIR_MESSAGE: &str =
    "无法确定应用数据目录（项目内 date 目录），无法读取分析数据。";

/// 启动时数据库初始化失败的中文提示前缀（后面接 [`command_error`] 的中文原因）。
const DATABASE_OPEN_FAILED_PREFIX: &str = "无法打开本地数据库：";

/// `database_path()` / `engine()` 等待后台初始化完成的最长时间；超时返回中文错误而非永久挂起。
const READY_TIMEOUT: Duration = Duration::from_secs(60);

/// 应用后端状态：`app.manage(BackendState)` 后由命令用 `State<BackendState>` 取用。
pub struct BackendState {
    inner: Arc<BackendInner>,
}

struct BackendInner {
    /// 解析出的数据库路径；无法确定数据目录时为 `None`（此时 `result` 同步保存不可用原因）。
    database: Option<PathBuf>,
    /// 后台初始化结果：打开成功（持有常驻引擎）或不可用原因；只写入一次。
    result: OnceLock<Backend>,
    /// 与 `ready_cv` 配合等待 `result` 写入；先写结果再 `notify_all`，等待方用同一把锁检查谓词。
    ready_lock: Mutex<()>,
    ready_cv: Condvar,
    /// 退出时置位；后台线程打开完成后若发现已请求退出会立即关闭引擎。
    shutdown_requested: AtomicBool,
}

enum Backend {
    /// 数据库已打开，扫描引擎常驻（写连接由引擎持有并复用）。
    Ready { engine: Arc<ScanEngine> },
    /// 一开始就不可用（无法确定数据目录）或后台打开失败：查询与 `rescan` 返回这条中文错误。
    Unavailable { message: String },
}

/// 启动最早期并行预打开的数据库：在创建 WebView / Tauri 窗口的同时后台执行 `Store::open`，
/// 在 `setup` 里由 [`BackendState::initialize`] 接管结果（已就绪则直接构造扫描引擎）。
pub struct DatabasePreload {
    /// 解析出的数据库路径；`None` 表示无法确定数据目录。
    database: Option<PathBuf>,
    /// 后台打开任务结果；`None` 表示未启动（缺路径或线程创建失败，初始化时回退同步打开）。
    open: Option<JoinHandle<Result<Store, String>>>,
    /// 预打开开始时刻，用于 backend-init 耗时日志。
    started: Instant,
}

impl DatabasePreload {
    /// 立即解析数据库路径并在后台线程开始 `Store::open`（失败消息已映射为中文）。
    pub fn spawn() -> Self {
        let started = Instant::now();
        let Some(database) = default_database_path() else {
            return Self {
                database: None,
                open: None,
                started,
            };
        };
        let path = database.clone();
        let open = match std::thread::Builder::new()
            .name("spacelume-db-preload".to_owned())
            .spawn(move || open_store(&path))
        {
            Ok(handle) => Some(handle),
            Err(error) => {
                tracing::warn!(
                    kind = "database-preload",
                    error = %error,
                    "启动数据库预打开线程失败，改在后端初始化线程中打开"
                );
                None
            }
        };
        Self {
            database: Some(database),
            open,
            started,
        }
    }
}

fn lock_ready(lock: &Mutex<()>) -> MutexGuard<'_, ()> {
    match lock.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

impl BackendState {
    /// 在 Tauri `setup` 里调用：只解析路径并启动后台初始化线程，立即返回（不触发扫描）。
    ///
    /// 无法确定数据目录时同步标记为不可用；系统线程创建失败时回退为同步打开（功能保持可用）。
    /// 失败不 panic：记录 `tracing::warn`（只写错误文本，不写完整路径）并保存中文错误。
    pub fn initialize(app: &AppHandle, preload: DatabasePreload) -> Self {
        let Some(database) = preload.database.clone() else {
            tracing::warn!(
                kind = "database-path",
                "无法确定应用数据目录（项目内 date 目录），数据功能不可用"
            );
            let inner = BackendInner {
                database: None,
                result: OnceLock::new(),
                ready_lock: Mutex::new(()),
                ready_cv: Condvar::new(),
                shutdown_requested: AtomicBool::new(false),
            };
            let _ = inner.result.set(Backend::Unavailable {
                message: MISSING_DATA_DIR_MESSAGE.to_owned(),
            });
            return Self {
                inner: Arc::new(inner),
            };
        };
        let inner = Arc::new(BackendInner {
            database: Some(database.clone()),
            result: OnceLock::new(),
            ready_lock: Mutex::new(()),
            ready_cv: Condvar::new(),
            shutdown_requested: AtomicBool::new(false),
        });
        let worker = Arc::clone(&inner);
        let worker_app = app.clone();
        let worker_database = database.clone();
        let task = move || {
            let started = preload.started;
            let result = match preload.open {
                Some(handle) => match handle.join() {
                    Ok(Ok(store)) => backend_from_store(store, &worker_app),
                    Ok(Err(message)) => Backend::Unavailable { message },
                    Err(_) => Backend::Unavailable {
                        message: format!("{DATABASE_OPEN_FAILED_PREFIX}本地索引打开线程异常终止。"),
                    },
                },
                None => open_backend(&worker_database, &worker_app),
            };
            {
                // 写入结果时持锁，等待方在同一把锁上检查谓词，避免丢失唤醒。
                let _guard = lock_ready(&worker.ready_lock);
                let _ = worker.result.set(result);
            }
            worker.ready_cv.notify_all();
            if worker.shutdown_requested.load(Ordering::SeqCst)
                && let Some(Backend::Ready { engine }) = worker.result.get()
            {
                engine.shutdown();
            }
            tracing::info!(
                kind = "backend-init",
                elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                "本地索引初始化完成"
            );
        };
        match std::thread::Builder::new()
            .name("spacelume-backend-init".to_owned())
            .spawn(task)
        {
            Ok(_handle) => {}
            Err(error) => {
                // 系统线程创建失败（罕见）的兜底：在主线程同步打开，功能保持可用。
                tracing::warn!(
                    kind = "backend-init",
                    error = %error,
                    "启动后台初始化线程失败，改为同步打开本地索引"
                );
                let result = open_backend(&database, app);
                let _ = inner.result.set(result);
                inner.ready_cv.notify_all();
            }
        }
        Self { inner }
    }

    /// 等待后台初始化结束并返回结果引用（最长 [`READY_TIMEOUT`]）。
    fn wait_ready(&self) -> Result<&Backend, String> {
        if let Some(result) = self.inner.result.get() {
            return Ok(result);
        }
        let deadline = Instant::now() + READY_TIMEOUT;
        let mut guard = lock_ready(&self.inner.ready_lock);
        loop {
            if let Some(result) = self.inner.result.get() {
                return Ok(result);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("本地索引初始化超时，请稍后重试。".to_owned());
            }
            guard = match self.inner.ready_cv.wait_timeout(guard, remaining) {
                Ok((next, _timeout)) => next,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
    }

    /// 本地数据库路径；初始化仍在进行时等待其完成（调用方命令在异步线程池执行）。
    /// 初始化失败时返回保存的中文错误。
    pub fn database_path(&self) -> Result<&Path, String> {
        match self.wait_ready()? {
            Backend::Ready { .. } => self
                .inner
                .database
                .as_deref()
                .ok_or_else(|| MISSING_DATA_DIR_MESSAGE.to_owned()),
            Backend::Unavailable { message } => Err(message.clone()),
        }
    }

    /// 常驻扫描引擎；后台初始化未完成时等待，初始化失败时返回保存的中文错误。
    pub fn engine(&self) -> Result<Arc<ScanEngine>, String> {
        match self.wait_ready()? {
            Backend::Ready { engine } => Ok(Arc::clone(engine)),
            Backend::Unavailable { message } => Err(message.clone()),
        }
    }

    /// 退出时关闭扫描引擎：取消进行中的批次、清空待处理请求并拒绝新请求。
    ///
    /// 若后台初始化尚未完成，置位标志后立即返回；初始化线程完成打开后会检查该标志并补调
    /// `engine.shutdown()`。协作式取消不等待线程；扫描线程是进程内后台线程，随进程退出回收。
    pub fn shutdown(&self) {
        self.inner.shutdown_requested.store(true, Ordering::SeqCst);
        if let Some(Backend::Ready { engine }) = self.inner.result.get() {
            engine.shutdown();
        }
    }
}

/// 打开数据库并把错误映射为面向用户的中文消息（失败只记日志，不写完整路径）。
fn open_store(database: &Path) -> Result<Store, String> {
    match Store::open(database) {
        Ok(store) => Ok(store),
        Err(error) => {
            let message = format!("{DATABASE_OPEN_FAILED_PREFIX}{}", command_error(error));
            tracing::warn!(
                kind = "database-open",
                error = %message,
                "打开本地数据库失败，数据功能不可用"
            );
            Err(message)
        }
    }
}

/// 由已打开的 Store 构造常驻扫描引擎。
fn backend_from_store(store: Store, app: &AppHandle) -> Backend {
    let observer: ScanObserver = {
        let app = app.clone();
        Arc::new(move |event| emit_scan_event(&app, event))
    };
    let engine = Arc::new(ScanEngine::new(
        store,
        ScanEngineConfig::real().with_observer(observer),
    ));
    Backend::Ready { engine }
}

/// 打开数据库并构造常驻扫描引擎（在后台初始化线程或线程创建失败的回退路径中调用）。
fn open_backend(database: &Path, app: &AppHandle) -> Backend {
    match open_store(database) {
        Ok(store) => backend_from_store(store, app),
        Err(message) => Backend::Unavailable { message },
    }
}

/// 用独立只读连接执行一次查询或导出：每次调用新开 [`ReadStore`]（只读连接 + `BEGIN DEFERRED`
/// 读事务），读完随函数返回释放，因此不会持有旧快照、能看到扫描完成后的最新数据。
///
/// 错误统一经 [`command_error`] 映射为前端可直接 toast 的中文文案。
pub(crate) fn with_read_store<T>(
    database_path: &Path,
    query: impl FnOnce(&ReadStore) -> spacelume_core::Result<T>,
) -> Result<T, String> {
    let store = ReadStore::open(database_path).map_err(command_error)?;
    query(&store).map_err(command_error)
}

/// `export_clean_list` 的数据部分：只读打开数据库，委托 `scan::clean::export_csv`
///（校验保存路径 / 所选候选并原子写入 UTF-8 BOM CSV；校验错误原文经 `command_error` 透传）。
pub(crate) fn export_clean_list(
    database_path: &Path,
    paths: &[String],
    save_path: &Path,
) -> Result<(), String> {
    with_read_store(database_path, |store| {
        spacelume_core::scan::clean::export_csv(store, paths, save_path)
    })
}

/// 核心错误 → 前端可直接 toast 的中文文案。
///
/// - `InvalidData` 的 message 本身就是面向用户的中文提示（如不支持壁纸格式、CSV 保存路径
///   校验、所选清理项不在候选内等），直接返回，不带 `SpacelumeError::Display` 的「数据无效：」
///   前缀；
/// - 扫描写锁被占用（[`is_scanning_error`]：`busy_error` 或底层 SQLite `locked` / `busy`）
///   → 精确 [`BUSY_MESSAGE`]「正在扫描中」，不带「文件读写失败：」前缀；
/// - 其余（`NotFound` 的「尚未扫描…」/「找不到应用：…」、`Unsupported`、`Io`、`Sqlite` 等）
///   用 `Display` 的统一中文前缀，内容不变。
pub(crate) fn command_error(error: SpacelumeError) -> String {
    match error {
        SpacelumeError::InvalidData(message) => message,
        other if is_scanning_error(&other) => BUSY_MESSAGE.to_owned(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests;
