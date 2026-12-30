//! 纯缓存文件夹检测（`list_cache_folders` 底层）：只读索引快照，不访问/不删除用户文件。
//!
//! 规则口径（`docs/scope.md` §4.5.1 缓存文件夹检测）：
//! - 只在在线卷当前 `head` 代的目录（`entry.folder=1 AND skip IS NULL`）里找；
//! - 目录大小/文件数取 `roll` 按目录汇总（`sum(bytes)` / `sum(files)`）；仅保留
//!   `bytes >= 20 MiB` 的目录；
//! - **临时目录**：目录名是 `Temp`（或 `Temp1`/`Temp_xxx` 等 `temp` 后接非 ASCII
//!   字母的写法、`Temporary`），或按分隔符切出的完整 token 为 `temp`/`temporary`；
//!   **不按子串**匹配，所以 `Templates`、`attempt` 等不会被误判；
//! - **缓存目录**：目录名含中文 `缓存`，整名为 `cache`/`caches`，以 `cache`/`caches`
//!   结尾（如 `ml_cache`、`htmlcache`、`GPUCache`），按分隔符切出的 token 为
//!   `cache`/`caches`（如 `Cache_Data`），或显式已知名（`CacheStorage`、`CachedData`）；
//! - **明确排除**：`ProgramData\Package Cache` 与 `AppData\Local\Package Cache` 是安装器/
//!   修复缓存；任一盘根下第一级目录为 `Windows` 的路径（`Windows\Temp`、`WinSxS\Temp`、
//!   `assembly\temp` 等系统目录）；祖先目录段为 `maps` 的游戏地图/关卡目录（如
//!   `...\csgo\maps\prefabs\de_cache`）；`AppData\Local\Microsoft\Windows\WebCache`
//!   系统共享缓存数据库；
//! - **最外层去重**：若某个命中目录的祖先也命中（如 `Temp\sscache`、`Cache\Cache_Data`），
//!   只保留最外层祖先目录，子目录大小已包含在祖先的汇总里；
//! - **分类标签**：`临时目录` / `浏览器 / WebView 缓存` / `包管理器 / 构建缓存` /
//!   `应用 / 项目缓存`，用于提示清理影响；最终删除仍由用户在文件管理器手动决定。

use rusqlite::Connection;

use crate::error::Result;
use crate::model::ci::{CiMap, ci_cmp, ci_eq};
use crate::model::paths;
use crate::query::CacheFolder;
use crate::store::ReadStore;

/// 仅列出至少 20 MiB 的缓存文件夹（与清理名单 C2 的大小门槛一致）。
pub(super) const CACHE_FOLDER_MIN_BYTES: u64 = 20 * 1024 * 1024;

const KIND_TEMP: &str = "临时目录";
const KIND_BROWSER: &str = "浏览器 / WebView 缓存";
const KIND_PACKAGE: &str = "包管理器 / 构建缓存";
const KIND_APP: &str = "应用 / 项目缓存";

const NOTE_TEMP: &str = "目录名命中临时目录（Temp）；删除后由程序按需重建，请先关闭占用它的程序";
const NOTE_BROWSER: &str = "目录名/位置命中浏览器或 WebView 缓存；删除后对应应用会按需重建";
const NOTE_PACKAGE: &str = "目录名/位置命中包管理器或构建缓存；删除后需要重新下载或构建依赖";
const NOTE_APP: &str =
    "目录名命中缓存目录；仅按名称与位置判断，删除前请确认该目录不含需要保留的数据";

/// 显式允许的缓存名：名字不是以 cache 结尾或含分隔符 token 的已知目录。
const CACHE_NAME_ALLOWLIST: [&str; 6] = [
    "cachestorage",
    "cacheddata",
    "cache_data",
    "component_crx_cache",
    "extensions_crx_cache",
    "inetcache",
];

/// 包管理器/构建缓存目录的整名（大小写不敏感）。
const PACKAGE_CACHE_NAMES: [&str; 15] = [
    "npm-cache",
    "npm_cache",
    "npmcache",
    "pnpm-cache",
    "pnpm_cache",
    "pnpmcache",
    "pip-cache",
    "pip_cache",
    "pipcache",
    "_cacache",
    "go-cache",
    "sccache-cache",
    "sccache",
    "ccache",
    "modcache",
];

/// 祖先目录段命中这些名字时，子级 `Cache` 归为包管理器/构建缓存。
const PACKAGE_CACHE_ANCESTORS: [&str; 15] = [
    "pip",
    "uv",
    "node-gyp",
    "go",
    "npm-cache",
    "pnpm-cache",
    "sccache",
    "sccache-cache",
    ".gradle",
    "gradle",
    ".m2",
    ".npm",
    ".pnpm-store",
    "pnpm-store",
    "cargo",
];

/// 名字本身就是高置信浏览器/WebView 缓存的目录。
const BROWSER_CACHE_NAMES: [&str; 15] = [
    "code cache",
    "gpucache",
    "shadercache",
    "grshadercache",
    "dawncache",
    "dawngraphitecache",
    "dawnwebgpucache",
    "cachestorage",
    "cacheddata",
    "htmlcache",
    "cef_cache",
    "uicache",
    "appcache",
    "component_crx_cache",
    "extensions_crx_cache",
];

/// 祖先目录段含这些词时，通用 `Cache` 归为浏览器/WebView 缓存。
const BROWSER_CACHE_ANCESTORS: [&str; 12] = [
    "user data",
    "service worker",
    "webview",
    "cef",
    "chrome",
    "chromium",
    "firefox",
    "mozilla",
    "opera",
    "brave",
    "vivaldi",
    "webkit",
];

/// 允许的打包/安装器缓存名（在 `ProgramData` 下时显式排除）。
const PACKAGE_INSTALLER_CACHE_NAME: &str = "Package Cache";

#[derive(Debug, Clone, PartialEq, Eq)]
struct FolderRow {
    path: String,
    bytes: u64,
    files: u64,
}

/// SQL 读取在线卷当前 head 中目录名可能命中缓存规则的目录汇总（大小/文件数）。
fn load_folder_rows(conn: &Connection, online_volumes: &[String]) -> Result<Vec<FolderRow>> {
    if online_volumes.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = (0..online_volumes.len())
        .map(|offset| format!("?{}", offset + 1))
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT e.dir, sum(coalesce(r.bytes, 0)), sum(coalesce(r.files, 0)) \
FROM entry e \
JOIN head h ON h.g = e.g AND h.vol COLLATE NOCASE IN ({placeholders}) \
JOIN roll r ON r.g = e.g AND r.n = e.n \
WHERE e.folder = 1 AND e.skip IS NULL AND e.dir IS NOT NULL \
  AND (lower(e.name) LIKE '%cache%' OR lower(e.name) LIKE '%temp%' \
       OR e.name LIKE '%缓存%' \
       OR lower(e.name) IN ('pnpm-store', '.pnpm-store')) \
GROUP BY e.g, e.n"
    );
    let params: Vec<rusqlite::types::Value> = online_volumes
        .iter()
        .map(|volume| rusqlite::types::Value::Text(volume.clone()))
        .collect();
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(rusqlite::params_from_iter(params.iter()))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let Some(path) = row.get::<_, Option<String>>(0)? else {
            continue;
        };
        let bytes = row.get::<_, i64>(1)?;
        let files = row.get::<_, i64>(2)?;
        let Ok(bytes) = u64::try_from(bytes) else {
            continue;
        };
        let Ok(files) = u64::try_from(files) else {
            continue;
        };
        out.push(FolderRow { path, bytes, files });
    }
    Ok(out)
}

/// 目录名是否为临时目录：单词边界匹配，避免 `Templates`/`attempt` 误报。
fn is_temp_folder_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower == "temp" || lower == "temporary" {
        return true;
    }
    if let Some(rest) = lower.strip_prefix("temp")
        && !rest.is_empty()
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|token| token == "temp")
}

/// 目录名是否命中缓存命名词汇（不含 temp；temp 单独判定）。
fn is_cache_folder_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.contains("缓存") {
        return true;
    }
    if lower == "cache" || lower == "caches" {
        return true;
    }
    if lower.ends_with("cache") || lower.ends_with("caches") {
        return true;
    }
    if CACHE_NAME_ALLOWLIST.contains(&lower.as_str()) {
        return true;
    }
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|token| token == "cache" || token == "caches")
}

/// 明确排除的目录：安装器修复缓存、系统目录、游戏地图目录与系统 WebCache 数据库。
fn is_excluded_cache_folder(name: &str, ancestor_dirs: &[&str]) -> bool {
    if ci_eq(name, PACKAGE_INSTALLER_CACHE_NAME) {
        let parent_is_programdata = ancestor_dirs
            .last()
            .is_some_and(|parent| ci_eq(parent, "ProgramData"));
        let parent_is_appdata_local = ancestor_dirs.len() >= 2
            && ancestor_dirs
                .last()
                .is_some_and(|parent| ci_eq(parent, "Local"))
            && ci_eq(ancestor_dirs[ancestor_dirs.len() - 2], "AppData");
        if parent_is_programdata || parent_is_appdata_local {
            return true;
        }
    }
    // 盘根下第一级目录为 Windows 的路径属于系统目录，不作为“纯缓存”推荐手动删除。
    if ancestor_dirs
        .first()
        .is_some_and(|first| ci_eq(first, "Windows"))
    {
        return true;
    }
    // 地图/关卡目录中的 cache 命名（如 csgo\maps\prefabs\de_cache）是游戏资源，不是缓存。
    if ancestor_dirs.iter().any(|dir| ci_eq(dir, "maps")) {
        return true;
    }
    // System32/WebCache 式的系统共享缓存数据库（AppData\Local\Microsoft\Windows\WebCache）。
    if ci_eq(name, "WebCache")
        && ancestor_dirs.len() >= 2
        && ci_eq(ancestor_dirs[ancestor_dirs.len() - 2], "Microsoft")
        && ci_eq(ancestor_dirs[ancestor_dirs.len() - 1], "Windows")
    {
        return true;
    }
    false
}

/// 包管理器/构建缓存判定。
fn is_package_cache_folder(name: &str, ancestor_dirs: &[&str]) -> bool {
    let lower = name.to_ascii_lowercase();
    if PACKAGE_CACHE_NAMES.contains(&lower.as_str()) {
        return true;
    }
    ancestor_dirs.iter().any(|dir| {
        let lower = dir.to_ascii_lowercase();
        PACKAGE_CACHE_ANCESTORS.contains(&lower.as_str())
            || lower.starts_with(".pnpm-store")
            || lower.starts_with("pnpm-store")
    })
}

/// 浏览器/WebView 缓存判定。
fn is_browser_cache_folder(name: &str, ancestor_dirs: &[&str]) -> bool {
    let lower = name.to_ascii_lowercase();
    if BROWSER_CACHE_NAMES.contains(&lower.as_str()) {
        return true;
    }
    if lower.contains("webview") || lower.contains("webkit") || lower.contains("cef") {
        return true;
    }
    ancestor_dirs.iter().any(|dir| {
        let lower = dir.to_ascii_lowercase();
        BROWSER_CACHE_ANCESTORS
            .iter()
            .any(|keyword| lower.contains(keyword))
    })
}

/// 纯函数规则层：目录路径命中缓存文件夹规则时返回 `(类型, 说明)`。
fn classify_cache_folder(path: &str) -> Option<(&'static str, &'static str)> {
    let name = paths::file_name(path);
    if name.is_empty() {
        return None;
    }
    let parts = super::split_path(path);
    if is_excluded_cache_folder(name, &parts.dirs) {
        return None;
    }
    if is_temp_folder_name(name) {
        return Some((KIND_TEMP, NOTE_TEMP));
    }
    if !is_cache_folder_name(name) {
        return None;
    }
    if is_package_cache_folder(name, &parts.dirs) {
        return Some((KIND_PACKAGE, NOTE_PACKAGE));
    }
    if is_browser_cache_folder(name, &parts.dirs) {
        return Some((KIND_BROWSER, NOTE_BROWSER));
    }
    Some((KIND_APP, NOTE_APP))
}

fn is_ancestor_of_kept(path: &str, kept: &CiMap<()>) -> bool {
    let mut current = paths::directory_name(path).map(str::to_owned);
    while let Some(parent) = current {
        if kept.contains_key(&parent) {
            return true;
        }
        current = paths::directory_name(&parent).map(str::to_owned);
    }
    false
}

/// 纯函数选择层：过滤大小阈值、规范化/去重、按最外层去重并排序。
fn select_cache_folders(rows: &[FolderRow]) -> Vec<CacheFolder> {
    let mut seen: CiMap<()> = CiMap::new();
    let mut candidates: Vec<CacheFolder> = Vec::new();
    for row in rows {
        if row.bytes < CACHE_FOLDER_MIN_BYTES {
            continue;
        }
        let path = paths::normalize(&row.path);
        if path.is_empty() || seen.insert(&path, ()).is_some() {
            continue;
        }
        let Some((kind, note)) = classify_cache_folder(&path) else {
            continue;
        };
        candidates.push(CacheFolder {
            path,
            bytes: row.bytes,
            files: row.files,
            kind: kind.to_owned(),
            note: note.to_owned(),
        });
    }
    // 先按层级浅到深处理，确保祖先先入 kept、后代被折叠。
    candidates.sort_by(|a, b| {
        a.path
            .matches('\\')
            .count()
            .cmp(&b.path.matches('\\').count())
            .then_with(|| ci_cmp(&a.path, &b.path))
            .then_with(|| a.path.cmp(&b.path))
    });
    let mut kept: CiMap<()> = CiMap::new();
    let mut topmost: Vec<CacheFolder> = Vec::new();
    for folder in candidates {
        if is_ancestor_of_kept(&folder.path, &kept) {
            continue;
        }
        kept.insert(&folder.path, ());
        topmost.push(folder);
    }
    topmost.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| ci_cmp(&a.path, &b.path))
            .then_with(|| a.path.cmp(&b.path))
    });
    topmost
}

/// 纯缓存文件夹列表（`list_cache_folders` 底层）：只读 DB 快照，不读取/修改用户文件。
pub fn list_cache_folders(store: &ReadStore) -> Result<Vec<CacheFolder>> {
    let snapshot = store.read_snapshot()?;
    let online_volumes: Vec<String> = snapshot
        .volumes
        .iter()
        .filter(|volume| volume.online)
        .map(|volume| volume.id.clone())
        .collect();
    let rows = store.with_conn(|conn| load_folder_rows(conn, &online_volumes))?;
    Ok(select_cache_folders(&rows))
}

#[cfg(test)]
mod tests;
