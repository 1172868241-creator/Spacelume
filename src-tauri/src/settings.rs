//! 界面设置读写（`settings.json` 是界面设置唯一真源，见 `docs/architecture.md` §5.1、§7）。
//!
//! 位置：`<数据目录>\settings.json`（默认项目根下 `date\settings.json`；core 只管 DB 与壁纸目录，设置由 Tauri 层负责）。
//! 本模块只放纯逻辑（接受任意路径、不依赖 Tauri 运行时），便于单测；Tauri 命令层见 `commands.rs`。
//!
//! 容错原则：读取时文件不存在、读不了、JSON 损坏或字段非法都**不报错阻塞启动**——
//! 能纠正的纠正（窗口尺寸收进上下限、非法主题回退深色、壁纸五项参数按契约回退默认或夹到范围），
//! 不能纠正的整段用默认值；原因只记日志，且只写文件名/字段名与原因，不写完整路径。壁纸标识是
//! 字符串就原样保留（即便指向的壁纸已不存在），由 `list_wallpapers` 的 `current` 负责回退默认
//! 壁纸，这里不改写保存值。

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use spacelume_core::ipc::{Settings, Theme, WallpaperTuning, WindowSettings};
use spacelume_core::wallpapers::DEFAULT_WALLPAPER_ID;

/// 默认主题：深色。
pub const DEFAULT_THEME: Theme = Theme::Dark;
/// 默认窗口宽度（逻辑像素；与 `tauri.conf.json` 的 `width` 一致）。
pub const DEFAULT_WINDOW_WIDTH: u32 = 1500;
/// 默认窗口高度（逻辑像素；与 `tauri.conf.json` 的 `height` 一致）。
pub const DEFAULT_WINDOW_HEIGHT: u32 = 940;
/// 窗口最小宽度（逻辑像素；与 `tauri.conf.json` 的 `minWidth` 一致）。
pub const MIN_WINDOW_WIDTH: u32 = 1100;
/// 窗口最小高度（逻辑像素；与 `tauri.conf.json` 的 `minHeight` 一致）。
pub const MIN_WINDOW_HEIGHT: u32 = 700;
/// 窗口最大宽度（逻辑像素）。设置无法访问真实显示器（纯逻辑），用固定上限挡住离谱数值撑爆窗口。
pub const MAX_WINDOW_WIDTH: u32 = 16384;
/// 窗口最大高度（逻辑像素）。
pub const MAX_WINDOW_HEIGHT: u32 = 16384;

/// 默认窗口尺寸。
pub fn default_window() -> WindowSettings {
    WindowSettings {
        width: DEFAULT_WINDOW_WIDTH,
        height: DEFAULT_WINDOW_HEIGHT,
    }
}

/// 默认界面设置：深色主题、内置「星空之城 4K」、1500×940。
pub fn default_settings() -> Settings {
    Settings {
        theme: DEFAULT_THEME,
        wallpaper: DEFAULT_WALLPAPER_ID.to_owned(),
        wallpaper_tuning: WallpaperTuning::default(),
        window: default_window(),
    }
}

/// 数据目录里的设置文件：`<数据目录>\settings.json`（默认项目根下 `date\settings.json`）。
///
/// 无法确定数据目录时返回 `None`：调用方改用内存里的默认值且不写盘
/// （绝不回退到其它目录，避免违反“只写项目内 `date\` 数据目录”的边界）。
pub fn default_settings_path() -> Option<PathBuf> {
    spacelume_core::store::default_data_directory().map(|dir| dir.join("settings.json"))
}

/// 把单个窗口维度收进 `[min, max]`：`0` 视为无效（不是“略小”）用默认值，其余越界值夹到边界。
fn clamp_dimension(value: u32, min: u32, max: u32, default: u32) -> u32 {
    if value == 0 {
        default
    } else {
        value.clamp(min, max)
    }
}

/// 纠正窗口尺寸：越界值收进 `[MIN, MAX]`，`0` 用该项默认值。
pub fn clamp_window(window: &WindowSettings) -> WindowSettings {
    WindowSettings {
        width: clamp_dimension(
            window.width,
            MIN_WINDOW_WIDTH,
            MAX_WINDOW_WIDTH,
            DEFAULT_WINDOW_WIDTH,
        ),
        height: clamp_dimension(
            window.height,
            MIN_WINDOW_HEIGHT,
            MAX_WINDOW_HEIGHT,
            DEFAULT_WINDOW_HEIGHT,
        ),
    }
}

/// 写入前的规整：主题与壁纸原样保留（`Settings` 的 `theme` 已是枚举，壁纸标识由
/// `list_wallpapers` 的 `current` 兜底）；壁纸五项参数逐字段夹到契约范围、负数回退默认
/// （不合法项记字段名与原因，不写路径）；窗口尺寸按上下限纠正后写盘。
pub fn prepare_for_save(settings: &Settings) -> Settings {
    let wallpaper_tuning = clamp_tuning(&settings.wallpaper_tuning);
    log_tuning_corrections(&settings.wallpaper_tuning, &wallpaper_tuning);
    Settings {
        theme: settings.theme,
        wallpaper: settings.wallpaper.clone(),
        wallpaper_tuning,
        window: clamp_window(&settings.window),
    }
}

/// 壁纸参数的夹取规则（与读取容错一致）：负数回退该项默认值，其余夹到 `[min, max]`。
fn clamp_tuning_value(value: i32, default: i32, min: i32, max: i32) -> i32 {
    if value < 0 {
        default
    } else {
        value.clamp(min, max)
    }
}

/// 把壁纸五项参数逐字段规整到契约范围（docs/scope.md §4.14）。
pub fn clamp_tuning(tuning: &WallpaperTuning) -> WallpaperTuning {
    let defaults = WallpaperTuning::default();
    WallpaperTuning {
        background_blur: clamp_tuning_value(
            tuning.background_blur,
            defaults.background_blur,
            0,
            24,
        ),
        frost: clamp_tuning_value(tuning.frost, defaults.frost, 0, 100),
        glass_transparency: clamp_tuning_value(
            tuning.glass_transparency,
            defaults.glass_transparency,
            0,
            100,
        ),
        saturation: clamp_tuning_value(tuning.saturation, defaults.saturation, 50, 150),
        edge_highlight: clamp_tuning_value(tuning.edge_highlight, defaults.edge_highlight, 0, 100),
    }
}

/// 保存前规整发生改动时记 warn：只写字段标识与原因（clamped / invalid），不写路径。
fn log_tuning_corrections(original: &WallpaperTuning, bounded: &WallpaperTuning) {
    let fields = [
        (
            "wallpaper_tuning.background_blur",
            original.background_blur,
            bounded.background_blur,
        ),
        ("wallpaper_tuning.frost", original.frost, bounded.frost),
        (
            "wallpaper_tuning.glass_transparency",
            original.glass_transparency,
            bounded.glass_transparency,
        ),
        (
            "wallpaper_tuning.saturation",
            original.saturation,
            bounded.saturation,
        ),
        (
            "wallpaper_tuning.edge_highlight",
            original.edge_highlight,
            bounded.edge_highlight,
        ),
    ];
    for (field, before, after) in fields {
        if before != after {
            let reason = if before < 0 { "invalid" } else { "clamped" };
            tracing::warn!(field, reason, "壁纸参数不合法，已按契约范围纠正");
        }
    }
}

/// 读取设置。文件不存在 → 默认值（首次启动的正常路径，不记日志）；其余任何问题都回退/纠正，
/// 只记 warn 日志（文件名 + 原因，不含完整路径）。
pub fn load(path: &Path) -> Settings {
    let file = file_label(path);
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return default_settings(),
        Err(error) => {
            tracing::warn!(file = %file, error = %error, "读取设置文件失败，使用默认设置");
            return default_settings();
        }
    };
    let value: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(error) => {
            tracing::warn!(file = %file, error = %error, "设置文件不是合法 JSON，使用默认设置");
            return default_settings();
        }
    };
    let (settings, issues) = sanitize(&value);
    for issue in &issues {
        tracing::warn!(file = %file, reason = %issue, "设置项不合法，已按规则纠正");
    }
    settings
}

/// 日志里只允许出现文件名，不出现完整路径。
fn file_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "settings.json".to_owned())
}

/// 把任意 JSON 值纠正成合法设置；返回 `(纠正后的设置, 需要记日志的原因列表)`。
///
/// 规则：
/// - 顶层不是对象 → 全部默认（原因 `root:not-object`）；
/// - `theme` 缺失或不是 `"dark"`/`"light"` → `dark`（非法主题一律回退深色）；
/// - `wallpaper` 缺失或不是字符串 → 默认壁纸；是字符串就**原样保留**（即使指向的壁纸不存在，
///   由 `list_wallpapers` 的 `current` 负责回退，这里不改写，避免把旧标识悄悄抹掉）；
/// - `wallpaper_tuning` 缺失或不是对象 → 五项全用默认值；对象内每个字段单独判定：
///   缺失/非整数/负数 → 该项默认值；非负整数越界 → 夹到上/下限（原因记 `clamped`）；
/// - `window` 缺失或不是对象 → 默认尺寸；`width`/`height` 必须是正整数：缺失/非整数/`0`/负数 →
///   用该项默认值，正整数但低于下限/高于上限 → 夹到 `[MIN, MAX]`；对象内其它字段忽略。
pub fn sanitize(value: &Value) -> (Settings, Vec<String>) {
    let defaults = default_settings();
    let Some(object) = value.as_object() else {
        return (defaults, vec!["root:not-object".to_owned()]);
    };
    let mut issues: Vec<String> = Vec::new();

    let theme = match object.get("theme") {
        None => {
            issues.push("theme:missing".to_owned());
            DEFAULT_THEME
        }
        Some(raw) => match raw.as_str() {
            Some("dark") => Theme::Dark,
            Some("light") => Theme::Light,
            _ => {
                issues.push("theme:invalid".to_owned());
                Theme::Dark
            }
        },
    };

    let wallpaper = match object.get("wallpaper") {
        None => {
            issues.push("wallpaper:missing".to_owned());
            defaults.wallpaper.clone()
        }
        Some(Value::String(text)) => text.clone(),
        Some(_) => {
            issues.push("wallpaper:invalid".to_owned());
            defaults.wallpaper.clone()
        }
    };

    let tuning_defaults = WallpaperTuning::default();
    let wallpaper_tuning = match object.get("wallpaper_tuning") {
        None => {
            issues.push("wallpaper_tuning:missing".to_owned());
            tuning_defaults
        }
        Some(Value::Object(tuning_object)) => WallpaperTuning {
            background_blur: read_tuning_field(
                tuning_object.get("background_blur"),
                "wallpaper_tuning.background_blur",
                tuning_defaults.background_blur,
                0,
                24,
                &mut issues,
            ),
            frost: read_tuning_field(
                tuning_object.get("frost"),
                "wallpaper_tuning.frost",
                tuning_defaults.frost,
                0,
                100,
                &mut issues,
            ),
            glass_transparency: read_tuning_field(
                tuning_object.get("glass_transparency"),
                "wallpaper_tuning.glass_transparency",
                tuning_defaults.glass_transparency,
                0,
                100,
                &mut issues,
            ),
            saturation: read_tuning_field(
                tuning_object.get("saturation"),
                "wallpaper_tuning.saturation",
                tuning_defaults.saturation,
                50,
                150,
                &mut issues,
            ),
            edge_highlight: read_tuning_field(
                tuning_object.get("edge_highlight"),
                "wallpaper_tuning.edge_highlight",
                tuning_defaults.edge_highlight,
                0,
                100,
                &mut issues,
            ),
        },
        Some(_) => {
            issues.push("wallpaper_tuning:invalid".to_owned());
            tuning_defaults
        }
    };

    let window = match object.get("window") {
        None => {
            issues.push("window:missing".to_owned());
            default_window()
        }
        Some(Value::Object(window_object)) => {
            let width = read_dimension(
                window_object.get("width"),
                "window.width",
                DEFAULT_WINDOW_WIDTH,
                MIN_WINDOW_WIDTH,
                MAX_WINDOW_WIDTH,
                &mut issues,
            );
            let height = read_dimension(
                window_object.get("height"),
                "window.height",
                DEFAULT_WINDOW_HEIGHT,
                MIN_WINDOW_HEIGHT,
                MAX_WINDOW_HEIGHT,
                &mut issues,
            );
            WindowSettings { width, height }
        }
        Some(_) => {
            issues.push("window:invalid".to_owned());
            default_window()
        }
    };

    (
        Settings {
            theme,
            wallpaper,
            wallpaper_tuning,
            window,
        },
        issues,
    )
}

/// 解析单个壁纸参数：缺失/非整数（含小数、字符串、布尔、null）/负数 → 默认值；
/// 非负整数越界 → 夹到 `[min, max]` 并记 `clamped`。
fn read_tuning_field(
    raw: Option<&Value>,
    field: &str,
    default: i32,
    min: i32,
    max: i32,
    issues: &mut Vec<String>,
) -> i32 {
    let Some(raw) = raw else {
        issues.push(format!("{field}:missing"));
        return default;
    };
    match raw.as_u64() {
        Some(number) => {
            let bounded = number.clamp(min as u64, max as u64);
            if bounded != number {
                issues.push(format!("{field}:clamped"));
            }
            bounded as i32
        }
        None => {
            issues.push(format!("{field}:invalid"));
            default
        }
    }
}

/// 解析一个窗口维度：缺失/非整数/0/负数 → 默认值；正整数越界 → 夹到 `[min, max]`。
fn read_dimension(
    raw: Option<&Value>,
    field: &str,
    default: u32,
    min: u32,
    max: u32,
    issues: &mut Vec<String>,
) -> u32 {
    let Some(raw) = raw else {
        issues.push(format!("{field}:missing"));
        return default;
    };
    match raw.as_u64() {
        Some(number) if number > 0 => {
            let bounded = number.clamp(u64::from(min), u64::from(max)) as u32;
            if u64::from(bounded) != number {
                issues.push(format!("{field}:clamped"));
            }
            bounded
        }
        _ => {
            issues.push(format!("{field}:invalid"));
            default
        }
    }
}

/// 原子写入设置：先写同目录临时文件，再 `rename` 覆盖目标；任一步失败都会清理临时文件。
///
/// 返回 `io::Error`（错误消息不含完整路径），由命令层转成中文提示。
/// 目标父目录不存在时自动创建（项目内 `date\` 数据目录是唯一允许写的位置）。
pub fn save(path: &Path, settings: &Settings) -> io::Result<()> {
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "设置文件路径没有文件名"))?;
    let dir = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    fs::create_dir_all(dir)?;

    let mut bytes = serde_json::to_vec_pretty(settings).map_err(io::Error::other)?;
    bytes.push(b'\n');

    let temp_path = dir.join(temp_file_name(file_name));
    if let Err(error) = fs::write(&temp_path, &bytes) {
        discard_temp_file(&temp_path);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        discard_temp_file(&temp_path);
        return Err(error);
    }
    Ok(())
}

/// 清理失败路径上自己创建的设置临时文件；清理本身失败只记日志（只写文件名与原因，
/// 不写完整路径），不覆盖要返回的原始错误。
fn discard_temp_file(temp_path: &Path) {
    if let Err(error) = fs::remove_file(temp_path) {
        let file = temp_path.file_name().map_or_else(
            || "settings.json.tmp".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        tracing::warn!(file = %file, error = %error, "清理设置临时文件失败");
    }
}

/// 同目录临时文件名：`.<原名>.<pid>.<nanos>.<seq>.tmp`，进程内并发/多进程同时写也不冲突。
fn temp_file_name(file_name: &OsStr) -> OsString {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let mut name = OsString::from(".");
    name.push(file_name);
    name.push(format!(".{}.{nanos}.{seq}.tmp", std::process::id()));
    name
}

/// 应用内共享的设置状态：设置文件路径 + 启动时读一次的内存缓存。
///
/// 不依赖 Tauri 类型（便于单测）；由 `main.rs` 在 `setup` 里 `app.manage(...)` 注册。
/// 字段私有，所有读取都经 [`SettingsState::snapshot`] 拿到克隆，写入走 [`SettingsState::replace`]。
pub struct SettingsState {
    path: Option<PathBuf>,
    current: Mutex<Settings>,
}

impl SettingsState {
    /// `path` 为 `Some` 时同步读一次设置文件（容错，见 [`load`]）；`None` 时用默认值且不可持久化。
    pub fn load(path: Option<PathBuf>) -> Self {
        let current = path.as_deref().map(load).unwrap_or_else(default_settings);
        Self {
            path,
            current: Mutex::new(current),
        }
    }

    /// 设置文件路径（`None` 表示无法确定应用数据目录）。
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// 当前持久化设置的快照。
    pub fn snapshot(&self) -> Settings {
        lock_current(self).clone()
    }

    /// 用新设置替换内存缓存，返回替换前的设置。
    pub fn replace(&self, next: Settings) -> Settings {
        let mut current = lock_current(self);
        std::mem::replace(&mut current, next)
    }
}

fn lock_current(state: &SettingsState) -> MutexGuard<'_, Settings> {
    // 持锁期间 panic 导致锁中毒时恢复内部值继续用，避免设置功能永久失效。
    state
        .current
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests;
