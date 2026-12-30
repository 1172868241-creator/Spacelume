//! Tauri IPC 共享契约类型：设置、主题、扫描状态与事件载荷（`architecture.md` §7）。
//!
//! 查询门面 DTO 在 `query.rs`；壁纸 DTO 在 `wallpapers.rs`。本模块与它们一样是
//! **前后端契约唯一真源**：`cfg(test)` 下派生 `ts_rs::TS` 并在测试运行时导出到
//! `frontend/src/lib/bindings/`（见 `.cargo/config.toml` 的 `TS_RS_*`）。
//! `src-tauri` 与 `spacelume-cli` 直接使用这些类型，前端通过 `lib/bindings` barrel 引用。

use serde::{Deserialize, Serialize};

/// 主题（JSON 为 `"dark"` / `"light"`，默认深色）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// 深色（默认）。
    #[default]
    Dark,
    /// 浅色。
    Light,
}

/// 窗口尺寸设置（`settings.json.window`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct WindowSettings {
    /// 窗口宽度（逻辑像素）。
    pub width: u32,
    /// 窗口高度（逻辑像素）。
    pub height: u32,
}

/// 界面设置（`settings.json` 的内容；`get_settings` / `set_settings`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct Settings {
    /// 主题。
    pub theme: Theme,
    /// 壁纸标识（`builtin:<file>` / `user:<file>` / `solid`）。
    pub wallpaper: String,
    /// 窗口尺寸。
    pub window: WindowSettings,
}

/// 扫描状态（`scan://progress` 事件载荷用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
#[serde(rename_all = "lowercase")]
pub enum ScanState {
    /// 等待开始。
    Pending,
    /// 扫描中。
    Scanning,
    /// 完成。
    Done,
    /// 失败。
    Failed,
}

/// `scan://progress` 事件载荷（节流后最多每 ~200ms 一条）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct ScanProgressEvent {
    /// 盘符（如 `F:`）。
    pub drive: String,
    /// 当前状态。
    pub state: ScanState,
    /// 已看到的文件数。
    pub files_seen: u64,
    /// 已看到的字节数。
    pub bytes_seen: u64,
    /// 该盘错误信息（仅 `failed` 时可能有）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(test, ts(optional))]
    pub error: Option<String>,
}

/// 单块磁盘的扫描失败信息（`scan://done.failed[]`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct ScanFailure {
    /// 盘符。
    pub drive: String,
    /// 错误信息。
    pub error: String,
}

/// `scan://done` 事件载荷（必发）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct ScanDoneEvent {
    /// 本次刷新耗时（毫秒）。
    pub elapsed_ms: u64,
    /// 本次处理的条目/扫描计数（由 scan 编排定义）。
    pub scanned: u64,
    /// 失败的磁盘列表。
    pub failed: Vec<ScanFailure>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipc_json_shapes_follow_architecture() {
        let settings = Settings {
            theme: Theme::Dark,
            wallpaper: "builtin:star-city.jpg".to_owned(),
            window: WindowSettings {
                width: 1500,
                height: 940,
            },
        };
        let value = serde_json::to_value(settings).expect("序列化 Settings");
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["window"]["width"], 1500);
        assert_eq!(value["window"]["height"], 940);

        let scan = ScanProgressEvent {
            drive: "F:".to_owned(),
            state: ScanState::Scanning,
            files_seen: 10,
            bytes_seen: 20,
            error: None,
        };
        let value = serde_json::to_value(scan).expect("序列化 ScanProgressEvent");
        assert_eq!(value["state"], "scanning");
        assert_eq!(value["files_seen"], 10);
        assert!(
            value.get("error").is_none(),
            "None 的 error 不应出现在 JSON 中"
        );

        let done = ScanDoneEvent {
            elapsed_ms: 1234,
            scanned: 5678,
            failed: vec![ScanFailure {
                drive: "G:".to_owned(),
                error: "读取失败".to_owned(),
            }],
        };
        let value = serde_json::to_value(done).expect("序列化 ScanDoneEvent");
        assert_eq!(value["elapsed_ms"], 1234);
        assert_eq!(value["scanned"], 5678);
        assert_eq!(value["failed"][0]["drive"], "G:");
    }
}
