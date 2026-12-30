//! 使用历史（空间变化）：每次成功扫描后记录分类/一级目录/应用的占用聚合快照，
//! 按 7/30/90 天窗口对比基线与最新的增减。契约见 `docs/scope.md` §4.13。
//!
//! - 只写自有数据库的 `space_history`/`space_history_dim` 辅助表（不写用户文件、不改索引表）；
//! - 只保存聚合数字：固定 13 个分类、在线已索引卷的一级目录路径、应用归属实体的 ID 与名称；
//!   不保存文件名、文件列表或二级及更深目录；
//! - 历史按记录当时的分类口径保存（含当时生效的手动改分类规则），之后改规则不回改旧快照；
//! - 扫描引擎在未取消的批次结束后调用 [`record_after_scan`]，失败只由调用方记警告日志。

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::{Result, SpacelumeError};
use crate::query::{self, AppListQuery};
use crate::store::db::{ReadStore, Store};

/// 旧快照保留天数：最近这些天全部保留，更早的快照按月只保留该月最后一份。
pub const SPACE_HISTORY_KEEP_DAYS: i64 = 90;
/// 支持的时间窗口（天）。
pub const HISTORY_DAYS: [u32; 3] = [7, 30, 90];

const DAY_SECS: i64 = 86_400;
const DIM_CATEGORY: &str = "category";
const DIM_DIR: &str = "dir";
const DIM_APP: &str = "app";

/// 一份历史快照头（`space_history` 行）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct HistoryPoint {
    /// 快照行 id。
    pub id: i64,
    /// 记录时的 UTC 日期（`YYYY-MM-DD`，唯一）。
    pub day: String,
    /// 记录时的 Unix 时间（秒，UTC）。
    pub captured_at: i64,
    /// 13 个固定分类的字节合计。
    pub total_bytes: u64,
}

/// 单个维度项从基线到最新的变化。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct HistoryChange {
    /// 维度键：分类名为分类名；目录为小写完整路径；应用为应用 ID。
    pub key: String,
    /// 展示名：最新快照优先，仅基线有此项时用基线名。
    pub name: String,
    /// 最新快照的字节数（缺失按 0）。
    pub latest_bytes: u64,
    /// 基线快照的字节数（缺失按 0）。
    pub baseline_bytes: u64,
    /// 变化字节数（最新 − 基线，有符号）。
    pub delta_bytes: i64,
}

/// 空间变化报告（`get_history`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct HistoryReport {
    /// 请求的时间窗口（天）：7、30 或 90。
    pub days: u32,
    /// 最新一份快照；没有任何快照时为 `None`。
    pub latest: Option<HistoryPoint>,
    /// 对比基线快照；没有任何快照时为 `None`；只有一份快照时与 `latest` 相同。
    pub baseline: Option<HistoryPoint>,
    /// 全部快照，按 `captured_at` 升序、同时间按 id 升序。
    pub points: Vec<HistoryPoint>,
    /// 固定分类的增减。
    pub categories: Vec<HistoryChange>,
    /// 一级目录的增减。
    pub directories: Vec<HistoryChange>,
    /// 应用的增减。
    pub apps: Vec<HistoryChange>,
}

struct DimSample {
    key: String,
    name: String,
    bytes: u64,
}

struct SnapshotSample {
    total_bytes: u64,
    categories: Vec<DimSample>,
    directories: Vec<DimSample>,
    apps: Vec<DimSample>,
}

impl SnapshotSample {
    fn dims(&self) -> [(&'static str, &[DimSample]); 3] {
        [
            (DIM_CATEGORY, &self.categories),
            (DIM_DIR, &self.directories),
            (DIM_APP, &self.apps),
        ]
    }
}

/// 由 Unix 秒得到 UTC 日期 `YYYY-MM-DD`。
fn utc_day(unix_secs: i64) -> String {
    let (year, month, day) = civil_from_days(unix_secs.div_euclid(DAY_SECS));
    format!("{year:04}-{month:02}-{day:02}")
}

/// 自 1970-01-01 起的天数 → 公历 (年, 月, 日)。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn to_i64(bytes: u64) -> i64 {
    i64::try_from(bytes).unwrap_or(i64::MAX)
}

fn to_u64(bytes: i64) -> u64 {
    u64::try_from(bytes).unwrap_or(0)
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1",
            params![name],
            |r| r.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

/// 一级目录的规范化键：`/`→`\`、小写、去掉盘符根之外的尾部反斜杠。
fn normalize_dir_key(path: &str) -> String {
    let mut key = path.trim().replace('/', "\\").to_lowercase();
    while key.ends_with('\\') && key.len() > 3 {
        key.pop();
    }
    key
}

/// 从只读连接计算当前聚合快照；没有任何在线且已索引的卷时返回 `None`。
fn collect_sample(read: &ReadStore) -> Result<Option<SnapshotSample>> {
    let snapshot = read.read_snapshot()?;
    let indexed: Vec<&str> = snapshot
        .volumes
        .iter()
        .filter(|v| v.online && v.generation > 0)
        .map(|v| v.id.as_str())
        .collect();
    if indexed.is_empty() {
        return Ok(None);
    }
    let overview = query::get_overview(read)?;
    let mut total_bytes: u64 = 0;
    let mut categories = Vec::with_capacity(overview.categories.len());
    for category in &overview.categories {
        total_bytes = total_bytes.saturating_add(category.bytes);
        categories.push(DimSample {
            key: category.name.clone(),
            name: category.name.clone(),
            bytes: category.bytes,
        });
    }
    let mut dirs: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for volume in &indexed {
        for bucket in read.category_dir_buckets(volume)? {
            if bucket.depth != 1 || bucket.bytes <= 0 {
                continue;
            }
            let name = bucket.path.trim().to_owned();
            if name.is_empty() {
                continue;
            }
            let key = normalize_dir_key(&name);
            let entry = dirs.entry(key).or_insert_with(|| (name, 0));
            entry.1 = entry.1.saturating_add(to_u64(bucket.bytes));
        }
    }
    let directories = dirs
        .into_iter()
        .filter(|(_, (_, bytes))| *bytes > 0)
        .map(|(key, (name, bytes))| DimSample { key, name, bytes })
        .collect();
    let mut apps_map: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for app in query::list_apps_query(read, &AppListQuery::default())? {
        if app.bytes == 0 {
            continue;
        }
        let entry = apps_map
            .entry(app.id.clone())
            .or_insert_with(|| (app.name.clone(), 0));
        entry.1 = entry.1.saturating_add(app.bytes);
    }
    let apps = apps_map
        .into_iter()
        .map(|(key, (name, bytes))| DimSample { key, name, bytes })
        .collect();
    Ok(Some(SnapshotSample {
        total_bytes,
        categories,
        directories,
        apps,
    }))
}

/// 扫描完成后记录快照：失败只由调用方记警告日志，不影响扫描结果。
pub fn record_after_scan(store: &Store) -> Result<bool> {
    record_snapshot(store, now_unix())
}

/// 记录一份当前空间的聚合快照（`captured_at = now`，Unix 秒）。
///
/// - 内存库或没有在线且已索引的卷：不记录，返回 `Ok(false)`；
/// - 同 UTC 日已有快照：与当天行的 `total_bytes` 及全部维度 `(key, bytes, name)` 一致则跳过，
///   否则更新当天行的 `captured_at`/`total_bytes` 并替换其维度行；
/// - 当 UTC 日还没有快照：与最新快照完全一致则跳过，否则插入新快照；
/// - 无论插入/覆盖，都会裁剪 `now - 90 天` 以前的快照：按 `day` 的年月分组，每组只留最后一份，
///   其余连同维度行一起删除；
/// - 返回 `Ok(true)` 表示实际写入了快照。
pub fn record_snapshot(store: &Store, now: i64) -> Result<bool> {
    let Some(path) = store.path() else {
        return Ok(false);
    };
    let Some(sample) = ({
        let read = ReadStore::open(path)?;
        collect_sample(&read)?
    }) else {
        return Ok(false);
    };
    store.begin_immediate()?;
    let result = store.with_conn(|conn| write_snapshot(conn, &sample, now));
    match result {
        Ok(changed) => match store.commit() {
            Ok(()) => Ok(changed),
            Err(error) => {
                store.rollback();
                Err(error)
            }
        },
        Err(error) => {
            store.rollback();
            Err(error)
        }
    }
}

fn write_snapshot(conn: &Connection, sample: &SnapshotSample, now: i64) -> Result<bool> {
    let day = utc_day(now);
    let existing_day: Option<i64> = conn
        .query_row(
            "SELECT id FROM space_history WHERE day=?1",
            params![day],
            |r| r.get(0),
        )
        .optional()?;
    let compare_id = match existing_day {
        Some(id) => Some(id),
        None => conn
            .query_row(
                "SELECT id FROM space_history ORDER BY captured_at DESC, id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?,
    };
    if let Some(id) = compare_id
        && same_as_row(conn, id, sample)?
    {
        return Ok(false);
    }
    let snap_id = match existing_day {
        Some(id) => {
            conn.execute(
                "UPDATE space_history SET captured_at=?2, total_bytes=?3 WHERE id=?1",
                params![id, now, to_i64(sample.total_bytes)],
            )?;
            conn.execute("DELETE FROM space_history_dim WHERE snap=?1", params![id])?;
            id
        }
        None => {
            conn.execute(
                "INSERT INTO space_history(day, captured_at, total_bytes) VALUES(?1, ?2, ?3)",
                params![day, now, to_i64(sample.total_bytes)],
            )?;
            conn.last_insert_rowid()
        }
    };
    insert_dims(conn, snap_id, sample)?;
    prune_old(conn, now)?;
    Ok(true)
}

fn insert_dims(conn: &Connection, snap_id: i64, sample: &SnapshotSample) -> Result<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO space_history_dim(snap, dim, key, name, bytes) VALUES(?1, ?2, ?3, ?4, ?5)",
    )?;
    for (dim, rows) in sample.dims() {
        for row in rows {
            stmt.execute(params![
                snap_id,
                dim,
                row.key.as_str(),
                row.name.as_str(),
                to_i64(row.bytes)
            ])?;
        }
    }
    Ok(())
}

/// 已有快照行与样本是否完全一致（`total_bytes` 与全部维度行的 key/name/bytes）。
fn same_as_row(conn: &Connection, id: i64, sample: &SnapshotSample) -> Result<bool> {
    let total: Option<i64> = conn
        .query_row(
            "SELECT total_bytes FROM space_history WHERE id=?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    if total != Some(to_i64(sample.total_bytes)) {
        return Ok(false);
    }
    let mut actual: BTreeMap<(String, String), (String, i64)> = BTreeMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT dim, key, name, bytes FROM space_history_dim WHERE snap=?1 ORDER BY dim, key",
        )?;
        let rows = stmt.query_map(params![id], |r| {
            Ok((
                (r.get::<_, String>(0)?, r.get::<_, String>(1)?),
                (r.get::<_, String>(2)?, r.get::<_, i64>(3)?),
            ))
        })?;
        for row in rows {
            let (key, value) = row?;
            actual.insert(key, value);
        }
    }
    let mut expected: BTreeMap<(String, String), (String, i64)> = BTreeMap::new();
    for (dim, rows) in sample.dims() {
        for row in rows {
            expected.insert(
                (dim.to_owned(), row.key.clone()),
                (row.name.clone(), to_i64(row.bytes)),
            );
        }
    }
    Ok(actual == expected)
}

/// 裁剪 `now - 90 天` 以前的快照：按 `day` 的年月分组，每组只保留 `day` 最大的一份。
fn prune_old(conn: &Connection, now: i64) -> Result<()> {
    let cutoff = now.saturating_sub(SPACE_HISTORY_KEEP_DAYS.saturating_mul(DAY_SECS));
    let old: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT id, day FROM space_history WHERE captured_at < ?1 ORDER BY day ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![cutoff], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        out
    };
    if old.is_empty() {
        return Ok(());
    }
    let mut keep_by_month: BTreeMap<String, i64> = BTreeMap::new();
    for (id, day) in &old {
        let month = match day.get(0..7) {
            Some(prefix) => prefix.to_owned(),
            None => day.clone(),
        };
        keep_by_month.insert(month, *id);
    }
    let keep: HashSet<i64> = keep_by_month.into_values().collect();
    for (id, _) in &old {
        if keep.contains(id) {
            continue;
        }
        conn.execute("DELETE FROM space_history_dim WHERE snap=?1", params![id])?;
        conn.execute("DELETE FROM space_history WHERE id=?1", params![id])?;
    }
    Ok(())
}

/// 读取空间变化报告（只读）；`days` 只接受 7/30/90，其他返回中文 `InvalidData`。
///
/// - 缺历史表（旧库）或没有快照：`latest`/`baseline` 为 `None`，其余为空；
/// - `baseline` 为 `captured_at <= latest.captured_at - days * 86400` 的最新一份，
///   找不到时退回最早一份（单份快照时 `baseline == latest`）；
/// - 每个维度取基线与最新的 key 并集，按 `delta_bytes` 降序、同值按 `name` 升序。
pub fn get_history(store: &ReadStore, days: u32) -> Result<HistoryReport> {
    if !HISTORY_DAYS.contains(&days) {
        return Err(SpacelumeError::InvalidData(format!(
            "不支持的时间范围：{days}（应为 7、30 或 90 天）"
        )));
    }
    store.with_conn(|conn| build_report(conn, days))
}

fn build_report(conn: &Connection, days: u32) -> Result<HistoryReport> {
    let empty = |conn: &Connection| -> Result<HistoryReport> {
        let _ = conn;
        Ok(HistoryReport {
            days,
            latest: None,
            baseline: None,
            points: Vec::new(),
            categories: Vec::new(),
            directories: Vec::new(),
            apps: Vec::new(),
        })
    };
    if !table_exists(conn, "space_history")? || !table_exists(conn, "space_history_dim")? {
        return empty(conn);
    }
    let mut points: Vec<HistoryPoint> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, day, captured_at, total_bytes FROM space_history \
             ORDER BY captured_at ASC, id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(HistoryPoint {
                id: r.get(0)?,
                day: r.get(1)?,
                captured_at: r.get(2)?,
                total_bytes: to_u64(r.get(3)?),
            })
        })?;
        for row in rows {
            points.push(row?);
        }
    }
    let Some(latest) = points.last().cloned() else {
        return empty(conn);
    };
    let cutoff = latest
        .captured_at
        .saturating_sub(i64::from(days).saturating_mul(DAY_SECS));
    let baseline = points
        .iter()
        .rev()
        .find(|point| point.captured_at <= cutoff)
        .cloned()
        .unwrap_or_else(|| points[0].clone());
    let categories = diff_dimension(conn, baseline.id, latest.id, DIM_CATEGORY)?;
    let directories = diff_dimension(conn, baseline.id, latest.id, DIM_DIR)?;
    let apps = diff_dimension(conn, baseline.id, latest.id, DIM_APP)?;
    Ok(HistoryReport {
        days,
        latest: Some(latest),
        baseline: Some(baseline),
        points,
        categories,
        directories,
        apps,
    })
}

fn dimension_map(
    conn: &Connection,
    snap: i64,
    dim: &str,
) -> Result<BTreeMap<String, (String, u64)>> {
    let mut out = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT key, name, bytes FROM space_history_dim WHERE snap=?1 AND dim=?2 ORDER BY key",
    )?;
    let rows = stmt.query_map(params![snap, dim], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            to_u64(r.get::<_, i64>(2)?),
        ))
    })?;
    for row in rows {
        let (key, name, bytes) = row?;
        out.insert(key, (name, bytes));
    }
    Ok(out)
}

fn diff_dimension(
    conn: &Connection,
    baseline_id: i64,
    latest_id: i64,
    dim: &str,
) -> Result<Vec<HistoryChange>> {
    let baseline = dimension_map(conn, baseline_id, dim)?;
    let latest = dimension_map(conn, latest_id, dim)?;
    let keys: BTreeSet<&str> = baseline
        .keys()
        .chain(latest.keys())
        .map(String::as_str)
        .collect();
    let mut out = Vec::with_capacity(keys.len());
    for key in keys {
        let base = baseline.get(key);
        let late = latest.get(key);
        let name = match late {
            Some((name, _)) => name.clone(),
            None => match base {
                Some((name, _)) => name.clone(),
                None => continue,
            },
        };
        let latest_bytes = late.map(|(_, bytes)| *bytes).unwrap_or(0);
        let baseline_bytes = base.map(|(_, bytes)| *bytes).unwrap_or(0);
        let delta = i128::from(latest_bytes) - i128::from(baseline_bytes);
        let delta_bytes = delta.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64;
        out.push(HistoryChange {
            key: key.to_owned(),
            name,
            latest_bytes,
            baseline_bytes,
            delta_bytes,
        });
    }
    out.sort_by(|a, b| {
        b.delta_bytes
            .cmp(&a.delta_bytes)
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.key.cmp(&b.key))
    });
    Ok(out)
}

#[cfg(test)]
mod tests;
