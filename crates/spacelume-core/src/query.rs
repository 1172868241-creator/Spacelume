//! 查询门面 DTO 契约（UI / Tauri / MCP / CLI 共用，返回 serde 类型）。
//!
//! 字段名与 `docs/architecture.md` §6/§7 的 JSON 字段一一对应，数值一律整数 `bytes`。
//! **这里是前后端契约的唯一真源**：测试构建（`cfg(test)`）下这些类型派生 `ts_rs::TS`，
//! 运行 `cargo test -p spacelume-core`（或 `pnpm gen:contract`）会自动生成
//! `frontend/src/lib/bindings/*.ts`；前端 `lib/data.ts` 直接引用生成物，不再手写一份类型。
//! 改字段后请重跑生成并把 `bindings/` 一起提交（`pnpm check:contract` 会检查是否最新）。
//! 设置 / 主题 / 扫描事件等 IPC 契约在 `ipc.rs`；壁纸契约在 `wallpapers.rs`。
//!
//! 查询实现（`get_overview`/`list_apps` 等）由 M4 完成，返回下列类型。

use serde::{Deserialize, Serialize};

/// 应用/游戏的类型（JSON 为中文 `"应用"` / `"游戏"`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub enum AppKind {
    /// 应用。
    #[serde(rename = "应用")]
    Application,
    /// 游戏。
    #[serde(rename = "游戏")]
    Game,
}

impl AppKind {
    /// 中文展示名（与 JSON 一致）。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Application => "应用",
            Self::Game => "游戏",
        }
    }
}

/// 总览里的分类占比（`get_overview` 的 `categories[]`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct CategoryShare {
    /// 分类名。
    pub name: String,
    /// 占用字节数。
    pub bytes: u64,
    /// 占比（百分数，0～100）。
    pub pct: f64,
    /// 分类色（`#rrggbb`）。
    pub color: String,
}

/// 总览（`get_overview`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct Overview {
    /// 最近一次成功扫描的时间（ISO-8601 字符串；尚未扫描为 `None`）。
    pub scanned_at: Option<String>,
    /// 在线磁盘数。
    pub drives_online: usize,
    /// 已用字节数。
    pub used_bytes: u64,
    /// 总容量字节数。
    pub total_bytes: u64,
    /// 剩余字节数。
    pub free_bytes: u64,
    /// 应用与游戏实体数。
    pub apps_count: usize,
    /// 位置总数。
    pub locations_count: usize,
    /// 分类占比。
    pub categories: Vec<CategoryShare>,
}

/// 单块磁盘（`list_disks`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct DiskInfo {
    /// 盘符（如 `F:`，带冒号）。
    pub drive: String,
    /// 卷标。
    pub name: String,
    /// 文件系统（如 NTFS）。
    pub fs: String,
    /// 总容量字节数。
    pub total_bytes: u64,
    /// 已用字节数。
    pub used_bytes: u64,
    /// 剩余字节数。
    pub free_bytes: u64,
    /// 使用率（百分数，0～100）。
    pub pct: f64,
    /// 状态（`online` / `offline`）。
    pub state: String,
}

/// 某块磁盘上的分类拆分（`get_disk` / `get_disk_categories`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct DiskCategory {
    /// 分类名。
    pub name: String,
    /// 占用字节数。
    pub bytes: u64,
    /// 分类色。
    pub color: String,
}

/// 单块磁盘详情（`get_disk`：磁盘字段平铺 + 分类拆分）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct DiskDetail {
    /// 磁盘基本信息（`#[serde(flatten)]` 平铺到顶层）。
    #[serde(flatten)]
    pub disk: DiskInfo,
    /// 该盘分类拆分。
    pub categories: Vec<DiskCategory>,
}

/// 应用位置的概要（`list_apps` 的 `locations[]`；`path` 供真实模式按位置路径搜索）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct AppLocationBrief {
    /// 所在盘符（如 `F:`）。
    pub drive: String,
    /// 位置路径（真实扫描填充；既有数据/示例可为空）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// 占用字节数。
    pub bytes: u64,
}

/// 应用位置的明细（`get_app` 的 `locations[]`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct AppLocation {
    /// 所在盘符（如 `F:`）。
    pub drive: String,
    /// 目录路径。
    pub path: String,
    /// 占用字节数。
    pub bytes: u64,
}

/// 应用/游戏摘要（`list_apps`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct AppSummary {
    /// 实体 id。
    pub id: String,
    /// 中文展示名。
    pub name: String,
    /// 类型（应用/游戏）。
    pub kind: AppKind,
    /// 英文文件夹名。
    pub folder_name: String,
    /// 总占用字节数。
    pub bytes: u64,
    /// 各位置概要。
    pub locations: Vec<AppLocationBrief>,
}

/// 应用/游戏详情（`get_app`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct AppDetail {
    /// 实体 id。
    pub id: String,
    /// 中文展示名。
    pub name: String,
    /// 类型（应用/游戏）。
    pub kind: AppKind,
    /// 英文文件夹名。
    pub folder_name: String,
    /// 总占用字节数。
    pub bytes: u64,
    /// 各位置明细。
    pub locations: Vec<AppLocation>,
}

/// 分类汇总（`list_categories` 返回 `Vec<CategoryShare>`；`CategoryInfo` 为保留别名）。
pub type CategoryInfo = CategoryShare;

/// 文件查询项（`list_files`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct FileItem {
    /// 文件路径。
    pub path: String,
    /// 大小（字节）。
    pub bytes: u64,
    /// 修改时间（Unix 秒）。
    pub mtime: i64,
}

/// 文件查询分页结果（`list_files`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct FilePage {
    /// 匹配总数。
    pub total: usize,
    /// 当前页条目。
    pub items: Vec<FileItem>,
}

/// 清理名单候选项（`list_clean_candidates`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct CleanCandidate {
    /// 文件路径。
    pub path: String,
    /// 大小（字节）。
    pub bytes: u64,
    /// 说明（`临时 / 缓存`、`旧安装包`、`下载大文件`、`大文件`）。
    pub note: String,
}

// ===========================================================================
// 查询门面实现（M4）：只读 `store::ReadStore`，不写 DB、不读真实磁盘（`ReadStore::open` 除外）
// ===========================================================================

use crate::category_labels::{CategoryAppRow, CategoryDirRow, ManualCategoryTargets};
use crate::classify::Kind;
use crate::error::{Result, SpacelumeError};
use crate::model::ci::{ci_cmp, ci_eq, contains_ci};
use crate::model::models::{Snapshot, Volume};
use crate::model::paths;
use crate::store::{FileQuery, FileSort, ReadStore, RootRow};

/// 固定 13 类展示名与设计色板（`frontend/src/theme/tokens.ts` `categories` /
/// `docs/design.md` §2.4）。顺序即色板表顺序（并列时的稳定序）。
const CATEGORY_COLORS: [(&str, &str); 13] = [
    ("照片", "#7cc4ff"),
    ("视频", "#ff7e79"),
    ("音乐", "#2dd4bf"),
    ("其他已用", "#8d99ad"),
    ("游戏", "#ffb86b"),
    ("项目", "#8ee08a"),
    ("文档", "#b9a6ff"),
    ("应用", "#ff7ab8"),
    ("Windows 系统", "#6fd8e8"),
    ("AI 模型", "#e879f9"),
    ("数据文件", "#e2e8f0"),
    ("备份与归档", "#f7c95c"),
    ("下载", "#9be27a"),
];

/// 未知分类的默认色（`tokens.ts` `categories.default`）。
const DEFAULT_CATEGORY_COLOR: &str = "#6aa6ff";

/// `list_files` 的默认页大小（未指定 `limit` 时）。
pub const DEFAULT_FILE_LIMIT: usize = 100;
/// `list_files` 允许的最大页大小（`limit` 超过时返回 [`SpacelumeError::InvalidData`]）。
pub const MAX_FILE_LIMIT: usize = 1000;

fn not_scanned() -> SpacelumeError {
    SpacelumeError::NotFound("尚未扫描：请先执行一次磁盘扫描。".to_owned())
}

/// 读取快照；数据库存在但从未成功写入过快照（空库）→ `NotFound("尚未扫描…")`。
fn load_snapshot(store: &ReadStore) -> Result<Snapshot> {
    let snapshot = store.read_snapshot()?;
    if snapshot.saved == 0 && snapshot.volumes.is_empty() && snapshot.apps.is_empty() {
        return Err(not_scanned());
    }
    Ok(snapshot)
}

/// 分类名对应的展示色（固定 13 类；未知分类用默认色）。
pub fn category_color(name: &str) -> &'static str {
    CATEGORY_COLORS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, color)| *color)
        .unwrap_or(DEFAULT_CATEGORY_COLOR)
}

/// 盘符（`F:`）；从 `root` 或 `F:\...` 路径取前两个字符（大写盘符 + 冒号）。
fn drive_of_path(path: &str) -> String {
    if path.len() >= 2 && path.as_bytes()[1] == b':' {
        path[..2].to_ascii_uppercase()
    } else {
        String::new()
    }
}

fn volume_drive(volume: &Volume) -> String {
    drive_of_path(&volume.root)
}

/// 100ns tick（自 0001-01-01 UTC 起）→ Unix 秒；`<= 0` 返回 0。
fn ticks_to_unix_seconds(ticks: i64) -> i64 {
    const UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
    if ticks <= 0 {
        return 0;
    }
    ticks
        .saturating_sub(UNIX_EPOCH_TICKS)
        .div_euclid(10_000_000)
}

/// Windows FILETIME（100ns，1601-01-01 UTC 起）→ Unix 秒；`<= 0` 返回 0。
fn filetime_to_unix_seconds(filetime: i64) -> i64 {
    const WINDOWS_EPOCH_SECONDS: i64 = 11_644_473_600;
    if filetime <= 0 {
        return 0;
    }
    filetime
        .div_euclid(10_000_000)
        .saturating_sub(WINDOWS_EPOCH_SECONDS)
}

/// 公历日期（Howard Hinnant 的 civil_from_days 算法；`days` 是自 1970-01-01 起的天数）。
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 100ns tick（UTC）→ ISO-8601 字符串（`YYYY-MM-DDTHH:MM:SSZ`）；`ticks <= 0` → `None`。
fn iso8601_from_ticks(ticks: i64) -> Option<String> {
    if ticks <= 0 {
        return None;
    }
    let secs = ticks_to_unix_seconds(ticks);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

fn non_negative(value: i64) -> u64 {
    u64::try_from(value.max(0)).unwrap_or(0)
}

fn percent(part: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    ((part as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
}

/// 二级目录所属的一级目录键（`X:\a\b` → `x:\a`）；不是二级目录时返回 `None`。
fn parent_level1_key(path: &str) -> Option<String> {
    let normalized = path.trim().replace('/', "\\");
    let trimmed = normalized.trim_end_matches('\\');
    let bytes = trimmed.as_bytes();
    if bytes.len() < 4 || bytes[1] != b':' || bytes[2] != b'\\' {
        return None;
    }
    let rest = &trimmed[3..];
    let mut segments = rest.split('\\');
    let first = segments.next()?;
    let second = segments.next()?;
    if first.is_empty() || second.is_empty() || segments.next().is_some() {
        return None;
    }
    Some(format!("{}:\\{}", &trimmed[..1], first).to_lowercase())
}

/// 单卷分类统计：卷根归属桶按自然分类（或应用手动规则）累加，再用目录规则做差量覆盖。
///
/// 生效优先级：二级目录规则 > 一级目录规则 > 应用规则 > 自动分类。
/// 一级目录规则命中时该一级目录下全部字节先记到规则分类；其下命中二级目录规则的部分再从
/// 一级规则分类挪到二级规则分类；未命中任何目录规则的字节保持卷根归属结果。
fn volume_category_totals(
    store: &ReadStore,
    volume_id: &str,
    rules: &crate::category_labels::ManualRules,
) -> Result<Vec<(String, u64)>> {
    let mut totals: std::collections::BTreeMap<String, i128> = CATEGORY_COLORS
        .iter()
        .map(|(name, _)| ((*name).to_owned(), 0i128))
        .collect();
    {
        let mut shift = |name: &str, delta: i128| {
            if let Some(slot) = totals.get_mut(name) {
                *slot += delta;
            }
        };
        for bucket in store.category_root_buckets(Some(volume_id))? {
            let natural = Kind::category(&bucket.kind);
            let applied = rules.app_category(&bucket.owner).unwrap_or(natural);
            shift(applied, i128::from(non_negative(bucket.bytes)));
        }
        for bucket in store.category_dir_buckets(volume_id)? {
            let Some(rule) = rules.dir_category(&bucket.path) else {
                continue;
            };
            let bytes = i128::from(non_negative(bucket.bytes));
            if bytes == 0 {
                continue;
            }
            let base = rules
                .app_category(&bucket.owner)
                .unwrap_or_else(|| Kind::category(&bucket.kind))
                .to_owned();
            let parent_rule = if bucket.depth == 2 {
                parent_level1_key(&bucket.path).and_then(|key| rules.dirs.get(&key).cloned())
            } else {
                None
            };
            let from = parent_rule.unwrap_or(base);
            if from != rule {
                shift(&from, -bytes);
                shift(rule, bytes);
            }
        }
    }
    Ok(CATEGORY_COLORS
        .iter()
        .map(|(name, _)| {
            let amount = totals.get(*name).copied().unwrap_or(0).max(0);
            (
                (*name).to_owned(),
                u64::try_from(amount).unwrap_or(u64::MAX),
            )
        })
        .collect())
}

fn sort_categories_desc(out: &mut [(String, u64)]) {
    // 并列时保持固定色板顺序（stable sort）。
    out.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
}

fn build_category_shares(bytes: &[(String, u64)], denominator: u64) -> Vec<CategoryShare> {
    bytes
        .iter()
        .map(|(name, amount)| CategoryShare {
            name: name.clone(),
            bytes: *amount,
            pct: percent(*amount, denominator),
            color: category_color(name).to_owned(),
        })
        .collect()
}

/// 在线卷的已用/总容量/剩余合计（离线卷不计入 KPI）。
fn capacity_totals(snapshot: &Snapshot) -> (u64, u64, u64) {
    let mut total = 0u64;
    let mut used = 0u64;
    for v in snapshot.volumes.iter().filter(|v| v.online) {
        let t = non_negative(v.total);
        let u = non_negative(v.used());
        total = total.saturating_add(t);
        used = used.saturating_add(u.min(t));
    }
    (used, total, total.saturating_sub(used))
}

/// 在线且已写入索引的卷的分类汇总（固定 13 类，应用目录/应用手动改分类规则）。
fn online_category_bytes(store: &ReadStore, snapshot: &Snapshot) -> Result<Vec<(String, u64)>> {
    let rules = crate::category_labels::rules(store)?;
    let mut merged: Vec<(String, u64)> = CATEGORY_COLORS
        .iter()
        .map(|(name, _)| ((*name).to_owned(), 0u64))
        .collect();
    for v in snapshot
        .volumes
        .iter()
        .filter(|v| v.online && v.generation > 0)
    {
        for (name, amount) in volume_category_totals(store, &v.id, &rules)? {
            if let Some(slot) = merged.iter_mut().find(|(n, _)| *n == name) {
                slot.1 = slot.1.saturating_add(amount);
            }
        }
    }
    sort_categories_desc(&mut merged);
    Ok(merged)
}

/// 总览（`get_overview`）。
///
/// 口径：
/// - `scanned_at`：快照 `saved`（100ns tick，UTC）→ ISO-8601（`Z` 结尾）；
/// - `drives_online`：快照中 `online` 的卷数；
/// - `used_bytes`/`total_bytes`/`free_bytes`：在线卷合计（`Volume.used()` 口径，`total - used` 为剩余）；
/// - `apps_count`：决策数据中应用/游戏实体数（同 `list_apps().len()`）；
/// - `locations_count`：这些实体的（卷 + 目录）位置总数（同 `list_apps` 各 `locations.len()` 之和）；
/// - `categories`：固定 13 类，汇总所有「在线且已写入索引（generation > 0）」卷的当前 head 归属，
///   并按目录/应用手动改分类规则覆盖；
///   `pct = bytes / used_bytes * 100`（0–100；`used_bytes == 0` 时为 0），按字节降序。
pub fn get_overview(store: &ReadStore) -> Result<Overview> {
    let snapshot = load_snapshot(store)?;
    let (used_bytes, total_bytes, free_bytes) = capacity_totals(&snapshot);
    let drives_online = snapshot.volumes.iter().filter(|v| v.online).count();
    let apps = collect_apps(store, &snapshot)?;
    let locations_count: usize = apps.iter().map(|a| a.locations.len()).sum();
    let categories = online_category_bytes(store, &snapshot)?;
    Ok(Overview {
        scanned_at: iso8601_from_ticks(snapshot.saved),
        drives_online,
        used_bytes,
        total_bytes,
        free_bytes,
        apps_count: apps.len(),
        locations_count,
        categories: build_category_shares(&categories, used_bytes),
    })
}

fn disk_info(volume: &Volume) -> DiskInfo {
    let total_bytes = non_negative(volume.total);
    let used_bytes = non_negative(volume.used()).min(total_bytes);
    let free_bytes = total_bytes.saturating_sub(used_bytes);
    DiskInfo {
        drive: volume_drive(volume),
        name: volume.label.clone(),
        fs: volume.format.clone(),
        total_bytes,
        used_bytes,
        free_bytes,
        pct: percent(used_bytes, total_bytes),
        state: if volume.online {
            "online".to_owned()
        } else {
            "offline".to_owned()
        },
    }
}

/// 可见磁盘列表，按盘符升序：在线卷始终可见；同盘符的离线缓存卷被当前在线卷遮蔽
/// （两块移动硬盘轮流挂同一个盘符时，只显示当前那块，不出现重复 `G:` 卡）；没有在线卷占用
/// 盘符时，同盘符最多显示一个离线缓存卷占位（兼容单盘拔掉后的离线提示）。
pub fn list_disks(store: &ReadStore) -> Result<Vec<DiskInfo>> {
    let snapshot = load_snapshot(store)?;
    let mut online_drives = crate::model::ci::CiSet::new();
    let mut offline_drives = crate::model::ci::CiSet::new();
    let mut disks: Vec<DiskInfo> = Vec::new();
    for volume in &snapshot.volumes {
        let drive = volume_drive(volume);
        if volume.online && online_drives.insert(&drive) {
            disks.push(disk_info(volume));
        }
    }
    for volume in snapshot.volumes.iter().filter(|v| !v.online) {
        let drive = volume_drive(volume);
        if online_drives.contains(&drive) || !offline_drives.insert(&drive) {
            continue;
        }
        disks.push(disk_info(volume));
    }
    disks.sort_by(|a, b| ci_cmp(&a.drive, &b.drive).then_with(|| ci_cmp(&a.name, &b.name)));
    Ok(disks)
}

/// 单盘的分类拆分（归并到固定 13 类并应用手动改分类规则；只返回有字节的类别，按字节降序）。
fn disk_categories(store: &ReadStore, volume: &Volume) -> Result<Vec<DiskCategory>> {
    let rules = crate::category_labels::rules(store)?;
    let mut merged = volume_category_totals(store, &volume.id, &rules)?;
    sort_categories_desc(&mut merged);
    Ok(merged
        .into_iter()
        .filter(|(_, bytes)| *bytes > 0)
        .map(|(name, bytes)| DiskCategory {
            color: category_color(&name).to_owned(),
            name,
            bytes,
        })
        .collect())
}

/// 按用户给出的盘符/卷标识在快照中查卷：`F`、`F:`、`F:\`、卷根、卷 Id（大小写不敏感）。
fn normalize_drive_query(drive: &str) -> Option<String> {
    let trimmed = drive
        .trim()
        .trim_end_matches(['\\', '/'])
        .trim_end_matches(':');
    let mut chars = trimmed.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(letter), None, None) if letter.is_ascii_alphabetic() => {
            Some(format!("{}:", letter.to_ascii_uppercase()))
        }
        _ => None,
    }
}

fn find_volume<'a>(snapshot: &'a Snapshot, drive: &str) -> Option<&'a Volume> {
    let wanted = drive.trim();
    if wanted.is_empty() {
        return None;
    }
    let as_drive = normalize_drive_query(wanted);
    let matches = |v: &&Volume| {
        if let Some(target) = &as_drive {
            return volume_drive(v) == *target;
        }
        ci_eq(&v.id, wanted)
            || ci_eq(&v.root, wanted)
            || ci_eq(
                v.root.trim_end_matches(['\\', '/']),
                wanted.trim_end_matches(['\\', '/']),
            )
    };
    // 按盘符查询时优先当前在线卷（同盘符可能还有别的盘的离线缓存）；按卷 Id 查询时精确匹配。
    // 盘符没有在线卷时退回离线缓存，保留单盘离线详情可查的既有口径。
    if as_drive.is_some() {
        snapshot
            .volumes
            .iter()
            .find(|v| v.online && matches(v))
            .or_else(|| snapshot.volumes.iter().find(matches))
    } else {
        snapshot.volumes.iter().find(matches)
    }
}

#[derive(Default)]
struct DirTargetAccum {
    path: String,
    name: String,
    bytes: i128,
    files: i128,
    natural: std::collections::BTreeMap<String, i128>,
}

fn clamp_u64(value: i128) -> u64 {
    u64::try_from(value.max(0)).unwrap_or(u64::MAX)
}

fn top_natural_category(natural: &std::collections::BTreeMap<String, i128>) -> String {
    let mut best: Option<(&str, i128)> = None;
    for (name, _) in CATEGORY_COLORS {
        let Some(&amount) = natural.get(name) else {
            continue;
        };
        if best.is_none_or(|(_, top)| amount > top) {
            best = Some((name, amount));
        }
    }
    best.map(|(name, _)| name.to_owned())
        .unwrap_or_else(|| Kind::CATEGORY_OTHER_USED.to_owned())
}

fn dir_target_row(
    key: &str,
    acc: DirTargetAccum,
    rules: &crate::category_labels::ManualRules,
    children: Vec<CategoryDirRow>,
) -> CategoryDirRow {
    CategoryDirRow {
        path: acc.path,
        name: acc.name,
        bytes: clamp_u64(acc.bytes),
        files: clamp_u64(acc.files),
        auto_category: top_natural_category(&acc.natural),
        manual: rules.dirs.get(key).cloned(),
        children,
    }
}

/// 手动改分类面板的数据源：在线且已索引卷的一级/二级目录（含字节、自然自动分类、自有手动规则）
/// 与应用列表（含字节、自动分类「游戏」/「应用」、手动规则）。
///
/// 目录行来自 `entry` 的 `folder=1 AND depth IN (1,2)` 节点在 `roll` 中的汇总（`roll.n=目录节点`），
/// 与卷根 `roll.n=1` 同源，确保目录合计与总览口径一致；没有字节且没有手动规则的目录不返回。
pub fn list_manual_category_targets(store: &ReadStore) -> Result<ManualCategoryTargets> {
    let snapshot = load_snapshot(store)?;
    let rules = crate::category_labels::rules(store)?;
    let mut directories: Vec<CategoryDirRow> = Vec::new();
    for volume in snapshot
        .volumes
        .iter()
        .filter(|v| v.online && v.generation > 0)
    {
        let mut level1: std::collections::BTreeMap<String, DirTargetAccum> =
            std::collections::BTreeMap::new();
        let mut level2: std::collections::BTreeMap<String, DirTargetAccum> =
            std::collections::BTreeMap::new();
        for bucket in store.category_dir_buckets(&volume.id)? {
            if bucket.depth != 1 && bucket.depth != 2 {
                continue;
            }
            let display = bucket.path.trim().trim_end_matches('\\').to_owned();
            let key = crate::category_labels::normalized_dir_key(&display);
            if key.is_empty() {
                continue;
            }
            let name = display.rsplit('\\').next().unwrap_or_default().to_owned();
            let map = if bucket.depth == 1 {
                &mut level1
            } else {
                &mut level2
            };
            let entry = map.entry(key).or_insert_with(|| DirTargetAccum {
                path: display,
                name,
                ..DirTargetAccum::default()
            });
            let bytes = i128::from(non_negative(bucket.bytes));
            let files = i128::from(non_negative(bucket.files));
            entry.bytes += bytes;
            entry.files += files;
            *entry
                .natural
                .entry(Kind::category(&bucket.kind).to_owned())
                .or_insert(0) += bytes;
        }
        let mut children_by_parent: std::collections::BTreeMap<String, Vec<CategoryDirRow>> =
            std::collections::BTreeMap::new();
        let mut synthetic_parents: std::collections::BTreeSet<String> =
            std::collections::BTreeSet::new();
        for (key, acc) in level2 {
            let Some(parent_key) = parent_level1_key(&acc.path) else {
                continue;
            };
            if !level1.contains_key(&parent_key) {
                let rest = acc.path.get(3..).unwrap_or_default();
                let first_seg = rest.split('\\').next().unwrap_or_default().to_owned();
                let parent_path = format!("{}\\{first_seg}", acc.path.get(..2).unwrap_or_default());
                let parent_name = first_seg.clone();
                level1.insert(
                    parent_key.clone(),
                    DirTargetAccum {
                        path: parent_path,
                        name: parent_name,
                        ..DirTargetAccum::default()
                    },
                );
                synthetic_parents.insert(parent_key.clone());
            }
            if synthetic_parents.contains(&parent_key)
                && let Some(parent_acc) = level1.get_mut(&parent_key)
            {
                parent_acc.bytes += acc.bytes;
                parent_acc.files += acc.files;
                for (category, amount) in &acc.natural {
                    *parent_acc.natural.entry(category.clone()).or_insert(0) += amount;
                }
            }
            let child = dir_target_row(&key, acc, &rules, Vec::new());
            children_by_parent
                .entry(parent_key)
                .or_default()
                .push(child);
        }
        for (key, acc) in level1 {
            let has_rule = rules.dirs.contains_key(&key);
            if acc.bytes <= 0 && !has_rule {
                continue;
            }
            let mut children = children_by_parent.remove(&key).unwrap_or_default();
            children.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| ci_cmp(&a.path, &b.path)));
            directories.push(dir_target_row(&key, acc, &rules, children));
        }
    }
    directories.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| ci_cmp(&a.path, &b.path)));

    let mut apps: Vec<CategoryAppRow> = collect_apps(store, &snapshot)?
        .into_iter()
        .map(|app| {
            let auto_category = match app_kind(&app) {
                AppKind::Game => Kind::CATEGORY_GAMES,
                AppKind::Application => Kind::CATEGORY_APPS,
            };
            CategoryAppRow {
                id: app.id.clone(),
                name: app.title.clone(),
                bytes: non_negative(app.bytes),
                auto_category: auto_category.to_owned(),
                manual: rules.app_category(&app.id).map(str::to_owned),
            }
        })
        .collect();
    apps.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| ci_cmp(&a.name, &b.name))
            .then_with(|| ci_cmp(&a.id, &b.id))
    });
    Ok(ManualCategoryTargets { directories, apps })
}

/// 分类汇总（`list_categories`）：固定 13 类（含 0 字节类），按字节降序、并列按色板顺序。
/// `pct = bytes / used_bytes * 100`（在线卷已用合计；与 `get_overview.categories` 相同）。
pub fn list_categories(store: &ReadStore) -> Result<Vec<CategoryShare>> {
    let snapshot = load_snapshot(store)?;
    let (used_bytes, _, _) = capacity_totals(&snapshot);
    let categories = online_category_bytes(store, &snapshot)?;
    Ok(build_category_shares(&categories, used_bytes))
}

/// 某盘分类拆分（`get_disk_categories`）；盘不存在 → `NotFound`。
pub fn get_disk_categories(store: &ReadStore, drive: &str) -> Result<Vec<DiskCategory>> {
    let snapshot = load_snapshot(store)?;
    let Some(volume) = find_volume(&snapshot, drive) else {
        return Err(SpacelumeError::NotFound(format!(
            "找不到该磁盘：{}",
            drive.trim()
        )));
    };
    disk_categories(store, volume)
}

/// 单盘详情（`#[serde(flatten)] disk + categories`）；盘不存在 → `NotFound`。
pub fn get_disk(store: &ReadStore, drive: &str) -> Result<DiskDetail> {
    let snapshot = load_snapshot(store)?;
    let Some(volume) = find_volume(&snapshot, drive) else {
        return Err(SpacelumeError::NotFound(format!(
            "找不到该磁盘：{}",
            drive.trim()
        )));
    };
    Ok(DiskDetail {
        disk: disk_info(volume),
        categories: disk_categories(store, volume)?,
    })
}

/// 应用/游戏实体的聚合中间态（来自当前各卷 head 的 `roll n=1` + `decision` 根行）。
struct AppAgg {
    id: String,
    title: String,
    bytes: i64,
    game_bytes: i64,
    app_bytes: i64,
    saw_game: bool,
    saw_app: bool,
    locations: Vec<LocAgg>,
}

struct LocAgg {
    volume: String,
    path: String,
    bytes: i64,
}

fn is_app_kind(kind: &str) -> bool {
    Kind::is(kind, Kind::APP) || Kind::is(kind, Kind::GAME)
}

fn is_synthetic_owner(owner: &str) -> bool {
    ["location:", "candidate:", "share:", "more:", "internal:"]
        .iter()
        .any(|prefix| owner.starts_with(prefix))
        || owner == "windows"
}

fn fallback_title(owner: &str) -> String {
    for prefix in ["product:", "local-app:", "wegame:", "songs:", "music:"] {
        if let Some(rest) = owner.strip_prefix(prefix)
            && !rest.is_empty()
        {
            return rest.to_owned();
        }
    }
    owner.to_owned()
}

fn fallback_folder_name(owner: &str) -> String {
    for prefix in ["product:", "local-app:", "wegame:"] {
        if let Some(rest) = owner.strip_prefix(prefix)
            && !rest.is_empty()
        {
            return rest.to_owned();
        }
    }
    owner.to_owned()
}

fn sorted_locations(app: &AppAgg) -> Vec<&LocAgg> {
    let mut locs: Vec<&LocAgg> = app.locations.iter().collect();
    locs.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| ci_cmp(&a.path, &b.path))
            .then_with(|| ci_cmp(&a.volume, &b.volume))
    });
    locs
}

fn folder_name_of(app: &AppAgg) -> String {
    let mut leaves: Vec<&str> = Vec::new();
    for loc in sorted_locations(app) {
        let name = paths::file_name(&loc.path).trim();
        if !name.is_empty() && !leaves.iter().any(|x| ci_eq(x, name)) {
            leaves.push(name);
        }
    }
    if leaves.is_empty() {
        fallback_folder_name(&app.id)
    } else {
        leaves.join(" · ")
    }
}

/// 收集应用/游戏实体：`decision.kind` 为「应用」或「游戏」的 owner（排除 `location:` 等合成
/// owner），按 owner 跨卷聚合 `roll n=1` 的字节与 `origin` 位置（同一卷同一目录的多个角色合并）。
fn collect_apps(store: &ReadStore, snapshot: &Snapshot) -> Result<Vec<AppAgg>> {
    let mut apps: Vec<AppAgg> = Vec::new();
    let mut index: crate::model::ci::CiMap<usize> = crate::model::ci::CiMap::new();
    let mut seen_volumes: crate::model::ci::CiSet = crate::model::ci::CiSet::new();
    for volume in &snapshot.volumes {
        // 应用/游戏统计只合计当前在线卷；同盘符的其他盘缓存（application roots historical）不算进来。
        if !volume.online {
            continue;
        }
        if !seen_volumes.insert(&volume.id) {
            continue;
        }
        let head = store.head(&volume.id)?;
        if head == 0 {
            continue;
        }
        let rows: Vec<RootRow> = store.root_rows(head)?;
        if rows.iter().all(|r| !is_app_kind(&r.kind)) {
            continue;
        }
        for row in rows {
            if !is_app_kind(&row.kind) || row.owner.is_empty() || is_synthetic_owner(&row.owner) {
                continue;
            }
            let idx = match index.get(&row.owner) {
                Some(&idx) => idx,
                None => {
                    let title = snapshot
                        .get(&row.owner)
                        .map(|a| a.name.trim().to_owned())
                        .filter(|name| !name.is_empty())
                        .or_else(|| {
                            let t = row.title.trim();
                            (!t.is_empty()).then(|| t.to_owned())
                        })
                        .unwrap_or_else(|| fallback_title(&row.owner));
                    apps.push(AppAgg {
                        id: row.owner.clone(),
                        title,
                        bytes: 0,
                        game_bytes: 0,
                        app_bytes: 0,
                        saw_game: false,
                        saw_app: false,
                        locations: Vec::new(),
                    });
                    let idx = apps.len() - 1;
                    index.insert(&row.owner, idx);
                    idx
                }
            };
            let app = &mut apps[idx];
            let bytes = row.bytes.max(0);
            app.bytes = app.bytes.saturating_add(bytes);
            if Kind::is(&row.kind, Kind::GAME) {
                app.saw_game = true;
                app.game_bytes = app.game_bytes.saturating_add(bytes);
            } else {
                app.saw_app = true;
                app.app_bytes = app.app_bytes.saturating_add(bytes);
            }
            let origin = row.origin.trim();
            if !origin.is_empty() {
                if let Some(existing) = app
                    .locations
                    .iter_mut()
                    .find(|l| ci_eq(&l.volume, &volume.id) && ci_eq(&l.path, origin))
                {
                    existing.bytes = existing.bytes.saturating_add(bytes);
                } else {
                    app.locations.push(LocAgg {
                        volume: volume.id.clone(),
                        path: origin.to_owned(),
                        bytes,
                    });
                }
            }
        }
    }
    Ok(apps)
}

fn app_kind(app: &AppAgg) -> AppKind {
    let game = app.game_bytes > app.app_bytes || (app.game_bytes == app.app_bytes && app.saw_game);
    if game {
        AppKind::Game
    } else {
        AppKind::Application
    }
}

fn app_locations(app: &AppAgg) -> Vec<(&LocAgg, String)> {
    // 优先用路径本身推导盘符；退化时用快照对应卷的根。
    sorted_locations(app)
        .into_iter()
        .map(|loc| {
            let mut drive = drive_of_path(&loc.path);
            if drive.is_empty() {
                drive = loc
                    .volume
                    .chars()
                    .take(2)
                    .collect::<String>()
                    .to_ascii_uppercase();
            }
            (loc, drive)
        })
        .collect()
}

/// 应用列表查询的全部参数（`list_apps` 是默认排序的简化版；MCP 的 `sort?`/`limit?` 用本结构）。
#[derive(Clone, Debug, Default)]
pub struct AppListQuery<'a> {
    /// 匹配中文名 / 英文文件夹名 / 位置路径（大小写不敏感子串）。
    pub query: Option<&'a str>,
    /// `Some("应用")` / `Some("游戏")`（空串视为不过滤）。
    pub kind: Option<&'a str>,
    /// `size`（默认，字节降序）/ `name`（名称不区分大小写升序）。
    pub sort: Option<&'a str>,
    /// 最多返回条数（`None` 不限）。
    pub limit: Option<usize>,
}

fn parse_kind_filter(kind: Option<&str>) -> Result<Option<AppKind>> {
    match kind.map(str::trim) {
        None | Some("") => Ok(None),
        Some("应用") => Ok(Some(AppKind::Application)),
        Some("游戏") => Ok(Some(AppKind::Game)),
        Some(other) => Err(SpacelumeError::InvalidData(format!(
            "不支持的 kind：{other}（应为「应用」或「游戏」）"
        ))),
    }
}

fn matches_app_query(app: &AppAgg, folder_name: &str, title: &str, query: &str) -> bool {
    if contains_ci(title, query) || contains_ci(&app.id, query) || contains_ci(folder_name, query) {
        return true;
    }
    app.locations
        .iter()
        .any(|loc| contains_ci(&loc.path, query))
}

/// 应用列表（带完整查询参数）：只有「应用」「游戏」两类归属实体；默认按字节降序。
pub fn list_apps_query(store: &ReadStore, options: &AppListQuery<'_>) -> Result<Vec<AppSummary>> {
    let snapshot = load_snapshot(store)?;
    let kind_filter = parse_kind_filter(options.kind)?;
    let sort = options.sort.map(str::trim).filter(|s| !s.is_empty());
    let sort_by_name = match sort {
        None | Some("size") => false,
        Some("name") => true,
        Some(other) => {
            return Err(SpacelumeError::InvalidData(format!(
                "不支持的排序方式：{other}（应为 size 或 name）"
            )));
        }
    };
    let query = options.query.map(str::trim).filter(|q| !q.is_empty());
    let mut result: Vec<AppSummary> = Vec::new();
    for app in collect_apps(store, &snapshot)? {
        let kind = app_kind(&app);
        if let Some(wanted) = kind_filter
            && kind != wanted
        {
            continue;
        }
        let folder_name = folder_name_of(&app);
        let title = app.title.clone();
        if let Some(q) = query
            && !matches_app_query(&app, &folder_name, &title, q)
        {
            continue;
        }
        let locations: Vec<AppLocationBrief> = app_locations(&app)
            .into_iter()
            .map(|(loc, drive)| AppLocationBrief {
                drive,
                path: Some(loc.path.clone()),
                bytes: non_negative(loc.bytes),
            })
            .collect();
        result.push(AppSummary {
            id: app.id.clone(),
            name: title,
            kind,
            folder_name,
            bytes: non_negative(app.bytes),
            locations,
        });
    }
    if sort_by_name {
        result.sort_by(|a, b| ci_cmp(&a.name, &b.name).then_with(|| ci_cmp(&a.id, &b.id)));
    } else {
        result.sort_by(|a, b| {
            b.bytes
                .cmp(&a.bytes)
                .then_with(|| ci_cmp(&a.name, &b.name))
                .then_with(|| ci_cmp(&a.id, &b.id))
        });
    }
    if let Some(limit) = options.limit {
        result.truncate(limit);
    }
    Ok(result)
}

/// 应用列表（前端/MCP 主入口）：`query` 匹配中文名/英文文件夹名/位置路径（大小写不敏感），
/// `kind` 为 `"应用"`/`"游戏"`（见 [`AppKind`] 的 serde 中文）；默认按总占用字节降序。
/// 每个位置的 `path` 在真实模式填充。
pub fn list_apps(
    store: &ReadStore,
    query: Option<&str>,
    kind: Option<&str>,
) -> Result<Vec<AppSummary>> {
    list_apps_query(
        store,
        &AppListQuery {
            query,
            kind,
            sort: None,
            limit: None,
        },
    )
}

/// 应用详情（`get_app`）：`id` 先按实体 id（owner 口径：`steam:<id>`、`msix:<family>`、
/// `product:<产品名>`、`local-app:<名>`、手动偏好 id 等）匹配，再按中文名匹配（MCP `get_app`
/// 入参可为 `id` 或 `name`）；找不到 → `NotFound("找不到应用：…")`。
pub fn get_app(store: &ReadStore, id: &str) -> Result<AppDetail> {
    let snapshot = load_snapshot(store)?;
    let wanted = id.trim();
    if wanted.is_empty() {
        return Err(SpacelumeError::NotFound(
            "找不到应用：未提供标识".to_owned(),
        ));
    }
    let apps = collect_apps(store, &snapshot)?;
    let found = apps
        .iter()
        .find(|app| ci_eq(&app.id, wanted))
        .or_else(|| apps.iter().find(|app| ci_eq(&app.title, wanted)))
        .ok_or_else(|| SpacelumeError::NotFound(format!("找不到应用：{wanted}")))?;
    let locations: Vec<AppLocation> = app_locations(found)
        .into_iter()
        .map(|(loc, drive)| AppLocation {
            drive,
            path: loc.path.clone(),
            bytes: non_negative(loc.bytes),
        })
        .collect();
    Ok(AppDetail {
        id: found.id.clone(),
        name: found.title.clone(),
        kind: app_kind(found),
        folder_name: folder_name_of(found),
        bytes: non_negative(found.bytes),
        locations,
    })
}

/// 文件查询的完整参数（`list_files` 的简单入口是它按默认值的包装）。
#[derive(Clone, Debug, Default)]
pub struct FileListQuery<'a> {
    /// 只列出该目录及其子目录下的文件（盘符路径；`None` 不限）。
    pub root: Option<&'a str>,
    /// 只列出大小 ≥ 此字节数的文件（`None`/`Some(0)` 不限）。
    pub min_bytes: Option<u64>,
    /// `size`（默认，降序）/ `mtime`（降序）/ `path`（升序）。
    pub sort: Option<&'a str>,
    /// 页大小（默认 100，范围 1..=1000）。
    pub limit: Option<usize>,
    /// 偏移（默认 0）。
    pub offset: Option<usize>,
}

fn parse_file_sort(sort: Option<&str>) -> Result<FileSort> {
    match sort.map(str::trim) {
        None | Some("") | Some("size") => Ok(FileSort::Size),
        Some("mtime") => Ok(FileSort::Mtime),
        Some("path") => Ok(FileSort::Path),
        Some(other) => Err(SpacelumeError::InvalidData(format!(
            "不支持的排序方式：{other}（应为 size、mtime 或 path）"
        ))),
    }
}

fn file_page(store: &ReadStore, query: &FileListQuery<'_>) -> Result<FilePage> {
    // 先确认库不是空的（空库统一返回「尚未扫描」口径，而不是空页）。
    let snapshot = load_snapshot(store)?;
    let online_volumes: Vec<String> = snapshot
        .volumes
        .iter()
        .filter(|v| v.online)
        .map(|v| v.id.clone())
        .collect();
    if online_volumes.is_empty() {
        return Ok(FilePage {
            total: 0,
            items: Vec::new(),
        });
    }
    let sort = parse_file_sort(query.sort)?;
    let min_bytes = match query.min_bytes.unwrap_or(0) {
        value if value > i64::MAX as u64 => {
            return Err(SpacelumeError::InvalidData(
                "min_bytes 超出可表示范围。".to_owned(),
            ));
        }
        value => value as i64,
    };
    let limit = query.limit.unwrap_or(DEFAULT_FILE_LIMIT);
    if limit == 0 || limit > MAX_FILE_LIMIT {
        return Err(SpacelumeError::InvalidData(format!(
            "limit 必须在 1..={MAX_FILE_LIMIT} 之间。"
        )));
    }
    let root = query.root.map(str::trim).filter(|r| !r.is_empty());
    if let Some(root) = root
        && !paths::is_drive_path(root)
    {
        return Err(SpacelumeError::InvalidData(format!(
            "root 必须是盘符绝对路径：{root}"
        )));
    }
    let offset = query.offset.unwrap_or(0);
    let page = store.charged_files(&FileQuery {
        root,
        min_bytes,
        sort,
        limit,
        offset,
        volumes: Some(&online_volumes),
    })?;
    Ok(FilePage {
        total: page.total,
        items: page
            .items
            .into_iter()
            .map(|item| FileItem {
                path: item.path,
                bytes: non_negative(item.bytes),
                mtime: filetime_to_unix_seconds(item.changed),
            })
            .collect(),
    })
}

/// 文件查询（MCP `list_files`）：`root?`（盘符目录前缀）、`min_bytes?`、`sort?`
///（`size`/`mtime`/`path`，默认 `size` 降序）、`limit?`（默认 100，1..=1000）、`offset?`（默认 0）。
/// 数据来自 `entry` 中当前 head 的已计费普通文件（`bill > 0`，跳过项/目录除外）。
pub fn list_files(
    store: &ReadStore,
    root: Option<&str>,
    min_bytes: Option<u64>,
    sort: Option<&str>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<FilePage> {
    file_page(
        store,
        &FileListQuery {
            root,
            min_bytes,
            sort,
            limit,
            offset,
        },
    )
}

/// 文件查询的带结构参数版本（与 [`list_files`] 等价）。
pub fn list_files_query(store: &ReadStore, query: &FileListQuery<'_>) -> Result<FilePage> {
    file_page(store, query)
}

/// 清理名单候选（委托 `scan::clean::list_candidates`；规则见 `docs/scope.md` §4.5.1）。
///
/// 先按查询门面统一口径确认库不是空的（空库/缺库 → `NotFound("尚未扫描…")`），再委托
/// clean-m4 的候选规则（自身不写任何清理规则）。
pub fn list_clean_candidates(store: &ReadStore) -> Result<Vec<CleanCandidate>> {
    load_snapshot(store)?;
    crate::scan::clean::list_candidates(store)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 序列化形状自检：JSON 字段名须与 docs/architecture.md §6/§7 一致。
    #[test]
    fn dto_json_field_names_follow_contract() {
        let summary = AppSummary {
            id: "steam".to_owned(),
            name: "Steam 游戏库".to_owned(),
            kind: AppKind::Game,
            folder_name: "SteamLibrary".to_owned(),
            bytes: 1024,
            locations: vec![AppLocationBrief {
                drive: "F:".to_owned(),
                path: Some("F:\\SteamLibrary".to_owned()),
                bytes: 1024,
            }],
        };
        let value = serde_json::to_value(summary).expect("序列化 AppSummary");
        assert_eq!(value["kind"], "游戏");
        assert_eq!(value["folderName"], serde_json::Value::Null);
        assert_eq!(value["folder_name"], "SteamLibrary");
        assert_eq!(value["locations"][0]["path"], "F:\\SteamLibrary");
    }
}

#[cfg(test)]
mod impl_tests;
