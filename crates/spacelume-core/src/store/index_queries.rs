//! 基于 `entry`/`roll`/`decision` 的索引查询。
//!
//! 约定：
//! - 不做隐私空间过滤（`docs/scope.md` §3）：`browse_page`/`more`/`locations` 不含隐私参数与
//!   隐私过滤。
//! - 目录不存在时返回 `Io(NotFound)`。
//! - 分页/总数 SQL 使用 SQLite 编号参数 `?1..?6`。
//!
//! 供查询门面使用的只读能力（`docs/architecture.md` §6 `get_overview`/`list_apps`/`get_app`/`list_files`）：
//! - [`root_rows`]：单卷根目录 `roll n=1` 的逐归属明细（分类/应用/位置字节）；
//! - [`category_totals`]：跨卷当前 head 的分类汇总；
//! - [`charged_files`]：按 `bill>0` 计费文件的分页列表（大小/时间/路径排序，可选根目录前缀）；
//! - `connections`/`detail` 给出应用跨卷位置与文件身份明细，可直接支撑应用详情。

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::classify::Kind;
use crate::error::{Result, SpacelumeError};
use crate::model::index_pages::{AnalysisPage, AnalysisRow, NavFrame};
use crate::model::models::{Info, Volume};
use crate::model::paths;
use crate::win::CancelToken;

use super::db::{ReadStore, io_other};
use super::file_index::scan_revision;
use super::index_reconciler::find_folder;
use super::index_sql::head;

/// 一条跨卷归属位置（共享/关联/应用明细用）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelatedPlace {
    pub volume: String,
    pub owner: String,
    pub title: String,
    pub category: String,
    pub role: String,
    pub path: String,
    pub evidence: String,
    pub related: String,
    pub bytes: i64,
    pub files: i64,
}

/// 一个文件身份在索引里的全部位置与分类。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexedDetail {
    pub volume: String,
    pub key: String,
    pub path: String,
    pub owner: String,
    pub category: String,
    pub title: String,
    pub role: String,
    pub reason: String,
    pub related: String,
    pub generation: i64,
    pub revision: i64,
    pub bytes: i64,
    pub files: i64,
    pub shared: i64,
    pub links: i64,
    pub skipped: i64,
    pub directory: bool,
    pub names: Vec<String>,
}

/// 校验卷可用且索引 head/修订与快照一致。
pub fn active_generation(conn: &Connection, volume: &Volume) -> Result<i64> {
    if volume.index_error.is_some() {
        return Err(io_other("该卷需要重新核对，请按 F5。"));
    }
    let g = head(conn, &volume.id)?;
    if g == 0 || g != volume.generation || scan_revision(conn, volume, g)? != volume.revision {
        return Err(io_other("文件索引已变化，请重新打开。"));
    }
    Ok(g)
}

// ---------------------------------------------------------------------------
// 浏览分页 / 更多位置 / 位置列表（无隐私过滤）
// ---------------------------------------------------------------------------

const FOLDER_DETAILS: &str = "SELECT e.n,e.name,e.k,e.folder,e.dir path,sum(r.bytes) amount,sum(r.logical) logical,
     CASE WHEN count(distinct d.role)=1 THEN min(d.role) ELSE '目录 · '||count(distinct d.role)||' 类用途' END role,
     CASE WHEN count(distinct d.owner)=1 THEN min(d.owner) ELSE '' END owner,
     CASE WHEN count(distinct d.kind)=1 THEN min(d.kind) ELSE '' END kind,
     CASE WHEN count(distinct d.why)=1 THEN min(d.why) ELSE '包含多种用途，请展开查看' END why,
     min(d.related) related";

const FILE_DETAILS: &str =
    "SELECT e.n,e.name,e.k,0,NULL,e.bytes,e.logical,d.role,d.owner,d.kind,d.why,d.related";

const ITEM_COLUMNS: &str = "SELECT name,k,folder,path,amount,logical,role,owner,kind,why,related,";

/// 构造目录子项查询 SQL（`details` 输出完整列，`page_only` 从选中集回表）。
fn children_sql(details: bool, page_only: bool) -> String {
    let table = if page_only {
        "selected x CROSS JOIN entry e ON e.g=?1 AND e.n=x.n"
    } else {
        "entry e INDEXED BY by_parent"
    };
    let filter = " AND (?3='' OR d.owner=?3) AND (?4='' OR d.kind=?4)";
    format!(
        "{} FROM {} CROSS JOIN roll r ON r.g=e.g AND r.n=e.n CROSS JOIN decision d ON d.t=r.t WHERE e.g=?1 AND e.p=?2 AND e.folder=1{} GROUP BY e.n UNION ALL {} FROM {} CROSS JOIN decision d ON d.t=e.bill WHERE e.g=?1 AND e.p=?2 AND e.folder=0 AND e.bill<>0{}",
        if details {
            FOLDER_DETAILS
        } else {
            "SELECT e.n,e.name,sum(r.bytes) amount"
        },
        table,
        filter,
        if details {
            FILE_DETAILS
        } else {
            "SELECT e.n,e.name,e.bytes"
        },
        table,
        filter
    )
}

fn sort_sql(by_name: bool) -> &'static str {
    if by_name {
        " ORDER BY name COLLATE NOCASE,n"
    } else {
        " ORDER BY amount DESC,name COLLATE NOCASE,n"
    }
}

/// 构造浏览分页 SQL：`WITH sizes/selected/items` 形态，不含隐私过滤。
fn browse_sql(by_name: bool) -> String {
    let order = sort_sql(by_name);
    format!(
        "WITH sizes AS ({sizes}), selected AS MATERIALIZED (SELECT n,count(*) OVER() total FROM sizes{order} LIMIT ?5 OFFSET ?6), items AS ({items}) {columns}(SELECT total FROM selected LIMIT 1) FROM items{order}",
        sizes = children_sql(false, false),
        items = children_sql(true, true),
        columns = ITEM_COLUMNS,
    )
}

/// 浏览分页：按导航帧定位目录并返回一页子项（不做隐私空间过滤）。
pub fn browse_page(
    conn: &Connection,
    frame: &mut NavFrame,
    disk: &Volume,
    token: &CancelToken,
) -> Result<AnalysisPage> {
    let g = active_generation(conn, disk)?;
    token.check()?;
    frame.generation = g;
    if frame.owner.starts_with("more:") {
        return more(conn, frame, disk, token);
    }
    if frame.mode == "places" {
        return locations(conn, frame, disk, token);
    }
    let mut place = find_folder(conn, g, &frame.path)?;
    if !frame.key.is_empty() && place.as_ref().map(|p| p.key.as_str()) != Some(frame.key.as_str()) {
        // 按身份索引找迁移后的目录（dir），找不到则视为原目录已消失。
        let moved: String = conn
            .query_row(
                "SELECT dir FROM entry INDEXED BY by_identity WHERE g=?1 AND k=?2 AND k<>'' AND folder=1",
                params![g, frame.key],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_default();
        place = if moved.is_empty() {
            None
        } else {
            find_folder(conn, g, &moved)?
        };
    }
    if place.is_none() && frame.key.is_empty() && !frame.owner.is_empty() {
        frame.path.clear();
        frame.mode = "places".to_owned();
        return locations(conn, frame, disk, token);
    }
    let Some(place) = place else {
        return Err(SpacelumeError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "目录不存在或已被替换。",
        )));
    };
    let has_package_table: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE name='package_root' AND type='table'",
        [],
        |r| r.get(0),
    )?;
    let bridge = (place.skip.is_some() || place.key.is_empty())
        && has_package_table != 0
        && conn
            .query_row(
                "SELECT 1 FROM package_root b JOIN entry e ON b.g=e.g AND b.n=e.n WHERE b.g=?1 AND b.attached=1 AND e.p=?2 LIMIT 1",
                params![g, place.id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some();
    if !bridge && (place.skip.is_some() || place.key.is_empty()) {
        return Err(io_other("此目录只能查看上次汇总。"));
    }
    if bridge {
        frame.mode = "registered".to_owned();
    }
    if !paths::same(&frame.path, &place.directory) && !frame.key.is_empty() {
        if !frame.label.is_empty() {
            frame.label = paths::file_name(&place.directory).to_owned();
        }
        if frame.owner.starts_with("location:") {
            let replacement: Option<String> = conn
                .query_row(
                    "SELECT d.owner FROM roll r JOIN decision d ON d.t=r.t WHERE r.g=?1 AND r.n=?2 AND d.kind=?3 AND d.owner LIKE 'location:%' ORDER BY r.bytes DESC LIMIT 1",
                    params![g, place.id, frame.category],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(rep) = replacement
                && !rep.is_empty()
            {
                frame.owner = rep;
            }
        }
    }
    frame.path = place.directory.clone();
    frame.key = place.key.clone();
    let mut page = AnalysisPage::default();
    let bytes: i64 = conn.query_row(
        "SELECT coalesce(sum(r.bytes),0) FROM roll r JOIN decision d ON d.t=r.t WHERE r.g=?1 AND r.n=?2 AND (?3='' OR d.owner=?3) AND (?4='' OR d.kind=?4)",
        params![g, place.id, frame.owner, frame.category],
        |r| r.get(0),
    )?;
    frame.bytes = Some(bytes);
    let scope = if frame.owner.is_empty() && frame.category.is_empty() {
        "全部已计量内容"
    } else {
        "仅本分类计入"
    };
    page.note = format!(
        "{}{} {}  ·  {}{}",
        if bridge {
            "仅当前账户已登记的可读包 · "
        } else {
            ""
        },
        scope,
        Info::bytes(Some(bytes), 1),
        frame.path,
        if disk.needs_check || !disk.online {
            "  ·  上次结果"
        } else {
            ""
        }
    );
    let sql = browse_sql(frame.by_name);
    let offset = i64::from(frame.page) * i64::from(frame.size);
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params![
        g,
        place.id,
        frame.owner,
        frame.category,
        frame.size,
        offset
    ])?;
    while let Some(r) = rows.next()? {
        token.check()?;
        let name: String = r.get(0)?;
        let key: String = r.get(1)?;
        let directory = r.get::<_, i64>(2)? != 0;
        let path = match r.get::<_, Option<String>>(3)? {
            Some(p) => p,
            None => paths::combine(&frame.path, &name),
        };
        let total: i64 = r.get(11)?;
        page.items.push(AnalysisRow {
            volume: frame.volume.clone(),
            name,
            key,
            directory,
            path,
            bytes: Some(r.get(4)?),
            logical: Some(r.get(5)?),
            role: r.get(6)?,
            owner: r.get(7)?,
            category: r.get(8)?,
            reason: r.get(9)?,
            related: r.get(10)?,
            ..AnalysisRow::default()
        });
        page.total = total as i32;
    }
    Ok(page)
}

/// `more:<kind>` 的其余位置分页。
fn more(
    conn: &Connection,
    f: &NavFrame,
    disk: &Volume,
    token: &CancelToken,
) -> Result<AnalysisPage> {
    let mut page = AnalysisPage {
        note: format!(
            "按已计量容量汇总 · {} · 点击位置进入目录",
            Info::bytes(f.bytes, 1)
        ),
        ..AnalysisPage::default()
    };
    let order = if f.by_name {
        "ORDER BY title COLLATE NOCASE"
    } else {
        "ORDER BY amount DESC,owner"
    };
    let sql = format!(
        "WITH rest AS (SELECT d.owner,d.title,d.origin,d.role,d.why,sum(r.bytes) amount FROM roll r JOIN decision d ON d.t=r.t WHERE r.g=?1 AND r.n=1 AND d.kind=?2 AND (d.owner LIKE 'location:%' OR d.owner LIKE 'candidate:%') GROUP BY d.owner ORDER BY amount DESC,d.owner LIMIT -1 OFFSET ?3) SELECT owner,title,origin,role,why,amount,count(*) OVER() FROM rest {order} LIMIT ?4 OFFSET ?5"
    );
    let offset = i64::from(f.size) * i64::from(f.page);
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params![
        disk.generation,
        f.category,
        i64::from(super::accounting::POSITION_LIMIT),
        f.size,
        offset
    ])?;
    while let Some(r) = rows.next()? {
        token.check()?;
        let total: i64 = r.get(6)?;
        page.items.push(AnalysisRow {
            volume: disk.id.clone(),
            name: r.get(1)?,
            owner: r.get(0)?,
            path: r.get(2)?,
            role: r.get(3)?,
            reason: r.get(4)?,
            bytes: Some(r.get(5)?),
            directory: true,
            mode: "position".to_owned(),
            category: f.category.clone(),
            ..AnalysisRow::default()
        });
        page.total = total as i32;
    }
    Ok(page)
}

/// `places` 模式按卷根浏览。
fn locations(
    conn: &Connection,
    f: &mut NavFrame,
    disk: &Volume,
    token: &CancelToken,
) -> Result<AnalysisPage> {
    let root = find_folder(conn, disk.generation, &disk.index_root)?
        .ok_or_else(|| io_other("缺少索引根。"))?;
    let mut page = AnalysisPage {
        note: format!(
            "{} · 本盘计入 {} · 可查看其他磁盘和归属依据",
            f.category,
            Info::bytes(f.bytes, 1)
        ),
        ..AnalysisPage::default()
    };
    let sql = browse_sql(f.by_name);
    let offset = i64::from(f.page) * i64::from(f.size);
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params![
        disk.generation,
        root.id,
        f.owner,
        f.category,
        f.size,
        offset
    ])?;
    while let Some(r) = rows.next()? {
        token.check()?;
        let name: String = r.get(0)?;
        let key: String = r.get(1)?;
        let directory = r.get::<_, i64>(2)? != 0;
        let path = match r.get::<_, Option<String>>(3)? {
            Some(p) => p,
            None => paths::combine(&root.directory, &name),
        };
        let total: i64 = r.get(11)?;
        page.items.push(AnalysisRow {
            volume: f.volume.clone(),
            name,
            key,
            directory,
            path,
            bytes: Some(r.get(4)?),
            logical: Some(r.get(5)?),
            role: r.get(6)?,
            owner: r.get(7)?,
            category: r.get(8)?,
            reason: r.get(9)?,
            related: r.get(10)?,
            ..AnalysisRow::default()
        });
        page.total = total as i32;
    }
    Ok(page)
}

// ---------------------------------------------------------------------------
// Connections / Detail：跨卷位置与文件身份明细
// ---------------------------------------------------------------------------

/// 与该归属（`owner = id`）或 `related` 里列出它的归属相关的所有卷位置。
pub fn connections(conn: &Connection, id: &str) -> Result<Vec<RelatedPlace>> {
    let mut stmt = conn.prepare(
        "SELECT h.vol,d.owner,d.title,d.kind,d.role,d.origin,d.why,d.related,r.bytes,r.files
FROM head h JOIN roll r ON r.g=h.g AND r.n=1 JOIN decision d ON d.t=r.t
WHERE d.owner=?1 OR instr('|'||d.related||'|','|'||?1||'|')>0 ORDER BY r.bytes DESC",
    )?;
    let rows = stmt.query_map(params![id], |r| {
        Ok(RelatedPlace {
            volume: r.get(0)?,
            owner: r.get(1)?,
            title: r.get(2)?,
            category: r.get(3)?,
            role: r.get(4)?,
            path: r.get(5)?,
            evidence: r.get(6)?,
            related: r.get(7)?,
            bytes: r.get(8)?,
            files: r.get(9)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 按文件身份列出全部位置；目录额外汇总分类/文件数/跳过数，共享类别统计共享字节。
pub fn detail(conn: &Connection, v: &Volume, key: &str, path: &str) -> Result<IndexedDetail> {
    let g = active_generation(conn, v)?;
    let mut item = IndexedDetail {
        volume: v.id.clone(),
        generation: g,
        revision: v.revision,
        key: key.to_owned(),
        path: path.to_owned(),
        ..IndexedDetail::default()
    };
    let mut id: i64 = 0;
    {
        let mut stmt = conn.prepare(
            "SELECT e.n,ifnull(e.dir,''),e.folder,e.bytes,e.links,ifnull(p.dir,''),e.name,d.kind,d.owner,d.title,d.role,d.why,d.related,e.bill
FROM entry e INDEXED BY by_identity LEFT JOIN entry p ON p.g=e.g AND p.n=e.p LEFT JOIN decision d ON d.t=CASE WHEN e.bill=0 THEN e.tag ELSE e.bill END
WHERE e.g=?1 AND e.k=?2 AND e.k<>'' ORDER BY e.bill DESC,e.n",
        )?;
        let mut rows = stmt.query(params![g, key])?;
        while let Some(r) = rows.next()? {
            let folder = r.get::<_, i64>(2)? == 1;
            let location = if folder {
                r.get::<_, String>(1)?
            } else {
                paths::combine(&r.get::<_, String>(5)?, &r.get::<_, String>(6)?)
            };
            item.names.push(location);
            if id != 0 {
                continue;
            }
            id = r.get(0)?;
            item.directory = folder;
            if !folder {
                item.bytes = r.get(3)?;
                item.files = 1;
            }
            item.links = r.get(4)?;
            if let Some(kind) = r.get::<_, Option<String>>(7)? {
                item.category = kind;
                item.owner = r.get::<_, Option<String>>(8)?.unwrap_or_default();
                item.title = r.get::<_, Option<String>>(9)?.unwrap_or_default();
                item.role = r.get::<_, Option<String>>(10)?.unwrap_or_default();
                item.reason = r.get::<_, Option<String>>(11)?.unwrap_or_default();
                item.related = r.get::<_, Option<String>>(12)?.unwrap_or_default();
            }
        }
    }
    if id == 0 || !item.names.iter().any(|x| paths::same(x, path)) {
        return Err(io_other("原对象已变化，无法继续。"));
    }
    if item.directory {
        let mut stmt = conn.prepare(
            "SELECT d.kind,sum(r.bytes),sum(r.files) FROM roll r JOIN decision d ON r.t=d.t
WHERE r.g=?1 AND r.n=?2 GROUP BY d.kind",
        )?;
        let mut rows = stmt.query(params![g, id])?;
        while let Some(r) = rows.next()? {
            let kind: String = r.get(0)?;
            let bytes: i64 = r.get::<_, Option<i64>>(1)?.unwrap_or(0);
            let files: i64 = r.get::<_, Option<i64>>(2)?.unwrap_or(0);
            item.bytes += bytes;
            item.files += files;
            if kind == Kind::SHARED {
                item.shared += bytes;
            }
        }
        let mut stmt = conn.prepare(
            "SELECT ifnull(e.dir,p.dir) FROM entry e INDEXED BY skipped LEFT JOIN entry p ON p.g=e.g AND p.n=e.p WHERE e.g=?1 AND e.skip IS NOT NULL",
        )?;
        let mut rows = stmt.query(params![g])?;
        while let Some(r) = rows.next()? {
            if let Some(dir) = r.get::<_, Option<String>>(0)?
                && paths::inside(&dir, path)
            {
                item.skipped += 1;
            }
        }
    } else if item.category == Kind::SHARED {
        item.shared = item.bytes;
    }
    Ok(item)
}

// ---------------------------------------------------------------------------
// 查询门面的只读能力（见模块头注释）
// ---------------------------------------------------------------------------

/// 单卷根目录 `roll(g, n=1)` 的逐归属明细。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootRow {
    pub kind: String,
    pub owner: String,
    pub title: String,
    pub role: String,
    pub reason: String,
    pub related: String,
    pub origin: String,
    pub bytes: i64,
    pub files: i64,
    pub logical: i64,
}

/// 单卷根目录逐归属明细，按 `r.bytes DESC` 排序。
pub fn root_rows(conn: &Connection, generation: i64) -> Result<Vec<RootRow>> {
    let mut stmt = conn.prepare(
        "SELECT d.kind,d.owner,d.title,d.role,d.why,d.related,d.origin,r.bytes,r.files,r.logical FROM roll r
CROSS JOIN decision d ON d.g=r.g AND d.t=r.t WHERE r.g=?1 AND r.n=1 ORDER BY r.bytes DESC",
    )?;
    let rows = stmt.query_map(params![generation], |r| {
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
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 分类汇总行（`decision.kind` 原值；固定 13 类展示映射由查询层 `Kind::category` 完成）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryTotal {
    pub kind: String,
    pub bytes: i64,
    pub files: i64,
    pub logical: i64,
}

/// 跨卷（只统计当前 `head` 代）按 `decision.kind` 汇总字节/文件数/逻辑大小。
///
/// `volume` 为 `Some(vol)` 时只统计该卷。
pub fn category_totals(conn: &Connection, volume: Option<&str>) -> Result<Vec<CategoryTotal>> {
    let base = "SELECT d.kind,coalesce(sum(r.bytes),0),coalesce(sum(r.files),0),coalesce(sum(r.logical),0) FROM head h CROSS JOIN roll r ON r.g=h.g AND r.n=1 CROSS JOIN decision d ON d.g=r.g AND d.t=r.t";
    let sql = if volume.is_some() {
        format!("{base} WHERE h.vol=?1 GROUP BY d.kind ORDER BY 2 DESC,d.kind")
    } else {
        format!("{base} GROUP BY d.kind ORDER BY 2 DESC,d.kind")
    };
    let mut stmt = conn.prepare(&sql)?;
    let mapper = |r: &rusqlite::Row<'_>| {
        Ok(CategoryTotal {
            kind: r.get(0)?,
            bytes: r.get(1)?,
            files: r.get(2)?,
            logical: r.get(3)?,
        })
    };
    let rows = match volume {
        Some(vol) => stmt.query_map(params![vol], mapper)?,
        None => stmt.query_map([], mapper)?,
    };
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 卷根归属桶（当前 `head` 的 `roll.n=1` 行 join 决策）：`decision.kind` + `decision.owner`。
///
/// 手动改分类按 `owner` 匹配应用规则，`kind` 映射为自动分类；不保留路径，不用于展示用户文件路径。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryRootBucket {
    /// `decision.kind` 原值。
    pub kind: String,
    /// `decision.owner`（应用规则按它匹配；系统/共享等非应用归属自然不命中）。
    pub owner: String,
    /// 分配字节数合计。
    pub bytes: i64,
    /// 文件数合计。
    pub files: i64,
}

/// 跨卷（或单卷）卷根归属桶汇总当前 `head` 代；与 [`category_totals`] 同源（`roll.n=1` + 决策 `t`），
/// 额外保留 `owner` 供应用级手动分类覆盖使用。
pub fn category_root_buckets(
    conn: &Connection,
    volume: Option<&str>,
) -> Result<Vec<CategoryRootBucket>> {
    let base = "SELECT d.kind,d.owner,coalesce(sum(r.bytes),0),coalesce(sum(r.files),0) FROM head h CROSS JOIN roll r ON r.g=h.g AND r.n=1 CROSS JOIN decision d ON d.g=r.g AND d.t=r.t";
    let sql = if volume.is_some() {
        format!("{base} WHERE h.vol=?1 GROUP BY d.kind,d.owner ORDER BY 3 DESC,d.kind,d.owner")
    } else {
        format!("{base} GROUP BY d.kind,d.owner ORDER BY 3 DESC,d.kind,d.owner")
    };
    let mut stmt = conn.prepare(&sql)?;
    let mapper = |r: &rusqlite::Row<'_>| {
        Ok(CategoryRootBucket {
            kind: r.get(0)?,
            owner: r.get(1)?,
            bytes: r.get(2)?,
            files: r.get(3)?,
        })
    };
    let rows = match volume {
        Some(vol) => stmt.query_map(params![vol], mapper)?,
        None => stmt.query_map([], mapper)?,
    };
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 一级/二级目录节点的归属桶：`entry` 中 `folder=1 AND depth IN (1,2)` 的目录节点，按该节点的
/// `roll` 行 join 决策汇总（`roll.n=目录节点`，即该目录子树下按决策归属的字节/文件数）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryDirBucket {
    /// 目录深度（1 = 一级目录，2 = 二级目录）。
    pub depth: i64,
    /// 目录完整路径（`entry.dir`，如 `G:\data`、`G:\data\sub`）。
    pub path: String,
    /// `decision.kind` 原值。
    pub kind: String,
    /// `decision.owner`。
    pub owner: String,
    /// 该目录子树下归到此决策的字节数。
    pub bytes: i64,
    /// 该目录子树下归到此决策的文件数。
    pub files: i64,
}

/// 单卷一级/二级目录的归属桶（当前 `head` 代），按 `(节点, kind, owner)` 合并。
///
/// 依赖 `entry` 的 `by_level` 部分索引（`folder=1`）与 `roll` 主键前缀 `(g,n)`。
pub fn category_dir_buckets(conn: &Connection, volume: &str) -> Result<Vec<CategoryDirBucket>> {
    let mut stmt = conn.prepare(
        "SELECT e.depth,e.dir,d.kind,d.owner,coalesce(sum(r.bytes),0),coalesce(sum(r.files),0) \
         FROM head h JOIN entry e ON e.g=h.g AND e.folder=1 AND e.depth IN (1,2) \
         JOIN roll r ON r.g=e.g AND r.n=e.n JOIN decision d ON d.g=r.g AND d.t=r.t \
         WHERE h.vol=?1 GROUP BY e.n,e.depth,e.dir,d.kind,d.owner",
    )?;
    let rows = stmt.query_map(params![volume], |r| {
        Ok(CategoryDirBucket {
            depth: r.get(0)?,
            path: r.get(1)?,
            kind: r.get(2)?,
            owner: r.get(3)?,
            bytes: r.get(4)?,
            files: r.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 单卷指定父目录的直接子目录归属桶（当前 `head` 代）：`parent_key` 为规范化小写路径
/// （如 `f:\games`）；父目录必须是第 1–4 级目录，子目录为第 2–5 级，按 `(节点, kind, owner)` 合并。
/// 依赖 `by_directory` 的 `dir COLLATE NOCASE` 与 `by_parent`。
pub fn category_dir_children_buckets(
    conn: &Connection,
    volume: &str,
    parent_key: &str,
) -> Result<Vec<CategoryDirBucket>> {
    let mut stmt = conn.prepare(
        "SELECT e.depth,e.dir,d.kind,d.owner,coalesce(sum(r.bytes),0),coalesce(sum(r.files),0) \
         FROM head h \
         JOIN entry p ON p.g=h.g AND p.folder=1 AND p.depth BETWEEN 1 AND 4 \
           AND p.dir = ?2 COLLATE NOCASE \
         JOIN entry e ON e.g=p.g AND e.p=p.n AND e.folder=1 AND e.depth=p.depth+1 \
         JOIN roll r ON r.g=e.g AND r.n=e.n JOIN decision d ON d.g=r.g AND d.t=r.t \
         WHERE h.vol=?1 GROUP BY e.n,e.depth,e.dir,d.kind,d.owner",
    )?;
    let rows = stmt.query_map(params![volume, parent_key], |r| {
        Ok(CategoryDirBucket {
            depth: r.get(0)?,
            path: r.get(1)?,
            kind: r.get(2)?,
            owner: r.get(3)?,
            bytes: r.get(4)?,
            files: r.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 单卷指定目录规则路径的归属桶（当前 `head` 代）：只查第 1–5 级目录中命中
/// `rule_keys`（规范化小写路径）的目录节点，按 `(节点, kind, owner)` 合并。
/// 供目录规则差量覆盖使用，避免加载全盘所有层级目录。
pub fn category_rule_dir_buckets(
    conn: &Connection,
    volume: &str,
    rule_keys: &[String],
) -> Result<Vec<CategoryDirBucket>> {
    if rule_keys.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT e.depth,e.dir,d.kind,d.owner,coalesce(sum(r.bytes),0),coalesce(sum(r.files),0) \
         FROM head h \
         JOIN entry e ON e.g=h.g AND e.folder=1 AND e.depth BETWEEN 1 AND 5 \
           AND e.dir = ?2 COLLATE NOCASE \
         JOIN roll r ON r.g=e.g AND r.n=e.n JOIN decision d ON d.g=r.g AND d.t=r.t \
         WHERE h.vol=?1 GROUP BY e.n,e.depth,e.dir,d.kind,d.owner",
    )?;
    let mut out = Vec::new();
    for key in rule_keys {
        let rows = stmt.query_map(params![volume, key], |r| {
            Ok(CategoryDirBucket {
                depth: r.get(0)?,
                path: r.get(1)?,
                kind: r.get(2)?,
                owner: r.get(3)?,
                bytes: r.get(4)?,
                files: r.get(5)?,
            })
        })?;
        for row in rows {
            out.push(row?);
        }
    }
    Ok(out)
}

/// 计费文件列表的排序方式（`list_files` 的 `sort`：size/mtime/path）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSort {
    /// 按分配字节降序（`entry.bytes DESC`）。
    Size,
    /// 按 `entry.changed`（FILETIME 刻度）降序。
    Mtime,
    /// 按父目录路径、名称（ASCII 大小写不敏感）。
    Path,
}

/// 计费文件查询参数。
#[derive(Clone, Debug)]
pub struct FileQuery<'a> {
    /// 只列出该目录及其子目录下的文件（盘符路径；`None` 不限）。
    pub root: Option<&'a str>,
    /// 最小字节（`entry.bytes >= min_bytes`）。
    pub min_bytes: i64,
    /// 排序。
    pub sort: FileSort,
    /// 页大小。
    pub limit: usize,
    /// 偏移。
    pub offset: usize,
    /// 只统计这些卷 Id 的当前 head（大小写敏感，与 `head.vol` 存储一致）。
    /// `None` = 不过滤（存储层原始查询/直接调用测试）；`query::list_files` 传入快照里的在线卷 Id，
    /// 这样同盘符多块盘的离线缓存不会混入当前文件列表。空切片直接返回空页。
    pub volumes: Option<&'a [String]>,
}

/// 一条计费文件记录（路径由父目录 + 名称在 Rust 侧拼接）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRecord {
    pub path: String,
    pub key: String,
    pub name: String,
    pub dir: String,
    pub bytes: i64,
    /// `entry.changed`（FILETIME 100ns 刻度；由查询层换算 mtime）。
    pub changed: i64,
    pub kind: String,
    pub owner: String,
}

/// 计费文件分页结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilePageResult {
    pub total: usize,
    pub items: Vec<FileRecord>,
}

fn escape_like(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 4);
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '%' => out.push_str("\\%"),
            '_' => out.push_str("\\_"),
            other => out.push(other),
        }
    }
    out
}

/// 按 `bill>0` 的已计费普通文件分页（跨所有当前 head 代）。见模块头查询能力列表。
pub fn charged_files(conn: &Connection, query: &FileQuery<'_>) -> Result<FilePageResult> {
    let base = "FROM entry e JOIN entry p ON p.g=e.g AND p.n=e.p JOIN head h ON h.g=e.g LEFT JOIN decision d ON d.g=e.g AND d.t=e.bill WHERE e.folder=0 AND e.skip IS NULL AND e.bill>0 AND e.bytes>=?1";
    let mut values: Vec<Value> = vec![Value::Integer(query.min_bytes)];
    let mut filter = String::from(base);
    if let Some(root) = query.root {
        let base_dir = if paths::is_drive_path(root) && root.len() == 3 {
            root.to_owned()
        } else {
            let trimmed = root.trim_end_matches(['\\', '/']);
            if trimmed.is_empty() {
                root.to_owned()
            } else {
                trimmed.to_owned()
            }
        };
        let mut pattern = escape_like(&base_dir);
        if !base_dir.ends_with('\\') {
            pattern.push_str("\\\\");
        }
        pattern.push('%');
        filter.push_str(" AND (p.dir=?2 COLLATE NOCASE OR p.dir LIKE ?3 ESCAPE '\\')");
        values.push(Value::Text(base_dir));
        values.push(Value::Text(pattern));
    }
    if let Some(volumes) = query.volumes {
        if volumes.is_empty() {
            return Ok(FilePageResult::default());
        }
        let start = values.len() + 1;
        let placeholders = (0..volumes.len())
            .map(|offset| format!("?{}", start + offset))
            .collect::<Vec<_>>()
            .join(",");
        filter.push_str(&format!(" AND h.vol IN ({placeholders})"));
        values.extend(volumes.iter().map(|volume| Value::Text(volume.clone())));
    }
    let total: i64 = conn.query_row(
        &format!("SELECT count(*) {filter}"),
        params_from_iter(values.iter()),
        |r| r.get(0),
    )?;
    let order = match query.sort {
        FileSort::Size => "e.bytes DESC,e.g,e.n",
        FileSort::Mtime => "e.changed DESC,e.g,e.n",
        FileSort::Path => "p.dir COLLATE NOCASE,e.name COLLATE NOCASE,e.g,e.n",
    };
    let limit_at = values.len() + 1;
    let offset_at = values.len() + 2;
    let sql = format!(
        "SELECT e.k,e.name,e.bytes,e.changed,p.dir,d.kind,d.owner {filter} ORDER BY {order} LIMIT ?{limit_at} OFFSET ?{offset_at}"
    );
    values.push(Value::Integer(query.limit as i64));
    values.push(Value::Integer(query.offset as i64));
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(values.iter()))?;
    let mut items = Vec::new();
    while let Some(r) = rows.next()? {
        let key: String = r.get(0)?;
        let name: String = r.get(1)?;
        let bytes: i64 = r.get(2)?;
        let changed: i64 = r.get(3)?;
        let dir: String = r.get(4)?;
        let kind: String = r.get::<_, Option<String>>(5)?.unwrap_or_default();
        let owner: String = r.get::<_, Option<String>>(6)?.unwrap_or_default();
        items.push(FileRecord {
            path: paths::combine(&dir, &name),
            key,
            name,
            dir,
            bytes,
            changed,
            kind,
            owner,
        });
    }
    Ok(FilePageResult {
        total: usize::try_from(total.max(0)).unwrap_or(usize::MAX),
        items,
    })
}

impl ReadStore {
    /// 卷当前已发布代的 head。
    pub fn head(&self, volume: &str) -> Result<i64> {
        self.with_conn(|conn| head(conn, volume))
    }

    /// 单卷根目录明细（`roll n=1`）。
    pub fn root_rows(&self, generation: i64) -> Result<Vec<RootRow>> {
        self.with_conn(|conn| root_rows(conn, generation))
    }

    /// 跨卷（或单卷）分类汇总。
    pub fn category_totals(&self, volume: Option<&str>) -> Result<Vec<CategoryTotal>> {
        self.with_conn(|conn| category_totals(conn, volume))
    }

    /// 跨卷（或单卷）卷根归属桶（按 `kind`/`owner` 合并）的只读汇总。
    pub fn category_root_buckets(&self, volume: Option<&str>) -> Result<Vec<CategoryRootBucket>> {
        self.with_conn(|conn| category_root_buckets(conn, volume))
    }

    /// 单卷一级/二级目录节点的归属桶只读汇总。
    pub fn category_dir_buckets(&self, volume: &str) -> Result<Vec<CategoryDirBucket>> {
        self.with_conn(|conn| category_dir_buckets(conn, volume))
    }

    /// 单卷指定父目录的直接子目录归属桶只读汇总（`parent_key` 为规范化小写路径）。
    pub fn category_dir_children_buckets(
        &self,
        volume: &str,
        parent_key: &str,
    ) -> Result<Vec<CategoryDirBucket>> {
        self.with_conn(|conn| category_dir_children_buckets(conn, volume, parent_key))
    }

    /// 单卷指定目录规则路径的归属桶只读汇总（第 1–5 级）。
    pub fn category_rule_dir_buckets(
        &self,
        volume: &str,
        rule_keys: &[String],
    ) -> Result<Vec<CategoryDirBucket>> {
        self.with_conn(|conn| category_rule_dir_buckets(conn, volume, rule_keys))
    }

    /// 跨卷归属位置的只读入口。
    pub fn connections(&self, id: &str) -> Result<Vec<RelatedPlace>> {
        self.with_conn(|conn| connections(conn, id))
    }

    /// 文件身份明细的只读入口。
    pub fn detail(&self, volume: &Volume, key: &str, path: &str) -> Result<IndexedDetail> {
        self.with_conn(|conn| detail(conn, volume, key, path))
    }

    /// 浏览分页的只读入口（无隐私过滤）。
    pub fn browse_page(
        &self,
        frame: &mut NavFrame,
        disk: &Volume,
        token: &CancelToken,
    ) -> Result<AnalysisPage> {
        self.with_conn(|conn| browse_page(conn, frame, disk, token))
    }

    /// 计费文件分页（M4 `list_files` 底层）。
    pub fn charged_files(&self, query: &FileQuery<'_>) -> Result<FilePageResult> {
        self.with_conn(|conn| charged_files(conn, query))
    }
}
