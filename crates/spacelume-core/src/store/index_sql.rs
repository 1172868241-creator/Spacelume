//! 索引 schema / 版本、二级索引、连接级辅助，以及 `classify` 层的 [`DecisionRepository`] /
//! [`EvidenceSource`] 的 store 实现。
//!
//! 单库结构（`docs/architecture.md` §5）：
//! - [`initialize_schema`] 用于新库，一次性建全 `scan`/`head`/`dirty`/`entry`/`decision`/`roll`、
//!   `meta`/`preferences`/`review_log`、`skipped`/`markers`/`by_directory`/`by_level`/`by_owner`、
//!   `by_parent`/`by_identity`/`by_platform`/`by_search_size`，以及 `package_root`/`by_large`/
//!   `by_size`/`by_empty_charge`、`publication`、合集辅助表 `collections`/`members`、
//!   人工关联规则表 `link_choices`（含 `by_link_end`）、手动改分类规则表 `category_rules`
//!   与空间占用历史辅助表 `space_history`/`space_history_dim`；`by_reference_doc` 是反向引用扫描用的部分索引，
//!   只收录可能是结构化引用文档的文件行（`package.json` 或受支持的扩展名）；
//!   [`ensure_schema_objects`] 用于既有库，只补齐 `IF NOT EXISTS` 的索引/辅助表（含合集表、
//!   人工关联规则表、手动改分类规则表与空间占用历史表）。
//! - 不在存储范围内的表：`ai_cache`（AI 分类）、图标/缩略图索引、引用文档、历史趋势记录。
//! - [`REQUIRED_SCHEMA`] 只覆盖 11 张核心表；合集表与人工关联规则表属于可补齐的辅助表，
//!   不参与核心结构校验，因此缺少它们的既有库仍能通过校验并在打开时补齐。
//! - `entry` 建表即含 `search_alias`，不做缺列 `ALTER TABLE` 补列或逐行回退匹配。
//! - `user_version` 固定为 [`SCHEMA_VERSION`] = 1，表结构由 [`schema_complete`] 的逐表列名核对。

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::classify::{DecisionRepository, EvidenceSource, Ownership};
use crate::error::Result;

use super::catalog::CATALOG_SCHEMA;
use super::db::{SCHEMA_VERSION, Store, invalid_data};
use super::index_writes::insert_decision;
use super::large_items::LARGE_INDEX;
use super::package_index::PACKAGE_SCHEMA;

/// 本程序表：`meta`/`preferences`/`review_log` 及规则日志的身份索引。
pub const STORE_TABLES: &str = "\
CREATE TABLE IF NOT EXISTS meta (k TEXT NOT NULL PRIMARY KEY, v TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS preferences (app TEXT PRIMARY KEY, doc TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS review_log (seq INTEGER PRIMARY KEY AUTOINCREMENT,vol TEXT NOT NULL,entity TEXT NOT NULL,doc TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS review_identity ON review_log(vol,entity,seq);
";

/// 索引主体表：`scan`/`head`/`dirty`/`entry`/`decision`/`roll`。
const INDEX_TABLES: &str = "\
CREATE TABLE IF NOT EXISTS scan(g INTEGER PRIMARY KEY AUTOINCREMENT,vol TEXT NOT NULL,root TEXT NOT NULL,full INTEGER NOT NULL,
 checked INTEGER DEFAULT 0,stamp TEXT,rev INTEGER DEFAULT 0,doc TEXT);
CREATE TABLE IF NOT EXISTS head(vol TEXT PRIMARY KEY,g INTEGER NOT NULL UNIQUE REFERENCES scan(g));
CREATE TABLE IF NOT EXISTS dirty(vol TEXT NOT NULL,path TEXT NOT NULL,seq INTEGER NOT NULL,PRIMARY KEY(vol,path)) WITHOUT ROWID;
-- 同一实体可有多个路径。tag 记录路径提供的证据，bill 仅在实际主记账行非零。
-- 文件路径由父目录和名称拼接，避免保存百万次冗长的父路径。
CREATE TABLE IF NOT EXISTS entry(g INTEGER NOT NULL,n INTEGER NOT NULL,p INTEGER NOT NULL,depth INTEGER NOT NULL,
 name TEXT NOT NULL,k TEXT NOT NULL,folder INTEGER NOT NULL,dir TEXT,bytes INTEGER,logical INTEGER,
 changed INTEGER,links INTEGER,flags INTEGER,skip TEXT,marker TEXT,tag INTEGER NOT NULL DEFAULT 0,bill INTEGER NOT NULL DEFAULT 0,search_alias TEXT,
 PRIMARY KEY(g,n)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS decision(t INTEGER PRIMARY KEY,g INTEGER NOT NULL,kind TEXT NOT NULL,owner TEXT NOT NULL,title TEXT NOT NULL,
 role TEXT NOT NULL,why TEXT NOT NULL,related TEXT NOT NULL,origin TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS roll(g INTEGER NOT NULL,n INTEGER NOT NULL,t INTEGER NOT NULL,bytes INTEGER NOT NULL,logical INTEGER NOT NULL,
 files INTEGER NOT NULL, PRIMARY KEY(g,n,t)) WITHOUT ROWID;
";

/// 随表一起建立的基础索引：`skipped`/`markers`/`by_directory`/`by_level`/`by_owner`。
const BASE_INDEXES: &str = "\
CREATE INDEX IF NOT EXISTS skipped ON entry(g,skip) WHERE skip IS NOT NULL;
CREATE INDEX IF NOT EXISTS markers ON entry(g,marker) WHERE marker IS NOT NULL;
CREATE INDEX IF NOT EXISTS by_directory ON entry(g,dir COLLATE NOCASE) WHERE folder=1;
CREATE INDEX IF NOT EXISTS by_level ON entry(g,depth) WHERE folder=1;
CREATE INDEX IF NOT EXISTS by_owner ON decision(g,owner);
";

/// 查找类索引：`by_parent`/`by_identity`/`by_platform`/`by_search_size`/`by_reference_doc`。
///
/// `by_platform` 常量来自 `classify::launcher_libraries::CREATE_PLATFORM_INDEX`。
fn lookup_statements() -> String {
    format!(
        "CREATE INDEX IF NOT EXISTS by_parent ON entry(g,p,n);\n\
CREATE INDEX IF NOT EXISTS by_identity ON entry(g,k) WHERE k<>'';\n\
{};\n\
CREATE INDEX IF NOT EXISTS by_search_size\n ON entry(g,bytes DESC,n,name,search_alias) WHERE n>1 AND skip IS NULL AND k<>'' AND folder=0;\n\
CREATE INDEX IF NOT EXISTS by_reference_doc ON entry(g, name COLLATE NOCASE, n) WHERE folder=0 AND skip IS NULL AND k<>'' AND bill>0 AND logical>0 AND {};",
        crate::classify::launcher_libraries::CREATE_PLATFORM_INDEX,
        crate::references::reference_name_filter("name")
    )
}

/// `publication` 表：与 `head` 同事务写入的恢复副本快照（`IF NOT EXISTS`，每次写打开时补齐）。
pub const PUBLICATION_SCHEMA: &str = "CREATE TABLE IF NOT EXISTS publication(singleton INTEGER PRIMARY KEY CHECK(singleton=1),vol TEXT,g INTEGER,rev INTEGER,doc TEXT NOT NULL);";

/// 合集辅助表：合集元数据与成员引用（自有 DB，`IF NOT EXISTS` 在新库与既有库补齐）。
///
/// - `collections.folded` 为大写折叠名，唯一约束保证不区分大小写的重名拒绝；
/// - `members` 以 `(shelf, vol, entity)` 为主键并随合集删除级联清理，`by_member` 供按身份查找。
pub const COLLECTIONS_SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS collections(id TEXT PRIMARY KEY, name TEXT NOT NULL, folded TEXT NOT NULL UNIQUE, created INTEGER NOT NULL, modified INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS members(shelf TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE, vol TEXT NOT NULL, entity TEXT NOT NULL, path TEXT NOT NULL, folder INTEGER NOT NULL, kind TEXT NOT NULL, added INTEGER NOT NULL, PRIMARY KEY(shelf, vol, entity)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS by_member ON members(vol, entity);
";

/// 人工关联规则表：同一对对象按排序后的 `volume|key` 存一行（`a`、`b`），`doc` 为关联记录 JSON。
///
/// 属于可补齐的辅助表：在新库建立与既有库打开时以 `IF NOT EXISTS` 补齐，不参与 11 张核心表校验。
pub const LINK_CHOICES_SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS link_choices(a TEXT NOT NULL,b TEXT NOT NULL,doc TEXT NOT NULL,PRIMARY KEY(a,b)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS by_link_end ON link_choices(b);
";

/// 手动改分类规则表：按作用域（`dir` 目录一级/二级、`app` 应用）把字节改记到固定分类。
///
/// - `scope` + `key` 为主键：`key` 为规范化键（目录路径或应用标识的小写形式）；
/// - `path` 保留界面显示写法（目录路径或应用标识）；`category` 为固定分类展示名（写入前校验）；
/// - 只保存规则，不改动扫描决策、索引或任何用户文件；删除规则即恢复自动分类。
pub const CATEGORY_RULES_SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS category_rules(scope TEXT NOT NULL, key TEXT NOT NULL, path TEXT NOT NULL, category TEXT NOT NULL, created INTEGER NOT NULL, PRIMARY KEY(scope, key)) WITHOUT ROWID;
";

/// 空间占用历史辅助表：扫描完成后的聚合快照头与维度行（自有 DB，`IF NOT EXISTS` 在新库与既有库补齐）。
///
/// - `space_history`：每行一份快照，`day` 为记录时 UTC 日期（唯一），`captured_at` 为 Unix 秒，
///   `total_bytes` 为 13 个固定分类字节合计；
/// - `space_history_dim`：`dim` 为 `category`/`dir`/`app`，`key` 为分类名/一级目录小写路径/应用 ID，
///   `name` 为展示名或原始路径，`bytes` 为聚合字节；随快照删除级联清理。
/// - 只保存聚合数字（不含文件名/文件列表），不修改索引表。
pub const HISTORY_SCHEMA: &str = "\
CREATE TABLE IF NOT EXISTS space_history(id INTEGER PRIMARY KEY AUTOINCREMENT, day TEXT NOT NULL UNIQUE, captured_at INTEGER NOT NULL, total_bytes INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS space_history_dim(snap INTEGER NOT NULL REFERENCES space_history(id) ON DELETE CASCADE, dim TEXT NOT NULL, key TEXT NOT NULL, name TEXT NOT NULL, bytes INTEGER NOT NULL, PRIMARY KEY(snap, dim, key)) WITHOUT ROWID;
";

/// 建新库：在一个事务里写全当前版本的表/索引并置 `user_version=1`。
pub fn initialize_schema(conn: &Connection) -> Result<()> {
    let existing: i64 = conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
        [],
        |r| r.get(0),
    )?;
    if existing != 0 {
        return Err(invalid_data("同名文件不是空间索引，已停止写入。"));
    }
    let sql = format!(
        "BEGIN IMMEDIATE;\n{INDEX_TABLES}\n{STORE_TABLES}\n{BASE_INDEXES}\n{}\n{PACKAGE_SCHEMA}\n{LARGE_INDEX};\n{CATALOG_SCHEMA}\n{PUBLICATION_SCHEMA}\n{COLLECTIONS_SCHEMA}\n{LINK_CHOICES_SCHEMA}\n{CATEGORY_RULES_SCHEMA}\n{HISTORY_SCHEMA}\nPRAGMA user_version={SCHEMA_VERSION};\nCOMMIT;",
        lookup_statements()
    );
    if let Err(err) = conn.execute_batch(&sql) {
        super::db::rollback_quietly(conn);
        return Err(err.into());
    }
    Ok(())
}

/// 既有库：幂等补齐 `IF NOT EXISTS` 的索引与辅助表。
pub fn ensure_schema_objects(conn: &Connection) -> Result<()> {
    let sql = format!(
        "{BASE_INDEXES}\n{}\n{PACKAGE_SCHEMA}\n{LARGE_INDEX};\n{CATALOG_SCHEMA}\n{PUBLICATION_SCHEMA}\n{COLLECTIONS_SCHEMA}\n{LINK_CHOICES_SCHEMA}\n{CATEGORY_RULES_SCHEMA}\n{HISTORY_SCHEMA}",
        lookup_statements()
    );
    conn.execute_batch(&sql)?;
    Ok(())
}

/// 单独补齐查找类索引（`by_parent`/`by_identity`/`by_platform`/`by_search_size`）。
pub fn ensure_lookups(conn: &Connection) -> Result<()> {
    conn.execute_batch(&lookup_statements())?;
    Ok(())
}

/// 是否存在 `by_search_size` 索引。
pub fn has_search_index(conn: &Connection) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_schema WHERE type='index' AND name='by_search_size' AND tbl_name='entry'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")?;
    let rows = stmt.query_map(params![table], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 必需的 11 张表及其列顺序（结构校验口径）。
pub const REQUIRED_SCHEMA: &[(&str, &[&str])] = &[
    (
        "scan",
        &["g", "vol", "root", "full", "checked", "stamp", "rev", "doc"],
    ),
    ("head", &["vol", "g"]),
    ("dirty", &["vol", "path", "seq"]),
    (
        "entry",
        &[
            "g",
            "n",
            "p",
            "depth",
            "name",
            "k",
            "folder",
            "dir",
            "bytes",
            "logical",
            "changed",
            "links",
            "flags",
            "skip",
            "marker",
            "tag",
            "bill",
            "search_alias",
        ],
    ),
    (
        "decision",
        &[
            "t", "g", "kind", "owner", "title", "role", "why", "related", "origin",
        ],
    ),
    ("roll", &["g", "n", "t", "bytes", "logical", "files"]),
    (
        "package_root",
        &["g", "n", "family", "fullname", "title", "role", "attached"],
    ),
    ("publication", &["singleton", "vol", "g", "rev", "doc"]),
    ("meta", &["k", "v"]),
    ("preferences", &["app", "doc"]),
    ("review_log", &["seq", "vol", "entity", "doc"]),
];

/// 结构校验：逐表核对列名与顺序（`entry.search_alias` 是必需列）。
pub fn schema_complete(conn: &Connection) -> Result<bool> {
    for (table, expected) in REQUIRED_SCHEMA {
        let actual = table_columns(conn, table)?;
        if actual.len() != expected.len() || actual.iter().zip(expected.iter()).any(|(a, b)| a != b)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

// ---------------------------------------------------------------------------
// 索引级辅助：head / dirty / pending / drop_old / issues
// ---------------------------------------------------------------------------

/// 卷当前已发布代的 head（无行 → 0）。
pub fn head(conn: &Connection, volume: &str) -> Result<i64> {
    let g: Option<i64> = conn
        .query_row("SELECT g FROM head WHERE vol=?1", params![volume], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(g.unwrap_or(0))
}

/// 标记待核对路径：路径规范化、只保留盘符路径、大小写不敏感去重后写 `dirty`。
pub fn mark_dirty(conn: &Connection, volume: &str, paths: &[String], seq: i64) -> Result<()> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let body = (|| -> Result<()> {
        let mut seen = crate::model::ci::CiSet::new();
        let mut stmt =
            conn.prepare_cached("INSERT OR REPLACE INTO dirty(vol,path,seq) VALUES(?1,?2,?3)")?;
        for raw in paths {
            let normalized = crate::model::paths::normalize(raw);
            if normalized.is_empty() || !crate::model::paths::is_drive_path(&normalized) {
                continue;
            }
            if !seen.insert(&normalized) {
                continue;
            }
            stmt.execute(params![volume, normalized, seq])?;
        }
        Ok(())
    })();
    match body {
        Ok(()) => {
            conn.execute_batch("COMMIT")?;
            Ok(())
        }
        Err(err) => {
            super::db::rollback_quietly(conn);
            Err(err)
        }
    }
}

/// 待核对目录（按插入顺序）。
pub fn pending(conn: &Connection, volume: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT path FROM dirty WHERE vol=?1")?;
    let rows = stmt.query_map(params![volume], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 分批删除该卷不在 `head` 的代索引（`entry`/`roll` 每批 12000 行），再删关联表与 `scan` 行。
pub fn drop_old(conn: &Connection, volume: &str, token: &crate::win::CancelToken) -> Result<()> {
    let mut ids: Vec<i64> = Vec::new();
    {
        let mut stmt =
            conn.prepare("SELECT g FROM scan WHERE vol=?1 AND g NOT IN (SELECT g FROM head)")?;
        let rows = stmt.query_map(params![volume], |r| r.get::<_, i64>(0))?;
        for row in rows {
            ids.push(row?);
        }
    }
    for g in ids {
        for table in ["entry", "roll"] {
            let mut step: i64 = 0;
            loop {
                token.check()?;
                // 表名只来自上方固定字面量，不来自外部输入。
                let sql_limit = format!(
                    "SELECT max(n) FROM (SELECT n FROM {table} WHERE g=?1 AND n>?2 ORDER BY n LIMIT 12000)"
                );
                let limit: i64 = conn.query_row(&sql_limit, params![g, step], |r| {
                    r.get::<_, Option<i64>>(0).map(|v| v.unwrap_or(0))
                })?;
                if limit == 0 {
                    break;
                }
                conn.execute_batch("BEGIN IMMEDIATE")?;
                let deleted = conn
                    .execute(
                        &format!("DELETE FROM {table} WHERE g=?1 AND n<=?2"),
                        params![g, limit],
                    )
                    .and_then(|_| conn.execute_batch("COMMIT"));
                if let Err(err) = deleted {
                    super::db::rollback_quietly(conn);
                    return Err(err.into());
                }
                step = limit;
            }
        }
        conn.execute_batch("BEGIN IMMEDIATE")?;
        let body = (|| -> Result<()> {
            conn.execute("DELETE FROM package_root WHERE g=?1", params![g])?;
            conn.execute("DELETE FROM decision WHERE g=?1", params![g])?;
            conn.execute("DELETE FROM scan WHERE g=?1", params![g])?;
            Ok(())
        })();
        match body {
            Ok(()) => conn.execute_batch("COMMIT")?,
            Err(err) => {
                super::db::rollback_quietly(conn);
                return Err(err);
            }
        }
    }
    Ok(())
}

/// 跳过原因汇总，形如 `"没有访问权限  ·  12 项"`。
pub fn issues(conn: &Connection, generation: i64) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT skip,count(*) FROM entry WHERE g=?1 AND skip IS NOT NULL GROUP BY skip ORDER BY count(*) DESC LIMIT 24",
    )?;
    let rows = stmt.query_map(params![generation], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (reason, count) = row?;
        out.push(format!("{reason}  ·  {} 项", group_thousands(count)));
    }
    Ok(out)
}

/// 千分位格式化。
pub(crate) fn group_thousands(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if value < 0 {
        out.push('-');
    }
    let first = digits.len() % 3;
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (idx == first || (idx > first && (idx - first) % 3 == 0)) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

// ---------------------------------------------------------------------------
// 便捷写入（写连接操作，均在调用方事务/连接上执行）
// ---------------------------------------------------------------------------

/// 写入条目的归属索引 `tag` 与实际计费索引 `bill`。
pub fn assign_entry(conn: &Connection, generation: i64, id: i64, tag: i64) -> Result<()> {
    super::index_writes::assign_entry(conn, generation, id, tag)
}

// ---------------------------------------------------------------------------
// classify 注入点：DecisionRepository / EvidenceSource
// ---------------------------------------------------------------------------

fn decision_from_row(row: &Row<'_>) -> rusqlite::Result<(i64, Ownership)> {
    Ok((
        row.get(0)?,
        Ownership {
            category: row.get(1)?,
            owner: row.get(2)?,
            title: row.get(3)?,
            role: row.get(4)?,
            reason: row.get(5)?,
            related: row.get(6)?,
            origin: row.get(7)?,
        },
    ))
}

const ALL_DECISIONS: &str =
    "SELECT t,kind,owner,title,role,why,related,origin FROM decision WHERE g=?1";

/// `Definitions` 所依赖的 DB 读写：`decision` 表的查询与写入。
impl DecisionRepository for Connection {
    fn has_decisions_beyond(&mut self, generation: i64, offset: i64) -> Result<bool> {
        let found: Option<i64> = self
            .query_row(
                "SELECT 1 FROM decision INDEXED BY by_owner WHERE g=?1 LIMIT 1 OFFSET ?2",
                params![generation, offset],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    fn load_all_decisions(&mut self, generation: i64) -> Result<Vec<(i64, Ownership)>> {
        let mut stmt = self.prepare(ALL_DECISIONS)?;
        let rows = stmt.query_map(params![generation], decision_from_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    fn load_decision(&mut self, generation: i64, id: i64) -> Result<Option<(i64, Ownership)>> {
        let sql = format!("{ALL_DECISIONS} AND t=?2");
        Ok(self
            .query_row(&sql, params![generation, id], decision_from_row)
            .optional()?)
    }

    fn load_decisions_by_owner(
        &mut self,
        generation: i64,
        owner: &str,
    ) -> Result<Vec<(i64, Ownership)>> {
        let sql = "SELECT t,kind,owner,title,role,why,related,origin FROM decision INDEXED BY by_owner WHERE g=?1 AND owner=?2";
        let mut stmt = self.prepare(sql)?;
        let rows = stmt.query_map(params![generation, owner], decision_from_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    fn insert_decision(&mut self, generation: i64, ownership: &Ownership) -> Result<i64> {
        insert_decision(self, generation, ownership)
    }
}

/// `Store` 也可直接作为 `DecisionRepository`（每次调用短暂拿连接锁，不持锁跨分类回调）。
impl DecisionRepository for Store {
    fn has_decisions_beyond(&mut self, generation: i64, offset: i64) -> Result<bool> {
        self.with_conn(|conn| {
            <Connection as DecisionRepository>::has_decisions_beyond(conn, generation, offset)
        })
    }

    fn load_all_decisions(&mut self, generation: i64) -> Result<Vec<(i64, Ownership)>> {
        self.with_conn(|conn| {
            <Connection as DecisionRepository>::load_all_decisions(conn, generation)
        })
    }

    fn load_decision(&mut self, generation: i64, id: i64) -> Result<Option<(i64, Ownership)>> {
        self.with_conn(|conn| {
            <Connection as DecisionRepository>::load_decision(conn, generation, id)
        })
    }

    fn load_decisions_by_owner(
        &mut self,
        generation: i64,
        owner: &str,
    ) -> Result<Vec<(i64, Ownership)>> {
        self.with_conn(|conn| {
            <Connection as DecisionRepository>::load_decisions_by_owner(conn, generation, owner)
        })
    }

    fn insert_decision(&mut self, generation: i64, ownership: &Ownership) -> Result<i64> {
        self.with_conn(|conn| insert_decision(conn, generation, ownership))
    }
}

/// `EvidenceSource` 的 store 实现：按目录名链核对伴随证据。
///
/// `classify::LocalClassifier` 持有 `Box<dyn EvidenceSource>`，故这里克隆一份廉价的
/// [`Store`] 句柄（共享同一连接）并在需要时短暂加锁；不会与写事务互锁（写路径在可能的
/// 情况下不跨分类回调持锁）。
pub struct EvidenceQuery {
    store: Store,
    generation: i64,
}

impl EvidenceQuery {
    /// 绑定到某次扫描的索引代。
    pub fn new(store: Store, generation: i64) -> Self {
        Self { store, generation }
    }
}

fn evidence_below_conn(
    conn: &Connection,
    generation: i64,
    folder_id: i64,
    members: &[&str],
) -> Result<bool> {
    let mut parent = folder_id;
    for (index, member) in members.iter().enumerate() {
        let folder = i64::from(index + 1 != members.len());
        let next: Option<i64> = conn
            .query_row(
                "SELECT n FROM entry INDEXED BY by_parent WHERE g=?1 AND p=?2 AND name=?3 COLLATE NOCASE AND folder=?4 AND skip IS NULL AND k<>'' LIMIT 1",
                params![generation, parent, member, folder],
                |r| r.get(0),
            )
            .optional()?;
        match next {
            Some(n) if n != 0 => parent = n,
            _ => return Ok(false),
        }
    }
    Ok(true)
}

impl EvidenceSource for EvidenceQuery {
    fn evidence_below(&self, folder_id: i64, members: &[&str]) -> bool {
        // trait 只返回 bool；查询失败无法向上传播，记日志并返回 false。
        match self
            .store
            .with_conn(|conn| evidence_below_conn(conn, self.generation, folder_id, members))
        {
            Ok(found) => found,
            Err(err) => {
                tracing::warn!(error = %err, "核对伴随证据的查询失败");
                false
            }
        }
    }
}

// ---------------------------------------------------------------------------
// win::JournalIndex 的 store 实现（USN 重放：一次只读连接内核对 head 并遍历目录行）
// ---------------------------------------------------------------------------

fn head_matches_conn(conn: &Connection, volume_id: &str, generation: i64) -> Result<bool> {
    // trait 约定：无该卷 head 也算不匹配（Ok(false)），不是 head=0。
    let head: Option<i64> = conn
        .query_row("SELECT g FROM head WHERE vol=?1", params![volume_id], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(head == Some(generation))
}

fn visit_folders_conn(
    conn: &Connection,
    volume_id: &str,
    generation: i64,
    cancel: &crate::win::CancelToken,
    visit: &mut dyn FnMut(&str, &str, Option<&str>),
) -> Result<bool> {
    cancel.check()?;
    if !head_matches_conn(conn, volume_id, generation)? {
        return Ok(false);
    }
    let mut stmt = conn.prepare("SELECT k, dir, skip FROM entry WHERE g=?1 AND folder=1")?;
    let mut rows = stmt.query(params![generation])?;
    while let Some(row) = rows.next()? {
        cancel.check()?;
        let key: String = row.get(0)?;
        // 目录列 `dir` 为 NULL 视为数据库错误（按 String 读取）。
        let dir: String = row.get(1)?;
        let skip: Option<String> = row.get(2)?;
        visit(&key, &dir, skip.as_deref());
    }
    cancel.check()?;
    Ok(true)
}

impl crate::win::JournalIndex for super::db::ReadStore {
    fn exists(&self) -> bool {
        self.path().is_file()
    }

    fn head_matches(&self, volume_id: &str, generation: i64) -> Result<bool> {
        self.with_conn(|conn| head_matches_conn(conn, volume_id, generation))
    }

    fn visit_folders(
        &self,
        volume_id: &str,
        generation: i64,
        cancel: &crate::win::CancelToken,
        visit: &mut dyn FnMut(&str, &str, Option<&str>),
    ) -> Result<bool> {
        self.with_conn(|conn| visit_folders_conn(conn, volume_id, generation, cancel, visit))
    }
}

impl crate::win::JournalIndex for Store {
    fn exists(&self) -> bool {
        Store::exists(self)
    }

    fn head_matches(&self, volume_id: &str, generation: i64) -> Result<bool> {
        self.with_conn(|conn| head_matches_conn(conn, volume_id, generation))
    }

    fn visit_folders(
        &self,
        volume_id: &str,
        generation: i64,
        cancel: &crate::win::CancelToken,
        visit: &mut dyn FnMut(&str, &str, Option<&str>),
    ) -> Result<bool> {
        self.with_conn(|conn| visit_folders_conn(conn, volume_id, generation, cancel, visit))
    }
}

#[cfg(test)]
mod tests;
