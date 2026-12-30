//! 目录变化通知合并（`ChangeFeed`）与 USN 变更日志读取（`ChangeJournal`）。
//!
//! * `ChangeFeed`：监听回调只产生"待核对目录"的合并队列，事件可能重复或乱序，
//!   最终状态始终由扫描层重新枚举；用 `ReadDirectoryChangesW`
//!   （`FILE_FLAG_OVERLAPPED` + 后台线程）递归监听，并上报错误/溢出。
//! * `ChangeJournal`：只尝试读取已有 NTFS USN 日志，**不创建日志、不提权**；
//!   版本/范围/权限不满足时返回不可用，由调用方回退目录 mtime 剪枝。其 MFT 父链核实部分在
//!   [`super::mft_branches`]。
//!
//! 并发约定：`gate` 保护全部内存状态；`Clock` 可注入（测试用假时钟）。

use super::bytes::{read_i32, read_i64, read_u16, read_u32, read_u64};
use super::cancel::CancelToken;
use super::handle::OwnedHandle;
use super::local_program;
use super::mft_branches::MftBranches;
use super::ntfs::{self, VolumeInfo};
use super::util::{ci_key, last_error, wide};
use crate::error::{Result, SpacelumeError};

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{
    ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, GENERIC_READ, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, ReadDirectoryChangesW,
};
use windows_sys::Win32::System::IO::{
    CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects,
};

/// 安静后等待枚举/事务/显示的时间（毫秒）。
pub const QUIET_MS: i64 = 400;
/// 连续写入时单目录最长保留（毫秒）。
pub const MAX_WAIT_MS: i64 = 30_000;
/// 不同目录错峰写入时批量交给索引的最小间隔（毫秒）。
pub const BATCH_INTERVAL_MS: i64 = 900;
/// 待核对目录上限；超过即记为丢失事件并要求补扫。
pub const MAX_FOLDERS: usize = 2048;

/// 时钟注入类型：返回单调毫秒（`Fn() -> i64`）。
pub type Clock = Box<dyn Fn() -> i64 + Send + Sync>;

struct PendingEntry {
    /// 首次插入时的原样路径（同目录后续事件只更新时间/版本，不覆盖该路径）。
    path: String,
    first: i64,
    last: i64,
    version: i64,
}

#[derive(Default)]
struct State {
    pending: HashMap<String, PendingEntry>,
    next_batch: i64,
    sequence: i64,
    lost: i64,
    retry_at: i64,
    failures: i32,
    disposed: bool,
    continuous: bool,
}

struct Shared {
    gate: Mutex<State>,
    ignore: String,
    root: String,
    volume: String,
    clock: Clock,
    /// watcher 线程是否在正常监听。
    listening: AtomicBool,
    /// 停止监听的手动重置事件；创建失败时没有 watcher。
    stop: Option<OwnedHandle>,
}

impl Shared {
    /// 锁定 gate；锁中毒（其它线程 panic 时）仍取回状态，避免在库代码里 panic。
    fn lock(&self) -> MutexGuard<'_, State> {
        self.gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// 记录"可能已丢失事件"，等待补扫。
    fn lose_locked(st: &mut State) {
        st.continuous = false;
        st.lost += 1;
    }

    /// 把事件路径折叠为待核对的父目录；供 watcher 线程与测试直接调用。
    fn queue(&self, path: &str) {
        if path.is_empty() || ntfs::inside(path, &self.ignore) || !ntfs::under(path, &self.root) {
            return;
        }
        // 取不到父目录（`Path::parent` 为 `None`）时忽略。
        let Some(parent) = Path::new(path).parent() else {
            return;
        };
        let parent = parent.to_string_lossy().into_owned();
        if !ntfs::inside(&parent, &self.root) {
            return;
        }
        let mut guard = self.lock();
        let st = &mut *guard;
        if st.disposed {
            return;
        }
        let now = (self.clock)();
        let key = ci_key(&parent);
        let next_sequence = st.sequence + 1;
        if let Some(entry) = st.pending.get_mut(&key) {
            entry.last = now;
            entry.version = next_sequence;
            st.sequence = next_sequence;
        } else if st.pending.len() < MAX_FOLDERS {
            st.sequence = next_sequence;
            st.pending.insert(
                key,
                PendingEntry {
                    path: parent,
                    first: now,
                    last: now,
                    version: next_sequence,
                },
            );
        } else if st.continuous {
            Self::lose_locked(st);
        } else {
            st.lost += 1;
        }
    }
}

/// 监听线程私有状态：句柄与异步 I/O 缓冲固定在同一堆分配里，地址在线程期间不变。
struct WatcherIo {
    directory: OwnedHandle,
    io_event: OwnedHandle,
    buffer: Box<[u8]>,
    overlapped: OVERLAPPED,
}

// Safety: WatcherIo 独占目录/事件句柄与 OVERLAPPED；OVERLAPPED 只是传给内核的异步 I/O 描述，
// 在 io 完成/取消之前只被本拥有线程使用；将整个 Box 移动到监听线程是安全的（地址不变）。
unsafe impl Send for WatcherIo {}

/// 目录变化监听合并器。
pub struct ChangeFeed {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl ChangeFeed {
    /// `test_root` 用于在合成目录上监听（仍要求与 `volume.id` 同卷且 `safe_parents` 通过）；
    /// `monotonic` 为空时用 `GetTickCount64`。卷不支持 / 根路径不可靠 / 监听失败时仍返回可用对象，
    /// 只是 `listening() == false`。
    ///
    /// 监听用重叠 I/O + 后台线程实现（32 KiB 缓冲、递归监听、过滤掩码覆盖文件名/目录名/大小/
    /// 最后写入/属性），所有动作只把事件路径交给待核对队列，后续在该队列上做过滤/合并/版本确认。
    pub fn new(
        volume: &VolumeInfo,
        ignore: &str,
        test_root: Option<&str>,
        monotonic: Option<Clock>,
    ) -> Self {
        let root = test_root.map_or_else(|| volume.root.clone(), str::to_owned);
        let clock: Clock = monotonic.unwrap_or_else(|| Box::new(local_program::get_tick_count_64));
        let stop = create_event();
        let shared = Arc::new(Shared {
            gate: Mutex::new(State::default()),
            ignore: ignore.to_owned(),
            root,
            volume: volume.id.clone(),
            clock,
            listening: AtomicBool::new(false),
            stop,
        });
        let mut feed = Self {
            shared: shared.clone(),
            thread: None,
        };
        if !volume.supported() {
            return feed;
        }
        let valid = ntfs::volume_at(&shared.root)
            .map(|now| now.id == volume.id)
            .unwrap_or(false)
            && ntfs::safe_parents(&shared.root, true).is_ok();
        if !valid || shared.stop.is_none() {
            return feed;
        }
        // 递归监听子目录，内部缓冲 32 KiB；过滤掩码覆盖文件名/目录名/大小/最后写入/属性。
        let w = wide(&shared.root);
        // Safety: 目录路径以 NUL 结尾且存活；安全属性/模板传 null。
        let raw = unsafe {
            CreateFileW(
                w.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };
        let Some(directory) = OwnedHandle::from_raw(raw) else {
            return feed;
        };
        let Some(io_event) = create_event() else {
            return feed;
        };
        let overlapped = OVERLAPPED {
            hEvent: io_event.raw(),
            ..OVERLAPPED::default()
        };
        let mut io = Box::new(WatcherIo {
            directory,
            io_event,
            buffer: vec![0u8; 32_768].into_boxed_slice(),
            overlapped,
        });
        let notify_filter: u32 = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE
            | FILE_NOTIFY_CHANGE_ATTRIBUTES;
        // Safety: 所有缓冲区在堆上且地址固定到线程结束；OVERLAPPED 已绑定 io_event；
        // 异步读挂起期间缓冲区不会被移动/释放。
        let started = unsafe {
            ReadDirectoryChangesW(
                io.directory.raw(),
                io.buffer.as_mut_ptr().cast(),
                io.buffer.len() as u32,
                1, // bWatchSubtree
                notify_filter,
                null_mut(),
                &mut io.overlapped,
                None,
            )
        };
        if started == 0 && last_error() != ERROR_IO_PENDING {
            return feed;
        }
        let worker_shared = shared.clone();
        // 先置 listening=true 再启动线程：监听线程退出时会把它置回 false；若在 spawn 之后再置 true，
        // 线程极快失败时可能把 false 覆盖回 true。
        shared.listening.store(true, Ordering::SeqCst);
        match std::thread::Builder::new()
            .name("spacelume-change-feed".into())
            .spawn(move || watcher_main(worker_shared, io))
        {
            Ok(handle) => {
                feed.thread = Some(handle);
            }
            Err(_) => {
                // 线程创建失败：io 已在闭包捕获对象析构时释放。
                shared.listening.store(false, Ordering::SeqCst);
            }
        }
        feed
    }

    /// 监听根目录。
    pub fn root(&self) -> &str {
        &self.shared.root
    }

    /// 卷 ID。
    pub fn volume(&self) -> &str {
        &self.shared.volume
    }

    /// 当前待核对目录数。
    pub fn count(&self) -> usize {
        self.shared.lock().pending.len()
    }

    /// 是否正在监听（未停止且监听线程在正常监听）。
    pub fn listening(&self) -> bool {
        let st = self.shared.lock();
        !st.disposed && self.shared.listening.load(Ordering::SeqCst)
    }

    /// 事件丢失世代（补扫成功后用 `acknowledge(epoch)` 确认）。
    pub fn epoch(&self) -> i64 {
        self.shared.lock().lost
    }

    /// 监听全过程连续、未丢事件且当前仍在监听。
    pub fn reliable(&self) -> bool {
        let st = self.shared.lock();
        !st.disposed && st.continuous && self.shared.listening.load(Ordering::SeqCst)
    }

    /// 是否有待核对目录。
    pub fn has_pending(&self) -> bool {
        !self.shared.lock().pending.is_empty()
    }

    /// 确认指定世代的事件丢失已被补扫消除。
    ///
    /// 只有 `epoch` 与当前丢失世代一致且未停止时才生效：置 `continuous = true` 并清空失败计数与退避。
    /// 世代不匹配时那次丢失事件仍未确认，不得清退避。
    pub fn acknowledge(&self, epoch: i64) {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        if epoch == st.lost && !st.disposed {
            st.continuous = true;
            st.failures = 0;
            st.retry_at = 0;
        }
    }

    /// 标记可能已丢失部分事件，缺口必须由日志或补扫消除。
    pub fn lost(&self) {
        let mut guard = self.shared.lock();
        Shared::lose_locked(&mut guard);
    }

    /// 把事件路径折叠为其父目录（同目录合并，保留最后写入时间与版本号）。
    pub fn queue(&self, path: &str) {
        self.shared.queue(path);
    }

    /// 扫描/取消失败后把已触及目录放回待核对队列，
    /// 并指数退避（`min(300000, 15000 << (failures - 1))`，`failures` 上限 5）。
    pub fn requeue(&self, directories: &[String]) {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        if st.disposed {
            return;
        }
        let now = (self.shared.clock)();
        st.failures = (st.failures + 1).min(5);
        // 退避位移：15000 << (failures - 1)（failures 1..=5 → 移 0..=4 位，不会溢出）。
        let delay = 15_000i64
            .checked_shl((st.failures - 1) as u32)
            .unwrap_or(i64::MAX)
            .min(300_000);
        st.retry_at = now.saturating_add(delay);
        for folder in directories {
            if !ntfs::inside(folder, &self.shared.root) || ntfs::inside(folder, &self.shared.ignore)
            {
                continue;
            }
            let key = ci_key(folder);
            if st.pending.contains_key(&key) {
                continue;
            }
            if st.pending.len() >= MAX_FOLDERS {
                Shared::lose_locked(st);
                break;
            }
            st.sequence += 1;
            let version = st.sequence;
            st.pending.insert(
                key,
                PendingEntry {
                    path: folder.clone(),
                    first: now,
                    last: now,
                    version,
                },
            );
        }
    }

    /// 取当前所有待核对目录及其版本号的快照（全量扫描"借阅"用）。
    ///
    /// 返回 `Vec<(路径, 版本)>`，交给 [`Self::confirm`] 使用（按版本号确认）。
    pub fn capture(&self) -> Vec<(String, i64)> {
        let st = self.shared.lock();
        st.pending
            .values()
            .map(|e| (e.path.clone(), e.version))
            .collect()
    }

    /// 只清版本号仍与捕获时一致的目录（期间又有新事件则保留）。
    pub fn confirm(&self, batch: &[(String, i64)]) {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        for (path, version) in batch {
            let key = ci_key(path);
            let matches = st
                .pending
                .get(&key)
                .is_some_and(|current| current.version == *version);
            if matches {
                st.pending.remove(&key);
            }
        }
    }

    /// 一次索引完成后清失败计数与退避。
    pub fn completed(&self) {
        let mut guard = self.shared.lock();
        guard.failures = 0;
        guard.retry_at = 0;
    }

    /// 不同目录错峰写入时，把已安静的目录一起交给索引。
    ///
    /// 用户刷新/操作完成/30 秒内的热点目录不受 `BATCH_INTERVAL_MS` 间隔限制。
    pub fn take_for_publication(&self, consume: bool) -> Vec<String> {
        let mut guard = self.shared.lock();
        let st = &mut *guard;
        if st.disposed || st.pending.is_empty() {
            return Vec::new();
        }
        let now = (self.shared.clock)();
        if now < st.next_batch
            && !st
                .pending
                .values()
                .any(|e| now.saturating_sub(e.first) >= MAX_WAIT_MS)
        {
            return Vec::new();
        }
        let ready = take_locked(st, now, false, consume);
        if !ready.is_empty() {
            st.next_batch = now.saturating_add(BATCH_INTERVAL_MS);
        }
        ready
    }

    /// 取出已到期的待核对目录。
    ///
    /// 到期条件：`immediate` 或安静满 `QUIET_MS` 或自首次事件已满 `MAX_WAIT_MS`；
    /// 非 immediate 且处于退避期（`now < retry_at`）时返回空。
    pub fn take(&self, immediate: bool, consume: bool) -> Vec<String> {
        let mut guard = self.shared.lock();
        let now = (self.shared.clock)();
        take_locked(&mut guard, now, immediate, consume)
    }

    /// 停止监听、清空待核对队列并返回清空前的目录（顺序无关）。
    ///
    /// 先 `SetEvent` 唤醒监听线程（由监听线程 `CancelIoEx` 取消挂起读），再 join 监听线程，
    /// 保证线程与句柄不泄漏。
    pub fn stop_and_capture(&mut self) -> Vec<String> {
        let paths = {
            let mut guard = self.shared.lock();
            let st = &mut *guard;
            if st.disposed {
                return Vec::new();
            }
            st.disposed = true;
            let paths: Vec<String> = st.pending.drain().map(|(_, e)| e.path).collect();
            paths
        };
        if let Some(stop) = &self.shared.stop {
            // Safety: stop 为手动重置事件句柄，本对象持有且有效；SetEvent 无指针前置条件。
            unsafe {
                SetEvent(stop.raw());
            }
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        paths
    }
}

impl Drop for ChangeFeed {
    fn drop(&mut self) {
        let _ = self.stop_and_capture();
    }
}

fn create_event() -> Option<OwnedHandle> {
    // Safety: 匿名手动重置事件（bManualReset=1，初始未触发=0）；属性与名字传 null。
    let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
    OwnedHandle::from_raw(raw)
}

fn take_locked(st: &mut State, now: i64, immediate: bool, consume: bool) -> Vec<String> {
    if st.disposed || st.pending.is_empty() {
        return Vec::new();
    }
    if !immediate && now < st.retry_at {
        return Vec::new();
    }
    let due: Vec<String> = st
        .pending
        .iter()
        .filter(|(_, e)| {
            immediate
                || now.saturating_sub(e.last) >= QUIET_MS
                || now.saturating_sub(e.first) >= MAX_WAIT_MS
        })
        .map(|(key, _)| key.clone())
        .collect();
    let mut result = Vec::with_capacity(due.len());
    for key in due {
        if let Some(entry) = st.pending.get(&key) {
            result.push(entry.path.clone());
        }
        if consume {
            st.pending.remove(&key);
        }
    }
    result
}

/// 监听线程主循环。
///
/// 优化：`Box<WatcherIo>` 必须保持堆分配——`OVERLAPPED` 与读缓冲的地址已交给内核的挂起 I/O，
/// 若按值移入栈会破坏异步操作（clippy::boxed_local 在这里是刻意保留）。
#[allow(clippy::boxed_local)]
fn watcher_main(shared: Arc<Shared>, mut io: Box<WatcherIo>) {
    let Some(stop) = shared.stop.as_ref() else {
        shared.listening.store(false, Ordering::SeqCst);
        return;
    };
    let handles: [HANDLE; 2] = [stop.raw(), io.io_event.raw()];
    loop {
        // Safety: handles 为两个有效的手动重置事件句柄；等待期间它们由 Shared/WatcherIo 保活。
        let wait = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) };
        if wait == WAIT_OBJECT_0 {
            // 停止请求：取消挂起的读并回收完成状态后再释放缓冲。
            // Safety: io.directory 与 io.overlapped 有效；挂起 I/O 取消后 GetOverlappedResult(bWait=1)
            // 立即返回（完成或已取消），之后缓冲区即可安全释放。
            unsafe {
                CancelIoEx(io.directory.raw(), &io.overlapped);
                let mut bytes: u32 = 0;
                GetOverlappedResult(io.directory.raw(), &io.overlapped, &mut bytes, 1);
            }
            break;
        }
        if wait != WAIT_OBJECT_0 + 1 {
            let mut guard = shared.lock();
            Shared::lose_locked(&mut guard);
            break;
        }
        let mut bytes: u32 = 0;
        // Safety: io_event 已触发，对应的 OVERLAPPED 完成；参数有效。
        let ok = unsafe { GetOverlappedResult(io.directory.raw(), &io.overlapped, &mut bytes, 1) };
        if ok == 0 {
            let err = last_error();
            if err != ERROR_OPERATION_ABORTED {
                let mut guard = shared.lock();
                Shared::lose_locked(&mut guard);
            }
            break;
        }
        let count = bytes as usize;
        if count == 0 || count > io.buffer.len() {
            // 内部缓冲溢出时内核以 0 字节完成：记录丢失事件并继续监听。
            let mut guard = shared.lock();
            Shared::lose_locked(&mut guard);
        } else {
            for (_action, name) in decode_notify(&io.buffer[..count]) {
                // Changed/Deleted/Created 与 Renamed 的原名/新名都按完整路径入队。
                let full = ntfs::combine(&shared.root, &name);
                shared.queue(&full);
            }
        }
        // 重新发起一次异步监听：先重置 OVERLAPPED 状态与事件。
        io.overlapped.Internal = 0;
        io.overlapped.InternalHigh = 0;
        // Safety: io_event 为本线程独占的手动重置事件句柄。
        unsafe {
            ResetEvent(io.io_event.raw());
        }
        let notify_filter: u32 = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE
            | FILE_NOTIFY_CHANGE_ATTRIBUTES;
        // Safety: 缓冲区/OVERLAPPED 在堆上且保持到下一次完成/取消；句柄有效。
        let started = unsafe {
            ReadDirectoryChangesW(
                io.directory.raw(),
                io.buffer.as_mut_ptr().cast(),
                io.buffer.len() as u32,
                1,
                notify_filter,
                null_mut(),
                &mut io.overlapped,
                None,
            )
        };
        if started == 0 {
            let err = last_error();
            if err != ERROR_IO_PENDING {
                let mut guard = shared.lock();
                Shared::lose_locked(&mut guard);
                break;
            }
        }
    }
    shared.listening.store(false, Ordering::SeqCst);
    // io 在此析构：关闭目录与事件句柄。
}

/// 解析 `FILE_NOTIFY_INFORMATION` 链（偏移 0 NextEntryOffset、4 Action、8 FileNameLength、12 起 UTF-16 文件名）。
///
/// 返回 `(action, 相对文件名)`；所有动作都返回并参与入队。
/// 畸形链提前截断（不 panic）。
fn decode_notify(buffer: &[u8]) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset + 12 <= buffer.len() {
        let next = u32::from_le_bytes([
            buffer[offset],
            buffer[offset + 1],
            buffer[offset + 2],
            buffer[offset + 3],
        ]);
        let action = u32::from_le_bytes([
            buffer[offset + 4],
            buffer[offset + 5],
            buffer[offset + 6],
            buffer[offset + 7],
        ]);
        let name_len = u32::from_le_bytes([
            buffer[offset + 8],
            buffer[offset + 9],
            buffer[offset + 10],
            buffer[offset + 11],
        ]) as usize;
        let name_start = offset + 12;
        if name_len % 2 != 0 || name_start + name_len > buffer.len() {
            break;
        }
        let mut units = Vec::with_capacity(name_len / 2);
        let (pairs, _) = buffer[name_start..name_start + name_len].as_chunks::<2>();
        for pair in pairs {
            units.push(u16::from_le_bytes(*pair));
        }
        out.push((action, String::from_utf16_lossy(&units)));
        if next == 0 {
            break;
        }
        let next = next as usize;
        if next < 12 {
            break;
        }
        match offset.checked_add(next) {
            Some(v) if v < buffer.len() => offset = v,
            _ => break,
        }
    }
    out
}

// ---------------------------------------------------------------------------
// ChangeJournal（USN）
// ---------------------------------------------------------------------------

const FSCTL_QUERY_USN_JOURNAL: u32 = 0x0009_00F4;
const FSCTL_READ_USN_JOURNAL: u32 = 0x0009_00BB;

/// USN 日志游标：日志 ID + 下一条待读 USN。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct JournalCursor {
    /// USN 日志 ID（`UsnJournalID`）。
    pub id: i64,
    /// 下一个 USN 位置（`NextUsn`）。
    pub next: i64,
}

/// `ChangeJournal::replay` 对索引库的只读查询端口。
///
/// `store/`（M3）实现它，把一次只读连接内的核对与遍历封装起来；`win/` 不依赖 store。
pub trait JournalIndex {
    /// 索引库是否已存在。
    fn exists(&self) -> bool;

    /// 只读核对索引当前 head 是否等于预期世代。
    ///
    /// `replay` 在打开卷 / 走 `cursor == end` 快路径**之前**调用它（不能只靠调用方自觉核对，
    /// 否则并发/取消编排里忘一次就会把断点推进到不一致的世代）；实现只需一次只读查询，成本可忽略。
    /// 返回 `Ok(false)` 表示索引已换世代（或不存在该卷的 head），`replay` 立即回退 `Ok(None)`；
    /// 数据库/IO 错误应作为 `Err` 向上传播（调用方回退/报错，不得当作匹配）。
    fn head_matches(&self, volume_id: &str, generation: i64) -> Result<bool>;

    /// 在一次只读连接内：先核对 `head(volume_id) == generation`（不相等即返回 `Ok(false)`），
    /// 相等时等价执行 `SELECT k, dir, skip FROM entry WHERE g = ? AND folder = 1`，
    /// 对每行调用 `visit(key, dir, skip)`。
    ///
    /// 实现须在遍历中响应 `cancel`（取消时返回中断错误）；
    /// `folder = 1` 的行 `dir` 应非空。返回 `Ok(true)` 表示 head 一致并完成遍历。
    fn visit_folders(
        &self,
        volume_id: &str,
        generation: i64,
        cancel: &CancelToken,
        visit: &mut dyn FnMut(&str, &str, Option<&str>),
    ) -> Result<bool>;
}

/// USN 变更日志读取器。
pub struct ChangeJournal;

impl ChangeJournal {
    /// 查询卷的 USN 日志 ID 与下一个 USN。
    ///
    /// 卷不支持、无权限或日志停用等不可读情形返回 `Err(Unsupported)`，上层回退目录剪枝。
    pub fn current(v: &VolumeInfo) -> Result<JournalCursor> {
        if !v.supported() {
            return Err(SpacelumeError::Unsupported(
                "卷不是在线 NTFS，无法读取 USN 变更日志".into(),
            ));
        }
        let handle = Self::open_volume(v)?;
        match Self::cursor(&handle) {
            Some((id, _first, next)) => Ok(JournalCursor { id, next }),
            None => Err(SpacelumeError::Unsupported(
                "无法查询 USN 变更日志状态".into(),
            )),
        }
    }

    /// 打开卷句柄只读（`\\.\X:`，`GENERIC_READ`，共享读写删，`OPEN_EXISTING`）。
    ///
    /// 不创建 USN 日志、不请求额外权限；无权限/非卷失败统一 `Unsupported`（附带 Win32 错误码）。
    fn open_volume(v: &VolumeInfo) -> Result<OwnedHandle> {
        let Some(drive) = v.root.get(..2) else {
            return Err(SpacelumeError::Unsupported(
                "卷根路径无效，无法读取 USN 变更日志".into(),
            ));
        };
        let device = format!("\\\\.\\{drive}");
        let w = wide(&device);
        // Safety: device 为 NUL 结尾的设备路径；安全属性/模板传 null。
        let raw = unsafe {
            CreateFileW(
                w.as_ptr(),
                GENERIC_READ,
                ntfs::SHARE_READ | ntfs::SHARE_WRITE | ntfs::SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        match OwnedHandle::from_raw(raw) {
            Some(h) => Ok(h),
            None => Err(SpacelumeError::Unsupported(format!(
                "无法打开卷的 USN 变更日志（错误码 {}）",
                last_error()
            ))),
        }
    }

    /// 用 `FSCTL_QUERY_USN_JOURNAL` 读 (JournalId, FirstUsn, NextUsn)。
    ///
    /// `first = max(FirstUsn, LowestValidUsn)`；`next >= first && id != 0` 才有效。
    fn cursor(h: &OwnedHandle) -> Option<(i64, i64, i64)> {
        let mut buffer = [0u8; 128];
        let mut count: u32 = 0;
        // Safety: buffer 足够大（128 字节）；输入指针为 null 且长度 0 表示无需输入。
        let ok = unsafe {
            DeviceIoControl(
                h.raw(),
                FSCTL_QUERY_USN_JOURNAL,
                null(),
                0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut count,
                null_mut(),
            )
        };
        if ok == 0 || count < 56 {
            return None;
        }
        // USN_JOURNAL_DATA_V0：UsnJournalID@0、FirstUsn@8、NextUsn@16、LowestValidUsn@24。
        let id = read_i64(&buffer, 0);
        let first = read_i64(&buffer, 8).max(read_i64(&buffer, 24));
        let next = read_i64(&buffer, 16);
        if next >= first && id != 0 {
            Some((id, first, next))
        } else {
            None
        }
    }

    /// 重放 USN 变更日志，把需要重扫的已知目录路径追加到 `output`。
    ///
    /// 返回：
    /// * `Ok(Some(cursor))` —— 重放成功（或 `v.cursor == end` 无需变更），`output` 追加
    ///   需要重扫的已知目录路径，调用方可把断点推进到 `(id, next)`；
    /// * `Ok(None)` —— 前置条件/日志范围/索引头/新目录父链核实/二次游标校验不通过，
    ///   上层应回退全量或目录 mtime 剪枝；
    /// * `Err(SpacelumeError::Unsupported(_))` —— 卷句柄或 USN 查询本身不可读（无权限/非 NTFS/日志停用），
    ///   上层同样走回退；
    /// * 其它 `Err` —— 取消（`ErrorKind::Interrupted`）或 `JournalIndex` 的数据库错误，向上传播。
    ///
    /// 明确区分"不可读"（`Unsupported`）与"可读但无法安全续读"（`Ok(None)`），两者回退路径相同。
    pub fn replay<I: JournalIndex + ?Sized>(
        v: &VolumeInfo,
        index: &I,
        output: &mut HashSet<String>,
        ct: &CancelToken,
    ) -> Result<Option<JournalCursor>> {
        if v.journal == 0 || v.cursor <= 0 || !v.supported() || !index.exists() || v.generation == 0
        {
            return Ok(None);
        }
        // 无论是否走 `cursor == end` 快路径，replay 都先只读核对 head；
        // 不一致直接回退（不依赖调用方记得核对，见 JournalIndex::head_matches）。
        if !index.head_matches(&v.id, v.generation)? {
            return Ok(None);
        }
        let handle = Self::open_volume(v)?;
        let Some((id, first, end)) = Self::cursor(&handle) else {
            return Err(SpacelumeError::Unsupported(
                "无法查询 USN 变更日志状态".into(),
            ));
        };
        if id != v.journal || v.cursor < first || v.cursor > end {
            return Ok(None);
        }
        if v.cursor == end {
            // head 已在打开卷之前由 head_matches 核对为 v.generation；无需读取 USN 记录/遍历目录。
            return Ok(Some(JournalCursor { id, next: end }));
        }
        // 遍历 USN 记录，收集父目录 FRN 与"新建"的 FRN。
        let mut folders: HashSet<u64> = HashSet::new();
        let mut created: HashSet<u64> = HashSet::new();
        let mut cursor = v.cursor;
        let mut input = [0u8; 40];
        input[8..12].copy_from_slice(&u32::MAX.to_le_bytes()); // ReasonMask：全部原因
        input[32..40].copy_from_slice(&id.to_le_bytes()); // UsnJournalID
        let mut bytes = vec![0u8; 65_536];
        let mut calls: u32 = 0;
        while cursor < end {
            ct.check()?;
            input[0..8].copy_from_slice(&cursor.to_le_bytes());
            calls += 1;
            if calls > 256 {
                return Ok(None);
            }
            let mut got: u32 = 0;
            // Safety: handle 有效；input 为 READ_USN_JOURNAL_DATA_V0（40 字节）；bytes 输出缓冲 64 KiB。
            let ok = unsafe {
                DeviceIoControl(
                    handle.raw(),
                    FSCTL_READ_USN_JOURNAL,
                    input.as_ptr().cast(),
                    input.len() as u32,
                    bytes.as_mut_ptr().cast(),
                    bytes.len() as u32,
                    &mut got,
                    null_mut(),
                )
            };
            if ok == 0 || got < 8 {
                return Ok(None);
            }
            let got = got as usize;
            let next = read_i64(&bytes, 0);
            if next <= cursor {
                return Ok(None);
            }
            let mut i = 8usize;
            while i < got {
                // 记录头校验：版本 2、长度 60 起且不越出本批返回数据。
                if i + 60 > got || read_u16(&bytes, i + 4) != 2 {
                    return Ok(None);
                }
                let size = read_i32(&bytes, i);
                if size < 60 || size as usize > got - i {
                    return Ok(None);
                }
                // 只关心 USN < end 的记录；目录且原因含 FILE_CREATE 0x100。
                if read_i64(&bytes, i + 24) < end {
                    folders.insert(read_u64(&bytes, i + 16));
                    if (read_u32(&bytes, i + 52) & ntfs::DIRECTORY_FLAG) != 0
                        && (read_u32(&bytes, i + 40) & 0x100) != 0
                        && created.len() < 8192
                    {
                        created.insert(read_u64(&bytes, i + 8));
                    }
                }
                if folders.len() > 2048 {
                    return Ok(None);
                }
                i += size as usize;
            }
            cursor = next;
        }
        // 只读连接内核对 head 并遍历 entry 文件夹行，见 JournalIndex。
        let mut parents: HashSet<u64> = HashSet::new();
        let mut checked: Vec<String> = Vec::new();
        let mut checked_seen: HashSet<String> = HashSet::new();
        let head_ok = index.visit_folders(&v.id, v.generation, ct, &mut |key, dir, skip| {
            merge_index_row(
                &mut folders,
                &mut parents,
                &mut checked,
                &mut checked_seen,
                key,
                dir,
                skip,
            );
        })?;
        if !head_ok {
            return Ok(None);
        }
        // 仍有未在索引找到的父目录：必须都来自新建且父链从 MFT 核实到已知目录。
        if !folders.is_empty()
            && (v.removable
                || !folders.is_subset(&created)
                || !MftBranches::confirm_new_branches(
                    &handle, &folders, &parents, v.cursor, end, ct,
                )?)
        {
            return Ok(None);
        }
        // 二次读游标：日志未回绕/未被清除/未落后。
        let Some((latest_id, oldest, latest)) = Self::cursor(&handle) else {
            return Ok(None);
        };
        if latest_id != id || oldest > v.cursor || latest < end {
            return Ok(None);
        }
        output.extend(checked);
        Ok(Some(JournalCursor { id, next: end }))
    }
}

/// 从索引 `key`（66 字符 TagKey）取出第 33..49 位的十六进制文件引用号。
fn folder_frn_from_tag(key: &str) -> Option<u64> {
    if key.len() < 49 {
        return None;
    }
    let hex = key.get(33..49)?;
    u64::from_str_radix(hex, 16).ok()
}

/// 把索引目录行合并回 USN 收集的 `folders`。
fn merge_index_row(
    folders: &mut HashSet<u64>,
    parents: &mut HashSet<u64>,
    checked: &mut Vec<String>,
    checked_seen: &mut HashSet<String>,
    key: &str,
    dir: &str,
    skip: Option<&str>,
) {
    let Some(frn) = folder_frn_from_tag(key) else {
        return;
    };
    if !folders.remove(&frn) {
        return;
    }
    match skip {
        None => {
            parents.insert(frn);
            let k = ci_key(dir);
            if checked_seen.insert(k) {
                checked.push(dir.to_owned());
            }
        }
        Some("系统保留或回收站" | "本程序数据库" | "链接、脱机文件或云占位") =>
        {
            folders.insert(frn);
        }
        Some(_) => {}
    }
}

#[cfg(test)]
mod tests;
