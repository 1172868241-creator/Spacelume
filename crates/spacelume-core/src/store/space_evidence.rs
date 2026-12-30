//! 本程序自有数据占用的统计：`MeasureSelf` / `ManagerFootprint`（`docs/scope.md` §4.4）。
//!
//! 单库文件名口径（活动库名 = `store.file_name()`）：
//! - 活动库名本身与历史主库名 `space.db` → `Main`（在 `ManagerFootprint.main` 累计；独立索引的
//!   `Index` 口径在单库下为空）；
//! - `<活动库名>-wal|-shm|-journal`（以及历史 `space.db-*`/`index*.db-*` 日志名）→ `Journal`；
//! - `before-v<数字>-<数字>-<6或32位hex>.db` → `Archive`；
//! - `index.db` / `index-<32hex>.db`（历史独立索引文件命名）→ `Historical`。
//!
//! 返回 `Result<Option<ManagerFootprint>>`：数据目录不在本卷索引范围或不在同一卷根下时返回
//! `Ok(None)`；取消错误向上传播，其余可恢复错误返回 `Skipped+1` 的降级读数。

use rusqlite::{OptionalExtension, params};

use crate::error::Result;
use crate::model::ci::CiSet;
use crate::model::models::{ManagerFootprint, Volume};
use crate::model::paths;
use crate::win::ntfs::{self, FileFact, now_ticks};
use crate::win::{CancelToken, is_cancelled_error};

use super::db::{Store, io_other};

/// 自有数据文件的类别（`measure_self` 按类别累计到 `ManagerFootprint` 各字段）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnedFileKind {
    /// 主库（含历史主库名 `space.db`）。
    Main,
    /// 独立索引库（单库模式下无独立文件，该类别恒为空）。
    Index,
    /// `-wal`/`-shm`/`-journal` 伴随日志。
    Journal,
    /// 迁移/升级备份 `before-v*.db`。
    Archive,
    /// 历史独立索引 `index-<32hex>.db` / `index.db`。
    Historical,
}

fn all_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn all_hex(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 匹配 `before-v<数字>-<数字>-<6 或 32 位 hex>.db`（忽略大小写）。
fn is_archive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some(mid) = lower.strip_prefix("before-v") else {
        return false;
    };
    let Some(mid) = mid.strip_suffix(".db") else {
        return false;
    };
    let parts: Vec<&str> = mid.split('-').collect();
    if parts.len() != 3 {
        return false;
    }
    all_ascii_digits(parts[0])
        && all_ascii_digits(parts[1])
        && all_hex(parts[2])
        && (parts[2].len() == 6 || parts[2].len() == 32)
}

/// 匹配 `index.db` 或 `index-<32 位 hex>.db`（忽略大小写）。
fn is_history_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower == "index.db" {
        return true;
    }
    match lower
        .strip_prefix("index-")
        .and_then(|s| s.strip_suffix(".db"))
    {
        Some(hex) => hex.len() == 32 && all_hex(hex),
        None => false,
    }
}

fn is_journal_name(name: &str, active: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some((base, suffix)) = lower.rsplit_once(".db-") else {
        return false;
    };
    if !matches!(suffix, "wal" | "shm" | "journal") {
        return false;
    }
    let active_lower = active.to_ascii_lowercase();
    let active_base = active_lower.strip_suffix(".db").unwrap_or(&active_lower);
    if base == active_base || base == "space" {
        return true;
    }
    // 历史独立索引 index.db / index-<32hex>.db 的伴随日志
    if base == "index" {
        return true;
    }
    match base.strip_prefix("index-") {
        Some(hex) => hex.len() == 32 && all_hex(hex),
        None => false,
    }
}

/// 判定自有数据文件的类别：按文件名与活动库名归类，未识别返回 `None`。
pub fn kind_of_data(file: &str, active: &str) -> Option<OwnedFileKind> {
    if file.eq_ignore_ascii_case(active) {
        return Some(OwnedFileKind::Main);
    }
    if file.eq_ignore_ascii_case("space.db") {
        // 主库名 `space.db`：若活动库就是它则上面已返回 Main；否则同样按 Main 归类。
        return Some(OwnedFileKind::Main);
    }
    if is_journal_name(file, active) {
        return Some(OwnedFileKind::Journal);
    }
    if is_archive_name(file) {
        return Some(OwnedFileKind::Archive);
    }
    if is_history_name(file) {
        return Some(OwnedFileKind::Historical);
    }
    None
}

/// 打开句柄、核对最终路径后返回文件事实。
fn checked_fact(path: &str) -> Result<FileFact> {
    let handle = ntfs::open(path)?;
    let final_path = ntfs::final_name(&handle)?;
    if !ntfs::same(&final_path, path) {
        return Err(io_other("文件实际路径不符。"));
    }
    ntfs::fact_handle(&handle, path)
}

/// 统计本程序数据目录里的自有文件占用；
/// 数据目录不在本卷索引范围内或不在同一卷根下时返回 `Ok(None)`。
pub fn measure_self(
    store: &Store,
    disk: &Volume,
    seen: &mut CiSet,
    token: &CancelToken,
) -> Result<Option<ManagerFootprint>> {
    let Some(area_path) = store.directory_path() else {
        return Ok(None);
    };
    let area = area_path.to_string_lossy().into_owned();
    if !paths::inside(&area, &disk.index_root) || !paths::same(&disk.root, &paths::root_of(&area)) {
        return Ok(None);
    }
    let at = now_ticks();
    let active = store.file_name();
    let mut totals = ManagerFootprint {
        at,
        ..ManagerFootprint::default()
    };
    let outcome: Result<()> = (|| -> Result<()> {
        if ntfs::safe_parents(&area, true).is_err()
            || ntfs::volume_at(&area).map(|v| v.id).ok().as_deref() != Some(disk.id.as_str())
        {
            return Err(io_other("数据目录已变化。"));
        }
        let identity = checked_fact(&area)?.tag_key();
        for item in ntfs::enumerate(&area)? {
            token.check()?;
            if item.directory() || item.indirect() {
                continue;
            }
            let file_name = paths::file_name(&item.path);
            let Some(category) = kind_of_data(file_name, &active) else {
                continue;
            };
            match checked_fact(&item.path) {
                Ok(f) => {
                    if f.folder() {
                        continue;
                    }
                    let key = f.tag_key();
                    if !seen.insert(&key) {
                        continue;
                    }
                    match category {
                        OwnedFileKind::Main => totals.main += f.allocated,
                        OwnedFileKind::Index => totals.index += f.allocated,
                        OwnedFileKind::Journal => totals.journals += f.allocated,
                        OwnedFileKind::Archive => totals.archives += f.allocated,
                        OwnedFileKind::Historical => totals.historical += f.allocated,
                    }
                    let counted = store.with_conn(|conn| {
                        let hit: Option<i64> = conn
                            .query_row(
                                "SELECT 1 FROM entry INDEXED BY by_identity WHERE g=?1 AND k=?2 AND k<>'' AND bill>0 LIMIT 1",
                                params![disk.generation, key],
                                |r| r.get(0),
                            )
                            .optional()?;
                        Ok(hit.is_some())
                    });
                    match counted {
                        Ok(true) => totals.already_counted += f.allocated,
                        Ok(false) => {}
                        Err(err) if is_cancelled_error(&err) => return Err(err),
                        Err(_) => totals.skipped += 1,
                    }
                }
                Err(err) if is_cancelled_error(&err) => return Err(err),
                Err(_) => totals.skipped += 1,
            }
        }
        if checked_fact(&area)?.tag_key() != identity {
            return Err(io_other("采样时数据目录已替换。"));
        }
        Ok(())
    })();
    match outcome {
        Ok(()) => Ok(Some(totals)),
        Err(err) if is_cancelled_error(&err) => Err(err),
        Err(err) => {
            tracing::warn!(error = %err, "统计本程序数据占用失败，使用降级读数");
            Ok(Some(ManagerFootprint {
                at: totals.at,
                skipped: totals.skipped + 1,
                ..ManagerFootprint::default()
            }))
        }
    }
}

#[cfg(test)]
mod tests;
