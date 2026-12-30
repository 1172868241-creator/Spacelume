//! `entry` / `decision` 的高频写入语句。
//!
//! - 写入统一走参数化语句，由连接级语句缓存（`prepare_cached`）复用预编译语句。
//! - `entry` 表始终包含 `search_alias` 列，每次写入都按 `SearchText::alias(name)` 填别名。

use rusqlite::{Connection, params};

use crate::error::Result;
use crate::model::search_text::SearchText;

/// 扫描路径/条目行：真正入库的字段。
///
/// `id`/`parent`/`depth` 为一次扫描内的行号（父目录子项排序依赖 `n` 递增）；
/// `directory` 为 `Some` 表示目录。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryRow {
    /// 行号 `n`（根为 1）。
    pub id: i64,
    /// 父行号 `p`（根为 0）。
    pub parent: i64,
    /// 深度（根为 0）。
    pub depth: i64,
    /// 名称。
    pub name: String,
    /// 文件身份 `k`（目录/文件身份键；未知为空串）。
    pub key: String,
    /// 目录路径；`None` 表示普通文件。
    pub directory: Option<String>,
    /// 逻辑大小（目录为 `None`）。
    pub bytes: Option<i64>,
    /// 逻辑长度（目录为 `None`）。
    pub logical: Option<i64>,
    /// 最后写入/变更时间（FILETIME 100ns 刻度）。
    pub changed: i64,
    /// 硬链接数。
    pub links: i64,
    /// 属性位。
    pub flags: i64,
    /// 跳过原因（`None` 表示可正常读取）。
    pub skip: Option<String>,
    /// 标记（`rail:*` / `protect` 等）。
    pub marker: Option<String>,
    /// 归属索引 `tag`（只在 `assign_entry` 写入；其余情况由数据库中的既有值给出）。
    pub tag: i64,
    /// 实际计费索引 `bill`。
    pub bill: i64,
}

impl EntryRow {
    /// 是否为目录：`directory` 为 `Some` 即目录。
    pub fn folder(&self) -> bool {
        self.directory.is_some()
    }

    /// 由路径、文件事实与可选名称构造条目行；
    /// 目录时 `directory = Some(路径)`，否则 `None`。
    pub fn from_fact(path: &str, fact: &crate::win::FileFact, name: Option<&str>) -> Self {
        let name = name.map(str::to_owned).unwrap_or_else(|| {
            if path.chars().count() > 3 {
                crate::model::paths::file_name(path).to_owned()
            } else {
                path.to_owned()
            }
        });
        let folder = fact.folder();
        EntryRow {
            name,
            key: fact.tag_key(),
            directory: folder.then(|| path.to_owned()),
            bytes: if folder { None } else { Some(fact.allocated) },
            logical: if folder { None } else { Some(fact.size) },
            changed: fact.changed,
            links: i64::from(fact.links),
            flags: i64::from(fact.flags),
            ..EntryRow::default()
        }
    }
}

const INSERT_ENTRY_SQL: &str = "INSERT INTO entry(g,n,p,depth,name,k,folder,dir,bytes,logical,changed,links,flags,skip,marker,search_alias) \
     VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)";

/// 写入一条条目行（按名称计算并填充 `search_alias`）。
pub fn insert_entry(conn: &Connection, generation: i64, row: &EntryRow) -> Result<()> {
    let alias = SearchText::alias(&row.name);
    conn.prepare_cached(INSERT_ENTRY_SQL)?.execute(params![
        generation,
        row.id,
        row.parent,
        row.depth,
        row.name,
        row.key,
        i64::from(row.folder()),
        row.directory,
        row.bytes,
        row.logical,
        row.changed,
        row.links,
        row.flags,
        row.skip,
        row.marker,
        alias,
    ])?;
    Ok(())
}

/// 批量写入同一代的条目行：整批复用一条预编译语句，`search_alias` 逐行计算。
///
/// 调用方负责把这些写入包在同一个事务里（[`Store::insert_entry_batch`] 已保证）。
pub fn insert_entries(conn: &Connection, generation: i64, rows: &[EntryRow]) -> Result<()> {
    let mut stmt = conn.prepare_cached(INSERT_ENTRY_SQL)?;
    for row in rows {
        let alias = SearchText::alias(&row.name);
        stmt.execute(params![
            generation,
            row.id,
            row.parent,
            row.depth,
            row.name,
            row.key,
            i64::from(row.folder()),
            row.directory,
            row.bytes,
            row.logical,
            row.changed,
            row.links,
            row.flags,
            row.skip,
            row.marker,
            alias,
        ])?;
    }
    Ok(())
}

const DECISION_SQL: &str = "INSERT INTO decision(g,kind,owner,title,role,why,related,origin) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)";

/// 写入一条归属依据并返回新行的 rowid。
pub fn insert_decision(
    conn: &Connection,
    generation: i64,
    item: &crate::classify::Ownership,
) -> Result<i64> {
    conn.prepare_cached(DECISION_SQL)?.execute(params![
        generation,
        item.category,
        item.owner,
        item.title,
        item.role,
        item.reason,
        item.related,
        item.origin,
    ])?;
    Ok(conn.last_insert_rowid())
}

const ASSIGN_SQL: &str = "UPDATE entry SET tag=?1,bill=?1 WHERE g=?2 AND n=?3";

/// 为指定条目写归属索引 `tag` 与实际计费索引 `bill`。
pub fn assign_entry(conn: &Connection, generation: i64, id: i64, tag: i64) -> Result<()> {
    conn.prepare_cached(ASSIGN_SQL)?
        .execute(params![tag, generation, id])?;
    Ok(())
}

/// 批量写回同一代条目的归属索引，整批复用一条预编译语句。
pub fn assign_entries(conn: &Connection, generation: i64, updates: &[(i64, i64)]) -> Result<()> {
    let mut stmt = conn.prepare_cached(ASSIGN_SQL)?;
    for &(id, tag) in updates {
        stmt.execute(params![tag, generation, id])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_row_from_fact_flags_directory() {
        let fact = crate::win::FileFact {
            key: crate::win::FileKey::default(),
            size: 100,
            allocated: 4096,
            created: 1,
            modified: 2,
            changed: 3,
            flags: crate::win::ntfs::DIRECTORY_FLAG,
            links: 1,
        };
        let row = EntryRow::from_fact("C:\\data", &fact, None);
        assert!(row.folder());
        assert_eq!(row.directory.as_deref(), Some("C:\\data"));
        assert_eq!(row.bytes, None);
        assert_eq!(row.name, "data");
        let fact_file = crate::win::FileFact { flags: 0, ..fact };
        let file = EntryRow::from_fact("C:\\data\\a.txt", &fact_file, Some("a.txt"));
        assert!(!file.folder());
        assert_eq!(file.directory, None);
        assert_eq!(file.bytes, Some(4096));
        assert_eq!(file.logical, Some(100));
        assert_eq!(SearchText::alias("a.txt"), "");
    }
}
