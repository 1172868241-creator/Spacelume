//! 文件索引 `update` 的计划与复用判定：`UpdatePlan`、`prepare_update_plan`（定位目标卷与
//! 扫描根、校验索引同步、计算输入指纹/重分类策略与游标起点）、`reuse_published_totals`
//! 与 `can_reuse_totals`（文件监视器重复通知时复用已发布账目的判定）。对应 `file_index.rs`
//! 的「update 计划」职责。

use rusqlite::{Connection, OptionalExtension, params};

use crate::classify::ownership::ReviewRule;
use crate::error::Result;
use crate::model::ci::ci_eq;
use crate::model::models::{Snapshot, Volume};
use crate::model::paths;
use crate::win::ChangeJournal;
use crate::win::ntfs::now_ticks;

use super::super::accounting::volume_ledger_consistent;
use super::super::db::{Store, io_other};
use super::super::package_index::volume_info;
use super::{UpdateRequest, check_storage, input_stamp, scan_revision};

/// `update` 准备阶段的计划：目标卷定位、重分类策略、游标起点与本次输入指纹。
pub(super) struct UpdatePlan {
    /// 目标卷在 `Snapshot.volumes` 中的下标。
    pub(super) target_idx: usize,
    /// 本次实际使用的扫描根目录（`test_root` 覆盖或卷根）。
    pub(super) root: String,
    /// 是否走新索引代（含缺索引/根变化时的强制重建）。
    pub(super) full: bool,
    /// 当前索引代（全量建新代后更新为新代 id）。
    pub(super) generation: i64,
    /// 本次输入指纹。
    pub(super) stamp: String,
    /// 本卷人工规则日志。
    pub(super) decisions: Vec<ReviewRule>,
    /// 上一次的规则修订号（`last` 指纹中解析出的基线，用于判断是否仅规则变化）。
    pub(super) previous: i64,
    /// 是否全量重分类所有文件。
    pub(super) reclassify: bool,
    /// 是否只需应用规则变更。
    pub(super) rules_only: bool,
    /// 归档游标 `(journal id, next)`。
    pub(super) cursor: (i64, i64),
    /// 本轮开始时间（ticks）。
    pub(super) now: i64,
}

/// `update` 准备阶段：定位目标卷与扫描根、校验索引同步、计算输入指纹/重分类策略与游标起点。
pub(super) fn prepare_update_plan(
    store: &Store,
    source: &Snapshot,
    result: &Snapshot,
    req: &UpdateRequest<'_>,
) -> Result<UpdatePlan> {
    let target_idx = result
        .volumes
        .iter()
        .position(|v| ci_eq(&v.id, req.volume))
        .ok_or_else(|| io_other("没有目标磁盘。"))?;
    let root = req
        .test_root
        .map(str::to_owned)
        .unwrap_or_else(|| result.volumes[target_idx].root.clone());
    if req.test_root.is_some() && !paths::is_drive_path(&root) {
        return Err(io_other("无效测试目录。"));
    }
    if let Some(dir) = store.directory_path() {
        check_storage(&dir.to_string_lossy())?;
    }
    let mut full = req.full;
    let g = store.head(req.volume)?;
    let existing_root: String = if g != 0 {
        store.with_conn(|conn| {
            Ok(conn
                .query_row("SELECT root FROM scan WHERE g=?1", params![g], |r| r.get(0))
                .optional()?
                .unwrap_or_default())
        })?
    } else {
        String::new()
    };
    if g == 0 || !paths::same(&root, &existing_root) {
        if req.metadata_only || !req.allow_rebuild {
            return Err(io_other("请先为本盘建立文件索引。"));
        }
        full = true;
    }
    if !full {
        let target = &result.volumes[target_idx];
        let rev = store.with_conn(|conn| scan_revision(conn, target, g))?;
        if g != target.generation || rev != target.revision {
            return Err(io_other("当前快照与索引不同步，请重新核对本盘。"));
        }
    }
    let now = now_ticks();
    let stamp = input_stamp(
        source,
        req.volume,
        req.preferences,
        store.rule_revision(req.volume)?,
    );
    let last: String = store.with_conn(|conn| {
        Ok(conn
            .query_row("SELECT stamp FROM scan WHERE g=?1", params![g], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()?
            .flatten()
            .unwrap_or_default())
    })?;
    let decisions = store.reviews(Some(req.volume))?;
    let mut reclassify = full || req.metadata_only || last != stamp;
    let mut rules_only = false;
    let mut previous: i64 = 0;
    if !full && last != stamp {
        let keys: Vec<&str> = last.split('-').collect();
        let parsed = keys.len() >= 3 && keys[keys.len() - 2].parse::<i64>().is_ok();
        if parsed {
            if let Ok(p) = keys[keys.len() - 2].parse::<i64>() {
                previous = p;
            }
            if last == input_stamp(source, req.volume, req.preferences, previous)
                && decisions.iter().any(|x| x.seq > previous)
            {
                rules_only = true;
                reclassify = false;
            }
        }
    }
    // 游标：只有完整扫描或成功重放的上界才能推进断点。
    let mut cursor = (
        result.volumes[target_idx].journal,
        result.volumes[target_idx].cursor,
    );
    if !req.metadata_only {
        if full && req.test_root.is_none() {
            let cur = ChangeJournal::current(&volume_info(&result.volumes[target_idx]))
                .unwrap_or_default();
            cursor = (cur.id, cur.next);
        } else if !full && let Some(replayed) = req.replayed {
            let target = &result.volumes[target_idx];
            if replayed.id == target.journal && replayed.next >= target.cursor {
                cursor = (replayed.id, replayed.next);
            }
        }
    }
    Ok(UpdatePlan {
        target_idx,
        root,
        full,
        generation: g,
        stamp,
        decisions,
        previous,
        reclassify,
        rules_only,
        cursor,
        now,
    })
}

/// 判断当前代是否可复用已发布的汇总（`work`/`touched` 为空且账目一致）。
fn can_reuse_totals(conn: &Connection, generation: i64, v: &Volume) -> Result<bool> {
    let dirty: i64 = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM work) OR EXISTS(SELECT 1 FROM touched)",
        [],
        |r| r.get(0),
    )?;
    if dirty != 0 {
        return Ok(false);
    }
    if v.generation != generation
        || !volume_ledger_consistent(v)
        || v.breakdown.iter().map(|p| p.files).sum::<i64>() != v.files
    {
        return Ok(false);
    }
    let roll_ok: i64 = conn.query_row(
        "SELECT coalesce(sum(bytes),0)=?2 AND coalesce(sum(files),0)=?3
 FROM roll WHERE g=?1 AND n=1",
        params![generation, v.measured, v.files],
        |r| r.get(0),
    )?;
    if roll_ok != 1 {
        return Ok(false);
    }
    let skipped: i64 = conn.query_row(
        "SELECT count(*) FROM entry INDEXED BY skipped WHERE g=?1 AND skip IS NOT NULL",
        params![generation],
        |r| r.get(0),
    )?;
    Ok(skipped == v.skipped)
}

/// 文件监视器重复通知时可复用已发布账目的判定：只有未重分类、无规则/包变更、指纹与
/// 卷状态一致、索引根相同且 `can_reuse_totals` 成立才复用。
pub(super) fn reuse_published_totals(
    store: &Store,
    target: &Volume,
    plan: &UpdatePlan,
    req: &UpdateRequest<'_>,
) -> Result<bool> {
    Ok(!plan.reclassify
        && !plan.rules_only
        && req.registered.is_none()
        && plan.stamp == target.rules_version
        && target.whole
        && !target.legacy()
        && target.index_error.is_none()
        && target.scan_error.is_none()
        && paths::same(&target.index_root, &plan.root)
        && store.with_conn(|conn| can_reuse_totals(conn, plan.generation, target))?)
}
