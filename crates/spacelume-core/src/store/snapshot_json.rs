//! 快照 JSON 的编解码与校验（`write_snapshot`/`write_volume`/`decode_snapshot`/`valid_volume`）。
//!
//! 约定：
//! - `model` 的 DTO 统一 snake_case、区分大小写；仅支持当前版本的快照格式，不读取历史版本快照
//!   （`docs/scope.md` §3）。
//! - 解析统一走 `serde_json`，默认递归深度上限 128。
//! - 字段校验：空壳文档、负时间/越界 ticks、非盘符根路径、Id/Name 缺失、应用/卷 Id 大小写
//!   不敏感重复、根记录字节为负、缺少 `roots`/`keys` 等均拒绝。

use serde_json::Value;

use crate::error::{Result, SpacelumeError};
use crate::model::models::{Info, Snapshot, Volume};
use crate::model::paths;

/// 时间戳/刻度上限（与 .NET `DateTime.MaxValue.Ticks` 等值）。
pub const MAX_TICKS: i64 = 3_155_378_975_999_999_999;

/// 序列化快照。
pub fn write_snapshot(data: &Snapshot) -> Result<String> {
    Info::json(data)
}

/// 序列化单卷记录（写入 `scan.doc`）。
pub fn write_volume(disk: &Volume) -> Result<String> {
    Info::json(disk)
}

/// 校验卷记录：Id 非空、根为盘符路径、各时间戳不越界。
pub fn valid_volume(v: &Volume) -> bool {
    !v.id.is_empty()
        && paths::is_drive_path(&v.root)
        && v.sweep_time <= MAX_TICKS
        && v.last_seen <= MAX_TICKS
        && v.last_full <= MAX_TICKS
        && v.last_incremental <= MAX_TICKS
        && v.footprint.as_ref().is_none_or(|f| f.at <= MAX_TICKS)
        && v.changes
            .as_ref()
            .is_none_or(|c| c.compared_at <= MAX_TICKS)
}

fn bad_snapshot() -> SpacelumeError {
    SpacelumeError::InvalidData("扫描快照缺失必要信息。".to_owned())
}

/// 解析快照 JSON 并核对必要字段；不合法统一返回 `InvalidData("扫描快照缺失必要信息。")`。
pub fn decode_snapshot(doc: &str) -> Result<Snapshot> {
    let value: Value = serde_json::from_str(doc)
        .map_err(|e| SpacelumeError::InvalidData(format!("扫描快照无法读取：{e}")))?;
    let Some(object) = value.as_object() else {
        return Err(bad_snapshot());
    };
    // 不含 `volumes` 键、`saved` 为 0 或缺省、`apps`/`volumes` 为空或缺失的空壳文档视为无效
    // （空文档 `{}` 不能冒充一份空快照；字段名统一 snake_case）。
    if !object.contains_key("volumes") {
        let looks_empty = object
            .get("saved")
            .and_then(Value::as_i64)
            .is_none_or(|v| v == 0)
            && object
                .get("apps")
                .and_then(Value::as_array)
                .is_none_or(|a| a.is_empty())
            && object
                .get("volumes")
                .and_then(Value::as_array)
                .is_none_or(|a| a.is_empty());
        if looks_empty {
            return Err(bad_snapshot());
        }
    }
    let snapshot: Snapshot = serde_json::from_value(value.clone()).map_err(|_| bad_snapshot())?;
    if snapshot.saved < 0 || snapshot.saved > MAX_TICKS {
        return Err(bad_snapshot());
    }
    let mut app_ids = crate::model::ci::CiSet::new();
    for app in &snapshot.apps {
        if app.id.is_empty() || app.name.is_empty() || app.discovered > MAX_TICKS {
            return Err(bad_snapshot());
        }
        if !app_ids.insert(&app.id) {
            return Err(bad_snapshot());
        }
        for root in &app.roots {
            if !paths::is_drive_path(&root.path)
                || root.bytes.is_some_and(|b| b < 0)
                || root.scanned > MAX_TICKS
            {
                return Err(bad_snapshot());
            }
        }
    }
    // `#[serde(default)]` 会把缺失的 `roots`/`keys` 键变成空集合；这里回到原始 JSON 检查键
    // 是否存在，避免把残缺文档当成合法快照。
    if let Some(apps) = object.get("apps").and_then(Value::as_array) {
        for app in apps {
            let Some(fields) = app.as_object() else {
                return Err(bad_snapshot());
            };
            if !fields.get("roots").is_some_and(Value::is_array)
                || !fields.get("keys").is_some_and(Value::is_array)
            {
                return Err(bad_snapshot());
            }
        }
    }
    let mut volume_ids = crate::model::ci::CiSet::new();
    for volume in &snapshot.volumes {
        if !valid_volume(volume) || !volume_ids.insert(&volume.id) {
            return Err(bad_snapshot());
        }
    }
    // 卷/应用 Id 大小写不敏感去重由 CiSet 覆盖。
    Ok(snapshot)
}

#[cfg(test)]
mod tests;
