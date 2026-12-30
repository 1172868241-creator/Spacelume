//! 增量对账：目录子项差异 → `entry`/`roll` 更新，以及变更范围解析（`scope` / `reconcile` /
//! `replay_during_scan`）。
//!
//! 跨模块接口：store 不依赖 `scan/`，把对目录读取器的需求抽成 [`TreeSource`] trait，由扫描层实现：
//! - `children(folder, previous_count)`：枚举目录直接子项并分配行号；
//! - `next()/set_next()/alloc_id()`：当前行号与行号分配；
//! - `root()/data()/token()/disk()/check_volume()`：索引根、数据目录、取消令牌、目标卷与卷复核；
//! - `populate(store, g, progress)`：全量枚举落 `entry`，写库用
//!   [`super::index_writes::insert_entry`] 等。
//!
//! `TreeSource::children`/`check_volume` 实现在被调用期间不得回调 [`Store`] 的加锁方法
//! （调用方通常已持有连接锁）；只有 `populate` 是在不持锁时调用，可自由使用 `store` 的公开写方法。
//!
//! 规则：跳过原因文案、`by_parent`/`by_directory` 索引提示、`work`/`touched`/`removed`
//! 临时表、`newly_covered` 范围记账、`rail_files`/`WeGameLauncher`/`WeGameApps`/`jdk-` 触达规则。

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use crate::classify::Kind;
use crate::classify::launcher_libraries::game_library_name;
use crate::classify::markers::affects_boundary;
use crate::error::{Result, SpacelumeError};
use crate::model::ci::{ci_cmp, ends_with_ci, starts_with_ci};
use crate::model::models::{ProgressInfo, Volume};
use crate::model::paths;
use crate::win::CancelToken;

use super::db::{Store, io_other};
use super::index_writes::{EntryRow, insert_entry};
use super::volume_changes;

/// store 所需目录读取器的能力接口（由扫描层实现）。
pub trait TreeSource {
    /// 当前目标卷对象（登记包核对 `inspect` 时使用）。
    fn disk(&self) -> &Volume;
    /// 规范化后的索引根。
    fn root(&self) -> &str;
    /// 本程序数据目录（规范化后）。
    fn data(&self) -> &str;
    /// 取消令牌。
    fn token(&self) -> &CancelToken;
    /// 当前已分配的最大行号。
    fn next(&self) -> i64;
    /// 写回 `next` 行号。
    fn set_next(&mut self, value: i64);
    /// 分配下一个行号。
    fn alloc_id(&mut self) -> i64 {
        let id = self.next().saturating_add(1);
        self.set_next(id);
        id
    }
    /// 目录读取并行度（默认 1）。
    fn parallelism(&self) -> i32 {
        1
    }
    /// 设置是否顺序读取。
    fn set_sequential(&mut self, _value: bool) {}
    /// 是否顺序读取（用于批量元数据判定：`!tree.sequential()`）。
    fn sequential(&self) -> bool {
        false
    }
    /// 设置批量元数据模式。
    fn set_batch_metadata(&mut self, _value: bool) {}
    /// 设置是否在写入后校验最终路径。
    fn verify_final_paths(&mut self, _value: bool) {}
    /// 枚举该目录的直接子项并分配行号（`id = ++next`，`parent = folder.id`，`depth = folder.depth + 1`）。
    fn children(&mut self, folder: &EntryRow, previous_count: usize) -> Result<Vec<EntryRow>>;
    /// 复核根目录身份后返回最新卷读数。
    fn check_volume(&mut self) -> Result<Volume>;
    /// 全量枚举整棵树，逐批调用 [`Store::insert_entry_batch`] 写入不可见的代。
    /// 调用时 store 不持内部连接锁，可自由调用 store 的公开方法。
    fn populate(
        &mut self,
        store: &Store,
        generation: i64,
        progress: Option<&dyn Fn(ProgressInfo)>,
    ) -> Result<()>;
}

/// `find_folder` 命中的目录行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderRow {
    pub id: i64,
    pub parent: i64,
    pub depth: i64,
    pub key: String,
    pub directory: String,
    pub skip: Option<String>,
}

impl FolderRow {
    /// 转成 [`TreeSource::children`] 需要的文件夹行。
    pub fn as_entry(&self) -> EntryRow {
        EntryRow {
            id: self.id,
            parent: self.parent,
            depth: self.depth,
            name: paths::file_name(&self.directory).to_owned(),
            key: self.key.clone(),
            directory: Some(self.directory.clone()),
            skip: self.skip.clone(),
            ..EntryRow::default()
        }
    }
}

/// `reconcile` 中按名称索引的既有子项快照。
#[derive(Clone, Debug)]
struct OldEntry {
    n: i64,
    key: String,
    folder: bool,
    skip: Option<String>,
    changed: i64,
    bytes: i64,
    logical: i64,
    links: i64,
    flags: i64,
}

/// `reconcile`/`scope` 视为“永久排除”的跳过原因。
fn permanently_excluded(skip: &str) -> bool {
    matches!(
        skip,
        "系统保留或回收站" | "本程序数据库" | "本程序未提交的暂存项目" | "链接、脱机文件或云占位"
    )
}

/// 取不到属性且 Win32 错误码为 2/3 视为不存在。
fn is_missing(path: &str) -> bool {
    match crate::win::ntfs::file_attributes(path) {
        Ok(_) => false,
        Err(SpacelumeError::Win32 { code, .. }) => code == 2 || code == 3,
        Err(_) => false,
    }
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

/// 按 `dir` 大小写不敏感找目录行。
pub fn find_folder(conn: &Connection, generation: i64, path: &str) -> Result<Option<FolderRow>> {
    Ok(conn
        .query_row(
            "SELECT n,p,depth,k,dir,skip FROM entry INDEXED BY by_directory WHERE g=?1 AND folder=1 AND dir=?2 COLLATE NOCASE",
            params![generation, path],
            |r| {
                Ok(FolderRow {
                    id: r.get(0)?,
                    parent: r.get(1)?,
                    depth: r.get(2)?,
                    key: r.get(3)?,
                    directory: r.get(4)?,
                    skip: r.get(5)?,
                })
            },
        )
        .optional()?)
}

/// 把目录及其可读子树标为待重新分类。
pub fn touch_branch(conn: &Connection, generation: i64, id: i64) -> Result<()> {
    conn.execute(
        "WITH RECURSIVE branch(n) AS (VALUES(?2) UNION ALL
 SELECT e.n FROM branch b CROSS JOIN entry e INDEXED BY by_parent ON e.g=?1 AND e.p=b.n AND e.folder=1 AND e.skip IS NULL)
INSERT OR REPLACE INTO work SELECT n,1 FROM branch",
        params![generation, id],
    )?;
    Ok(())
}

/// 删除分支：文件直接删行（非空身份记入 `touched`）；目录递归收集子树 → 记下子树内文件身份 →
/// 删 `roll`/`entry`。
pub fn remove_branch(
    conn: &Connection,
    generation: i64,
    id: i64,
    folder: bool,
    key: &str,
) -> Result<()> {
    if !folder {
        if !key.is_empty() {
            conn.execute("INSERT OR IGNORE INTO touched VALUES(?1)", params![key])?;
        }
        conn.execute(
            "DELETE FROM entry WHERE g=?1 AND n=?2",
            params![generation, id],
        )?;
        return Ok(());
    }
    conn.execute_batch("CREATE TEMP TABLE IF NOT EXISTS removed(n INTEGER PRIMARY KEY);")?;
    conn.execute("DELETE FROM removed", [])?;
    conn.execute(
        "WITH RECURSIVE branch(n) AS (VALUES(?2) UNION ALL SELECT e.n FROM branch b CROSS JOIN entry e INDEXED BY by_parent ON e.g=?1 AND e.p=b.n)
INSERT INTO removed SELECT n FROM branch",
        params![generation, id],
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO touched SELECT e.k FROM removed b CROSS JOIN entry e ON e.g=?1 AND e.n=b.n WHERE e.k<>'' AND e.folder=0",
        params![generation],
    )?;
    conn.execute(
        "DELETE FROM roll WHERE g=?1 AND n IN (SELECT n FROM removed)",
        params![generation],
    )?;
    conn.execute(
        "DELETE FROM entry WHERE g=?1 AND n IN (SELECT n FROM removed)",
        params![generation],
    )?;
    Ok(())
}

/// 深度优先展开新增/变化目录（只读子项；`work` 全部标 1）。
pub fn expand_new(
    conn: &Connection,
    generation: i64,
    start: &EntryRow,
    reader: &mut dyn TreeSource,
) -> Result<()> {
    let mut pending: Vec<EntryRow> = vec![start.clone()];
    while let Some(current) = pending.pop() {
        conn.execute(
            "INSERT OR REPLACE INTO work VALUES(?1,1)",
            params![current.id],
        )?;
        let children = reader.children(&current, 0)?;
        for child in children {
            insert_entry(conn, generation, &child)?;
            if child.folder() && child.skip.is_none() {
                pending.push(child);
            }
        }
    }
    Ok(())
}

/// 全量扫描期间收到的变更路径逐个用 `SAVEPOINT changed_folder` 局部回滚；临时失败记入返回的
/// `deferred` 列表（之后写 `dirty`）。
pub fn replay_during_scan(
    conn: &Connection,
    generation: i64,
    reader: &mut dyn TreeSource,
    paths: &[String],
) -> Result<Vec<String>> {
    let mut deferred = Vec::new();
    let root = reader.root().to_owned();
    let data = reader.data().to_owned();
    let token = reader.token().clone();
    let mut list: Vec<String> = Vec::new();
    let mut seen = crate::model::ci::CiSet::new();
    for candidate in paths {
        if paths::inside(candidate, &root)
            && !paths::inside(candidate, &data)
            && seen.insert(candidate)
        {
            list.push(candidate.clone());
        }
    }
    list.sort_by_key(|p| utf16_len(p));
    for candidate in list {
        token.check()?;
        conn.execute_batch("SAVEPOINT changed_folder")?;
        match reconcile(conn, generation, reader, std::slice::from_ref(&candidate)) {
            Ok(()) => {
                conn.execute_batch("RELEASE changed_folder")?;
            }
            Err(err) if super::db::recoverable(&err) => {
                conn.execute_batch("ROLLBACK TO changed_folder; RELEASE changed_folder;")?;
                token.check()?;
                reader.check_volume()?;
                deferred.push(candidate);
            }
            Err(err) => {
                if let Err(cleanup) =
                    conn.execute_batch("ROLLBACK TO changed_folder; RELEASE changed_folder;")
                {
                    tracing::debug!(error = %cleanup, "回滚 changed_folder 保存点失败");
                }
                return Err(err);
            }
        }
    }
    Ok(deferred)
}

/// 把脏路径收敛到“仍可信且身份未变的已发布目录”的最小集合（按长度、CI 排序）。
pub fn scope(
    conn: &Connection,
    generation: i64,
    reader: &mut dyn TreeSource,
    paths: &[String],
) -> Result<Vec<String>> {
    let token = reader.token().clone();
    let root = reader.root().to_owned();
    let data = reader.data().to_owned();
    let mut normalized: Vec<String> = Vec::new();
    let mut seen = crate::model::ci::CiSet::new();
    for raw in paths {
        let p = paths::normalize(raw);
        if p.is_empty() || !paths::is_drive_path(&p) || !seen.insert(&p) {
            continue;
        }
        normalized.push(p);
    }
    let mut result: Vec<String> = Vec::new();
    let mut result_seen = crate::model::ci::CiSet::new();
    for raw in normalized {
        token.check()?;
        if !paths::inside(&raw, &root) || paths::inside(&raw, &data) {
            continue;
        }
        let mut path = raw;
        loop {
            let item = find_folder(conn, generation, &path)?;
            if let Some(it) = &item
                && it.skip.as_deref().is_some_and(permanently_excluded)
            {
                break;
            }
            if let Some(it) = &item
                && it.skip.is_none()
                && !is_missing(&path)
                && crate::win::ntfs::safe_parents(&path, true).is_ok()
                && crate::win::ntfs::try_tag(&path) == it.key
            {
                if result_seen.insert(&path) {
                    result.push(path);
                }
                break;
            }
            if paths::same(&path, &root) {
                return Err(io_other("索引根已变化，需要完整核对。"));
            }
            let Some(parent) = paths::directory_name(&path) else {
                return Err(io_other("索引根已变化，需要完整核对。"));
            };
            path = parent.to_owned();
            if !paths::inside(&path, &root) {
                return Err(io_other("目录已超出所选卷的索引范围。"));
            }
        }
    }
    result.sort_by(|a, b| utf16_len(a).cmp(&utf16_len(b)).then_with(|| ci_cmp(a, b)));
    Ok(result)
}

/// 逐个待核对目录与磁盘现状比对：未变行复用；变化/新增行插入；消失行删除子树；
/// 目录身份变化时沿父链解除作用域边界（`touch_branch`）。
pub fn reconcile(
    conn: &Connection,
    generation: i64,
    reader: &mut dyn TreeSource,
    pending: &[String],
) -> Result<()> {
    let token = reader.token().clone();
    let root = reader.root().to_owned();
    let data = reader.data().to_owned();
    let mut sorted: Vec<String> = Vec::new();
    let mut seen = crate::model::ci::CiSet::new();
    for raw in pending {
        if seen.insert(raw) {
            sorted.push(raw.clone());
        }
    }
    sorted.sort_by_key(|p| utf16_len(p));
    let mut done = crate::model::ci::CiSet::new();
    for candidate in sorted {
        token.check()?;
        let mut path = paths::normalize(&candidate);
        if path.is_empty() || !paths::inside(&path, &root) || paths::inside(&path, &data) {
            continue;
        }
        let resolved: Option<FolderRow> = loop {
            let found = find_folder(conn, generation, &path)?;
            if let Some(f) = &found
                && f.skip.as_deref().is_some_and(permanently_excluded)
            {
                break None;
            }
            if let Some(f) = &found
                && f.skip.is_none()
                && !is_missing(&path)
                && crate::win::ntfs::safe_parents(&path, true).is_ok()
                && crate::win::ntfs::try_tag(&path) == f.key
            {
                break Some(f.clone());
            }
            if paths::same(&path, &root) {
                return Err(io_other("索引根已变化，需要完整核对。"));
            }
            let Some(parent) = paths::directory_name(&path) else {
                return Err(io_other("索引根已变化，需要完整核对。"));
            };
            path = parent.to_owned();
            if !paths::inside(&path, &root) {
                return Err(io_other("目录已超出所选卷的索引范围。"));
            }
        };
        let Some(dir) = resolved else {
            continue;
        };
        if !done.insert(&path) {
            continue;
        }
        // 文件名区分大小写。
        let mut old: HashMap<String, OldEntry> = HashMap::new();
        let mut old_order: Vec<String> = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT n,name,k,folder,skip,changed,bytes,ifnull(logical,0),ifnull(links,0),ifnull(flags,0) FROM entry INDEXED BY by_parent WHERE g=?1 AND p=?2",
            )?;
            let mut rows = stmt.query(params![generation, dir.id])?;
            while let Some(r) = rows.next()? {
                let name: String = r.get(1)?;
                let entry = OldEntry {
                    n: r.get(0)?,
                    key: r.get(2)?,
                    folder: r.get::<_, i64>(3)? != 0,
                    skip: r.get(4)?,
                    changed: r.get::<_, Option<i64>>(5)?.unwrap_or(0),
                    bytes: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                    logical: r.get(7)?,
                    links: r.get(8)?,
                    flags: r.get(9)?,
                };
                if !old.contains_key(&name) {
                    old_order.push(name.clone());
                }
                old.insert(name, entry);
            }
        }
        // 枚举失败时外层事务整体回滚，不能把不可访问的既有路径当作已删除。
        let mut tree_change = false;
        let found = reader.children(&dir.as_entry(), old.len())?;
        let stat = crate::win::ntfs::fact(&dir.directory)?;
        if stat.tag_key() != dir.key {
            return Err(io_other("核对期间目录身份已变化。"));
        }
        let mut modified = conn.execute(
            "UPDATE entry SET changed=?3 WHERE g=?1 AND n=?2 AND changed IS NOT ?3",
            params![generation, dir.id, stat.changed],
        )? > 0;
        for row in found {
            let mut before_skipped = false;
            if let Some(before) = old.remove(&row.name) {
                before_skipped = before.skip.is_some();
                if row.folder()
                    && row.key == before.key
                    && before.skip.is_some()
                    && row.skip.is_none()
                {
                    // 有读取属性的权限不一定能枚举子项；只在恢复访问后替换受限边界。
                    let dir_path = row.directory.clone().unwrap_or_default();
                    if crate::win::ntfs::enumerate(&dir_path).is_err() {
                        continue;
                    }
                }
                if before.skip.is_none()
                    && row.skip.is_some()
                    && row.skip.as_deref() != Some("链接、脱机文件或云占位")
                {
                    return Err(io_other("存在暂时无法读取的项目，保留上次结果。"));
                }
                let unchanged = before.key == row.key
                    && before.folder == row.folder()
                    && before.skip == row.skip
                    && (row.folder()
                        || (row.changed == before.changed
                            && row.bytes.unwrap_or(0) == before.bytes
                            && row.logical.unwrap_or(0) == before.logical
                            && row.links == before.links
                            && row.flags == before.flags));
                if unchanged {
                    if row.folder() && row.changed != before.changed {
                        modified = true;
                        conn.execute(
                            "UPDATE entry SET changed=?3 WHERE g=?1 AND n=?2",
                            params![generation, before.n, row.changed],
                        )?;
                    }
                    continue;
                }
                remove_branch(conn, generation, before.n, before.folder, &before.key)?;
            }
            modified = true;
            insert_entry(conn, generation, &row)?;
            if row.folder() && row.skip.is_none() {
                let start = reader.next();
                expand_new(conn, generation, &row, reader)?;
                if before_skipped {
                    volume_changes::covered(conn, generation, start, reader.next())?;
                }
            } else if !row.folder() && before_skipped && row.skip.is_none() {
                volume_changes::covered(conn, generation, row.id - 1, row.id)?;
            }
            tree_change |= affects_boundary(&row.name, row.folder());
        }
        if modified || !old.is_empty() {
            conn.execute("INSERT OR REPLACE INTO work VALUES(?1,1)", params![dir.id])?;
        }
        for name in old_order {
            if let Some(absent) = old.remove(&name) {
                token.check()?;
                remove_branch(conn, generation, absent.n, absent.folder, &absent.key)?;
                tree_change |= affects_boundary(&absent.key, absent.folder);
            }
        }
        if tree_change && dir.id != 1 {
            touch_branch(conn, generation, dir.id)?;
            let parent_path = paths::directory_name(&path).unwrap_or("").to_owned();
            let leaf = paths::file_name(&path).to_owned();
            let parent_leaf = paths::file_name(&parent_path).to_owned();
            if dir.parent > 1
                && (game_library_name(&leaf)
                    || Kind::is(&leaf, "www")
                    || (Kind::is(&leaf, "pending")
                        && Kind::is(&parent_leaf, "antigravity-updater"))
                    || (Kind::is(&leaf, "bin") && starts_with_ci(&parent_leaf, "jdk-"))
                    || ends_with_ci(&leaf, "_data"))
            {
                touch_branch(conn, generation, dir.parent)?;
            } else if dir.parent > 1 && game_library_name(&parent_leaf) {
                let platform: Option<i64> = conn
                    .query_row(
                        "SELECT p FROM entry WHERE g=?1 AND n=?2",
                        params![generation, dir.parent],
                        |r| r.get(0),
                    )
                    .optional()?;
                if let Some(platform) = platform
                    && platform > 1
                {
                    touch_branch(conn, generation, platform)?;
                }
            }
        }
        let leaf = paths::file_name(&path);
        if (Kind::is(leaf, "rail_files") || Kind::is(leaf, "WeGameLauncher")) && dir.parent > 0 {
            touch_branch(conn, generation, dir.parent)?;
            let lib: Option<i64> = conn
                .query_row(
                    "SELECT p FROM entry WHERE g=?1 AND n=?2",
                    params![generation, dir.parent],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(lib) = lib
                && lib > 1
            {
                touch_branch(conn, generation, lib)?;
            }
        }
        if dir.parent > 1 {
            let parent_name = paths::directory_name(&path).unwrap_or("");
            if Kind::is(paths::file_name(parent_name), "WeGameApps") {
                touch_branch(conn, generation, dir.parent)?;
            }
        }
    }
    Ok(())
}
