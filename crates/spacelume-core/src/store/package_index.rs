//! `package_root` 表（Windows 当前账户应用包登记位置）、合并登记包（`merge_registered`）、
//! 包覆盖统计（`package_totals`）与分类器所需的证据 SQL 装载。
//!
//! 分类器接口：包证据判定逻辑在 `classify/package_evidence.rs`（接收 [`PackageEvidenceRow`]），
//! 本模块负责取行；`rail_evidence_rows` / `platform_locations` / `platform_members` 提供游戏与
//! 平台库证据的取行 SQL，由扫描的 assign 步骤注入分类器。
//!
//! 约定：
//! - `merge_registered` 返回新建的 [`PackageCoverage`] 统计（`TreeSource::disk()` 只读），
//!   由调用方写回 `target.packages`。
//! - 可恢复错误由 [`super::db::recoverable`] 判定（见该函数注释）。

use std::collections::HashSet;

use rusqlite::{Connection, params};

use crate::classify::launcher_libraries::{PLATFORM_QUERY, PlatformLocation, PlatformMember};
use crate::classify::{PackageEvidenceRow, RailEvidenceRow};
use crate::error::Result;
use crate::model::ci::{CiMap, ci_key};
use crate::model::models::{PackageCoverage, ProgressInfo, Volume};
use crate::model::paths;
use crate::win::ntfs::{FileFact, VolumeInfo, now_ticks};
use crate::win::{PackageCatalog, RegisteredPackage};

use super::db::io_other;
use super::index_reconciler::{TreeSource, expand_new, find_folder, remove_branch, touch_branch};
use super::index_writes::{EntryRow, insert_entry};
use super::volume_changes;

/// 包登记位置表 `package_root` 的定义。
pub const PACKAGE_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS package_root(
g INTEGER NOT NULL, n INTEGER NOT NULL, family TEXT NOT NULL, fullname TEXT NOT NULL, title TEXT NOT NULL,
role TEXT NOT NULL, attached INTEGER NOT NULL, PRIMARY KEY(g,n)) WITHOUT ROWID;";

/// `model::Volume` → `win::VolumeInfo`（供 `RegisteredPackage::inspect` / `ChangeJournal` 等 M1 接口）。
pub fn volume_info(v: &Volume) -> VolumeInfo {
    VolumeInfo {
        id: v.id.clone(),
        root: v.root.clone(),
        label: v.label.clone(),
        format: v.format.clone(),
        online: v.online,
        removable: v.removable,
        total: v.total,
        free: v.free,
        available: v.available,
        cluster: v.cluster,
        last_seen: v.last_seen,
        capacity: v.capacity.clone(),
        journal: v.journal,
        cursor: v.cursor,
        generation: v.generation,
    }
}

struct OldPackage {
    n: i64,
    parent: i64,
    attached: bool,
    identity: String,
}

/// 合并登记包：返回新建的覆盖统计（`registered`/`incomplete`/`unreadable`/`checked_at`）；
/// 调用方负责写入 `target.packages` 并在 `account` 时由 [`package_totals`] 补全
/// `covered/supplemental/bytes/files`。
/// 逐包使用 `SAVEPOINT one_package`，可恢复错误回滚该包并计入 `unreadable`（然后
/// `reader.check_volume()` 复核卷状态）。
pub fn merge_registered(
    conn: &Connection,
    generation: i64,
    reader: &mut dyn TreeSource,
    catalog: &PackageCatalog,
    progress: Option<&dyn Fn(ProgressInfo)>,
) -> Result<PackageCoverage> {
    let scope = reader.root().to_owned();
    let token = reader.token().clone();
    // rows: 位置（CI 去重）→ 第一个登记的包
    let mut row_keys: HashSet<String> = HashSet::new();
    let mut rows: Vec<&RegisteredPackage> = Vec::new();
    for pkg in &catalog.entries {
        if !pkg.belongs_to(&scope) {
            continue;
        }
        if row_keys.insert(ci_key(&pkg.location)) {
            rows.push(pkg);
        }
    }
    let mut stats = PackageCoverage {
        registered: i32::try_from(rows.len()).unwrap_or(i32::MAX),
        incomplete: !catalog.complete,
        ..PackageCoverage::default()
    };
    // 清理指向已不存在/非目录 entry 的残余登记。
    conn.execute(
        "DELETE FROM package_root WHERE g=?1 AND NOT EXISTS(
SELECT 1 FROM entry e WHERE e.g=package_root.g AND e.n=package_root.n AND e.folder=1)",
        params![generation],
    )?;
    let mut old: CiMap<OldPackage> = CiMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT e.dir,e.n,e.p,p.attached,p.fullname FROM package_root p
CROSS JOIN entry e ON e.g=p.g AND e.n=p.n WHERE p.g=?1",
        )?;
        let mut db_rows = stmt.query(params![generation])?;
        while let Some(r) = db_rows.next()? {
            let dir: String = r.get(0)?;
            old.insert(
                &dir,
                OldPackage {
                    n: r.get(1)?,
                    parent: r.get(2)?,
                    attached: r.get::<_, i64>(3)? != 0,
                    identity: r.get(4)?,
                },
            );
        }
    }
    for (key, prev) in old.iter() {
        if row_keys.contains(key) || !catalog.complete {
            continue;
        }
        conn.execute(
            "DELETE FROM package_root WHERE g=?1 AND n=?2",
            params![generation, prev.n],
        )?;
        if prev.attached {
            remove_branch(conn, generation, prev.n, true, "")?;
            conn.execute(
                "INSERT OR IGNORE INTO work VALUES(?1,0)",
                params![prev.parent],
            )?;
        } else {
            touch_branch(conn, generation, prev.n)?;
        }
    }
    let disk_snapshot = volume_info(reader.disk());
    let total = rows.len();
    for (index, pkg) in rows.iter().enumerate() {
        token.check()?;
        if index % 16 == 0
            && let Some(report) = progress
        {
            report(ProgressInfo {
                stage: "核对当前账户的应用包".to_owned(),
                detail: format!("{} · 仅读取登记位置", disk_snapshot.label),
                caption: format!("{} / {total}", index + 1),
                ..ProgressInfo::default()
            });
        }
        conn.execute_batch("SAVEPOINT one_package")?;
        let body = (|| -> Result<()> {
            let parent_dir = paths::directory_name(&pkg.location).unwrap_or("");
            let parent = find_folder(conn, generation, parent_dir)?;
            let parent = match parent {
                Some(parent) => parent,
                None => return Err(io_other("没有可核对的应用包父位置。")),
            };
            if let Some(skip) = &parent.skip
                && skip != "没有访问权限"
                && skip != "无法读取或正在变化"
            {
                return Err(io_other("没有可核对的应用包父位置。"));
            }
            let fact: FileFact = pkg.inspect(&disk_snapshot, &scope)?;
            let existing = find_folder(conn, generation, &pkg.location)?;
            let attached = old
                .get(&pkg.location)
                .is_some_and(|m| m.attached && Some(m.n) == existing.as_ref().map(|e| e.id));
            let mut changed = match &existing {
                None => true,
                Some(e) => e.key != fact.tag_key() || e.skip.is_some(),
            };
            if !changed
                && attached
                && let Some(e) = &existing
            {
                let changed_value: i64 = conn
                    .query_row(
                        "SELECT changed FROM entry WHERE g=?1 AND n=?2",
                        params![generation, e.id],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                changed = changed_value != fact.changed;
            }
            let mut current = existing.clone();
            let mut attached_now = attached;
            if changed {
                if let Some(ex) = &existing {
                    remove_branch(conn, generation, ex.id, true, &ex.key)?;
                    conn.execute(
                        "DELETE FROM package_root WHERE g=?1 AND n=?2",
                        params![generation, ex.id],
                    )?;
                }
                let start = reader.next();
                let mut row = EntryRow::from_fact(&pkg.location, &fact, None);
                row.id = reader.alloc_id();
                row.parent = parent.id;
                row.depth = parent.depth + 1;
                insert_entry(conn, generation, &row)?;
                reader.verify_final_paths(true);
                let expand_result = expand_new(conn, generation, &row, reader);
                reader.verify_final_paths(false);
                expand_result?;
                attached_now = parent.skip.is_some();
                if attached_now {
                    volume_changes::covered(conn, generation, start, reader.next())?;
                }
                current = Some(super::index_reconciler::FolderRow {
                    id: row.id,
                    parent: row.parent,
                    depth: row.depth,
                    key: row.key.clone(),
                    directory: pkg.location.clone(),
                    skip: row.skip.clone(),
                });
            } else if let Some(ex) = &current {
                let touched = match old.get(&pkg.location) {
                    None => true,
                    Some(m) => m.n != ex.id || m.identity != pkg.full_name,
                };
                if touched {
                    touch_branch(conn, generation, ex.id)?;
                }
            }
            let Some(current) = current else {
                return Err(io_other("没有可核对的应用包父位置。"));
            };
            // 核对期间应用已更新（身份变化）→ 放弃本包，由下一轮重新核对。
            if pkg.inspect(&disk_snapshot, &scope)?.tag_key() != fact.tag_key() {
                return Err(io_other("核对期间应用已更新。"));
            }
            conn.execute(
                "INSERT OR REPLACE INTO package_root(g,n,family,fullname,title,role,attached)
VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![
                    generation,
                    current.id,
                    pkg.family,
                    pkg.full_name,
                    pkg.title,
                    pkg.role,
                    i64::from(attached_now)
                ],
            )?;
            Ok(())
        })();
        match body {
            Ok(()) => {
                conn.execute_batch("RELEASE one_package")?;
            }
            Err(err) if super::db::recoverable(&err) => {
                conn.execute_batch("ROLLBACK TO one_package; RELEASE one_package;")?;
                reader.check_volume()?;
                stats.unreadable += 1;
            }
            Err(err) => {
                super::db::release_savepoint_after_error(conn, "one_package");
                return Err(err);
            }
        }
    }
    stats.checked_at = now_ticks();
    Ok(stats)
}

/// 用 `package_root` 对应目录的 `roll` 汇总回填 `covered/supplemental/bytes/files`。
pub fn package_totals(conn: &Connection, generation: i64, disk: &mut Volume) -> Result<()> {
    if disk.packages.is_none() {
        return Ok(());
    }
    let p = match disk.packages.as_mut() {
        Some(p) => p,
        None => return Ok(()),
    };
    p.covered = 0;
    p.supplemental = 0;
    p.bytes = 0;
    p.files = 0;
    let mut stmt = conn.prepare(
        "SELECT b.attached,coalesce(sum(r.bytes),0),coalesce(sum(r.files),0)
FROM package_root b CROSS JOIN entry e ON e.g=b.g AND e.n=b.n
LEFT JOIN roll r ON r.g=b.g AND r.n=b.n WHERE b.g=?1 GROUP BY b.n",
    )?;
    let mut rows = stmt.query(params![generation])?;
    while let Some(r) = rows.next()? {
        let attached: i64 = r.get(0)?;
        p.covered += 1;
        if attached == 0 {
            continue;
        }
        p.supplemental += 1;
        p.bytes += r.get::<_, i64>(1)?;
        p.files += r.get::<_, i64>(2)?;
    }
    Ok(())
}

/// 装载包证据：`package_root JOIN entry`，排除跳过目录。行 → [`PackageEvidenceRow`]。
pub fn package_evidence_rows(
    conn: &Connection,
    generation: i64,
) -> Result<Vec<PackageEvidenceRow>> {
    let mut stmt = conn.prepare(
        "SELECT b.n,b.family,b.title,b.role,e.dir FROM package_root b CROSS JOIN entry e ON b.g=e.g AND b.n=e.n
WHERE b.g=?1 AND e.skip IS NULL",
    )?;
    let rows = stmt.query_map(params![generation], |r| {
        Ok(PackageEvidenceRow {
            id: r.get(0)?,
            family: r.get(1)?,
            title: r.get(2)?,
            role: r.get(3)?,
            dir: r.get(4)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 装载游戏证据：有 `rail_files` 标记的游戏目录 → [`RailEvidenceRow`]。
pub fn rail_evidence_rows(conn: &Connection, generation: i64) -> Result<Vec<RailEvidenceRow>> {
    let mut stmt = conn.prepare(
        "SELECT app.n,app.p,mark.marker,lib.name,EXISTS(
 SELECT 1 FROM entry l INDEXED BY by_parent CROSS JOIN entry exe INDEXED BY by_parent ON exe.g=l.g AND exe.p=l.n
 WHERE l.g=?1 AND l.p=app.n AND l.name='WeGameLauncher' COLLATE NOCASE AND exe.name='launcher.exe' COLLATE NOCASE AND exe.skip IS NULL AND exe.folder=0)
 FROM entry mark INDEXED BY markers CROSS JOIN entry rail ON rail.g=mark.g AND rail.n=mark.p
 JOIN entry app ON app.g=rail.g AND app.n=rail.p JOIN entry lib ON lib.g=app.g AND lib.n=app.p
 WHERE mark.g=?1 AND mark.marker IS NOT NULL AND mark.marker GLOB 'rail:*' AND mark.skip IS NULL
 AND rail.name='rail_files' COLLATE NOCASE AND rail.skip IS NULL AND app.skip IS NULL",
    )?;
    let rows = stmt.query_map(params![generation], |r| {
        Ok(RailEvidenceRow {
            app_id: r.get(0)?,
            app_parent: r.get(1)?,
            marker: r.get(2)?,
            library_name: r.get(3)?,
            has_launcher: r.get::<_, i64>(4)? != 0,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 平台库位置查询：游戏库/平台目录行 → [`PlatformLocation`]。
pub fn platform_locations(conn: &Connection, generation: i64) -> Result<Vec<PlatformLocation>> {
    let mut stmt = conn.prepare(PLATFORM_QUERY)?;
    let rows = stmt.query_map(params![generation], |r| {
        Ok(PlatformLocation {
            id: r.get(0)?,
            parent: r.get(1)?,
            name: r.get(2)?,
            path: r.get(3)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 平台库成员：`entry` 的直接子项（`skip IS NULL`）。
pub fn platform_members(
    conn: &Connection,
    generation: i64,
    parent: i64,
) -> Result<Vec<PlatformMember>> {
    let mut stmt = conn.prepare(
        "SELECT n,name,folder FROM entry INDEXED BY by_parent WHERE g=?1 AND p=?2 AND skip IS NULL",
    )?;
    let rows = stmt.query_map(params![generation, parent], |r| {
        Ok(PlatformMember {
            id: r.get(0)?,
            name: r.get(1)?,
            is_dir: r.get::<_, i64>(2)? != 0,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
