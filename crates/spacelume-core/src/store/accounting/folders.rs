//! 目录读取与子项决策落库：对应 `accounting.rs` 的「读取目录与子项」职责。
//! 包含 `load_folder_entry`（读取单目录 `FolderFacts`）、`take_parent_snapshot`/
//! `store_folder_snapshot`（父目录快照表读写）、`classify_boundary_folder`（祖先/非分配
//! 目录的归属边界与位置范围）、`load_children`（读取直接子项）、`sync_protect_marker`/
//! `sync_dir_tag`（写回保护标记与目录归属 id）、`ChildBatch` 与 `apply_child_decisions`
//! （非目录子项逐项归属并写回 `entry.tag/bill`）。

use rusqlite::params;

use crate::classify::ownership::{Definitions, FolderFacts, IndexedChild, LocalClassifier};
use crate::error::Result;
use crate::win::CancelToken;

use super::super::db::{Store, invalid_data};
use super::super::index_writes::assign_entries;
use super::assign_setup::ParentSnapshots;

/// 读取单个目录节点的 `FolderFacts`（`p/dir/k/tag/marker` 列）及既有分类 tag。
pub(super) fn load_folder_entry(
    store: &Store,
    generation: i64,
    id: i64,
) -> Result<(FolderFacts, i64)> {
    let mut folder = FolderFacts {
        id,
        ..FolderFacts::default()
    };
    let mut last_tag: i64 = 0;
    store.with_conn(|conn| {
        conn.prepare_cached("SELECT p,dir,k,tag,marker FROM entry WHERE g=?1 AND n=?2")?
            .query_row(params![generation, id], |r| {
                folder.parent = r.get(0)?;
                folder.path = r.get::<_, Option<String>>(1)?.unwrap_or_default();
                folder.key = r.get(2)?;
                last_tag = r.get(3)?;
                if let Some(mark) = r.get::<_, Option<String>>(4)? {
                    folder.mark = mark;
                }
                Ok(())
            })?;
        Ok(())
    })?;
    Ok((folder, last_tag))
}

/// 返回 `folder.parent` 的当前快照，并在移除父目录占位后把当前 `folder` 快照写回其占位（若存在）。
pub(super) fn take_parent_snapshot(
    parents_map: &mut ParentSnapshots,
    folder: &FolderFacts,
    pos: usize,
) -> Option<FolderFacts> {
    let prior = parents_map
        .get(&folder.parent)
        .cloned()
        .unwrap_or((0, None));
    let parent = prior.1.clone();
    if prior.0 == pos {
        parents_map.remove(&folder.parent);
    }
    store_folder_snapshot(parents_map, folder);
    parent
}

/// 把当前目录的最新快照写回 `parents_map` 中的对应占位（若存在），使后续读取可见最新值。
pub(super) fn store_folder_snapshot(parents_map: &mut ParentSnapshots, folder: &FolderFacts) {
    if let Some(needed) = parents_map.get_mut(&folder.id) {
        needed.1 = Some(folder.clone());
    }
}

/// 对 `work.assign=0` 的祖先/非分配目录：解析归属边界（`boundary`）、位置 `scope` 与 `extra`，
/// 不决定其子项。
pub(super) fn classify_boundary_folder(
    classifier: &mut LocalClassifier,
    defs: &mut Definitions,
    repo: &mut Store,
    folder: &mut FolderFacts,
    parent: Option<&FolderFacts>,
    last_tag: i64,
) -> Result<()> {
    folder.boundary = defs.get(repo, last_tag)?;
    folder.scope = classifier.location(folder, parent);
    folder.extra = classifier.extra(folder, parent);
    Ok(())
}

/// 读取当前目录的直接子项（`by_parent` 索引，按 `n` 排序），追加到已清空的 `children`。
/// `fresh`（全量 staging 且无需子项键）时只取 `n,name,folder,marker`，其余列用默认值；
/// 否则同时读出 `k,tag,bill`。每读到第 0/256/512… 个子项时检查取消。
pub(super) fn load_children(
    store: &Store,
    generation: i64,
    id: i64,
    fresh: bool,
    children: &mut Vec<IndexedChild>,
    token: &CancelToken,
) -> Result<()> {
    store.with_conn(|conn| {
        let sql = if fresh {
            "SELECT n,name,folder,marker FROM entry INDEXED BY by_parent WHERE g=?1 AND p=?2 AND skip IS NULL ORDER BY n"
        } else {
            "SELECT n,name,folder,marker,k,tag,bill FROM entry INDEXED BY by_parent WHERE g=?1 AND p=?2 AND skip IS NULL ORDER BY n"
        };
        let mut stmt = conn.prepare_cached(sql)?;
        let mut rows = stmt.query(params![generation, id])?;
        while let Some(r) = rows.next()? {
            if (children.len() & 255) == 0 {
                token.check()?;
            }
            let mut child = IndexedChild {
                id: r.get(0)?,
                name: r.get(1)?,
                folder: r.get::<_, i64>(2)? != 0,
                marker: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                ..IndexedChild::default()
            };
            if !fresh {
                child.key = r.get(4)?;
                child.tag = r.get(5)?;
                child.bill = r.get(6)?;
            }
            children.push(child);
        }
        Ok(())
    })
}

/// 分类结果要求保护标记与库内 `marker` 不一致时写回 `entry.marker`。
pub(super) fn sync_protect_marker(
    store: &Store,
    generation: i64,
    id: i64,
    folder: &FolderFacts,
) -> Result<()> {
    if folder.protect != (folder.mark == "protect") {
        let marker = if folder.protect {
            Some("protect")
        } else {
            None
        };
        store.with_conn(|conn| {
            conn.prepare_cached("UPDATE entry SET marker=?3 WHERE g=?1 AND n=?2")?
                .execute(params![generation, id, marker])?;
            Ok(())
        })?;
    }
    Ok(())
}

/// 目录归属在 `Definitions` 中的 id 变化时写回 `entry.tag`。
pub(super) fn sync_dir_tag(
    store: &Store,
    generation: i64,
    id: i64,
    dir_tag: i64,
    last_tag: i64,
) -> Result<()> {
    if dir_tag != last_tag {
        store.with_conn(|conn| {
            conn.prepare_cached("UPDATE entry SET tag=?3 WHERE g=?1 AND n=?2")?
                .execute(params![generation, id, dir_tag])?;
            Ok(())
        })?;
    }
    Ok(())
}

/// 单个目录的子项落库上下文：分类器、归属定义、决策仓库、当前目录与其 `dir_tag`。
pub(super) struct ChildBatch<'a> {
    pub(super) classifier: &'a mut LocalClassifier,
    pub(super) defs: &'a mut Definitions,
    pub(super) repo: &'a mut Store,
    pub(super) folder: &'a mut FolderFacts,
    pub(super) dir_tag: i64,
}

/// 对当前目录的非目录子项逐个决定归属并写回 `entry.tag/bill`（非全量时把变化的键记入
/// `touched`）；`steps` 跨目录累计，每 256 步检查一次取消。
pub(super) fn apply_child_decisions(
    store: &Store,
    generation: i64,
    all: bool,
    token: &CancelToken,
    batch: &mut ChildBatch<'_>,
    children: &[IndexedChild],
    steps: &mut u64,
) -> Result<()> {
    let mut updates: Vec<(i64, i64)> = Vec::new();
    let mut touched: Vec<&str> = Vec::new();
    for child in children {
        if child.folder {
            continue;
        }
        *steps += 1;
        if (*steps & 255) == 0 {
            token.check()?;
        }
        let owner = batch.classifier.decide_file(batch.folder, child);
        // 优化：归属值相等即视为同一归属；
        // `Definitions` 按归属值去重，`defs.index(owner)` 与 `dir_tag` 同值必得同一 id。
        let tag = if batch.folder.boundary.as_ref() == Some(&owner) {
            batch.dir_tag
        } else {
            batch.defs.index(batch.repo, Some(&owner))?
        };
        if tag == 0 {
            return Err(invalid_data("未生成文件分类。"));
        }
        if child.tag != tag || (all && child.bill != tag) {
            updates.push((child.id, tag));
            if !all {
                touched.push(child.key.as_str());
            }
        }
    }
    if !updates.is_empty() {
        store.with_conn(|conn| {
            assign_entries(conn, generation, &updates)?;
            if !all {
                let mut stmt = conn.prepare_cached("INSERT OR IGNORE INTO touched VALUES(?1)")?;
                for key in &touched {
                    stmt.execute(params![key])?;
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}
