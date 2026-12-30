//! Tauri 事件名常量与发射（`docs/architecture.md` §7）。
//!
//! 扫描引擎的 observer（见 `backend.rs`）把 `ScanEvent::Progress` / `ScanEvent::Done` 分别发到
//! `scan://progress` / `scan://done`（节流由 core 引擎负责，约每 200ms 一条；`done` 必发）。
//! 载荷直接是 `spacelume_core::ipc` 的契约类型（serde snake_case），与前端 `lib/data.ts` 的监听
//! 字段一致。发射失败显式记录 `tracing::warn`（不写完整路径），不静默吞掉。

use spacelume_core::scan::ScanEvent;
use tauri::{AppHandle, Emitter};

/// 扫描进度事件名。载荷类型：`spacelume_core::ipc::ScanProgressEvent`
///（`{ drive, state, files_seen, bytes_seen, error? }`，`state` 为 `pending`/`scanning`/`done`/`failed`）。
pub const EVENT_SCAN_PROGRESS: &str = "scan://progress";

/// 扫描完成事件名。载荷类型：`spacelume_core::ipc::ScanDoneEvent`
///（`{ elapsed_ms, scanned, failed: [{ drive, error }] }`；必然发射）。
pub const EVENT_SCAN_DONE: &str = "scan://done";

/// 把扫描引擎事件转发到前端窗口。
///
/// `app.emit` 失败（如窗口已销毁、序列化 / 脚本注入失败）只记录警告，不向上传播——
/// 扫描已在后台线程完成，失败不能拖垮扫描线程；前端可用手动「重新扫描」或下次事件恢复。
pub fn emit_scan_event(app: &AppHandle, event: ScanEvent) {
    match event {
        ScanEvent::Progress(progress) => {
            if let Err(error) = app.emit(EVENT_SCAN_PROGRESS, &progress) {
                tracing::warn!(
                    kind = "scan-event-emit",
                    event = EVENT_SCAN_PROGRESS,
                    drive = %progress.drive,
                    error = %error,
                    "发送扫描进度事件失败"
                );
            }
        }
        ScanEvent::Done(done) => {
            if let Err(error) = app.emit(EVENT_SCAN_DONE, &done) {
                tracing::warn!(
                    kind = "scan-event-emit",
                    event = EVENT_SCAN_DONE,
                    error = %error,
                    "发送扫描完成事件失败"
                );
            }
        }
    }
}
