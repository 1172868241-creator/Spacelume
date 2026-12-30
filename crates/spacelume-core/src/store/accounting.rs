//! 归属分类落库（`assign`）、硬链接去重/同步（`resolve_links`）、目录汇总（`summarize`）与
//! 卷账目（`account`）。
//!
//! 约定：
//! - 分类所需的证据由本模块先查库得到行，再喂给分类器（纯数据入口，分类器不直接访问 store）。
//! - 分类器持有 `Box<dyn EvidenceSource>` 并向 store 回查证据，因此 `assign` 通过 `Store` 的
//!   公开加锁方法逐步读写，**不**在一次加锁里跑完整轮分类（避免同一连接重入死锁）；
//!   事务边界由 `update` 通过显式 `BEGIN IMMEDIATE`/`COMMIT` 维持。
//! - 不做中途提交：新代在发布前不可见，单事务失败整体回滚（大规模全量扫描的长事务可能增大
//!   WAL，后续性能调优再评估）。
//! - `account` 不执行隐私空间清理与图标/缩略图匹配（相应功能不在范围内），也不写入
//!   `StoragePart` 中已移除的 `Artwork*`/`PackageLocations` 字段；字符串比较统一用
//!   `ci_eq`/`ci_key`。
//! - 卷账目守恒校验在 `account` 末尾内联为 [`verify_volume_ledger`]。

use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};

use crate::classify::ownership::{Definitions, IndexedChild, LocalClassifier};
use crate::error::Result;
use crate::model::models::{ProgressInfo, Snapshot, Volume};
use crate::win::CancelToken;

use super::db::{Store, invalid_data};

mod assign_setup;
mod folders;
mod links;
mod rows;
mod summary;
mod verify;

use assign_setup::{
    OrderedFolders, load_classifier_evidence, load_ordered_folders, prepare_assign_work,
};
use folders::{
    ChildBatch, apply_child_decisions, classify_boundary_folder, load_children, load_folder_entry,
    store_folder_snapshot, sync_dir_tag, sync_protect_marker, take_parent_snapshot,
};
use links::resolve_links;
use rows::{accumulate_overview_rows, mark_platform_parent_roots, prepare_app_roots};
use summary::{BRANCH_TOTALS, apply_root_delta};
use verify::{finalize_volume_account, verify_entry_totals};

pub use verify::verify_volume_ledger;
pub(crate) use verify::volume_ledger_consistent;

/// `more:<kind>` 之前保留的位置数。
pub const POSITION_LIMIT: i32 = 180;

/// 创建/清空 `work` 与 `touched` 临时表。
pub fn begin_work(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS work(n INTEGER PRIMARY KEY,assign INTEGER NOT NULL);
CREATE TEMP TABLE IF NOT EXISTS touched(k TEXT PRIMARY KEY) WITHOUT ROWID;
DELETE FROM work; DELETE FROM touched;",
    )?;
    Ok(())
}

/// 把 `work` 中节点的祖先目录以 `assign=0` 补入。
pub fn parents(conn: &Connection, generation: i64) -> Result<()> {
    conn.execute(
        "WITH RECURSIVE ancestors(n) AS (
 SELECT n FROM work UNION SELECT e.p FROM ancestors a CROSS JOIN entry e ON e.g=?1 AND e.n=a.n WHERE e.p>0)
INSERT OR IGNORE INTO work SELECT n,0 FROM ancestors",
        params![generation],
    )?;
    Ok(())
}

/// `assign` 中除分类器以外的上下文。
///
/// - `all` = 全量重分类；`staging` = 全新索引代；
/// - 调用方须已开启写事务并持有写者互斥，并保证 `classifier` 与 `defs` 来自同一次更新。
#[derive(Clone, Copy)]
pub struct AssignContext<'a> {
    pub store: &'a Store,
    pub generation: i64,
    pub all: bool,
    pub staging: bool,
    pub token: &'a CancelToken,
    pub progress: Option<&'a dyn Fn(ProgressInfo)>,
    pub local_refresh: bool,
}

/// 按深度顺序分类所有 `work` 目录并汇总；调用方须已开启写事务并持有写者互斥。
pub fn assign(
    classifier: &mut LocalClassifier,
    defs: &mut Definitions,
    context: &AssignContext<'_>,
) -> Result<()> {
    let AssignContext {
        store,
        generation,
        all,
        staging,
        token,
        progress,
        local_refresh,
    } = *context;
    let mut patch_root = prepare_assign_work(store, generation, all, staging, local_refresh)?;
    load_classifier_evidence(store, generation, all, classifier)?;

    let OrderedFolders {
        ordered,
        mut parents_map,
    } = load_ordered_folders(store, generation)?;

    let mut children: Vec<IndexedChild> = Vec::new();
    let mut last_progress = Instant::now();
    let mut count: usize = 0;
    let mut steps: u64 = 0;
    let mut repo: Store = store.clone();
    let total_dirs = ordered.len();

    for (pos, &(id, assign_flag)) in ordered.iter().enumerate() {
        token.check()?;
        let (mut folder, last_tag) = load_folder_entry(store, generation, id)?;
        let parent = take_parent_snapshot(&mut parents_map, &folder, pos);
        if !assign_flag {
            classify_boundary_folder(
                classifier,
                defs,
                &mut repo,
                &mut folder,
                parent.as_ref(),
                last_tag,
            )?;
            store_folder_snapshot(&mut parents_map, &folder);
            continue;
        }
        children.clear();
        // 增量通过键维护 touched。全量只有人工规则和文件登记需要解码每个子项的身份字符串。
        let read_keys = !all || classifier.needs_child_keys(&mut folder);
        let fresh = staging && all && !read_keys;
        load_children(store, generation, id, fresh, &mut children, token)?;
        classifier.decide_folder(&mut folder, parent.as_ref(), &children);
        store_folder_snapshot(&mut parents_map, &folder);
        sync_protect_marker(store, generation, id, &folder)?;
        let dir_tag = defs.index(&mut repo, folder.boundary.as_ref())?;
        sync_dir_tag(store, generation, id, dir_tag, last_tag)?;
        {
            let mut batch = ChildBatch {
                classifier: &mut *classifier,
                defs: &mut *defs,
                repo: &mut repo,
                folder: &mut folder,
                dir_tag,
            };
            apply_child_decisions(
                store, generation, all, token, &mut batch, &children, &mut steps,
            )?;
        }
        count += 1;
        if last_progress.elapsed() >= Duration::from_millis(220) {
            if let Some(report) = progress {
                report(ProgressInfo {
                    stage: "在本机识别归属".to_owned(),
                    caption: format!("{count} / {total_dirs}"),
                    progress: Some(count as f64 / total_dirs as f64),
                    ..ProgressInfo::default()
                });
            }
            last_progress = Instant::now();
        }
    }

    if resolve_links(store, generation, defs, all, token, &mut repo)? {
        patch_root = false;
    }
    if !all {
        store.with_conn(|conn| parents(conn, generation))?;
    }
    summarize(store, generation, token, progress, patch_root)?;
    Ok(())
}

/// 按深度倒序重算 `work` 中所有目录的 `roll`（文件按 `bill` 归属、子目录 roll 累加）。
pub fn summarize(
    store: &Store,
    generation: i64,
    token: &CancelToken,
    progress: Option<&dyn Fn(ProgressInfo)>,
    patch_root: bool,
) -> Result<()> {
    store.with_conn(|conn| {
        conn.execute_batch("DROP TABLE IF EXISTS temp.root_delta;")?;
        Ok(())
    })?;
    let ids: Vec<i64> = store.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT e.n FROM work w CROSS JOIN entry e ON e.g=?1 AND e.n=w.n WHERE e.folder=1 ORDER BY e.depth DESC",
        )?;
        let rows = stmt.query_map(params![generation], |r| r.get::<_, i64>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    })?;
    let has_root_offset = store.with_conn(|conn| {
        Ok(conn
            .query_row(
                "SELECT 1 FROM roll WHERE g=?1 AND n=1 LIMIT 1 OFFSET 512",
                params![generation],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some())
    })?;
    let patch_root = patch_root
        && ids.len() > 1
        && ids.len() <= 128
        && ids.last() == Some(&1)
        && has_root_offset;
    if patch_root {
        store.with_conn(|conn| {
            conn.execute_batch(
                "CREATE TEMP TABLE root_delta(t INTEGER PRIMARY KEY,bytes INTEGER,logical INTEGER,files INTEGER);",
            )?;
            conn.execute(
                &format!(
                    "INSERT INTO root_delta(t,bytes,logical,files) {BRANCH_TOTALS}"
                ),
                params![generation],
            )?;
            Ok(())
        })?;
    }
    let mut sw = Instant::now();
    for dir in ids {
        token.check()?;
        if patch_root && dir == 1 {
            let applied = store.with_conn(|conn| apply_root_delta(conn, generation))?;
            if applied {
                continue;
            }
        }
        store.with_conn(|conn| {
            conn.execute(
                "DELETE FROM roll WHERE g=?1 AND n=?2",
                params![generation, dir],
            )?;
            conn.execute(
                "INSERT INTO roll(g,n,t,bytes,logical,files)
SELECT ?1,?2,t,sum(bytes),sum(logical),sum(files) FROM (
 SELECT bill t,bytes,logical,1 files FROM entry INDEXED BY by_parent WHERE g=?1 AND p=?2 AND bill>0
 UNION ALL
 SELECT r.t,r.bytes,r.logical,r.files FROM entry c INDEXED BY by_parent CROSS JOIN roll r ON r.g=c.g AND r.n=c.n
 WHERE c.g=?1 AND c.p=?2 AND c.folder=1
) GROUP BY t;",
                params![generation, dir],
            )?;
            Ok(())
        })?;
        if sw.elapsed() >= Duration::from_millis(240) {
            if let Some(report) = progress {
                report(ProgressInfo {
                    stage: "核对目录与磁盘用量".to_owned(),
                    detail: "按文件身份去重".to_owned(),
                    caption: "正在汇总目录".to_owned(),
                    ..ProgressInfo::default()
                });
            }
            sw = Instant::now();
        }
    }
    Ok(())
}

/// 把卷根 `roll n=1` 的逐归属计量写回快照（卷的分类拆解/已用/共享/文件数/`packages` 统计，
/// 以及应用的各根位置字节/状态/自动发现根），并在 `verify_all` 时独立复核单实体守恒。
pub fn account(
    conn: &Connection,
    generation: i64,
    snapshot: &mut Snapshot,
    volume_index: usize,
    verify_all: bool,
) -> Result<()> {
    let (volumes, apps) = (&mut snapshot.volumes[..], &mut snapshot.apps[..]);
    let Some(v_opt) = volumes.get_mut(volume_index) else {
        return Err(invalid_data("索引账目缺少目标卷。"));
    };
    let v: &mut Volume = v_opt;
    let mut roots = prepare_app_roots(conn, generation, apps, &v.id, v.sweep_time)?;
    v.pending_bytes = 0;
    v.conflict_bytes = 0;
    v.shared_count = 0;
    v.shared = 0;
    v.unresolved_games = 0;
    let (totals, parts) = accumulate_overview_rows(conn, generation, v, apps, &mut roots)?;
    mark_platform_parent_roots(apps, &v.id);
    if verify_all {
        verify_entry_totals(conn, generation, totals.measured, totals.files)?;
    }
    finalize_volume_account(conn, generation, v, &parts, &totals)?;
    Ok(())
}
