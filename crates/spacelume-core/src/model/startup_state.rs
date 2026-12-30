//! 启动状态：只读本机数据、卷连接与索引新鲜度。
//!
//! 范围：
//! - 不含 `PrivateSpace` 隐私空间（`scope.md` §3/§4.6）；
//! - v1 不建搬移任务表（`scope.md` §4.4 明确裁剪 `jobs`/`jobparts`），没有未决搬移任务，
//!   `unresolved_jobs` 字段保留但恒由构造方传 `false`。
//!
//! 跨模块接线（由 `store::db::Store::load_startup` 完成），按以下顺序：
//! 1. 读取启动时保存的快照（`StartupState.data`）；
//! 2. 校验/修复快照对应的索引状态；
//! 3. 读取应用级偏好（`StartupState.preferences`，键为应用 id、大小写不敏感）；
//! 4. `unresolved_jobs` 恒为 `false`。
//!
//! `store::db::Store::load_startup` 完成上述读取后调用 `StartupState::new(...)`；本模块不直接引用
//! `crate::store` / `crate::scan`。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use super::ci::CiMap;
use super::models::{Preference, Snapshot, Volume};

/// 启动状态：上次快照、应用级偏好与未决任务标志。
#[derive(Clone, Debug)]
pub struct StartupState {
    /// 启动时读到的上次快照。
    pub data: Snapshot,
    /// 应用级偏好（键为应用 id，大小写不敏感）。
    pub preferences: CiMap<Preference>,
    /// 未决搬移任务标志：v1 没有搬移任务表，调用方传 `false`。
    pub unresolved_jobs: bool,
}

impl StartupState {
    /// 由已加载的数据构造（加载顺序见模块注释）。
    pub fn new(data: Snapshot, preferences: CiMap<Preference>, unresolved_jobs: bool) -> Self {
        Self {
            data,
            preferences,
            unresolved_jobs,
        }
    }
}

/// 后台线程读取当前卷列表；读取完成前把快照里所有卷标为 `connection_pending`
/// （容量可浏览，但不派发依赖卷的任务）。
///
/// 完成才 `refresh_online` 并返回 `true`；未完成则全部置 `connection_pending` 并返回 `false`。
/// 使用 `std::thread::spawn`（不引入异步运行时）；读取线程 panic 按未完成处理并继续置 pending，
/// 不向上传播 panic。
pub struct StartupVolumes {
    reading: Option<JoinHandle<Vec<Volume>>>,
    panicked: Arc<AtomicBool>,
}

impl StartupVolumes {
    /// 立即在后台线程开始读取。
    pub fn new<F>(read: F) -> Self
    where
        F: FnOnce() -> Vec<Volume> + Send + 'static,
    {
        let panicked = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&panicked);
        let handle = std::thread::Builder::new()
            .name("spacelume-startup-volumes".to_owned())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read));
                match result {
                    Ok(volumes) => volumes,
                    Err(_) => {
                        flag.store(true, Ordering::SeqCst);
                        Vec::new()
                    }
                }
            });
        Self {
            reading: handle.ok(),
            panicked,
        }
    }

    /// 应用或延后：读取完成 → `snapshot.refresh_online(结果)` 并返回 `true`；否则所有卷
    /// `connection_pending = true`，返回 `false`。
    pub fn apply_or_defer(&mut self, snapshot: &mut Snapshot) -> bool {
        let Some(handle) = self.reading.as_ref() else {
            // 线程启动失败或已经完成/回收：视为未完成
            for disk in &mut snapshot.volumes {
                disk.connection_pending = true;
            }
            return false;
        };
        if !handle.is_finished() {
            for disk in &mut snapshot.volumes {
                disk.connection_pending = true;
            }
            return false;
        }
        let Some(handle) = self.reading.take() else {
            return false;
        };
        match handle.join() {
            Ok(volumes) if !self.panicked.load(Ordering::SeqCst) => {
                snapshot.refresh_online(&volumes);
                true
            }
            _ => {
                for disk in &mut snapshot.volumes {
                    disk.connection_pending = true;
                }
                false
            }
        }
    }

    /// 正在进行的读取任务句柄：未完成时为 `Some`；完成后为 `None`。
    pub fn reading(&self) -> Option<&JoinHandle<Vec<Volume>>> {
        self.reading.as_ref()
    }
}

#[cfg(test)]
mod tests;
