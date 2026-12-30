//! 硬链接去重：对应 `accounting.rs` 的「硬链接」职责。
//! 包含 `touched_keys`（分页读取 `touched`）、`LinkRow` 与 `resolve_links`（同卷同身份多条
//! 路径只在一个主路径记 `bill`，共享归属合并与最新属性同步）。

use rusqlite::params;

use crate::classify::ownership::{Definitions, Ownership};
use crate::classify::{DecisionRepository, Kind};
use crate::error::Result;
use crate::model::ci::CiSet;
use crate::win::CancelToken;

use super::super::db::{Store, invalid_data};

/// 按主键分页读取 `touched`（每页 1024）。
fn touched_keys(store: &Store) -> Result<Vec<String>> {
    let mut keys = Vec::new();
    let mut after = String::new();
    loop {
        let page: Vec<String> = store.with_conn(|conn| {
            let mut stmt =
                conn.prepare_cached("SELECT k FROM touched WHERE k>?1 ORDER BY k LIMIT 1024")?;
            let rows = stmt.query_map(params![after], |r| r.get::<_, String>(0))?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })?;
        let full_page = page.len() == 1024;
        if let Some(last) = page.last() {
            after = last.clone();
        }
        keys.extend(page);
        if !full_page {
            break;
        }
    }
    Ok(keys)
}

#[derive(Clone, Copy)]
struct LinkRow {
    id: i64,
    parent: i64,
    tag: i64,
    bytes: i64,
    bill: i64,
    changed: i64,
    logical: i64,
    links: i64,
}

/// 一条硬链接行的待写回字段（`bill`/最新属性同步）。
struct LinkUpdate {
    id: i64,
    parent: i64,
    charge: i64,
    bytes: i64,
    logical: i64,
    changed: i64,
    links: i64,
}

/// 在一个短连接闭包内批量写回待更新的链接行，并登记需要重算的父目录。
fn flush_link_updates(store: &Store, generation: i64, updates: &mut Vec<LinkUpdate>) -> Result<()> {
    if updates.is_empty() {
        return Ok(());
    }
    let batch = std::mem::take(updates);
    store.with_conn(|conn| {
        let mut update = conn.prepare_cached(
            "UPDATE entry SET bill=?2,bytes=?3,logical=?4,changed=?5,links=?6 WHERE g=?1 AND n=?7",
        )?;
        let mut work = conn.prepare_cached("INSERT OR IGNORE INTO work VALUES(?1,0)")?;
        for row in &batch {
            update.execute(params![
                generation,
                row.charge,
                row.bytes,
                row.logical,
                row.changed,
                row.links,
                row.id
            ])?;
            work.execute(params![row.parent])?;
        }
        Ok(())
    })
}

/// 对 `touched` 里的文件身份检查硬链接：同卷同身份多条路径只在一个主路径（`n` 最小）上记
/// `bill`，共享归属或同归属直接沿用；属性同步为最新一条路径的属性；返回根目录汇总是否受影响。
pub(super) fn resolve_links(
    store: &Store,
    generation: i64,
    defs: &mut Definitions,
    all: bool,
    token: &CancelToken,
    repo: &mut dyn DecisionRepository,
) -> Result<bool> {
    let mut root_changed = false;
    if all {
        store.with_conn(|conn| {
            conn.prepare_cached(
                "INSERT OR IGNORE INTO touched SELECT k FROM entry INDEXED BY by_identity WHERE g=?1 AND k<>'' GROUP BY k HAVING count(*)>1",
            )?
            .execute(params![generation])?;
            Ok(())
        })?;
    }
    let mut pending: Vec<LinkUpdate> = Vec::new();
    for key in touched_keys(store)? {
        token.check()?;
        let links: Vec<LinkRow> = store.with_conn(|conn| {
            let mut stmt = conn.prepare_cached(
                "SELECT n,p,tag,bytes,bill,changed,logical,links FROM entry INDEXED BY by_identity WHERE g=?1 AND k=?2 AND k<>'' AND folder=0 AND skip IS NULL ORDER BY n",
            )?;
            let rows = stmt.query_map(params![generation, key], |r| {
                Ok(LinkRow {
                    id: r.get(0)?,
                    parent: r.get(1)?,
                    tag: r.get(2)?,
                    bytes: r.get(3)?,
                    bill: r.get(4)?,
                    changed: r.get(5)?,
                    logical: r.get(6)?,
                    links: r.get(7)?,
                })
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })?;
        let Some(first) = links.first() else {
            continue;
        };
        let mut bill = first.tag;
        if links.len() > 1 {
            let mut uses: Vec<Ownership> = Vec::with_capacity(links.len());
            for link in &links {
                match defs.get(repo, link.tag)? {
                    Some(o) => uses.push(o),
                    None => return Err(invalid_data("硬链接归属缺失。")),
                }
            }
            let mut owners = CiSet::new();
            for use_ in &uses {
                owners.insert(&use_.owner);
            }
            if owners.len() > 1 {
                let parties_src: Vec<&str> = uses
                    .iter()
                    .map(|u| {
                        if u.category == Kind::SHARED {
                            u.related.as_str()
                        } else {
                            u.owner.as_str()
                        }
                    })
                    .collect();
                let parties = Ownership::merge_links(&parties_src);
                let shared = Ownership::shared(
                    "同一文件多个路径",
                    "同卷文件标识相同，跨对象只记一次。",
                    &parties,
                    "",
                );
                bill = defs.index(repo, Some(&shared))?;
            }
        }
        // 后写入的路径可能只有别名。把最新属性同步到所有路径，原主记账行也要重新汇总。
        let mut latest = *first;
        for link in links.iter().skip(1) {
            if link.changed > latest.changed
                || (link.changed == latest.changed && link.id > latest.id)
            {
                latest = *link;
            }
        }
        for link in &links {
            let charge = if link.id == first.id { bill } else { 0 };
            if charge == link.bill
                && link.bytes == latest.bytes
                && link.logical == latest.logical
                && link.links == latest.links
                && link.changed == latest.changed
            {
                continue;
            }
            pending.push(LinkUpdate {
                id: link.id,
                parent: link.parent,
                charge,
                bytes: latest.bytes,
                logical: latest.logical,
                changed: latest.changed,
                links: latest.links,
            });
            if link.parent == 1 {
                root_changed = true;
            }
        }
        if pending.len() >= 2048 {
            flush_link_updates(store, generation, &mut pending)?;
        }
    }
    flush_link_updates(store, generation, &mut pending)?;
    Ok(root_changed)
}
