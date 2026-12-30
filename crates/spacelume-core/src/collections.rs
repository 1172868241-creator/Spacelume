//! 合集存储与查询（`docs/architecture.md` §7、`docs/scope.md` §4.9）。
//!
//! 合集只保存索引中文件/目录的引用身份（卷 + 文件身份键 + 上次路径 + 是否目录 + 类型 + 加入时间），
//! 元数据写入自有数据库的 `collections` / `members` 辅助表，不复制、不移动、不改动用户文件。
//!
//! - 读接口只使用 [`ReadStore`]，不写库；
//! - 写接口使用 [`Store`] 的 `BEGIN IMMEDIATE` 事务，失败回滚，只写 `collections`/`members` 两张表；
//! - 成员详情按当前快照与索引核对位置，返回 `present`/`moved`/`offline`/`unindexed`/`missing`；
//! - 候选搜索只读当前在线且已有索引的卷，按名称或完整路径匹配（`%`/`_`/`\` 按字面量转义）。

use std::collections::HashSet;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::{Result, SpacelumeError};
use crate::model::models::Snapshot;
use crate::model::paths;
use crate::store::db::{ReadStore, Store};
use crate::store::index_sql;
use crate::win::ntfs::now_ticks;

/// 合集名称最大字符数（`trim()` 之后按 Unicode 标量计）。
const MAX_NAME_CHARS: usize = 80;
/// 候选搜索关键词最大字符数。
const MAX_QUERY_CHARS: usize = 200;
/// 候选搜索默认返回条数。
const DEFAULT_CANDIDATE_LIMIT: u32 = 60;
/// 候选搜索最大返回条数。
const MAX_CANDIDATE_LIMIT: u32 = 100;
/// 新合集编号冲突时的最大重试次数。
const ID_RETRIES: usize = 16;

const STATE_PRESENT: &str = "present";
const STATE_MOVED: &str = "moved";
const STATE_OFFLINE: &str = "offline";
const STATE_UNINDEXED: &str = "unindexed";
const STATE_MISSING: &str = "missing";

const LABEL_MOVED: &str = "位置已更新";
const LABEL_OFFLINE: &str = "磁盘离线";
const LABEL_UNINDEXED: &str = "等待核对磁盘";
const LABEL_MISSING: &str = "未找到原件";

/// 合集摘要（列表项）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct CollectionSummary {
    /// 合集编号。
    pub id: String,
    /// 合集名称。
    pub name: String,
    /// 成员数量。
    pub count: u32,
    /// 成员涉及的卷数量（按 `vol` 去重）。
    pub volumes: u32,
}

/// 合集成员：按当前快照与索引核对后的展示信息。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct CollectionMember {
    /// 卷标识。
    pub volume: String,
    /// 文件身份键。
    pub key: String,
    /// 当前路径（离线/未索引/未找到时为保存的路径）。
    pub path: String,
    /// 展示名称。
    pub name: String,
    /// 是否为目录。
    pub folder: bool,
    /// 类型（优先当前归属分类，否则为保存值）。
    pub kind: String,
    /// 占用字节数（文件取当前索引，目录取汇总；不可核对时为 0）。
    pub bytes: u64,
    /// `"present"` | `"moved"` | `"offline"` | `"unindexed"` | `"missing"`
    pub state: String,
    /// 状态说明（`present` 为空串）。
    pub state_label: String,
    /// 是否可打开/查看引用（仅在线且核对到当前条目）。
    pub ready: bool,
}

/// 合集详情。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct CollectionDetail {
    /// 合集编号。
    pub id: String,
    /// 合集名称。
    pub name: String,
    /// 成员数量。
    pub count: u32,
    /// 成员涉及的卷数量。
    pub volumes: u32,
    /// 成员列表（按加入时间倒序，然后按路径排序）。
    pub members: Vec<CollectionMember>,
}

/// 可加入合集的索引候选（文件或目录）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct CollectionCandidate {
    /// 卷标识。
    pub volume: String,
    /// 文件身份键。
    pub key: String,
    /// 完整路径。
    pub path: String,
    /// 名称。
    pub name: String,
    /// 是否为目录。
    pub folder: bool,
    /// 类型（归属分类，或目录的「文件夹」）。
    pub kind: String,
    /// 占用字节数（目录为 0）。
    pub bytes: u64,
}

/// 进程内单调时间戳：保证同一时刻连续操作也能得到严格递增的加入/修改时间。
static LAST_STAMP: AtomicI64 = AtomicI64::new(0);
/// 进程内编号序号，配合时间纳秒与进程号生成合集编号。
static ID_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn next_stamp() -> i64 {
    let now = now_ticks();
    let mut last = LAST_STAMP.load(Ordering::Relaxed);
    loop {
        let next = now.max(last.saturating_add(1));
        match LAST_STAMP.compare_exchange_weak(last, next, Ordering::SeqCst, Ordering::Relaxed) {
            Ok(_) => return next,
            Err(current) => last = current,
        }
    }
}

fn fresh_collection_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let seq = ID_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("c-{nanos:x}-{pid:x}-{seq:x}")
}

fn to_count(value: i64) -> u32 {
    u32::try_from(value.max(0)).unwrap_or(u32::MAX)
}

fn to_bytes(value: i64) -> u64 {
    u64::try_from(value.max(0)).unwrap_or(0)
}

fn collection_not_found() -> SpacelumeError {
    SpacelumeError::NotFound("找不到这个合集，请刷新。".to_owned())
}

fn duplicate_collection_name() -> SpacelumeError {
    SpacelumeError::InvalidData("已有同名合集，请换一个名称。".to_owned())
}

/// 校验并返回规整后的名称：去除首尾空白，1 至 80 个字符，不允许控制字符。
fn validate_name(input: &str) -> Result<String> {
    let text = input.trim();
    if text.is_empty() {
        return Err(SpacelumeError::InvalidData("请输入合集名称。".to_owned()));
    }
    if text.chars().count() > MAX_NAME_CHARS || text.chars().any(char::is_control) {
        return Err(SpacelumeError::InvalidData(
            "合集名称需为 1 至 80 个字符。".to_owned(),
        ));
    }
    Ok(text.to_owned())
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1",
            params![name],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

fn collection_exists(conn: &Connection, id: &str) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM collections WHERE id=?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

fn folded_taken(conn: &Connection, folded: &str, exclude: Option<&str>) -> Result<bool> {
    let found: Option<i64> = match exclude {
        Some(id) => conn
            .query_row(
                "SELECT 1 FROM collections WHERE folded=?1 AND id<>?2 LIMIT 1",
                params![folded, id],
                |row| row.get(0),
            )
            .optional()?,
        None => conn
            .query_row(
                "SELECT 1 FROM collections WHERE folded=?1 LIMIT 1",
                params![folded],
                |row| row.get(0),
            )
            .optional()?,
    };
    Ok(found.is_some())
}

fn member_stats(conn: &Connection, shelf: &str) -> Result<(u32, u32)> {
    let (count, volumes): (i64, i64) = conn.query_row(
        "SELECT count(entity), count(DISTINCT vol) FROM members WHERE shelf=?1",
        params![shelf],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok((to_count(count), to_count(volumes)))
}

/// 插入合集行；编号冲突时重新生成编号重试，其它冲突原样返回。
fn insert_collection(conn: &Connection, name: &str, folded: &str, stamp: i64) -> Result<String> {
    let mut last_error: Option<rusqlite::Error> = None;
    for _ in 0..ID_RETRIES {
        let id = fresh_collection_id();
        let outcome = conn.execute(
            "INSERT INTO collections(id, name, folded, created, modified) VALUES(?1, ?2, ?3, ?4, ?4)",
            params![id, name, folded, stamp],
        );
        match outcome {
            Ok(_) => return Ok(id),
            Err(err) => {
                let taken: Option<i64> = conn
                    .query_row(
                        "SELECT 1 FROM collections WHERE id=?1",
                        params![id],
                        |row| row.get(0),
                    )
                    .optional()?;
                if taken.is_none() {
                    return Err(err.into());
                }
                last_error = Some(err);
            }
        }
    }
    match last_error {
        Some(err) => Err(err.into()),
        None => Err(SpacelumeError::Sqlite("合集编号生成失败。".to_owned())),
    }
}

/// 写事务收尾：成功提交，失败（含提交失败）回滚。
fn finish_write<T>(store: &Store, result: Result<T>) -> Result<T> {
    match result {
        Ok(value) => match store.commit() {
            Ok(()) => Ok(value),
            Err(err) => {
                store.rollback();
                Err(err)
            }
        },
        Err(err) => {
            store.rollback();
            Err(err)
        }
    }
}

/// 列出全部合集摘要，按修改时间倒序、名称排序；旧库缺少合集表时返回空列表。
pub fn list_collections(store: &ReadStore) -> Result<Vec<CollectionSummary>> {
    store.with_conn(|conn| {
        if !table_exists(conn, "collections")? || !table_exists(conn, "members")? {
            return Ok(Vec::new());
        }
        let mut stmt = conn.prepare(
            "SELECT c.id, c.name, count(m.entity), count(DISTINCT m.vol) \
             FROM collections c LEFT JOIN members m ON m.shelf = c.id \
             GROUP BY c.id ORDER BY c.modified DESC, c.name",
        )?;
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let name: String = row.get(1)?;
            let count: i64 = row.get(2)?;
            let volumes: i64 = row.get(3)?;
            out.push(CollectionSummary {
                id,
                name,
                count: to_count(count),
                volumes: to_count(volumes),
            });
        }
        Ok(out)
    })
}

/// 读取合集详情；成员按当前快照与索引核对位置。合集不存在返回中文 `NotFound`。
pub fn get_collection(store: &ReadStore, id: &str) -> Result<CollectionDetail> {
    let snapshot = store.read_snapshot()?;
    store.with_conn(|conn| get_collection_conn(conn, id, &snapshot))
}

fn get_collection_conn(
    conn: &Connection,
    id: &str,
    snapshot: &Snapshot,
) -> Result<CollectionDetail> {
    if !table_exists(conn, "collections")? {
        return Err(collection_not_found());
    }
    let name: Option<String> = conn
        .query_row(
            "SELECT name FROM collections WHERE id=?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(name) = name else {
        return Err(collection_not_found());
    };
    let rows = if table_exists(conn, "members")? {
        load_member_rows(conn, id)?
    } else {
        Vec::new()
    };
    let mut members = Vec::with_capacity(rows.len());
    for row in &rows {
        members.push(resolve_member(conn, snapshot, row)?);
    }
    let count = to_count(i64::try_from(members.len()).unwrap_or(i64::MAX));
    let distinct: HashSet<&str> = members.iter().map(|item| item.volume.as_str()).collect();
    let volumes = to_count(i64::try_from(distinct.len()).unwrap_or(i64::MAX));
    Ok(CollectionDetail {
        id: id.to_owned(),
        name,
        count,
        volumes,
        members,
    })
}

struct MemberRow {
    vol: String,
    entity: String,
    path: String,
    folder: bool,
    kind: String,
}

fn load_member_rows(conn: &Connection, shelf: &str) -> Result<Vec<MemberRow>> {
    let mut stmt = conn.prepare(
        "SELECT vol, entity, path, folder, kind FROM members WHERE shelf=?1 \
         ORDER BY added DESC, path, vol, entity",
    )?;
    let mut rows = stmt.query(params![shelf])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(MemberRow {
            vol: row.get(0)?,
            entity: row.get(1)?,
            path: row.get(2)?,
            folder: row.get::<_, i64>(3)? != 0,
            kind: row.get(4)?,
        });
    }
    Ok(out)
}

fn resolve_member(
    conn: &Connection,
    snapshot: &Snapshot,
    member: &MemberRow,
) -> Result<CollectionMember> {
    let unresolved = |state: &str, label: &str| CollectionMember {
        volume: member.vol.clone(),
        key: member.entity.clone(),
        path: member.path.clone(),
        name: paths::file_name(&member.path).to_owned(),
        folder: member.folder,
        kind: member.kind.clone(),
        bytes: 0,
        state: state.to_owned(),
        state_label: label.to_owned(),
        ready: false,
    };
    let Some(disk) = snapshot.drive(&member.vol) else {
        return Ok(unresolved(STATE_OFFLINE, LABEL_OFFLINE));
    };
    if !disk.online {
        return Ok(unresolved(STATE_OFFLINE, LABEL_OFFLINE));
    }
    let generation = index_sql::head(conn, &disk.id)?;
    if disk.generation <= 0 || disk.index_error.is_some() || generation == 0 {
        return Ok(unresolved(STATE_UNINDEXED, LABEL_UNINDEXED));
    }
    if member.entity.is_empty() {
        return Ok(unresolved(STATE_MISSING, LABEL_MISSING));
    }
    let entries = find_entries(conn, generation, &member.entity, member.folder)?;
    let chosen = entries
        .iter()
        .find(|entry| paths::same(&entry.path, &member.path))
        .or_else(|| entries.first());
    let Some(entry) = chosen else {
        return Ok(unresolved(STATE_MISSING, LABEL_MISSING));
    };
    let present = paths::same(&entry.path, &member.path);
    let (state, label) = if present {
        (STATE_PRESENT, "")
    } else {
        (STATE_MOVED, LABEL_MOVED)
    };
    let kind = match &entry.kind {
        Some(kind) => kind.clone(),
        None => member.kind.clone(),
    };
    let name = if entry.name.is_empty() {
        paths::file_name(&entry.path).to_owned()
    } else {
        entry.name.clone()
    };
    Ok(CollectionMember {
        volume: member.vol.clone(),
        key: member.entity.clone(),
        path: entry.path.clone(),
        name,
        folder: member.folder,
        kind,
        bytes: to_bytes(entry.bytes),
        state: state.to_owned(),
        state_label: label.to_owned(),
        ready: true,
    })
}

struct EntryMatch {
    name: String,
    path: String,
    kind: Option<String>,
    bytes: i64,
}

/// 按 `(代, 身份键, 是否目录)` 取当前条目行，重建当前路径；按行号升序返回。
///
/// 显式使用 `by_identity(g,k)` 索引：优化器在 `ORDER BY e.n LIMIT` 等场景下可能改走主键
/// 逐卷扫描（大库上每次成员核对要上百毫秒）；索引提示只影响查找方式，不改变结果顺序。
const ENTRY_MATCH_SQL: &str = "\
SELECT e.name, e.dir, p.dir, d.kind, \
 CASE WHEN e.folder=1 THEN COALESCE((SELECT SUM(r.bytes) FROM roll r WHERE r.g=e.g AND r.n=e.n), 0) \
      ELSE COALESCE(e.bytes, 0) END \
FROM entry e INDEXED BY by_identity \
LEFT JOIN entry p ON p.g=e.g AND p.n=e.p \
LEFT JOIN decision d ON d.g=e.g AND d.t=e.bill \
WHERE e.g=?1 AND e.k=?2 AND e.k<>'' AND e.folder=?3 \
ORDER BY e.n";

fn find_entries(
    conn: &Connection,
    generation: i64,
    key: &str,
    folder: bool,
) -> Result<Vec<EntryMatch>> {
    let mut stmt = conn.prepare_cached(ENTRY_MATCH_SQL)?;
    let mut rows = stmt.query(params![generation, key, i64::from(folder)])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let dir: Option<String> = row.get(1)?;
        let parent_dir: Option<String> = row.get(2)?;
        let kind: Option<String> = row.get(3)?;
        let bytes: i64 = row.get(4)?;
        let path = if folder {
            match dir {
                Some(value) if !value.is_empty() => value,
                _ => continue,
            }
        } else {
            if name.is_empty() {
                continue;
            }
            match parent_dir {
                Some(value) if !value.is_empty() => paths::combine(&value, &name),
                _ => continue,
            }
        };
        if !paths::is_drive_path(&path) {
            continue;
        }
        out.push(EntryMatch {
            name,
            path,
            kind,
            bytes,
        });
    }
    Ok(out)
}

/// 创建合集；名称校验失败或与已有合集重名（不区分大小写）返回中文 `InvalidData`。
pub fn create_collection(store: &Store, name: &str) -> Result<CollectionSummary> {
    let valid = validate_name(name)?;
    let folded = valid.to_uppercase();
    store.begin_immediate()?;
    let result = store.with_conn(|conn| {
        if folded_taken(conn, &folded, None)? {
            return Err(duplicate_collection_name());
        }
        let stamp = next_stamp();
        let id = insert_collection(conn, &valid, &folded, stamp)?;
        Ok(CollectionSummary {
            id,
            name: valid.clone(),
            count: 0,
            volumes: 0,
        })
    });
    finish_write(store, result)
}

/// 重命名合集；不改动成员记录。合集不存在返回中文 `NotFound`。
pub fn rename_collection(store: &Store, id: &str, name: &str) -> Result<CollectionSummary> {
    let valid = validate_name(name)?;
    let folded = valid.to_uppercase();
    store.begin_immediate()?;
    let result = store.with_conn(|conn| {
        if !collection_exists(conn, id)? {
            return Err(collection_not_found());
        }
        if folded_taken(conn, &folded, Some(id))? {
            return Err(duplicate_collection_name());
        }
        let modified = next_stamp();
        let changed = conn.execute(
            "UPDATE collections SET name=?1, folded=?2, modified=?3 WHERE id=?4",
            params![valid, folded, modified, id],
        )?;
        if changed == 0 {
            return Err(collection_not_found());
        }
        let (count, volumes) = member_stats(conn, id)?;
        Ok(CollectionSummary {
            id: id.to_owned(),
            name: valid.clone(),
            count,
            volumes,
        })
    });
    finish_write(store, result)
}

/// 解散合集：只删除自有 DB 中的成员与合集记录，可重复调用（不存在也返回成功）。
pub fn dissolve_collection(store: &Store, id: &str) -> Result<()> {
    store.begin_immediate()?;
    let result = store.with_conn(|conn| {
        let _ = conn.execute("DELETE FROM members WHERE shelf=?1", params![id])?;
        let _ = conn.execute("DELETE FROM collections WHERE id=?1", params![id])?;
        Ok(())
    });
    finish_write(store, result)
}

/// 添加合集成员：逐项按当前快照与索引核对身份、目录位与路径，核对失败的项跳过；
/// 重复成员（同卷同身份键）跳过；返回实际新增数量。
pub fn add_collection_members(
    store: &Store,
    id: &str,
    items: &[CollectionCandidate],
) -> Result<u32> {
    store.begin_immediate()?;
    let result = (|| -> Result<u32> {
        if !store.with_conn(|conn| collection_exists(conn, id))? {
            return Err(collection_not_found());
        }
        if items.is_empty() {
            return Ok(0);
        }
        let snapshot = store.read_snapshot()?;
        store.with_conn(|conn| add_members_conn(conn, id, items, &snapshot))
    })();
    finish_write(store, result)
}

fn add_members_conn(
    conn: &Connection,
    shelf: &str,
    items: &[CollectionCandidate],
    snapshot: &Snapshot,
) -> Result<u32> {
    let mut written: u32 = 0;
    for item in items {
        if item.volume.is_empty() || item.key.is_empty() || !paths::is_drive_path(&item.path) {
            continue;
        }
        let Some(disk) = snapshot.drive(&item.volume) else {
            continue;
        };
        if !disk.online || disk.generation <= 0 || disk.index_error.is_some() {
            continue;
        }
        let generation = index_sql::head(conn, &disk.id)?;
        if generation == 0 {
            continue;
        }
        let entries = find_entries(conn, generation, &item.key, item.folder)?;
        let Some(entry) = entries
            .iter()
            .find(|entry| paths::same(&entry.path, &item.path))
        else {
            continue;
        };
        let kind = match &entry.kind {
            Some(kind) => kind.clone(),
            None => item.kind.clone(),
        };
        let changed = conn.execute(
            "INSERT INTO members(shelf, vol, entity, path, folder, kind, added) \
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7) \
             ON CONFLICT(shelf, vol, entity) DO NOTHING",
            params![
                shelf,
                disk.id,
                item.key,
                entry.path,
                i64::from(item.folder),
                kind,
                next_stamp(),
            ],
        )?;
        if changed > 0 {
            written = written.saturating_add(1);
        }
    }
    if written > 0 {
        let modified = next_stamp();
        let _ = conn.execute(
            "UPDATE collections SET modified=?1 WHERE id=?2",
            params![modified, shelf],
        )?;
    }
    Ok(written)
}

/// 移出单个成员：合集不存在返回中文 `NotFound`；返回是否实际删除了该成员。
pub fn remove_collection_member(store: &Store, id: &str, volume: &str, key: &str) -> Result<bool> {
    store.begin_immediate()?;
    let result = store.with_conn(|conn| {
        if !collection_exists(conn, id)? {
            return Err(collection_not_found());
        }
        let deleted = conn.execute(
            "DELETE FROM members WHERE shelf=?1 AND vol=?2 AND entity=?3",
            params![id, volume, key],
        )?;
        if deleted > 0 {
            let modified = next_stamp();
            let _ = conn.execute(
                "UPDATE collections SET modified=?1 WHERE id=?2",
                params![modified, id],
            )?;
        }
        Ok(deleted > 0)
    });
    finish_write(store, result)
}

/// 候选搜索：在当前在线且已有可用索引的卷中按名称或完整路径搜索目录与已计费文件。
///
/// `query` 去除首尾空白后为空返回空列表；超过 200 个字符返回中文 `InvalidData`；
/// `limit` 默认 60，限制在 1 至 100。结果先目录后文件，各自按名称（ASCII 不区分大小写）、
/// 条目行号排序。
pub fn search_collection_candidates(
    store: &ReadStore,
    query: &str,
    limit: Option<u32>,
) -> Result<Vec<CollectionCandidate>> {
    let text = query.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.chars().count() > MAX_QUERY_CHARS {
        return Err(SpacelumeError::InvalidData(format!(
            "搜索内容过长，请缩短到 {MAX_QUERY_CHARS} 个字符以内。"
        )));
    }
    let limit = limit
        .map(|value| value.clamp(1, MAX_CANDIDATE_LIMIT))
        .unwrap_or(DEFAULT_CANDIDATE_LIMIT);
    let pattern = format!("%{}%", escape_like(text));
    // 查询词不含路径分隔符时，完整路径包含它等价于：名称匹配、父目录完整路径匹配，或目录自身
    // 路径匹配（文件名与父目录的边界必然经过分隔符，无分隔符的查询不可能跨过该边界）。这样
    // 不必为每个条目拼接完整路径，可用父目录编号集合代替逐行子串比较；含分隔符的查询仍按
    // 完整路径精确比较。
    let exact_path_match = text.contains('\\') || text.contains('/');
    let snapshot = store.read_snapshot()?;
    store.with_conn(|conn| {
        let sql = candidate_query(exact_path_match);
        let mut stmt = conn.prepare(&sql)?;
        let mut seen_volumes: HashSet<String> = HashSet::new();
        let mut ranked: Vec<RankedCandidate> = Vec::new();
        for disk in &snapshot.volumes {
            if !disk.online || disk.generation <= 0 || disk.index_error.is_some() {
                continue;
            }
            if !seen_volumes.insert(disk.id.to_uppercase()) {
                continue;
            }
            let generation = index_sql::head(conn, &disk.id)?;
            if generation == 0 {
                continue;
            }
            let mut rows = stmt.query(params![generation, pattern, i64::from(limit)])?;
            while let Some(row) = rows.next()? {
                let entry_no: i64 = row.get(0)?;
                let key: String = row.get(1)?;
                let name: String = row.get(2)?;
                let folder = row.get::<_, i64>(3)? != 0;
                let kind: String = row.get(4)?;
                let bytes: i64 = row.get(5)?;
                let path: Option<String> = row.get(6)?;
                let Some(path) = path else {
                    continue;
                };
                if !paths::is_drive_path(&path) {
                    continue;
                }
                ranked.push(RankedCandidate {
                    folder,
                    sort_name: name.to_ascii_lowercase(),
                    entry_no,
                    volume: disk.id.clone(),
                    candidate: CollectionCandidate {
                        volume: disk.id.clone(),
                        key,
                        path,
                        name,
                        folder,
                        kind,
                        bytes: to_bytes(bytes),
                    },
                });
            }
        }
        ranked.sort_by(|a, b| {
            b.folder
                .cmp(&a.folder)
                .then_with(|| a.sort_name.cmp(&b.sort_name))
                .then_with(|| a.entry_no.cmp(&b.entry_no))
                .then_with(|| a.volume.cmp(&b.volume))
        });
        ranked.truncate(limit as usize);
        Ok(ranked.into_iter().map(|item| item.candidate).collect())
    })
}

struct RankedCandidate {
    folder: bool,
    sort_name: String,
    entry_no: i64,
    volume: String,
    candidate: CollectionCandidate,
}

/// 候选搜索中文件/目录的当前完整路径表达式：目录取 `e.dir`，文件取父目录加名称。
const CANDIDATE_PATH_EXPR: &str = "CASE WHEN e.folder=1 THEN e.dir ELSE COALESCE(p.dir, '') || CASE WHEN substr(COALESCE(p.dir, ''), -1) = '\\' THEN '' ELSE '\\' END || e.name END";

fn candidate_query(exact_path_match: bool) -> String {
    let path_match = if exact_path_match {
        format!("({CANDIDATE_PATH_EXPR} COLLATE NOCASE LIKE ?2 ESCAPE '\\')")
    } else {
        "e.p IN (SELECT fp.n FROM entry fp WHERE fp.g=?1 AND fp.folder=1 \
         AND fp.dir COLLATE NOCASE LIKE ?2 ESCAPE '\\') \
         OR (e.folder=1 AND e.dir COLLATE NOCASE LIKE ?2 ESCAPE '\\')"
            .to_owned()
    };
    format!(
        "SELECT e.n, e.k, e.name, e.folder, \
         COALESCE(d.kind, CASE WHEN e.folder=1 THEN '文件夹' ELSE '' END), \
         CASE WHEN e.folder=1 THEN 0 ELSE COALESCE(e.bytes, 0) END, \
         {CANDIDATE_PATH_EXPR} \
         FROM entry e \
         LEFT JOIN entry p ON p.g=e.g AND p.n=e.p \
         LEFT JOIN decision d ON d.g=e.g AND d.t=e.bill \
         WHERE e.g=?1 AND e.skip IS NULL AND e.k<>'' \
           AND (e.folder=1 OR (e.folder=0 AND e.bill>0)) \
           AND (e.name COLLATE NOCASE LIKE ?2 ESCAPE '\\' \
                OR {path_match}) \
         ORDER BY e.folder DESC, e.name COLLATE NOCASE, e.n \
         LIMIT ?3"
    )
}

/// 转义 LIKE 通配符，使 `%`、`_`、`\` 按字面量匹配（配合 `ESCAPE '\'`）。
fn escape_like(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests;
