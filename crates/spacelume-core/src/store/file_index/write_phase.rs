//! 文件索引 `update` 的写事务阶段：对应 `file_index.rs` 的「写入/账目/卷事实」职责。
//! `prepare_write_phase` 准备 `work`/事件重放/增量对账/包合并/仅规则变更目标；
//! `run_assign_phase` 执行归属分类落库；`refresh_target_volume`、`settle_target_ledger`、
//! `refresh_volume_facts`、`apply_volume_changes` 写回卷读数与账目、刷新卷事实、
//! 对比并写回卷修订变化。

use std::collections::HashSet;

use rusqlite::{OptionalExtension, params};

use crate::classify::LocalClassifier;
use crate::classify::ownership::{Definitions, ReviewRule};
use crate::error::Result;
use crate::model::ci::{CiSet, ci_eq};
use crate::model::models::{ProgressInfo, Snapshot};
use crate::win::ntfs::now_ticks;

use super::super::accounting::{account, assign, begin_work, verify_volume_ledger};
use super::super::db::{Store, invalid_data, io_other};
use super::super::index_reconciler::{
    TreeSource, reconcile, replay_during_scan, scope, touch_branch,
};
use super::super::package_index::merge_registered;
use super::super::space_evidence::measure_self;
use super::super::volume_changes::{self, compare as compare_changes};
use super::plan::UpdatePlan;
use super::{UpdateRequest, check_storage};

/// 写事务开始后的准备：清 `work/touched`、开启 `volume_changes` 捕获、重放扫描期间事件、
/// 增量核对变化目录、合并已注册包，并在 `rules_only` 时重建受影响目录的 `work`/分支提示。
/// 返回全量扫描期间事件重放留下的待核对目录（`deferred`）。
pub(super) fn prepare_write_phase(
    store: &Store,
    tree: &mut dyn TreeSource,
    req: &UpdateRequest<'_>,
    result: &mut Snapshot,
    plan: &UpdatePlan,
    during: &Option<Vec<String>>,
) -> Result<Vec<String>> {
    store.with_conn(|conn| begin_work(conn))?;
    store.with_conn(|conn| volume_changes::begin(conn, plan.full))?;
    let mut pending: Vec<String> = req.changed.to_vec();
    let mut deferred: Vec<String> = Vec::new();
    if let Some(during) = during
        && !during.is_empty()
    {
        deferred =
            store.with_conn(|conn| replay_during_scan(conn, plan.generation, tree, during))?;
    }
    if !plan.full && !req.metadata_only {
        pending.extend(store.pending_dirty(req.volume)?);
        let scope_paths = store.with_conn(|conn| scope(conn, plan.generation, tree, &pending))?;
        result.volumes[plan.target_idx].last_scope_count =
            i32::try_from(scope_paths.len()).unwrap_or(i32::MAX);
        if let Some(report) = req.progress {
            report(ProgressInfo {
                stage: "核对变化的目录".to_owned(),
                detail: format!(
                    "{} · {} 处",
                    result.volumes[plan.target_idx].name(),
                    scope_paths.len()
                ),
                ..ProgressInfo::default()
            });
        }
        store.with_conn(|conn| reconcile(conn, plan.generation, tree, &scope_paths))?;
    }
    if !req.metadata_only
        && let Some(registered) = req.registered
    {
        let stats = store.with_conn(|conn| {
            merge_registered(conn, plan.generation, tree, registered, req.progress)
        })?;
        result.volumes[plan.target_idx].packages = Some(stats);
    }
    if plan.rules_only {
        apply_rule_only_targets(store, plan.generation, &plan.decisions, plan.previous)?;
    }
    Ok(deferred)
}

/// `rules_only` 路径：对规则日志中新增规则命中的、未跳过且有身份键的目录/文件，目录走
/// `touch_branch` 标记分支，文件则把其父目录以 `work(n,1)` 重新加入本轮分类。
pub(super) fn apply_rule_only_targets(
    store: &Store,
    generation: i64,
    decisions: &[ReviewRule],
    previous: i64,
) -> Result<()> {
    let mut seen: HashSet<String> = HashSet::new();
    let changed_keys: Vec<String> = decisions
        .iter()
        .filter(|x| x.seq > previous)
        .map(|x| x.key.clone())
        .filter(|k| seen.insert(k.clone()))
        .collect();
    let mut hits: Vec<(i64, i64, bool)> = Vec::new();
    for key in &changed_keys {
        store.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT n,p,folder FROM entry INDEXED BY by_identity WHERE g=?1 AND k=?2 AND k<>'' AND skip IS NULL",
            )?;
            let rows = stmt.query_map(params![generation, key], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)? != 0,
                ))
            })?;
            for row in rows {
                hits.push(row?);
            }
            Ok(())
        })?;
    }
    for (id, parent, folder) in hits {
        if folder {
            store.with_conn(|conn| touch_branch(conn, generation, id))?;
        } else {
            store.with_conn(|conn| {
                conn.execute("INSERT OR REPLACE INTO work VALUES(?1,1)", params![parent])?;
                Ok(())
            })?;
        }
    }
    Ok(())
}

/// 运行归属分类与落库（`assign`）：把分类器、归属定义与记账上下文绑定到本次更新的索引代。
pub(super) fn run_assign_phase(
    store: &Store,
    source: &Snapshot,
    result: &mut Snapshot,
    plan: &UpdatePlan,
    req: &UpdateRequest<'_>,
) -> Result<()> {
    let target_idx = plan.target_idx;
    let mut classifier = LocalClassifier::new(
        source,
        &result.volumes[target_idx],
        &plan.root,
        req.preferences,
        &plan.decisions,
        req.areas,
    )?;
    let mut repo = store.clone();
    let mut defs = Definitions::new(&mut repo, plan.generation, !plan.reclassify)?;
    let local_refresh = !req.metadata_only
        && !plan.rules_only
        && req.registered.is_none()
        && plan.stamp == result.volumes[target_idx].rules_version;
    let context = super::super::accounting::AssignContext {
        store,
        generation: plan.generation,
        all: plan.reclassify,
        staging: plan.full,
        token: req.token,
        progress: req.progress,
        local_refresh,
    };
    assign(&mut classifier, &mut defs, &context)?;
    Ok(())
}

/// 把本次核对得到的空间读数、时间戳、索引根/指纹/游标与递增后的修订号写回目标卷，
/// 并清除已有的索引错误；`metadata_only` 时不改扫描时间与 `last_scope_count`。
pub(super) fn refresh_target_volume(
    store: &Store,
    tree: &mut dyn TreeSource,
    req: &UpdateRequest<'_>,
    result: &mut Snapshot,
    plan: &UpdatePlan,
) -> Result<()> {
    req.token.check()?;
    if let Some(dir) = store.directory_path() {
        check_storage(&dir.to_string_lossy())?;
    }
    let now_vol = tree.check_volume()?;
    let target_idx = plan.target_idx;
    {
        let target = &mut result.volumes[target_idx];
        target.adopt_space(&now_vol);
        if !req.metadata_only {
            target.sweep_time = now_ticks();
            target.last_incremental = if plan.full { 0 } else { target.sweep_time };
            if plan.full {
                target.last_scope_count = 0;
            }
        }
        target.last_full = store.with_conn(|conn| {
            Ok(conn
                .query_row(
                    "SELECT full FROM scan WHERE g=?1",
                    params![plan.generation],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(0))
        })?;
        target.index_root = plan.root.clone();
        target.rules_version = plan.stamp.clone();
        target.journal = plan.cursor.0;
        target.cursor = plan.cursor.1;
        let rev: i64 = store.with_conn(|conn| {
            Ok(conn
                .query_row(
                    "SELECT rev FROM scan WHERE g=?1",
                    params![plan.generation],
                    |r| r.get::<_, Option<i64>>(0),
                )
                .optional()?
                .flatten()
                .unwrap_or(0))
        })?;
        target.revision = rev.saturating_add(1);
        target.index_error = None;
    }
    Ok(())
}

/// 结算目标卷账目：复用路径校验卷账目并刷新应用根扫描时间；否则执行 `account`。
/// 之后核对 `metadata_only` 前后计量不变，以及整卷已用空间不小于文件计量（必要时重读卷空间）。
pub(super) fn settle_target_ledger(
    store: &Store,
    source: &Snapshot,
    result: &mut Snapshot,
    plan: &UpdatePlan,
    req: &UpdateRequest<'_>,
    tree: &mut dyn TreeSource,
    reuse: bool,
) -> Result<()> {
    let target_idx = plan.target_idx;
    if reuse {
        verify_volume_ledger(&result.volumes[target_idx])?;
        let sweep = result.volumes[target_idx].sweep_time;
        for app in result.apps.iter_mut() {
            for r in app.roots.iter_mut() {
                if ci_eq(&r.vol_id, req.volume) && !r.historical && !r.requires_review {
                    r.scanned = sweep;
                }
            }
        }
    } else {
        store.with_conn(|conn| {
            account(conn, plan.generation, result, target_idx, plan.reclassify)
        })?;
    }
    if req.metadata_only
        && result.volumes[target_idx].measured
            != source.drive(req.volume).map(|v| v.measured).unwrap_or(0)
    {
        return Err(invalid_data(
            "分类调整前后的文件占用不一致，保留上一版结果。",
        ));
    }
    if result.volumes[target_idx].whole_volume_known()
        && result.volumes[target_idx].measured > result.volumes[target_idx].used()
    {
        let now_vol = tree.check_volume()?;
        let target = &mut result.volumes[target_idx];
        target.adopt_space(&now_vol);
        if target.whole_volume_known() && target.measured > target.used() {
            return Err(io_other(&format!(
                "计量不一致，文件占用超过卷已用 {} 字节。保留上次结果，请复核。",
                target.measured - target.used()
            )));
        }
        target.scan_error = None;
    }
    Ok(())
}

/// 更新目标卷的测量记录与延迟核对标记，并按条件采样自身占用足迹（`footprint`）。
pub(super) fn refresh_volume_facts(
    store: &Store,
    result: &mut Snapshot,
    plan: &UpdatePlan,
    req: &UpdateRequest<'_>,
    deferred: &[String],
) -> Result<()> {
    let target = &mut result.volumes[plan.target_idx];
    if !req.metadata_only {
        target.last_measured_used = if target.whole_volume_known() {
            Some(target.used())
        } else {
            None
        };
        target.last_measured_reserve = target.capacity.as_ref().and_then(|c| c.reserved);
        target.deferred_folders = i32::try_from(deferred.len()).unwrap_or(i32::MAX);
        target.needs_check = !deferred.is_empty();
    }
    let need_footprint = !req.metadata_only
        && (plan.full
            || target.footprint.is_none()
            || plan
                .now
                .saturating_sub(target.footprint.as_ref().map(|f| f.at).unwrap_or(0))
                >= 2 * 60 * 10_000_000);
    if need_footprint {
        let mut seen = CiSet::new();
        let fp = measure_self(store, target, &mut seen, req.token)?;
        target.footprint = fp;
    }
    Ok(())
}

/// 对比更新前后卷的差异并写回 `result.volumes[target_idx].changes`。
pub(super) fn apply_volume_changes(
    store: &Store,
    source: &Snapshot,
    result: &mut Snapshot,
    plan: &UpdatePlan,
    req: &UpdateRequest<'_>,
) -> Result<()> {
    let target_idx = plan.target_idx;
    let changes = {
        let before = source.drive(req.volume);
        let after = &result.volumes[target_idx];
        store.with_conn(|conn| {
            compare_changes(
                conn,
                before.unwrap_or(after),
                after,
                plan.full,
                req.metadata_only,
            )
        })?
    };
    result.volumes[target_idx].changes = Some(changes);
    Ok(())
}
