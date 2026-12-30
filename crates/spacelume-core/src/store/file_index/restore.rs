//! 文件索引恢复辅助：对应 `file_index.rs` 中 `Store::restore` 的「恢复/发布副本」职责。
//! `ahead_of` 判断快照/索引代与修订先后；`restore_publication` 在主库快照落后而同代同修订时
//! 用 `publication` 恢复副本替换（并校验不倒退）；`store_back` 把处理后的卷写回工作副本。

use rusqlite::{Connection, OptionalExtension};

use crate::error::Result;
use crate::model::models::{Snapshot, Volume};

use super::super::db::invalid_data;
use super::super::snapshot_json::decode_snapshot;

/// 判断快照中的卷是否领先于给定的索引代/修订（代或修订更大）。
pub(super) fn ahead_of(current: &Volume, generation: i64, revision: i64) -> bool {
    current.generation > generation
        || (current.generation == generation && current.revision > revision)
}

/// 主库快照落后而同代同修订时，用 `publication` 里的恢复副本替换（并校验不倒退）。
pub(super) fn restore_publication(conn: &Connection, data: &mut Snapshot) -> Result<()> {
    let exists: i64 = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='publication')",
        [],
        |r| r.get(0),
    )?;
    if exists == 0 {
        return Ok(());
    }
    let mut rows: Vec<(String, i64, i64, Option<i64>)> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT p.vol,p.g,p.rev,s.full FROM publication p JOIN head h ON p.vol=h.vol AND p.g=h.g
                JOIN scan s ON s.g=p.g AND s.vol=p.vol AND s.rev=p.rev WHERE p.singleton=1",
        )?;
        let mut r = stmt.query([])?;
        while let Some(row) = r.next()? {
            rows.push((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?));
        }
    }
    for (id, g, rev, full) in rows {
        let full = full.unwrap_or(0);
        if let Some(current) = data.drive(&id)
            && (ahead_of(current, g, rev)
                || (current.generation == g
                    && (current.revision == rev
                        || (current.last_full != 0 && current.last_full != full))))
        {
            continue;
        }
        let doc: Option<String> = conn
            .query_row("SELECT doc FROM publication WHERE singleton=1", [], |r| {
                r.get(0)
            })
            .optional()?;
        let doc = doc.ok_or_else(|| invalid_data("恢复副本内容无效。"))?;
        let saved = decode_snapshot(&doc)?;
        let published = saved
            .drive(&id)
            .ok_or_else(|| invalid_data("恢复副本内容无效。"))?;
        if published.generation != g
            || published.revision != rev
            || (published.last_full != 0 && published.last_full != full)
        {
            return Err(invalid_data("恢复副本内容无效。"));
        }
        for prior in data.volumes.iter().filter(|v| v.generation > 0) {
            let Some(next) = saved.drive(&prior.id) else {
                return Err(invalid_data("恢复副本缺少主库已发布的结果。"));
            };
            if ahead_of(prior, next.generation, next.revision)
                || (next.generation == prior.generation
                    && prior.last_full != 0
                    && next.last_full != prior.last_full)
            {
                return Err(invalid_data("恢复副本缺少主库已发布的结果。"));
            }
        }
        data.volumes = saved.volumes;
        data.apps = saved.apps;
        data.saved = saved.saved;
        data.warnings = saved.warnings;
        data.whole = saved.whole;
        data.duration_ms = saved.duration_ms;
        data.discovery_only = saved.discovery_only;
    }
    Ok(())
}

/// 把处理后的卷写回工作副本：`recovering` 存在则改它，否则改 `data`。
pub(super) fn store_back(
    recovering: &mut Option<Snapshot>,
    data: &mut Snapshot,
    index: usize,
    volume: Volume,
) {
    match recovering {
        Some(rec) => rec.volumes[index] = volume,
        None => data.volumes[index] = volume,
    }
}
