//! 刷新编排：按 `docs/architecture.md` §4/§9；逐卷串行、单写者、队列合并/取消、USN 增量与
//! 目录 mtime/size 剪枝回退、~200ms 进度节流与 `scan://done` 必发。
//!
//! # 行为约定
//! - **入口**：[`ScanEngine`] 持有写连接（`Store` 句柄复用）；[`ScanEngine::scan_blocking`] 供
//!   CLI/MCP 同步阻断调用，[`ScanEngine::rescan`] 供 Tauri 后台触发（立即返回，结果走
//!   [`ScanObserver`]）。事件为 [`ScanEvent`]（`scan://progress` / `scan://done` 的纯回调版，
//!   M6 负责 `AppHandle::emit`）。不依赖 tauri / tokio。
//! - **单写者**：同一引擎同一时刻只有一个批次执行（`Mutex` 门，`try_lock` 失败立即返回
//!   [`busy_error`]：消息 [`BUSY_MESSAGE`]）；同进程内新的后台刷新请求（[`ScanEngine::rescan`]）
//!   会合并入队并取消正在执行的任务（`CancelToken` 协作取消；正在写的批次/事务完成后再
//!   退出）。跨进程用 SQLite 写锁：`Store::update` 的 `is_busy_error` 被映射为同一个
//!   「正在扫描中」错误。查询走只读连接，不受影响。
//! - **队列**：复用 [`crate::scan::refresh_coordinator::RefreshCoordinator`] 的合并规则。
//! - **全量/增量**：
//!   * `full = 请求强制 || 卷 generation==0 || index_error 非空 || index_root 与扫描根不同`；
//!     非手动请求若需要全量（没有可安全增量更新的索引）该卷失败并保留上次结果（文案
//!     「当前没有可安全增量更新的索引，请按 F5 补齐。」）。
//!   * 增量优先 USN：`ChangeJournal::replay` 成功（`Ok(Some(cursor))`）→ 用 USN 给出的目录 +
//!     `replayed` 游标，`continuous=true`；失败/`Unsupported`/`None` 回退目录剪枝。
//!     手动刷新且 USN replay 失败时按 `docs/architecture.md` §4/§9 的「USN 可读时优先，否则
//!     目录 mtime/size 剪枝回退」要求走 `Store::spot_changes` + 把扫描根加入待核对目录（根级
//!     reconcile 自顶向下按目录 changed/size 剪枝，未变化目录不再展开）。显式 `full`
//!     （`rescan(true)` / `scan --full`）仍强制全量。合成 `test_root` 不走 USN。
//!   * 监听（`win::ChangeFeed`）：每个目标卷刷新期间建立监听，用于全量扫描期间捕获同类变更
//!     （M3 `Store::update` 的 `feed`）与增量 `replay` 的可靠性判定；一次性引擎在批次结束后
//!     释放监听（定时自动刷新由 M6 通过再次调用 [`ScanEngine::rescan`] 实现；本模块不内置
//!     定时器）。取消/失败时待核对目录写入
//!     `dirty`（持久化），避免一次性监听释放后丢失待核对目录。
//! - **失败隔离**：单卷失败记入 `ScanDoneEvent.failed`（`ScanFailure{drive,error}`）并发送
//!   该卷 `ScanState::Failed`，继续后续卷；准备阶段的全局错误（读库/发现失败）以 `drive="*"`
//!   记入 `failed` 并通过返回值/回调报告。写锁被占（SQLite busy）映射为「正在扫描中」并在
//!   同步入口返回 Err。
//! - **进度节流**：[`ProgressThrottle`] 按卷合并，最多每 ~200ms 一条
//!   [`ScanProgressEvent`]（`Scanning`；终态 `Done`/`Failed` 立即发）。时钟可注入（测试用假
//!   时钟）。每个卷的 `files_seen`/`bytes_seen` 取 `Store::update` 进度回调在各阶段的累计
//!   最大值（建立文件索引阶段的累计文件数/字节数）。
//! - **`ScanDoneEvent`**：`elapsed_ms` 用注入时钟的单调差值；`scanned` = 本次成功更新的卷在
//!   返回快照中的 `Volume.files` 之和（整卷已索引文件实体数；未更新/跳过的卷不计）；`failed`
//!   见上。无论成功、失败、取消、全局错误都通过 observer 发出（`Done` 必发）。
//! - **发现**：手动来源（`origin.manual()`；或 `ScanRequest.discover` 显式指定）时先跑
//!   `discovery::discover`（见 `discovery.rs` 的范围与边界）；逐卷提交时用
//!   `RefreshCoordinator::for_volume` 保留其它卷上次已发布的根与读数；每卷提交
//!   成功后新快照立刻成为后续卷的源。
//!   没有 UI 的「当前分析页路径」参数：调用方可用 `paths` 显式传入。
//!   不单独提供「快速发现 + 按根零散测量 + `metadataOnly`」路径：按根测量/Volume 预聚合职责
//!   已由 M3 `store::accounting::account` 承接（v1 账目只来自 `entry/roll`）；本引擎
//!   「手动刷新」= 发现 + 逐卷全量/增量落库。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use crate::ipc::{ScanDoneEvent, ScanFailure, ScanProgressEvent, ScanState};
use crate::model::ci::{CiMap, CiSet, ci_cmp, ci_eq};
use crate::model::models::{Info, Preference, ProgressInfo, Snapshot, Volume};
use crate::model::paths;
use crate::store::db::io_other;
use crate::store::package_index::volume_info;
use crate::store::{self, Store, UpdateRequest};
use crate::win::ntfs;
use crate::win::{
    CancelToken, ChangeFeed, ChangeJournal, JournalCursor, PackageCatalog, is_cancelled_error,
};

use super::discovery::{self, DiscoveryEnv};
use super::refresh_coordinator::{RefreshCoordinator, ScanRequest};
use super::tree_reader::TreeReader;

/// 写锁被占（同进程重入或跨进程 SQLite 写锁）时的统一中文错误消息。
pub const BUSY_MESSAGE: &str = "正在扫描中";
/// 进度事件默认最小间隔（毫秒；界面进度节流 ~200ms）。
pub const PROGRESS_INTERVAL_MS: i64 = 200;

/// 单调时钟（毫秒）。真实环境用 `win::local_program::get_tick_count_64`；测试可注入假时钟。
pub type ScanClock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// 扫描事件回调（M6 把 `Progress`→`scan://progress`、`Done`→`scan://done` 发到前端）。
pub type ScanObserver = Arc<dyn Fn(ScanEvent) + Send + Sync>;

/// 扫描生命周期事件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanEvent {
    /// 单卷进度（节流后）。
    Progress(ScanProgressEvent),
    /// 整体完成（必发）。
    Done(ScanDoneEvent),
}

/// 构造「正在扫描中」错误（写锁被占用）。
pub fn busy_error() -> crate::error::SpacelumeError {
    crate::error::SpacelumeError::Io(std::io::Error::new(
        std::io::ErrorKind::WouldBlock,
        BUSY_MESSAGE,
    ))
}

/// 判断错误是否为「正在扫描中」：`scan` 的写锁占用（[`busy_error`]）或底层 SQLite 写锁
/// 被占（[`is_busy_error`]）。
pub fn is_scanning_error(err: &crate::error::SpacelumeError) -> bool {
    store::is_busy_error(err)
        || matches!(
            err,
            crate::error::SpacelumeError::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock
                && io.to_string().contains(BUSY_MESSAGE)
        )
}

/// 同步阻塞入口的一次结果（`ScanDoneEvent` + 是否被取消）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanOutcome {
    /// 本次刷新结束事件（与 observer 收到的 `ScanEvent::Done` 相同）。
    pub done: ScanDoneEvent,
    /// 是否因协作取消而提前结束（取消不记入 `done.failed`）。
    pub cancelled: bool,
}

/// 引擎配置：发现环境（卷/目录可注入）、事件回调、时钟、节流间隔。
#[derive(Clone)]
pub struct ScanEngineConfig {
    /// 发现环境（真实默认 [`DiscoveryEnv::from_environment`]；测试注入合成 `drives`/`packages`/`steam_roots`）。
    pub env: DiscoveryEnv,
    /// 事件回调（`scan://progress` / `scan://done`）。
    pub observer: Option<ScanObserver>,
    /// 单调时钟（毫秒）。
    pub clock: ScanClock,
    /// 进度节流最小间隔（毫秒，默认 200）。
    pub throttle_interval_ms: i64,
}

impl ScanEngineConfig {
    /// 使用给定发现环境的配置（真实时钟、无 observer、200ms 节流）。
    pub fn new(env: DiscoveryEnv) -> Self {
        Self {
            env,
            observer: None,
            clock: Arc::new(crate::win::local_program::get_tick_count_64),
            throttle_interval_ms: PROGRESS_INTERVAL_MS,
        }
    }

    /// 真实环境默认配置：环境变量拼路径、`win::ntfs::drives()` 读卷、`win::PackageCatalog` 读包。
    pub fn real() -> Self {
        Self::new(DiscoveryEnv::from_environment())
    }

    /// 设置事件回调。
    pub fn with_observer(mut self, observer: ScanObserver) -> Self {
        self.observer = Some(observer);
        self
    }

    /// 注入单调时钟（测试）。
    pub fn with_clock(mut self, clock: ScanClock) -> Self {
        self.clock = clock;
        self
    }
}

/// 按卷合并的进度节流器：`Scanning` 最多每 `interval_ms` 一条；`Done`/`Failed` 立即发出并
/// 清掉该卷待发项。时钟注入（毫秒）。
pub struct ProgressThrottle {
    interval_ms: i64,
    clock: ScanClock,
    last_sent: HashMap<String, i64>,
    pending: HashMap<String, ScanProgressEvent>,
}

impl ProgressThrottle {
    /// 用给定时钟/间隔构造。
    pub fn new(clock: ScanClock, interval_ms: i64) -> Self {
        Self {
            interval_ms: interval_ms.max(0),
            clock,
            last_sent: HashMap::new(),
            pending: HashMap::new(),
        }
    }

    fn key(drive: &str) -> String {
        drive.to_ascii_uppercase()
    }

    fn is_due(&self, key: &str, now: i64) -> bool {
        match self.last_sent.get(key) {
            None => true,
            Some(last) => now.saturating_sub(*last) >= self.interval_ms,
        }
    }

    fn expire(&mut self, now: i64) -> Vec<ScanProgressEvent> {
        let due: Vec<String> = self
            .pending
            .keys()
            .filter(|key| self.is_due(key, now))
            .cloned()
            .collect();
        let mut out = Vec::new();
        for key in due {
            if let Some(event) = self.pending.remove(&key) {
                self.last_sent.insert(key, now);
                out.push(event);
            }
        }
        out
    }

    /// 提交一条进度；返回此刻应实际发出的进度事件（0..n 条）。
    pub fn offer(&mut self, event: ScanProgressEvent) -> Vec<ScanProgressEvent> {
        let now = (self.clock)();
        let key = Self::key(&event.drive);
        let mut out = self.expire(now);
        let terminal = event.state == ScanState::Done || event.state == ScanState::Failed;
        if terminal || self.is_due(&key, now) {
            self.pending.remove(&key);
            self.last_sent.insert(key, now);
            out.push(event);
        } else {
            self.pending.insert(key, event);
        }
        out
    }

    /// 推进时钟：发出已到期的合并进度事件。
    pub fn tick(&mut self) -> Vec<ScanProgressEvent> {
        let now = (self.clock)();
        self.expire(now)
    }

    /// 强制取出所有待发项（结束前调用；不受间隔限制）。
    pub fn flush(&mut self) -> Vec<ScanProgressEvent> {
        let now = (self.clock)();
        let mut keys: Vec<String> = self.pending.keys().cloned().collect();
        keys.sort();
        let mut out = Vec::with_capacity(keys.len());
        for key in keys {
            if let Some(event) = self.pending.remove(&key) {
                self.last_sent.insert(key, now);
                out.push(event);
            }
        }
        out
    }
}

struct RunningTask {
    token: CancelToken,
}

#[derive(Default)]
struct EngineState {
    running: Option<RunningTask>,
    coordinator: RefreshCoordinator,
    worker_alive: bool,
    /// `shutdown` 后拒绝新请求。
    closed: bool,
}

struct EngineInner {
    store: Store,
    config: ScanEngineConfig,
    /// 批次执行门：同一时刻只有一个批次在跑（同进程单写者；`try_lock` 非阻塞）。
    gate: Mutex<()>,
    state: Mutex<EngineState>,
    cv: Condvar,
}

impl EngineInner {
    fn lock_state(&self) -> MutexGuard<'_, EngineState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn emit(&self, event: ScanEvent) {
        if let Some(observer) = &self.config.observer {
            observer(event);
        }
    }
}

/// 扫描编排引擎（写连接复用 + 队列/取消 + 事件回调）。
///
/// `Clone` 共享同一引擎状态（同一个写者门与队列）；引擎是 `Send + Sync`。
#[derive(Clone)]
pub struct ScanEngine {
    inner: Arc<EngineInner>,
}

impl ScanEngine {
    /// 用写连接与配置创建引擎（不启动线程、不触碰磁盘）。
    pub fn new(store: Store, config: ScanEngineConfig) -> Self {
        Self {
            inner: Arc::new(EngineInner {
                store,
                config,
                gate: Mutex::new(()),
                state: Mutex::new(EngineState::default()),
                cv: Condvar::new(),
            }),
        }
    }

    /// 真实环境默认配置的引擎。
    pub fn open(store: Store) -> Self {
        Self::new(store, ScanEngineConfig::real())
    }

    /// 引擎使用的写连接（借出）。
    pub fn store(&self) -> &Store {
        &self.inner.store
    }

    /// 后台触发刷新：合并入队、取消正在执行的任务（若有）、立即返回。
    ///
    /// 结果（进度/完成/失败）通过构造时的 [`ScanObserver`] 回调送达；observer 没有设置时
    /// 也可以用 [`Self::wait_idle`] 等待结束再通过查询读取新数据。
    pub fn rescan(&self, request: ScanRequest) -> crate::error::Result<()> {
        let inner = self.inner.clone();
        let mut state = inner.lock_state();
        if state.closed {
            return Err(io_other("扫描服务已关闭。"));
        }
        state
            .coordinator
            .add(request)
            .map_err(|err| io_other(&err.to_string()))?;
        if let Some(running) = &state.running {
            running.token.cancel();
        }
        if !state.worker_alive {
            state.worker_alive = true;
            drop(state);
            let worker = inner.clone();
            let spawned = std::thread::Builder::new()
                .name("spacelume-scan".to_owned())
                .spawn(move || worker_main(worker));
            if let Err(err) = spawned {
                let mut state = inner.lock_state();
                state.worker_alive = false;
                inner.cv.notify_all();
                return Err(io_other(&format!("无法启动扫描线程：{err}")));
            }
            return Ok(());
        }
        inner.cv.notify_all();
        Ok(())
    }

    /// 同步阻塞刷新：提交请求并执行到队列清空；返回最后完成的 `ScanDoneEvent`。
    ///
    /// * 同一引擎已有批次在跑（另一线程的 `scan_blocking`/后台 worker 正持有执行门）→ 立即
    ///   返回 [`busy_error`]（[`is_scanning_error`] 为真，消息含「正在扫描中」）。
    /// * 执行期间到达的 `rescan` 请求会合并入队并取消当前任务：当前批次协作退出后，本调用
    ///   继续处理这些新请求，最后返回最后一次完成事件。
    pub fn scan_blocking(&self, request: ScanRequest) -> crate::error::Result<ScanOutcome> {
        let inner = self.inner.clone();
        let Ok(_gate) = inner.gate.try_lock() else {
            return Err(busy_error());
        };
        {
            let mut state = inner.lock_state();
            if state.closed {
                return Err(io_other("扫描服务已关闭。"));
            }
            state
                .coordinator
                .add(request)
                .map_err(|err| io_other(&err.to_string()))?;
        }
        let mut last: Option<crate::error::Result<ScanOutcome>> = None;
        loop {
            let next = {
                let mut state = inner.lock_state();
                state.coordinator.take()
            };
            let Some(request) = next else {
                break;
            };
            last = Some(self.execute_request(&request));
        }
        match last {
            Some(outcome) => outcome,
            // 不应发生：本次调用已至少入队一个请求。
            None => Err(io_other("没有可执行的扫描请求。")),
        }
    }

    /// 取消正在执行的批次并清空待处理队列；等待方在任务协作退出后得到取消结果。不关闭引擎。
    pub fn cancel(&self) {
        let mut state = self.inner.lock_state();
        if let Some(running) = &state.running {
            running.token.cancel();
        }
        while state.coordinator.take().is_some() {}
        self.inner.cv.notify_all();
    }

    /// 关闭引擎：取消正在执行的批次、清空队列，并拒绝之后的新请求。
    pub fn shutdown(&self) {
        let mut state = self.inner.lock_state();
        state.closed = true;
        if let Some(running) = &state.running {
            running.token.cancel();
        }
        while state.coordinator.take().is_some() {}
        self.inner.cv.notify_all();
    }

    /// 等待引擎空闲（无正在执行、无待处理、无后台 worker）。带超时；返回是否在超时前空闲。
    pub fn wait_idle_timeout(&self, timeout: Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        let mut state = self.inner.lock_state();
        loop {
            let idle =
                state.running.is_none() && state.coordinator.is_empty() && !state.worker_alive;
            if idle {
                return true;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return false;
            }
            let remaining = deadline.saturating_duration_since(now);
            let (guard, _timeout) = match self.inner.cv.wait_timeout(state, remaining) {
                Ok(pair) => pair,
                Err(poisoned) => poisoned.into_inner(),
            };
            state = guard;
        }
    }

    /// 无限等待引擎空闲。
    pub fn wait_idle(&self) {
        let mut state = self.inner.lock_state();
        while state.running.is_some() || !state.coordinator.is_empty() || state.worker_alive {
            state = match self.inner.cv.wait(state) {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
    }

    fn execute_request(&self, request: &ScanRequest) -> crate::error::Result<ScanOutcome> {
        let inner = self.inner.clone();
        let token = CancelToken::new();
        {
            let mut state = inner.lock_state();
            state.running = Some(RunningTask {
                token: token.clone(),
            });
        }
        let started = (inner.config.clock)();
        let throttle = RefCell::new(ProgressThrottle::new(
            inner.config.clock.clone(),
            inner.config.throttle_interval_ms,
        ));
        let send_progress = |event: ScanProgressEvent| {
            let events = throttle.borrow_mut().offer(event);
            for out in events {
                inner.emit(ScanEvent::Progress(out));
            }
        };
        let result = execute_batch(&inner, request, &token, &send_progress);
        let elapsed_ms = (inner.config.clock)().saturating_sub(started).max(0);
        let completed = matches!(&result, Ok(executed) if !executed.cancelled);
        let (done, cancelled, fatal) = match result {
            Ok(executed) => (
                ScanDoneEvent {
                    elapsed_ms: u64::try_from(elapsed_ms).unwrap_or(u64::MAX),
                    scanned: executed.scanned,
                    failed: executed.failed,
                },
                executed.cancelled,
                None,
            ),
            Err(err) if is_cancelled_error(&err) || token.is_cancelled() => (
                ScanDoneEvent {
                    elapsed_ms: u64::try_from(elapsed_ms).unwrap_or(u64::MAX),
                    scanned: 0,
                    failed: Vec::new(),
                },
                true,
                None,
            ),
            Err(err) => (
                ScanDoneEvent {
                    elapsed_ms: u64::try_from(elapsed_ms).unwrap_or(u64::MAX),
                    scanned: 0,
                    failed: vec![ScanFailure {
                        drive: "*".to_owned(),
                        error: Info::short_error(&err),
                    }],
                },
                false,
                Some(err),
            ),
        };
        for event in throttle.borrow_mut().flush() {
            inner.emit(ScanEvent::Progress(event));
        }
        inner.emit(ScanEvent::Done(done.clone()));
        // 扫描完成事件先送达前端；随后在后台同一工作线程清理过期索引代（旧 head、
        // 失败/取消留下的不可见代）。清理期间仍占用 running 令牌：新刷新会取消它并快速退出。
        if !cancelled && completed {
            match inner.store.drop_obsolete_generations(&token) {
                Ok(()) => {}
                Err(err) if is_cancelled_error(&err) || token.is_cancelled() => {}
                Err(err) => {
                    let message = Info::short_error(&err);
                    tracing::warn!(
                        kind = "index-cleanup",
                        error = %message,
                        "清理过期索引代失败"
                    );
                }
            }
        }
        {
            let mut state = inner.lock_state();
            state.running = None;
            inner.cv.notify_all();
        }
        match fatal {
            None => Ok(ScanOutcome { done, cancelled }),
            Some(err) if is_scanning_error(&err) => Err(busy_error()),
            Some(err) => Err(err),
        }
    }
}

/// 后台 worker 主循环：持有执行门逐批取出队列请求执行；队列空后释放并退出。
fn worker_main(inner: Arc<EngineInner>) {
    let Ok(_gate) = inner.gate.try_lock() else {
        let mut state = inner.lock_state();
        state.worker_alive = false;
        inner.cv.notify_all();
        return;
    };
    loop {
        let request = {
            let mut state = inner.lock_state();
            if state.closed {
                state.worker_alive = false;
                inner.cv.notify_all();
                return;
            }
            state.coordinator.take()
        };
        let Some(request) = request else {
            let mut state = inner.lock_state();
            if state.coordinator.is_empty() {
                state.worker_alive = false;
                inner.cv.notify_all();
                return;
            }
            continue;
        };
        let engine = ScanEngine {
            inner: inner.clone(),
        };
        drop(engine.execute_request(&request));
    }
}

/// 进度显示用的盘符（`F:`）；根路径异常时退化为根文本。
fn drive_label(root: &str) -> String {
    let trimmed = root.trim();
    if trimmed.len() >= 2 && trimmed.as_bytes()[1] == b':' {
        trimmed[..2].to_ascii_uppercase()
    } else {
        trimmed.to_owned()
    }
}

struct Executed {
    scanned: u64,
    failed: Vec<ScanFailure>,
    cancelled: bool,
}

/// 单批次执行体：准备快照/发现 → 逐卷刷新。`send_progress` 为节流后的进度出口。
fn execute_batch(
    inner: &EngineInner,
    request: &ScanRequest,
    token: &CancelToken,
    send_progress: &dyn Fn(ScanProgressEvent),
) -> crate::error::Result<Executed> {
    let store = &inner.store;
    let startup = store.load_startup()?;
    let prefs: CiMap<Preference> = startup.preferences;
    let mut snap: Snapshot = startup.data;
    let probe = inner.config.env.drives();
    snap.refresh_online(&probe);
    let manual = request.manual();
    let wants_discovery = request.discover.unwrap_or(manual);
    let discovered: Option<Snapshot> = if wants_discovery {
        token.check()?;
        Some(discovery::discover(
            &snap,
            &prefs,
            &inner.config.env,
            token,
            None,
            false,
        )?)
    } else {
        None
    };
    let registered: Option<PackageCatalog> = if manual {
        match &inner.config.env.packages {
            Some(catalog) => Some(catalog.clone()),
            None => Some(PackageCatalog::current(token, None)?),
        }
    } else {
        None
    };
    // 扫描目标：Supported && Id 非空，按 Id（CI）去重取首个，按 Name（CI）排序。
    let source = discovered.as_ref().unwrap_or(&snap);
    let mut targets: Vec<Volume> = Vec::new();
    for v in source
        .volumes
        .iter()
        .filter(|v| v.supported() && !v.id.is_empty())
    {
        if !targets.iter().any(|t| ci_eq(&t.id, &v.id)) {
            targets.push(v.clone());
        }
    }
    targets.sort_by(|a, b| ci_cmp(a.name(), b.name()));
    let matched: Vec<Volume> = targets.into_iter().filter(|v| request.covers(v)).collect();
    if matched.is_empty() {
        return Err(io_other("没有可扫描的在线 NTFS 磁盘。"));
    }
    let data_dir = store
        .directory_path()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut scanned_total: u64 = 0;
    let mut failed: Vec<ScanFailure> = Vec::new();
    let mut cancelled = false;
    let mut updated_any = false;
    for target in &matched {
        if token.is_cancelled() {
            cancelled = true;
            break;
        }
        let candidate = match &discovered {
            Some(found) if manual => RefreshCoordinator::for_volume(&snap, found, &target.id),
            _ => snap.copy(),
        };
        let Some(v_now) = candidate
            .volumes
            .iter()
            .find(|v| ci_eq(&v.id, &target.id))
            .cloned()
        else {
            let message = "没有目标磁盘。".to_owned();
            failed.push(ScanFailure {
                drive: drive_label(&target.root),
                error: message.clone(),
            });
            send_progress(ScanProgressEvent {
                drive: drive_label(&target.root),
                state: ScanState::Failed,
                files_seen: 0,
                bytes_seen: 0,
                error: Some(message),
            });
            continue;
        };
        let label = drive_label(&v_now.root);
        let test_root: Option<String> = request.test_roots.get(&v_now.id).cloned();
        let scope = test_root.clone().unwrap_or_else(|| v_now.root.clone());
        let mut ctx = VolumeCtx {
            inner,
            request,
            token,
            prefs: &prefs,
            registered: registered.as_ref(),
            data_dir: &data_dir,
            snap: &mut snap,
            send_progress,
            label: label.clone(),
            vol_state: Cell::new((0, 0)),
        };
        let step = refresh_one_volume(&mut ctx, &candidate, &v_now, &scope, test_root.as_deref());
        match step {
            Ok(VolumeStep::Updated(files)) => {
                updated_any = true;
                scanned_total = scanned_total.saturating_add(files);
            }
            Ok(VolumeStep::Skipped) => {}
            Ok(VolumeStep::Cancelled) => {
                cancelled = true;
                break;
            }
            Ok(VolumeStep::Failed(err)) => {
                if is_scanning_error(&err) {
                    return Err(busy_error());
                }
                let message = Info::short_error(&err);
                failed.push(ScanFailure {
                    drive: label.clone(),
                    error: message.clone(),
                });
                send_progress(ScanProgressEvent {
                    drive: label,
                    state: ScanState::Failed,
                    files_seen: 0,
                    bytes_seen: 0,
                    error: Some(message),
                });
            }
            Err(err) if is_cancelled_error(&err) || token.is_cancelled() => {
                cancelled = true;
                break;
            }
            Err(err) => {
                if is_scanning_error(&err) {
                    return Err(busy_error());
                }
                let message = Info::short_error(&err);
                failed.push(ScanFailure {
                    drive: label.clone(),
                    error: message.clone(),
                });
                send_progress(ScanProgressEvent {
                    drive: label,
                    state: ScanState::Failed,
                    files_seen: 0,
                    bytes_seen: 0,
                    error: Some(message),
                });
            }
        }
    }
    // 成功发布过快照后，清掉不在最终快照卷 Id 集合里的无主卷索引（上次清理被取消或早期版本遗留）；
    // 同盘符交替插拔的其它盘仍作为离线缓存留在快照里，其索引与游标不会被清掉，重插后可增量复用。
    // 清理带取消语义：若被新请求打断或失败，残留成为无主孤儿，下次成功扫描按最新快照再次清理。
    if updated_any {
        let mut keep = CiSet::new();
        for volume in &snap.volumes {
            keep.insert(&volume.id);
        }
        match store.retain_volumes(&keep, token) {
            Ok(()) => {}
            Err(err) if token.is_cancelled() || is_cancelled_error(&err) => {
                cancelled = true;
            }
            Err(err) => {
                let message = Info::short_error(&err);
                tracing::warn!(kind = "volume-purge", error = %message, "清理已移除卷的旧索引失败");
                failed.push(ScanFailure {
                    drive: "*".to_owned(),
                    error: message,
                });
            }
        }
    }
    // 批次成功结束（未取消）后记录一份空间占用历史快照；记录失败只记警告，不影响扫描结果。
    if !cancelled && let Err(error) = crate::history::record_after_scan(store) {
        tracing::warn!(
            kind = "history",
            error = %Info::short_error(&error),
            "记录空间历史快照失败"
        );
    }
    Ok(Executed {
        scanned: scanned_total,
        failed,
        cancelled,
    })
}

enum VolumeStep {
    /// 成功更新（值为返回快照里该卷的 `files`）。
    Updated(u64),
    /// 无需更新（自动抽查无变化且无待核对目录）。
    Skipped,
    /// 当前卷/批次被取消。
    Cancelled,
    /// 单卷失败（已保留上次结果）。
    Failed(crate::error::SpacelumeError),
}

/// 单卷刷新的借用上下文（避免长参数列表）。
struct VolumeCtx<'a> {
    inner: &'a EngineInner,
    request: &'a ScanRequest,
    token: &'a CancelToken,
    prefs: &'a CiMap<Preference>,
    registered: Option<&'a PackageCatalog>,
    data_dir: &'a str,
    snap: &'a mut Snapshot,
    send_progress: &'a dyn Fn(ScanProgressEvent),
    label: String,
    vol_state: Cell<(i64, i64)>,
}

impl VolumeCtx<'_> {
    fn progress(&self, info: ProgressInfo) {
        let (mut files, mut bytes) = self.vol_state.get();
        if info.count > files {
            files = info.count;
        }
        if info.bytes > bytes {
            bytes = info.bytes;
        }
        self.vol_state.set((files, bytes));
        (self.send_progress)(ScanProgressEvent {
            drive: self.label.clone(),
            state: ScanState::Scanning,
            files_seen: u64::try_from(files.max(0)).unwrap_or(0),
            bytes_seen: u64::try_from(bytes.max(0)).unwrap_or(0),
            error: None,
        });
    }

    fn send_state(&self, state: ScanState, error: Option<String>) {
        let (files, bytes) = self.vol_state.get();
        (self.send_progress)(ScanProgressEvent {
            drive: self.label.clone(),
            state,
            files_seen: u64::try_from(files.max(0)).unwrap_or(0),
            bytes_seen: u64::try_from(bytes.max(0)).unwrap_or(0),
            error,
        });
    }

    fn fail(&self, err: crate::error::SpacelumeError) -> VolumeStep {
        if is_cancelled_error(&err) || self.token.is_cancelled() {
            self.send_state(ScanState::Failed, Some("操作已取消".to_owned()));
            return VolumeStep::Cancelled;
        }
        if is_scanning_error(&err) {
            self.send_state(ScanState::Failed, Some(BUSY_MESSAGE.to_owned()));
            return VolumeStep::Failed(busy_error());
        }
        self.send_state(ScanState::Failed, Some(Info::short_error(&err)));
        VolumeStep::Failed(err)
    }
}

fn refresh_one_volume(
    ctx: &mut VolumeCtx<'_>,
    candidate: &Snapshot,
    v_now: &Volume,
    scope: &str,
    test_root: Option<&str>,
) -> crate::error::Result<VolumeStep> {
    let store = &ctx.inner.store;
    let manual = ctx.request.manual();
    let resume = ctx.request.origin.resume();
    let full = ctx.request.full_scan()
        || v_now.generation == 0
        || v_now.index_error.is_some()
        || !ntfs::same(&v_now.index_root, scope);
    if full && !manual {
        let err = io_other("当前没有可安全增量更新的索引，请按 F5 补齐。");
        return Ok(ctx.fail(err));
    }
    let head_g = match store.head(&v_now.id) {
        Ok(g) => g,
        Err(err) => return Ok(ctx.fail(err)),
    };
    let last_id: i64 = if full || head_g == 0 {
        0
    } else {
        match store.with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT coalesce(max(n),0) FROM entry WHERE g=?1",
                rusqlite::params![head_g],
                |r| r.get(0),
            )?)
        }) {
            Ok(v) => v,
            Err(err) => return Ok(ctx.fail(err)),
        }
    };
    let mut tree = match TreeReader::new(v_now, scope, ctx.data_dir, ctx.token.clone(), last_id) {
        Ok(tree) => tree,
        Err(err) => return Ok(ctx.fail(err)),
    };
    let feed_info = volume_info(v_now);
    let feed = ChangeFeed::new(&feed_info, ctx.data_dir, test_root, None);
    let epoch = feed.epoch();
    let initial = feed.capture();
    let mut folders: Vec<String> = Vec::new();
    if manual {
        for (path, _) in &initial {
            push_folder(&mut folders, path);
        }
    }
    for path in &ctx.request.paths {
        if ntfs::inside(path, scope) {
            push_folder(&mut folders, path);
        }
    }
    for object in &ctx.request.objects {
        if ntfs::inside(object, scope)
            && let Some(parent) = paths::directory_name(object)
            && ntfs::inside(parent, scope)
        {
            push_folder(&mut folders, parent);
        }
    }
    let mut continuous = feed.reliable();
    let mut replayed: Option<JournalCursor> = None;
    let mut skip_volume = false;
    if !full && !continuous && (manual || resume) {
        let mut used_replay = false;
        if test_root.is_none() {
            let mut journal_folders: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            match ChangeJournal::replay(&feed_info, store, &mut journal_folders, ctx.token) {
                Ok(Some(cursor)) => {
                    used_replay = true;
                    continuous = true;
                    replayed = Some(cursor);
                    for folder in journal_folders {
                        push_folder(&mut folders, &folder);
                    }
                }
                Ok(None) => {
                    tracing::debug!("USN 重放不可用（前置条件/范围/父链校验不通过），回退目录剪枝");
                }
                Err(err) if is_cancelled_error(&err) => return Err(err),
                Err(err) => {
                    tracing::debug!(error = %err, "USN 重放不可读，回退目录剪枝");
                }
            }
        }
        if !used_replay {
            let spots = match store.spot_changes(v_now, ctx.token, None) {
                Ok(spots) => spots,
                Err(err) => return Ok(ctx.fail(err)),
            };
            for spot in spots {
                push_folder(&mut folders, &spot);
            }
            if !manual && folders.is_empty() && store.pending_dirty(&v_now.id)?.is_empty() {
                skip_volume = true;
            }
            // 手动刷新且 USN replay 失败时不强制 full：按架构 §4/§9「USN 不可读时回退目录
            // mtime/size 剪枝」走下面的根级 reconcile。
        }
    }
    if skip_volume {
        return Ok(VolumeStep::Skipped);
    }
    if !full && manual && folders.is_empty() {
        push_folder(&mut folders, scope);
    }
    if !folders.is_empty() {
        let seq = ctx.request.sequence.max(1);
        if let Err(err) = store.mark_dirty(&v_now.id, &folders, seq) {
            return Ok(ctx.fail(err));
        }
    }
    ctx.send_state(ScanState::Scanning, None);
    let changed: &[String] = if full { &[] } else { &folders };
    let updated = {
        let progress_cb = |info: ProgressInfo| ctx.progress(info);
        let mut req = UpdateRequest::new(&v_now.id, ctx.prefs, ctx.token);
        req.progress = Some(&progress_cb);
        req.full = full;
        req.changed = changed;
        req.test_root = test_root;
        req.metadata_only = false;
        req.allow_rebuild = manual;
        req.registered = ctx.registered;
        req.areas = None;
        req.feed = Some(&feed);
        req.replayed = replayed;
        store.update(candidate, &mut tree, &req)
    };
    let updated = match updated {
        Ok(updated) => updated,
        Err(err) => {
            if is_cancelled_error(&err) || ctx.token.is_cancelled() {
                if !folders.is_empty() {
                    let seq = ctx.request.sequence.max(1);
                    if let Err(dirty_err) = store.mark_dirty(&v_now.id, &folders, seq) {
                        tracing::debug!(error = %dirty_err, "取消时记录待核对目录失败");
                    }
                }
                ctx.send_state(ScanState::Failed, Some("操作已取消".to_owned()));
                return Ok(VolumeStep::Cancelled);
            }
            return Ok(ctx.fail(err));
        }
    };
    *ctx.snap = updated;
    if !full {
        let confirm: Vec<(String, i64)> = initial
            .iter()
            .filter(|(path, _)| folders.iter().any(|f| ci_eq(f, path)))
            .cloned()
            .collect();
        feed.confirm(&confirm);
    }
    if full || continuous {
        feed.acknowledge(epoch);
    } else {
        feed.completed();
    }
    let files = apply_feed_state(ctx.snap, &v_now.id, &feed);
    ctx.send_state(ScanState::Done, None);
    Ok(VolumeStep::Updated(
        u64::try_from(files.max(0)).unwrap_or(0),
    ))
}

fn apply_feed_state(snap: &mut Snapshot, volume_id: &str, feed: &ChangeFeed) -> i64 {
    let Some(vol) = snap.volumes.iter_mut().find(|v| ci_eq(&v.id, volume_id)) else {
        return 0;
    };
    let reliable = feed.reliable();
    vol.change_count = i32::try_from(feed.count()).unwrap_or(i32::MAX);
    vol.needs_check = vol.deferred_folders > 0 || !reliable || feed.has_pending();
    vol.check_note = if !reliable {
        "需要补充核对".to_owned()
    } else if vol.deferred_folders > 0 {
        "部分位置待核对".to_owned()
    } else {
        String::new()
    };
    vol.files
}

fn push_folder(folders: &mut Vec<String>, path: &str) {
    if !folders.iter().any(|f| ci_eq(f, path)) {
        folders.push(path.to_owned());
    }
}

/// 同步阻塞的一次性扫描（CLI `scan` / MCP `rescan`）：独立引擎，完成后返回 `ScanOutcome`。
pub fn scan_blocking_once(
    store: &Store,
    request: ScanRequest,
    config: ScanEngineConfig,
) -> crate::error::Result<ScanOutcome> {
    let engine = ScanEngine::new(store.clone(), config);
    engine.scan_blocking(request)
}
