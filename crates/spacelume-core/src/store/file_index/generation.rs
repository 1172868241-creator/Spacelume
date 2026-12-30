//! 文件索引新代启动（`start_generation`）：对应 `file_index.rs` 的「新代/写入前置」职责，
//! `full` 时配置树顺序与批量元数据、清理不在 head 的代、插入 `scan` 行并提交不可见代、填充
//! `entry` 与查找表、检查磁盘空间；非全量时只设置树顺序。

use rusqlite::params;

use crate::error::Result;
use crate::model::models::{ProgressInfo, Snapshot};
use crate::model::paths;

use super::super::db::Store;
use super::super::index_reconciler::TreeSource;
use super::super::index_sql::ensure_lookups;
use super::plan::UpdatePlan;
use super::{UpdateRequest, check_storage};

/// 启动新索引代（`full` 时）：配置树顺序/批量元数据、清理不在 head 的代、插入 `scan` 行并提交
/// 不可见代、由 `tree.populate` 填充 `entry` 与建立查找表，最后再检查磁盘空间。
/// 非全量时只设置树顺序。
pub(super) fn start_generation(
    store: &Store,
    tree: &mut dyn TreeSource,
    req: &UpdateRequest<'_>,
    result: &mut Snapshot,
    plan: &mut UpdatePlan,
) -> Result<()> {
    tree.set_sequential(!req.metadata_only && store.flag("serialScan", false)?);
    if plan.full {
        let target_idx = plan.target_idx;
        let removable = result.volumes[target_idx].removable;
        let supported = result.volumes[target_idx].supported();
        let disk_root = result.volumes[target_idx].root.clone();
        tree.set_batch_metadata(
            req.test_root.is_none()
                && !tree.sequential()
                && !removable
                && supported
                && paths::same(tree.root(), &disk_root),
        );
        let workers = tree.parallelism();
        result.volumes[target_idx].scan_workers = workers;
        store.drop_old(req.volume, req.token)?;
        store.begin_immediate()?;
        let inserted = store.with_conn(|conn| {
            conn.execute(
                "INSERT INTO scan(g,vol,root,full) VALUES(
                    CASE WHEN ?3>coalesce((SELECT seq FROM sqlite_sequence WHERE name='scan'),0) THEN ?3+1 END,
                    ?1,?2,?4)",
                params![
                    req.volume,
                    plan.root,
                    result.volumes[target_idx].generation,
                    plan.now
                ],
            )?;
            Ok(conn.last_insert_rowid())
        });
        let new_g = match inserted {
            Ok(v) => {
                store.commit()?;
                v
            }
            Err(err) => {
                store.rollback();
                return Err(err);
            }
        };
        plan.generation = new_g;
        tree.populate(store, plan.generation, req.progress)?;
        store.with_conn(|conn| ensure_lookups(conn))?;
        if let Some(report) = req.progress {
            report(ProgressInfo {
                stage: "准备归属分析".to_owned(),
                detail: "目录读取完毕，正在核对标记与占用".to_owned(),
                ..ProgressInfo::default()
            });
        }
        if let Some(dir) = store.directory_path() {
            check_storage(&dir.to_string_lossy())?;
        }
    }
    Ok(())
}
