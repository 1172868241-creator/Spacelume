//! 壁纸目录扫描 / 导入。
//!
//! 规则见 `docs/design.md` §2.7 与 `docs/architecture.md` §7：
//! - 三层来源：内置 4 张 + 纯色 / 用户目录 `<数据目录>\wallpapers\`（默认项目根下 `date\wallpapers\`）/ 从本地选图复制进来；
//! - 支持 `jpg` `jpeg` `png` `webp` `bmp` `gif`（大小写不敏感），**v1 不启用 AVIF**；
//! - 校验只读图头（[`image::image_dimensions`]），不做全图解码；
//! - 导入命名 `SHA-256(内容) 前 16 位 hex + 小写扩展名`，同图去重；流式 hash；
//! - 当前壁纸标识在列表里找不到 → 静默回退 `builtin:star-city.jpg`；
//! - `list_wallpapers` 每次调用现扫用户目录（不监听文件事件），内置在前、用户文件按文件名排序、`solid` 垫底；
//! - 跳过损坏/不支持的图片并 `tracing::warn!`，日志不带路径/文件名。

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{Result, SpacelumeError};

/// 默认内置壁纸标识（「星空之城 4K」）。
pub const DEFAULT_WALLPAPER_ID: &str = "builtin:star-city.jpg";
/// 纯色背景标识。
pub const SOLID_WALLPAPER_ID: &str = "solid";
/// 用户主动选图被拒时的提示文案（`design.md` §2.7）。
pub const UNSUPPORTED_FORMAT_MESSAGE: &str = "不支持该格式（支持 JPG/PNG/WebP/BMP/GIF）";
/// v1 支持的壁纸扩展名（小写；大小写不敏感匹配）。
pub const SUPPORTED_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "gif"];

/// 内置壁纸元数据（顺序即列表顺序；`position` 供前端设置 `--wall-pos`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinWallpaper {
    /// 文件名（位于 `frontend/public/wallpapers/`）。
    pub file: &'static str,
    /// 展示名称。
    pub name: &'static str,
    /// CSS `background-position`。
    pub position: &'static str,
}

/// 内置 4 张壁纸（与 `design.md` §2.7 一致）。图片文件不入库，由本机自备。
pub const BUILTIN_WALLPAPERS: [BuiltinWallpaper; 4] = [
    BuiltinWallpaper {
        file: "star-city.jpg",
        name: "星空之城 4K",
        position: "50% 42%",
    },
    BuiltinWallpaper {
        file: "sunset-cityscape.jpg",
        name: "Sunset Cityscape",
        position: "32% 50%",
    },
    BuiltinWallpaper {
        file: "your-name.jpg",
        name: "你的名字",
        position: "50% 35%",
    },
    BuiltinWallpaper {
        file: "walk-in-rain.jpg",
        name: "Walk in the rain",
        position: "50% 55%",
    },
];

/// 壁纸来源类型（序列化为 `"builtin"` / `"user"` / `"solid"`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
#[serde(rename_all = "snake_case")]
pub enum WallpaperKind {
    /// 内置图片。
    Builtin,
    /// 用户壁纸目录里的图片。
    User,
    /// 纯色背景。
    Solid,
}

/// 壁纸列表项（对应 `architecture.md` §7 `list_wallpapers` 的 `items[]`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct WallpaperItem {
    /// 标识：`builtin:<文件名>` / `user:<文件名>` / `solid`。
    pub id: String,
    /// 展示名称（用户图取文件名去扩展名）。
    pub name: String,
    /// 来源类型。
    pub kind: WallpaperKind,
    /// 内置图的静态资源 URL（`/wallpapers/<file>`）；用户图与纯色为空。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// 用户图的绝对路径；内置图与纯色为空。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// `list_wallpapers` 返回（`items` + 已回退的有效 `current`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct WallpaperList {
    /// 内置在前、用户文件按文件名排序、纯色垫底。
    pub items: Vec<WallpaperItem>,
    /// 当前生效的壁纸标识（找不到时已回退 `builtin:star-city.jpg`）。
    pub current: String,
}

/// `import_wallpaper` 返回（`architecture.md` §7）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct ImportedWallpaper {
    /// `user:<hash16>.<ext>`。
    pub id: String,
    /// 展示名称（即 `<hash16>`）。
    pub name: String,
    /// 复制后的绝对路径。
    pub path: String,
}

/// 用户壁纸目录：`<数据目录>\wallpapers`（默认项目根下 `date\wallpapers`）。
pub fn user_wallpaper_dir() -> Result<PathBuf> {
    let data_dir = crate::store::default_data_directory().ok_or_else(|| {
        SpacelumeError::Unsupported("无法确定应用数据目录，不能访问用户壁纸目录".to_owned())
    })?;
    Ok(data_dir.join("wallpapers"))
}

/// 扫描默认用户壁纸目录并合并内置列表；`preferred` 是设置里存的壁纸标识。
///
/// 目录不存在时自动创建。当前标识找不到（含 `None`/空串）时回退 [`DEFAULT_WALLPAPER_ID`]。
pub fn list_wallpapers(preferred: Option<&str>) -> Result<WallpaperList> {
    let dir = user_wallpaper_dir()?;
    list_wallpapers_in(&dir, preferred)
}

/// 同 [`list_wallpapers`]，但显式指定用户壁纸目录（测试/未来自定义数据目录用）。
pub fn list_wallpapers_in(user_dir: &Path, preferred: Option<&str>) -> Result<WallpaperList> {
    let user_dir = absolute_path(user_dir)?;
    std::fs::create_dir_all(&user_dir)?;

    // (排序键, 条目)：排序键 = 文件名的小写形式，再以原名打破平局。
    let mut users: Vec<(String, String, WallpaperItem)> = Vec::new();
    for entry in std::fs::read_dir(&user_dir)? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                tracing::warn!(kind = "wallpaper-read-entry", "跳过无法读取的壁纸目录项");
                continue;
            }
        };
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => {
                tracing::warn!(kind = "wallpaper-file-type", "跳过无法识别类型的壁纸目录项");
                continue;
            }
        };
        // 只收目录第一层的普通文件；子目录与符号链接/联接跳过。
        if !file_type.is_file() {
            continue;
        }
        let path = entry.path();
        let file_name = entry.file_name();
        let Some(file_name_text) = file_name.to_str() else {
            tracing::warn!(
                kind = "wallpaper-non-unicode-name",
                "跳过非 UTF-8 文件名的壁纸文件"
            );
            continue;
        };
        if supported_extension(&path).is_none() {
            tracing::warn!(
                kind = "wallpaper-unsupported-extension",
                "跳过不支持格式的壁纸文件"
            );
            continue;
        }
        if !has_valid_image_header(&path) {
            tracing::warn!(
                kind = "wallpaper-invalid-header",
                "跳过损坏或无法识别图头的壁纸文件"
            );
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(file_name_text)
            .to_owned();
        let item = WallpaperItem {
            id: format!("user:{file_name_text}"),
            name,
            kind: WallpaperKind::User,
            url: None,
            path: Some(path.to_string_lossy().into_owned()),
        };
        users.push((
            file_name_text.to_lowercase(),
            file_name_text.to_owned(),
            item,
        ));
    }
    users.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));

    let mut items = builtin_items();
    items.extend(users.into_iter().map(|(_, _, item)| item));
    items.push(solid_item());

    let current = preferred
        .filter(|id| !id.is_empty() && items.iter().any(|item| item.id.as_str() == *id))
        .unwrap_or(DEFAULT_WALLPAPER_ID)
        .to_owned();

    Ok(WallpaperList { items, current })
}

/// 导入本地图片到默认用户壁纸目录（见 [`import_wallpaper_into`]）。
pub fn import_wallpaper(source_path: &Path) -> Result<ImportedWallpaper> {
    let dir = user_wallpaper_dir()?;
    import_wallpaper_into(source_path, &dir)
}

/// 校验并导入一张本地图片到 `user_dir`：
/// 1. 扩展名必须是 [`SUPPORTED_EXTENSIONS`] 之一（大小写不敏感），否则返回
///    [`UNSUPPORTED_FORMAT_MESSAGE`]；
/// 2. 必须是普通文件，且 [`image::image_dimensions`] 能读出正尺寸（只读图头、不全图解码）；
/// 3. 流式计算 `SHA-256`，目标文件名 = 前 16 位小写 hex + `.` + 小写扩展名；
/// 4. 目标已存在 → 直接返回该项（同图去重，不重复复制）；否则 `std::fs::copy` 复制。
pub fn import_wallpaper_into(source_path: &Path, user_dir: &Path) -> Result<ImportedWallpaper> {
    let extension = supported_extension(source_path)
        .ok_or_else(|| SpacelumeError::InvalidData(UNSUPPORTED_FORMAT_MESSAGE.to_owned()))?;

    let metadata = std::fs::metadata(source_path)?;
    if !metadata.is_file() {
        return Err(SpacelumeError::InvalidData("所选路径不是文件".to_owned()));
    }
    if !has_valid_image_header(source_path) {
        return Err(SpacelumeError::InvalidData(
            "图片文件已损坏或无法识别".to_owned(),
        ));
    }

    let hash_hex = sha256_prefix_hex(source_path)?;
    let file_name = format!("{hash_hex}.{extension}");
    let dir = absolute_path(user_dir)?;
    std::fs::create_dir_all(&dir)?;
    let destination = dir.join(&file_name);

    if !destination.is_file() {
        // 先复制到同目录临时文件再改名，避免扫描看到写了一半的图片；
        // 失败时清理临时文件（它只可能是本次新建的 .part，不会覆盖已有壁纸）。
        let part = dir.join(format!("{file_name}.part"));
        if let Err(error) = std::fs::copy(source_path, &part) {
            let _ = std::fs::remove_file(&part);
            return Err(error.into());
        }
        if let Err(error) = std::fs::rename(&part, &destination) {
            let _ = std::fs::remove_file(&part);
            return Err(error.into());
        }
    }

    Ok(ImportedWallpaper {
        id: format!("user:{file_name}"),
        name: hash_hex,
        path: destination.to_string_lossy().into_owned(),
    })
}

/// 是否为受支持的壁纸扩展名（大小写不敏感）。
pub fn is_supported_extension(extension: &str) -> bool {
    let lower = extension.to_ascii_lowercase();
    SUPPORTED_EXTENSIONS.contains(&lower.as_str())
}

/// 取路径的小写扩展名；不在支持列表内（或无扩展名/非 UTF-8）返回 `None`。
fn supported_extension(path: &Path) -> Option<String> {
    let raw = path.extension()?.to_str()?;
    let lower = raw.to_ascii_lowercase();
    is_supported_extension(&lower).then_some(lower)
}

/// 只读图头校验：`image::image_dimensions` 能读出正宽高即可（不解码像素）。
fn has_valid_image_header(path: &Path) -> bool {
    matches!(image::image_dimensions(path), Ok((width, height)) if width > 0 && height > 0)
}

/// `SHA-256(文件内容)` 的前 16 位小写十六进制字符（8 字节）。
fn sha256_prefix_hex(path: &Path) -> Result<String> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(16);
    for byte in &digest[..8] {
        hex.push(HEX[usize::from(byte >> 4)] as char);
        hex.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    Ok(hex)
}

fn builtin_items() -> Vec<WallpaperItem> {
    BUILTIN_WALLPAPERS
        .iter()
        .map(|wallpaper| WallpaperItem {
            id: format!("builtin:{}", wallpaper.file),
            name: wallpaper.name.to_owned(),
            kind: WallpaperKind::Builtin,
            url: Some(format!("/wallpapers/{}", wallpaper.file)),
            path: None,
        })
        .collect()
}

fn solid_item() -> WallpaperItem {
    WallpaperItem {
        id: SOLID_WALLPAPER_ID.to_owned(),
        name: "纯色背景".to_owned(),
        kind: WallpaperKind::Solid,
        url: None,
        path: None,
    }
}

/// 返回绝对路径（不做 canonicalize，避免 Windows 的 `\\?\` 前缀影响 asset protocol）。
fn absolute_path(path: &Path) -> Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

#[cfg(test)]
mod tests;
