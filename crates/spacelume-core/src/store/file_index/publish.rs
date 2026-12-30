//! 文件索引 `update` 的发布与收尾：对应 `file_index.rs` 的「发布/收尾」职责。
//! `finalize_update_result` 检查规则变化并刷新整卷标志/保存时间/耗时/发现态；
//! `publish_update` 写回 `scan`/`head`/`dirty`/`publication` 并返回待写主库快照 JSON；
//! `cleanup_update_temp` 清掉本次更新期间在连接上创建的临时对象。

use std::time::Instant;

use rusqlite::{Connection, params};

use crate::error::Result;
use crate::model::models::Snapshot;
use crate::win::ntfs::now_ticks;

use super::super::db::{Store, io_other};
use super::super::snapshot_json::{write_snapshot, write_volume};
use super::super::volume_changes;
use super::plan::UpdatePlan;
use super::{RECOVERY_WARNING, UpdateRequest, check_storage, input_stamp};

/// 发布前收尾：若分类规则在本轮期间已变化则报错重试；刷新整卷标志、保存时间/耗时/发现态；
/// 全量时最后再检查一次磁盘空间。
pub(super) fn finalize_update_result(
    store: &Store,
    source: &Snapshot,
    result: &mut Snapshot,
    plan: &UpdatePlan,
    req: &UpdateRequest<'_>,
    timer: Instant,
) -> Result<()> {
    if plan.stamp
        != input_stamp(
            source,
            req.volume,
            req.preferences,
            store.rule_revision(req.volume)?,
        )
    {
        return Err(io_other("分类规则已更改，请重试。"));
    }
    result.whole = result
        .volumes
        .iter()
        .filter(|x| x.supported())
        .all(|x| x.generation > 0);
    result.saved = now_ticks();
    result.discovery_only = false;
    result.duration_ms = i64::try_from(timer.elapsed().as_millis()).unwrap_or(i64::MAX);
    if plan.full
        && let Some(dir) = store.directory_path()
    {
        check_storage(&dir.to_string_lossy())?;
    }
    Ok(())
}

/// 发布本次更新：写回 `scan` 的 checked/stamp/rev/doc、更新 `head`、重置/回填 `dirty`，
/// 保留与 head 同事务的最新 `publication` 快照，最后检查取消。返回待写主库的快照 JSON。
pub(super) fn publish_update(
    store: &Store,
    result: &mut Snapshot,
    plan: &UpdatePlan,
    req: &UpdateRequest<'_>,
    deferred: &[String],
) -> Result<String> {
    let target_idx = plan.target_idx;
    let rev_final = result.volumes[target_idx].revision;
    let sweep_final = result.volumes[target_idx].sweep_time;
    let scan_doc = write_volume(&result.volumes[target_idx])?;
    store.with_conn(|conn| {
        conn.execute(
            "UPDATE scan SET checked=?2,stamp=?3,rev=?4,doc=?5 WHERE g=?1",
            params![
                plan.generation,
                sweep_final,
                plan.stamp,
                rev_final,
                scan_doc
            ],
        )?;
        conn.execute(
            "INSERT INTO head(vol,g) VALUES(?1,?2) ON CONFLICT(vol) DO UPDATE SET g=excluded.g",
            params![req.volume, plan.generation],
        )?;
        if !req.metadata_only {
            conn.execute("DELETE FROM dirty WHERE vol=?1", params![req.volume])?;
            for path in deferred {
                conn.execute(
                    "INSERT OR REPLACE INTO dirty(vol,path,seq) VALUES(?1,?2,?3)",
                    params![req.volume, path, plan.now],
                )?;
            }
        }
        Ok(())
    })?;
    // WAL 下两个库不能保证一起提交。只留一份与 head 同事务的最新快照，包括首次出现的卷与
    // 应用身份。提交后不得再把结果当作「已取消」丢弃。
    result.warnings.retain(|w| w != RECOVERY_WARNING);
    let snapshot = write_snapshot(result)?;
    store.with_conn(|conn| {
        conn.execute_batch("CREATE TABLE IF NOT EXISTS publication(singleton INTEGER PRIMARY KEY CHECK(singleton=1),vol TEXT,g INTEGER,rev INTEGER,doc TEXT NOT NULL)")?;
        conn.execute(
            "INSERT OR REPLACE INTO publication VALUES(1,?1,?2,?3,?4)",
            params![req.volume, plan.generation, rev_final, snapshot],
        )?;
        Ok(())
    })?;
    req.token.check()?;
    Ok(snapshot)
}

/// 清掉本次更新期间在连接上创建的临时对象（`root_delta` 与 `volume_changes` 的触发器/表）。
pub(super) fn cleanup_update_temp(conn: &Connection) -> Result<()> {
    conn.execute_batch("DROP TABLE IF EXISTS temp.root_delta;")?;
    volume_changes::cleanup(conn)
}
