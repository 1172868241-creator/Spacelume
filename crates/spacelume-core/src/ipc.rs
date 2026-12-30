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

/// 壁纸五项调节参数（`settings.json.wallpaper_tuning`；范围/默认见 `docs/scope.md` §4.14）。
///
/// 五个字段均为整数；`Default` 即未调参时的设计基准（背景模糊 0、磨砂强度 100、
/// 玻璃透明度 0、色彩浓度 100、边缘高光 100），保持现有观感。缺省、回退与夹取规则由
/// `src-tauri/src/settings.rs` 负责；结构体级 `#[serde(default)]` 让对象内缺字段时逐字段取默认值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
#[serde(default)]
pub struct WallpaperTuning {
    /// 背景模糊（px，0–24，默认 0）：只作用于壁纸底图 `.bg`。
    pub background_blur: i32,
    /// 磨砂强度（%，0–100，默认 100）：等比缩放玻璃元素的 backdrop blur 半径。
    pub frost: i32,
    /// 玻璃透明度（%，0–100，默认 0）：把玻璃底色的基准 alpha 线性减薄到最多一半。
    pub glass_transparency: i32,
    /// 色彩浓度（%，50–150，默认 100）：等比缩放玻璃元素的 saturate 系数。
    pub saturation: i32,
    /// 边缘高光（%，0–100，默认 100）：等比缩放边框与窗口收边的基准 alpha。
    pub edge_highlight: i32,
}

impl Default for WallpaperTuning {
    fn default() -> Self {
        Self {
            background_blur: 0,
            frost: 100,
            glass_transparency: 0,
            saturation: 100,
            edge_highlight: 100,
        }
    }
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
    /// 壁纸五项调节参数（旧设置文件缺该字段时取设计基准默认值）。
    #[serde(default)]
    pub wallpaper_tuning: WallpaperTuning,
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
            wallpaper_tuning: WallpaperTuning {
                background_blur: 6,
                frost: 80,
                glass_transparency: 25,
                saturation: 120,
                edge_highlight: 60,
            },
            window: WindowSettings {
                width: 1500,
                height: 940,
            },
        };
        let value = serde_json::to_value(settings).expect("序列化 Settings");
        assert_eq!(value["theme"], "dark");
        assert_eq!(value["wallpaper"], "builtin:star-city.jpg");
        assert_eq!(value["wallpaper_tuning"]["background_blur"], 6);
        assert_eq!(value["wallpaper_tuning"]["frost"], 80);
        assert_eq!(value["wallpaper_tuning"]["glass_transparency"], 25);
        assert_eq!(value["wallpaper_tuning"]["saturation"], 120);
        assert_eq!(value["wallpaper_tuning"]["edge_highlight"], 60);
        assert_eq!(value["window"]["width"], 1500);
        assert_eq!(value["window"]["height"], 940);

        // 默认参数是设计基准（不是全 0）：磨砂 100 / 色彩浓度 100 / 边缘高光 100。
        assert_eq!(
            WallpaperTuning::default(),
            WallpaperTuning {
                background_blur: 0,
                frost: 100,
                glass_transparency: 0,
                saturation: 100,
                edge_highlight: 100,
            }
        );

        // 旧 JSON 缺 wallpaper_tuning → 取默认；对象内缺字段 → 逐字段取默认。
        let legacy: Settings = serde_json::from_value(serde_json::json!({
            "theme": "light",
            "wallpaper": "solid",
            "window": { "width": 1500, "height": 940 }
        }))
        .expect("旧设置 JSON 应能反序列化");
        assert_eq!(legacy.wallpaper_tuning, WallpaperTuning::default());
        let partial: Settings = serde_json::from_value(serde_json::json!({
            "theme": "dark",
            "wallpaper": "solid",
            "wallpaper_tuning": { "frost": 40, "saturation": 130 },
            "window": { "width": 1500, "height": 940 }
        }))
        .expect("部分参数的设置 JSON 应能反序列化");
        assert_eq!(
            partial.wallpaper_tuning,
            WallpaperTuning {
                background_blur: 0,
                frost: 40,
                glass_transparency: 0,
                saturation: 130,
                edge_highlight: 100,
            }
        );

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
