//! `assign` 侧准备与目录遍历输入：对应 `accounting.rs` 的「assign 准备/读取目录列表」职责。
//! 包含 `ParentSnapshots`/`OrderedFolders`、`prepare_assign_work`（`work` 初始化与
//! `patch_root` 判定）、`load_classifier_evidence`（分类器证据与包证据装载）与
//! `load_ordered_folders`（按深度/节点序读取 `work` 中有键目录并初始化父目录快照表）。

use std::cell::RefCell;
use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};

use crate::classify::launcher_libraries::{PlatformLocation, PlatformMember};
use crate::classify::ownership::{FolderFacts, LocalClassifier};
use crate::classify::{PackageEvidenceRow, RailEvidenceRow};
use crate::error::{Result, SpacelumeError};

use super::super::db::Store;
use super::super::package_index::{
    package_evidence_rows, platform_locations, platform_members, rail_evidence_rows,
};
use super::parents;

/// `assign` 的父目录快照表：父目录 id → (首次出现的目录序号, 已处理时的快照)。
pub(super) type ParentSnapshots = HashMap<i64, (usize, Option<FolderFacts>)>;

/// 一次 `assign` 的目录遍历输入：按深度/节点序排列的 `(目录 id, 是否分配)` 列表
/// 与父目录快照表。
pub(super) struct OrderedFolders {
    pub(super) ordered: Vec<(i64, bool)>,
    pub(super) parents_map: ParentSnapshots,
}

/// 确定是否允许复用既有根 `roll`（`patch_root`）并按 `all` 初始化 `work`：
/// 全量时把所有有键目录以 `assign=1` 写入，否则只把祖先目录以 `assign=0` 补入。
pub(super) fn prepare_assign_work(
    store: &Store,
    generation: i64,
    all: bool,
    staging: bool,
    local_refresh: bool,
) -> Result<bool> {
    let patch_root = local_refresh
        && !all
        && !staging
        && !store.with_conn(|conn| {
            Ok(conn
                .query_row("SELECT 1 FROM work WHERE n=1", [], |r| r.get::<_, i64>(0))
                .optional()?
                .is_some())
        })?;
    if all {
        store.with_conn(|conn| {
            conn.execute(
                "INSERT OR REPLACE INTO work SELECT n,1 FROM entry INDEXED BY by_level WHERE g=?1 AND folder=1 AND k<>''",
                params![generation],
            )?;
            Ok(())
        })?;
    } else {
        store.with_conn(|conn| parents(conn, generation))?;
    }
    Ok(patch_root)
}

/// 装载分类器所需的本代证据：store 回查端口、游戏/平台/包证据；全量时把已挂接包的父目录
/// 以 `assign=0` 补入 `work`。
pub(super) fn load_classifier_evidence(
    store: &Store,
    generation: i64,
    all: bool,
    classifier: &mut LocalClassifier,
) -> Result<()> {
    // 注入 store 证据端口。
    classifier.use_evidence(Box::new(super::super::index_sql::EvidenceQuery::new(
        store.clone(),
        generation,
    )));
    // 装载游戏证据。
    let rail: Vec<RailEvidenceRow> =
        store.with_conn(|conn| rail_evidence_rows(conn, generation))?;
    classifier.load_game_evidence(rail);
    // 装载平台库位置与成员。
    let locations: Vec<PlatformLocation> =
        store.with_conn(|conn| platform_locations(conn, generation))?;
    let load_error: RefCell<Option<SpacelumeError>> = RefCell::new(None);
    classifier.load_platforms(&locations, |id| {
        match store.with_conn(|conn| platform_members(conn, generation, id)) {
            Ok(members) => members,
            Err(err) => {
                // 回调内的 SQLite 异常先记下，调用结束后重新抛出（回调本身不能返回错误）。
                *load_error.borrow_mut() = Some(err);
                Vec::<PlatformMember>::new()
            }
        }
    });
    if let Some(err) = load_error.into_inner() {
        return Err(err);
    }
    // 装载包证据。
    let packages: Vec<PackageEvidenceRow> =
        store.with_conn(|conn| package_evidence_rows(conn, generation))?;
    classifier.load_package_evidence(packages);

    if all {
        store.with_conn(|conn| {
            let has_table: i64 = conn.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name='package_root' AND type='table'",
                [],
                |r| r.get(0),
            )?;
            if has_table != 0 {
                conn.execute(
                    "INSERT OR IGNORE INTO work SELECT e.p,0 FROM package_root b CROSS JOIN entry e ON b.g=e.g AND b.n=e.n WHERE b.g=?1 AND b.attached=1",
                    params![generation],
                )?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// 读取 `work` 中有键目录（`folder=1 AND k<>''`）按深度/节点序排列的 `(id, assign)` 列表，
/// 并初始化每个父目录在 `parents_map` 中的快照位置（最先遇到的序号，快照初值 `None`）。
pub(super) fn load_ordered_folders(store: &Store, generation: i64) -> Result<OrderedFolders> {
    let mut ordered: Vec<(i64, bool)> = Vec::new();
    let mut parents_map: ParentSnapshots = HashMap::new();
    store.with_conn(|conn| {
        let mut stmt = conn.prepare(
            "SELECT e.n,w.assign,e.p FROM work w CROSS JOIN entry e ON e.g=?1 AND e.n=w.n
 WHERE e.folder=1 AND e.k<>'' ORDER BY e.depth,e.n",
        )?;
        let mut rows = stmt.query(params![generation])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let assign_flag: bool = r.get::<_, i64>(1)? != 0;
            let parent: i64 = r.get(2)?;
            parents_map.insert(parent, (ordered.len(), None));
            ordered.push((id, assign_flag));
        }
        Ok(())
    })?;
    Ok(OrderedFolders {
        ordered,
        parents_map,
    })
}
