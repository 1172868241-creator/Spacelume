//! `account` 侧根位置与行累计：对应 `accounting.rs` 的「根位置准备/账目行累计」职责。
//! 包含 `LOOSE`/`OVERVIEW_ROWS` 与 `overview_rows`（根卷 `roll n=1` 的逐归属行，位置超过
//! 4096 时先在 SQL 里限量归并）、`folder_key_by_dir`、`AccountTotals`、`prepare_app_roots`
//! （应用根位置登记、既有自动发现根清理与人工确认目录复核）、`apply_row_kind`/
//! `apply_app_root_row`/`merge_storage_part`/`accumulate_overview_rows`（种类分项与根累计、
//! 行合并为 `StoragePart`）与 `mark_platform_parent_roots`（平台父登记入口状态）。

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use crate::classify::Kind;
use crate::classify::product_catalog::ProductCatalog;
use crate::error::Result;
use crate::model::ci::{ci_eq, ci_key};
use crate::model::disk_breakdown::StoragePart;
use crate::model::models::{Installed, RootInfo, Volume};
use crate::model::paths;

use super::super::db::invalid_data;
use super::super::index_queries::RootRow;
use super::POSITION_LIMIT;

const LOOSE: &str = "(d.owner LIKE 'location:%' OR d.owner LIKE 'candidate:%')";

/// 根卷 overview 行的基础查询。
const OVERVIEW_ROWS: &str = "SELECT d.kind,d.owner,d.title,d.role,d.why,d.related,d.origin,r.bytes,r.files,r.logical FROM roll r
CROSS JOIN decision d ON d.g=r.g AND d.t=r.t WHERE r.g=?1 AND r.n=1";

/// 位置超过 4096 时把零散位置在 SQL 里先限量归并。
fn overview_rows(conn: &Connection, generation: i64) -> Result<Vec<RootRow>> {
    let bounded: bool = conn
        .query_row(
            "SELECT 1 FROM roll WHERE g=?1 AND n=1 LIMIT 1 OFFSET 4096",
            params![generation],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some();
    let (sql, params_count) = if bounded {
        let grouped: bool = conn
            .query_row(
                &format!(
                    "SELECT 1 FROM decision d INDEXED BY by_owner WHERE d.g=?1 AND {LOOSE} GROUP BY d.owner HAVING count(*)>1 LIMIT 1"
                ),
                params![generation],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some();
        let positions = if grouped {
            format!(
                "SELECT d.kind,d.owner,min(d.t) t,sum(r.bytes) amount,sum(r.files) files,sum(r.logical) logical,min(d.origin)=max(d.origin) same FROM roll r CROSS JOIN decision d ON d.t=r.t AND d.g=r.g WHERE r.g=?1 AND r.n=1 AND {LOOSE} GROUP BY d.kind,d.owner"
            )
        } else {
            format!(
                "SELECT d.kind,d.owner,d.t,r.bytes amount,r.files,r.logical,1 same FROM roll r CROSS JOIN decision d ON d.t=r.t AND d.g=r.g WHERE r.g=?1 AND r.n=1 AND {LOOSE}"
            )
        };
        let sql = format!(
            "WITH positions AS ({positions}), ranked AS (SELECT kind,t,amount,files,logical,same,row_number() OVER(PARTITION BY kind ORDER BY amount DESC,owner) num FROM positions)
SELECT d.kind,d.owner,d.title,d.role,d.why,d.related,CASE WHEN x.same THEN d.origin ELSE '' END,x.amount,x.files,x.logical
FROM ranked x CROSS JOIN decision d ON x.t=d.t WHERE num<=?2
UNION ALL SELECT kind,'more:'||kind,'其余 '||count(*)||' 个位置','','按位置汇总，展开查看所有目录','','',
sum(amount),sum(files),sum(logical) FROM ranked WHERE num>?2 GROUP BY kind
UNION ALL {OVERVIEW_ROWS} AND NOT {LOOSE} ORDER BY 8 DESC"
        );
        (sql, true)
    } else {
        (format!("{OVERVIEW_ROWS} ORDER BY r.bytes DESC"), false)
    };
    let mut stmt = conn.prepare(&sql)?;
    let mapper = |r: &rusqlite::Row<'_>| {
        Ok(RootRow {
            kind: r.get(0)?,
            owner: r.get(1)?,
            title: r.get(2)?,
            role: r.get(3)?,
            reason: r.get(4)?,
            related: r.get(5)?,
            origin: r.get(6)?,
            bytes: r.get(7)?,
            files: r.get(8)?,
            logical: r.get(9)?,
        })
    };
    let mapped = if params_count {
        stmt.query_map(params![generation, POSITION_LIMIT], mapper)?
    } else {
        stmt.query_map(params![generation], mapper)?
    };
    let mut out = Vec::new();
    for row in mapped {
        out.push(row?);
    }
    Ok(out)
}

fn folder_key_by_dir(conn: &Connection, generation: i64, path: &str) -> Result<String> {
    let key: Option<String> = conn
        .query_row(
            "SELECT k FROM entry INDEXED BY by_directory WHERE g=?1 AND folder=1 AND dir=?2 COLLATE NOCASE",
            params![generation, path],
            |r| r.get(0),
        )
        .optional()?;
    Ok(key.unwrap_or_default())
}

/// 卷账目行遍历的累计量：`classified`（非共享/非待定的分类字节）、`files`（文件计数）、
/// `measured`（所有行的字节合计）。
#[derive(Default)]
pub(super) struct AccountTotals {
    pub(super) classified: i64,
    pub(super) files: i64,
    pub(super) measured: i64,
}

/// 为每个应用登记本卷的根位置下标（`roots` 按 `ci_key(app.id)` 索引），先清掉本卷
/// `from_index` 自动发现的既有根，再重置本卷根状态；人工确认目录若已被替换则标记需复核。
pub(super) fn prepare_app_roots(
    conn: &Connection,
    generation: i64,
    apps: &mut [Installed],
    volume_id: &str,
    sweep_time: i64,
) -> Result<HashMap<String, (usize, Vec<usize>)>> {
    let mut roots: HashMap<String, (usize, Vec<usize>)> = HashMap::new();
    for (ai, app) in apps.iter_mut().enumerate() {
        app.roots
            .retain(|r| !(r.from_index && ci_eq(&r.vol_id, volume_id)));
        let key = ci_key(&app.id);
        if roots.contains_key(&key) {
            // 应用登记 Id 大小写不敏感重复视为无效数据。
            return Err(invalid_data("应用登记 Id 重复。"));
        }
        let mut indices: Vec<usize> = Vec::new();
        for (ri, r) in app.roots.iter().enumerate() {
            if ci_eq(&r.vol_id, volume_id) && !r.requires_review && !r.historical {
                indices.push(ri);
            }
        }
        roots.insert(key, (ai, indices));
    }
    for &(ai, ref indices) in roots.values() {
        for &ri in indices {
            let rr = &mut apps[ai].roots[ri];
            rr.reset();
            rr.scanned = sweep_time;
            rr.status = "索引中未核实".to_owned();
            if rr.manual && !rr.confirmed_identity.is_empty() {
                let current = folder_key_by_dir(conn, generation, &rr.path)?;
                if current != rr.confirmed_identity
                    && (crate::win::ntfs::safe_parents(&rr.path, true).is_err()
                        || crate::win::ntfs::try_tag(&rr.path) != rr.confirmed_identity)
                {
                    rr.requires_review = true;
                    rr.historical = true;
                    rr.status = "原目录已替换，请重新确认".to_owned();
                    rr.skip = 1;
                }
            }
        }
    }
    Ok(roots)
}

/// 单行根账目的种类分项：共享/待定/已分类累计、共享冲突标记与共享方登记根状态；
/// 返回本行应计入 `classified` 的字节数。
fn apply_row_kind(
    v: &mut Volume,
    apps: &mut [Installed],
    roots: &HashMap<String, (usize, Vec<usize>)>,
    row: &RootRow,
) -> i64 {
    let amount = row.bytes;
    let kind = row.kind.as_str();
    let role = row.role.as_str();
    let mut classified = 0;
    if kind == Kind::SHARED {
        v.shared += amount;
        v.shared_count += row.files;
        if role == "共用安装目录" {
            v.conflict_bytes += amount;
        }
        for party in row.related.split('|') {
            if let Some((ai, list)) = roots.get(&ci_key(party)).cloned() {
                for ri in list {
                    let m = &mut apps[ai].roots[ri];
                    if paths::same(&m.path, &row.origin) {
                        m.status = "登记冲突，容量计入共享".to_owned();
                    }
                }
            }
        }
    } else if kind == Kind::PENDING {
        v.pending_bytes += amount;
    } else {
        classified += amount;
    }
    if role == "待识别游戏" {
        v.unresolved_games += amount;
    }
    classified
}

/// `Kind::APP`/`Kind::GAME` 行：把字节/文件数/逻辑量累加到匹配的已登记根（同路径且非历史），
/// 没有匹配时对盘符路径新建 `from_index` 自动发现根（同路径根属于需复核则跳过），
/// 并把根状态标为「索引实测」。
fn apply_app_root_row(
    apps: &mut [Installed],
    roots: &mut HashMap<String, (usize, Vec<usize>)>,
    volume_id: &str,
    sweep_time: i64,
    row: &RootRow,
) {
    let path = row.origin.as_str();
    let akey = ci_key(&row.owner);
    if roots.contains_key(&akey) {
        let (ai, found) = {
            let (ai, list) = &roots[&akey];
            let found = list.iter().copied().find(|&ri| {
                let rr = &apps[*ai].roots[ri];
                paths::same(&rr.path, path) && !rr.historical
            });
            (*ai, found)
        };
        let mut root_idx = found;
        if root_idx.is_none() && paths::is_drive_path(path) {
            let blocked = roots[&akey].1.iter().any(|&ri| {
                let rr = &apps[ai].roots[ri];
                rr.requires_review && paths::same(&rr.path, path)
            });
            if !blocked {
                let new_idx = apps[ai].roots.len();
                apps[ai].roots.push(RootInfo {
                    path: path.to_owned(),
                    role: row.role.clone(),
                    source: row.reason.clone(),
                    vol_id: volume_id.to_owned(),
                    from_index: true,
                    scanned: sweep_time,
                    ..RootInfo::default()
                });
                if let Some((_, list)) = roots.get_mut(&akey) {
                    list.push(new_idx);
                }
                if apps[ai].note == "没有可靠的安装目录，可手动关联" {
                    apps[ai].note = "已由文件索引核对所在位置".to_owned();
                }
                root_idx = Some(new_idx);
            }
        }
        if let Some(ri) = root_idx {
            let root = &mut apps[ai].roots[ri];
            root.bytes = Some(root.bytes.unwrap_or(0).saturating_add(row.bytes));
            root.count += row.files;
            root.logical += row.logical;
            root.status = "索引实测".to_owned();
        }
    }
}

/// 把一行账目按 `(kind, owner)` 合并进 `parts`：首次出现时用首行的标题/路径/原因/角色与关联
/// 构造 `StoragePart`；后续行若路径（大小写不敏感）不一致则清空 `path`，并累加 bytes/files。
fn merge_storage_part(
    parts: &mut Vec<StoragePart>,
    part_index: &mut HashMap<(String, String), usize>,
    row: RootRow,
) {
    let key = (row.kind.clone(), row.owner.clone());
    let idx = match part_index.get(&key) {
        Some(&i) => i,
        None => {
            let i = parts.len();
            parts.push(StoragePart {
                kind: row.kind,
                owner: row.owner,
                title: row.title,
                path: row.origin.clone(),
                reason: row.reason,
                role: row.role,
                association: row.related,
                ..StoragePart::default()
            });
            part_index.insert(key, i);
            i
        }
    };
    let part = &mut parts[idx];
    if !ci_eq(&part.path, &row.origin) {
        part.path.clear();
    }
    part.bytes += row.bytes;
    part.files += row.files;
}

/// 遍历根卷 `roll n=1` 的逐归属行（`overview_rows`）：累计卷级/应用根账目，并构造去重后的
/// `StoragePart` 列表。`v` 的共享/冲突/待定计数应在调用前清零。
pub(super) fn accumulate_overview_rows(
    conn: &Connection,
    generation: i64,
    v: &mut Volume,
    apps: &mut [Installed],
    roots: &mut HashMap<String, (usize, Vec<usize>)>,
) -> Result<(AccountTotals, Vec<StoragePart>)> {
    let mut parts: Vec<StoragePart> = Vec::new();
    let mut part_index: HashMap<(String, String), usize> = HashMap::new();
    let mut totals = AccountTotals::default();
    let rows = overview_rows(conn, generation)?;
    for row in rows {
        if row.bytes < 0 || row.files < 0 {
            return Err(invalid_data("容量或文件计数无效。"));
        }
        totals.files += row.files;
        totals.measured = totals
            .measured
            .checked_add(row.bytes)
            .ok_or_else(|| invalid_data("容量或文件计数无效。"))?;
        totals.classified += apply_row_kind(v, apps, roots, &row);
        if row.kind == Kind::APP || row.kind == Kind::GAME {
            apply_app_root_row(apps, roots, &v.id, v.sweep_time, &row);
        }
        merge_storage_part(&mut parts, &mut part_index, row);
    }
    Ok((totals, parts))
}

/// 某些游戏的卸载登记指向平台根：已有通过验证的子目录计量时，空父登记不再表示漏测
/// （状态说明并记 0 字节）。
pub(super) fn mark_platform_parent_roots(apps: &mut [Installed], volume_id: &str) {
    // 某些游戏的卸载登记指向平台根。已按已验证的子目录结算时，空父登记不再表示漏测。
    for app in apps.iter_mut() {
        let Some(registered) = ProductCatalog::registered(Some(app)) else {
            continue;
        };
        if ProductCatalog::platform(registered).is_none() {
            continue;
        }
        let nodes: Vec<usize> = app
            .roots
            .iter()
            .enumerate()
            .filter(|(_, x)| ci_eq(&x.vol_id, volume_id) && !x.historical && !x.requires_review)
            .map(|(i, _)| i)
            .collect();
        let parents: Vec<usize> = nodes
            .iter()
            .copied()
            .filter(|&pi| {
                let x = &app.roots[pi];
                x.bytes.is_none() && !x.manual && !x.from_index
            })
            .collect();
        for pi in parents {
            let measured_child = nodes.iter().any(|&ni| {
                let n = &app.roots[ni];
                n.from_index
                    && n.bytes.unwrap_or(0) > 0
                    && paths::under(&n.path, &app.roots[pi].path)
            });
            if measured_child {
                let parent = &mut app.roots[pi];
                parent.status = "平台登记入口，游戏已按下方独立目录计量".to_owned();
                parent.bytes = Some(0);
            }
        }
    }
}
