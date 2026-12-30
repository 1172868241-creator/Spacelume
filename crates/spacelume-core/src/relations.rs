//! 关联画板图查询与人工关联规则（`docs/scope.md` §4.10、`docs/architecture.md` §7）。
//!
//! 以当前索引中的文件/目录为中心构建一层关系图：
//! - **程序归属**：从快照 `apps` 的可核对位置解析主位置，连接同一应用的多位置，以及中心位于
//!   应用位置内时连接该应用主位置；
//! - **结构化引用**：经 [`references::file_references`] 只读解析中心文件（或中心目录直接子文件），
//!   并在当前在线卷索引中对受支持的引用文档做有界反向扫描，按精确规范路径解析目标；反向扫描的
//!   解析结果保存在本进程内的有界内存缓存（按路径、文件大小与修改时间校验，不落盘）；
//! - **人工规则**：读取自有数据库 `link_choices` 表的人工记录（`manual`/`confirm`/`hide`），
//!   覆盖自动结果；目标缺失时保留上次位置与身份作为缺失节点显示。
//!
//! 只读查询不写库、不写日志、不联网、不按解析出的引用路径直接读写用户文件；唯一写入路径是
//! [`set_relation_link`] 对自有数据库 `link_choices` 表的事务写入。
//!
//! # 口径与预算
//! - 方向：`incoming=true` 表示邻居指向中心（入边）；`incoming=false` 表示中心指向邻居（出边）。
//! - `sources`：成功解析出无提示的结构化报告的文档数（含 0 引用、被截断的报告）；
//!   `skipped`：候选文档读取/解析失败、返回提示报告（损坏、无可用内嵌 XMP）或解析返回 `None` 的文档数；
//! - 正向解析：中心文件自身（仅支持类型）或中心目录直接子文件（受支持类型，最多
//!   [`MAX_DIRECT_DOCS`] 个）；
//! - 反向扫描：当前在线卷索引中满足 `folder=0`、未跳过、`bill>0`、身份非空、`logical>0` 且文件名/
//!   扩展名受支持的候选文档，按「中心所在卷优先、同父目录优先、其余按文件名不区分大小写与行号」
//!   取前 [`MAX_SCAN_DOCS`] 个；候选来自同父目录的 `by_parent` 范围扫描与 `by_reference_doc` 部分索引；
//!   全图最多处理 [`MAX_HINTS`] 条引用、解析阶段时间预算 [`SCAN_BUDGET`]；任一上限截断时
//!   `limited=true`；
//! - 引用目标按规范盘符路径在当前在线卷索引中精确查找（目录按 `dir`，文件按父目录 `dir` +
//!   `name`，不区分大小写）；不按 `document`/`instance` 标识猜测，不读取磁盘核对目标；
//! - 未在当前索引定位的引用计入 `missing`，`unmatched` 最多保留 [`MAX_UNMATCHED`] 条简短中文
//!   说明（不含完整路径）；`RelationGraph.missing` 只统计正向引用线索，人工规则目标缺失只体现在
//!   对应 `RelationHit.missing` 与节点 `missing` 上；
//! - 节点 `kind`：优先当前归属决策 `decision.kind`；否则目录为 `"文件夹"`，文件为扩展名去掉前导点
//!   后的 ASCII 大写（如 `TXT`），无扩展名为 `"文件"`；`bytes` 文件取 `entry.bytes`，目录取
//!   `roll.bytes` 合计；`online` 取快照中该卷的在线状态（合成缺失节点也按快照卷状态给出）；
//! - 人工规则 `a`/`b` 为排序后的 `volume|key`，`doc` 为 JSON；解析失败的记录忽略；同一对对象只保留
//!   一行，写入覆盖旧规则；`reset` 只删除规则、不核对当前索引。

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::error::{Result, SpacelumeError};
use crate::model::ci::{ci_cmp, ci_eq, ci_key};
use crate::model::models::{Info, Snapshot, Volume};
use crate::model::paths;
use crate::references::{self, ReferenceHint};
use crate::store::db::{ReadStore, Store};
use crate::store::index_sql;
use crate::win::ntfs::now_ticks;

/// 反向扫描最多解析的候选文档数。
const MAX_SCAN_DOCS: usize = 200;
/// 整个关系图最多处理的引用线索条数（正向与反向合计）。
const MAX_HINTS: usize = 400;
/// 文档解析阶段的时间预算。
const SCAN_BUDGET: Duration = Duration::from_secs(8);
/// 中心为目录时最多解析的直接子文件数。
const MAX_DIRECT_DOCS: usize = 64;
/// `unmatched` 保留的最大条数。
const MAX_UNMATCHED: usize = 12;
/// 合并后的关系理由最大字符数。
const MAX_REASON_CHARS: usize = 380;
/// 人工规则理由最大字符数。
const MAX_LINK_REASON_CHARS: usize = 180;

const AUTO_ACTION: &str = "automatic";
const MANUAL_ACTION: &str = "manual";
const CONFIRM_ACTION: &str = "confirm";
const HIDE_ACTION: &str = "hide";
const RESET_ACTION: &str = "reset";
const PROGRAM_RELATION: &str = "程序归属";
const MANUAL_RELATION: &str = "人工关联";
const MANUAL_SOURCE: &str = "本机人工记录";
const DEFAULT_HIDE_REASON: &str = "已由你排除。";
const DEFAULT_MANUAL_REASON: &str = "已由你指定关联。";
const DEFAULT_CONFIRM_SET_REASON: &str = "已核实关联。";

/// 关联画板中的对象引用：卷标识、文件身份键、路径与是否目录。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct RelationRef {
    /// 卷标识（快照卷 Id）。
    pub volume: String,
    /// 文件身份键。
    pub key: String,
    /// 路径。
    pub path: String,
    /// 是否为目录。
    pub folder: bool,
}

/// 关联画板节点。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct RelationNode {
    /// 卷标识。
    pub volume: String,
    /// 文件身份键。
    pub key: String,
    /// 当前索引路径；缺失节点保留上次保存的路径。
    pub path: String,
    /// 路径最后一段（缺失节点按保存路径取）。
    pub name: String,
    /// 是否为目录。
    pub folder: bool,
    /// 类型：优先归属分类，否则「文件夹」/扩展名大写/「文件」。
    pub kind: String,
    /// 文件字节数；目录为 `roll` 汇总；缺失节点为 0。
    pub bytes: u64,
    /// 该卷在快照中是否在线。
    pub online: bool,
    /// 当前索引中是否未找到该对象。
    pub missing: bool,
}

/// 中心与邻居之间的一条关联命中。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct RelationHit {
    /// 邻居节点。
    pub node: RelationNode,
    /// 关系类型（如 `程序归属`、引用线索类型、`人工关联`）。
    pub relation_type: String,
    /// 依据说明（多条依据合并后的摘要）。
    pub reason: String,
    /// 依据来源（解析文档路径、应用位置根路径或人工记录）。
    pub source: String,
    /// `true` 表示邻居指向中心（入边）；`false` 表示中心指向邻居（出边）。
    pub incoming: bool,
    /// `"automatic"` | `"manual"` | `"confirm"` | `"hide"`
    pub action: String,
    /// 依据不确定。
    pub uncertain: bool,
    /// 目标当前是否缺失（人工规则目标不在当前索引时）。
    pub missing: bool,
}

/// 关联画板一层关系图。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct RelationGraph {
    /// 中心节点。
    pub center: RelationNode,
    /// 可见邻居（排序稳定）。
    pub items: Vec<RelationHit>,
    /// 被人工规则排除的邻居（排序稳定）。
    pub hidden: Vec<RelationHit>,
    /// 成功解析出无提示结构化报告的文档数。
    pub sources: u32,
    /// 读取/解析失败、提示报告或不可用候选文档数。
    pub skipped: u32,
    /// 是否触及文档数、引用数或时间预算上限。
    pub limited: bool,
    /// 正向引用线索中未在当前索引定位到的条数。
    pub missing: u32,
    /// 未定位线索的简短说明（最多 12 条）。
    pub unmatched: Vec<String>,
}

/// 人工规则里保存的对象快照（含上次路径与类型）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct SavedRelationNode {
    volume: String,
    key: String,
    path: String,
    folder: bool,
    kind: String,
}

/// `link_choices.doc` 的 JSON 结构。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct LinkDoc {
    from: SavedRelationNode,
    to: SavedRelationNode,
    action: String,
    reason: String,
    at: i64,
}

/// 索引条目行（含当前重建路径）。
struct EntryRecord {
    /// 条目行号 `n`。
    n: i64,
    /// 身份键。
    key: String,
    /// 当前重建路径。
    path: String,
    /// 展示名称。
    name: String,
    /// 是否目录。
    folder: bool,
    /// 当前类型（归属分类或回退值）。
    kind: String,
    /// 字节数（目录为汇总）。
    bytes: u64,
}

/// 当前在线且已有 head 的索引卷。
struct IndexedVolume<'a> {
    disk: &'a Volume,
    generation: i64,
}

/// 已解析到当前索引的应用位置。
struct AppLocation {
    role: String,
    root_path: String,
    node: RelationNode,
}

/// 一个应用的可用位置集合。
struct ParsedApp {
    label: Option<String>,
    locations: Vec<AppLocation>,
}

/// 查询准备阶段（持连接完成索引查询）的结果。
struct Prepared {
    center: RelationNode,
    apps: Vec<ParsedApp>,
    forward_docs: Vec<String>,
    reverse_docs: Vec<String>,
    limited: bool,
}

/// 正向解析得到的引用线索。
struct ForwardEvidence {
    source: String,
    hint: ReferenceHint,
}

/// 反向扫描命中的引用线索。
struct ReverseEvidence {
    doc_path: String,
    hint: ReferenceHint,
}

/// 文档解析阶段结果。
struct ScanResult {
    forward: Vec<ForwardEvidence>,
    reverse: Vec<ReverseEvidence>,
    sources: u32,
    skipped: u32,
    limited: bool,
}

/// 文档角色：正向中心/子文档或反向候选文档。
#[derive(Clone, Copy)]
enum DocRole {
    Forward,
    Reverse,
}

/// 解析阶段累计状态。
struct ScanState<'a> {
    center: &'a RelationNode,
    started: Instant,
    sources: u32,
    skipped: u32,
    limited: bool,
    hints_used: usize,
    forward: Vec<ForwardEvidence>,
    reverse: Vec<ReverseEvidence>,
}

impl ScanState<'_> {
    fn within_budget(&self) -> bool {
        self.started.elapsed() < SCAN_BUDGET
    }

    /// 解析一个文档；返回 `false` 表示已达上限/预算，调用方应停止后续扫描。
    fn parse_document(&mut self, doc_path: &str, role: DocRole) -> bool {
        if !self.within_budget() {
            self.limited = true;
            return false;
        }
        let Some(report) = cache::parse(doc_path) else {
            self.skipped = self.skipped.saturating_add(1);
            return true;
        };
        if !report.note.is_empty() {
            self.skipped = self.skipped.saturating_add(1);
            return true;
        }
        self.sources = self.sources.saturating_add(1);
        if report.truncated {
            self.limited = true;
        }
        for hint in &report.references {
            if !self.within_budget() {
                self.limited = true;
                return false;
            }
            if self.hints_used >= MAX_HINTS {
                self.limited = true;
                return false;
            }
            self.hints_used += 1;
            match role {
                DocRole::Forward => self.forward.push(ForwardEvidence {
                    source: doc_path.to_owned(),
                    hint: hint.clone(),
                }),
                DocRole::Reverse => {
                    if reverse_matches_center(self.center, doc_path, hint) {
                        self.reverse.push(ReverseEvidence {
                            doc_path: doc_path.to_owned(),
                            hint: hint.clone(),
                        });
                    }
                }
            }
        }
        true
    }
}

// ---------------------------------------------------------------------------
// 索引查询辅助
// ---------------------------------------------------------------------------

const NODE_COLUMNS: &str = "e.n, e.k, e.name, e.folder, e.dir, p.dir, COALESCE(d.kind, ''), \
CASE WHEN e.folder=1 THEN COALESCE((SELECT SUM(r.bytes) FROM roll r WHERE r.g=e.g AND r.n=e.n), 0) \
     ELSE COALESCE(e.bytes, 0) END";

/// 受支持引用文档的文件名/扩展名过滤（与 `references::supports_references` 同一集合，与
/// `by_reference_doc` 部分索引共用表达式）。
fn reference_name_filter() -> String {
    references::reference_name_filter("e.name")
}

/// 拼出带 `entry e`（`p` 为父目录、`d` 为归属决策）的节点查询 SQL。
///
/// `index_hint` 形如 `INDEXED BY by_identity`：身份/路径等值查找在本库规模下优化器不会
/// 自动选中对应索引，这里显式指定以走索引范围扫描而不是逐卷主键扫描。
fn node_select(index_hint: &str, where_clause: &str) -> String {
    format!(
        "SELECT {NODE_COLUMNS} FROM entry e {index_hint} \
         LEFT JOIN entry p ON p.g=e.g AND p.n=e.p \
         LEFT JOIN decision d ON d.g=e.g AND d.t=e.bill \
         WHERE {where_clause}"
    )
}

fn file_kind_label(path: &str) -> String {
    let ext = paths::extension(path).trim_start_matches('.');
    if ext.is_empty() {
        "文件".to_owned()
    } else {
        ext.to_ascii_uppercase()
    }
}

/// 解析一行节点列；路径无法重建或不是盘符路径时返回 `None`。
fn row_to_record(row: &Row<'_>) -> rusqlite::Result<Option<EntryRecord>> {
    let n: i64 = row.get(0)?;
    let key: String = row.get(1)?;
    let raw_name: String = row.get(2)?;
    let folder = row.get::<_, i64>(3)? != 0;
    let dir: Option<String> = row.get(4)?;
    let parent_dir: Option<String> = row.get(5)?;
    let raw_kind: String = row.get(6)?;
    let bytes: i64 = row.get(7)?;
    let path = if folder {
        match dir {
            Some(value) if !value.is_empty() => value,
            _ => return Ok(None),
        }
    } else {
        if raw_name.is_empty() {
            return Ok(None);
        }
        match parent_dir {
            Some(value) if !value.is_empty() => paths::combine(&value, &raw_name),
            _ => return Ok(None),
        }
    };
    if !paths::is_drive_path(&path) {
        return Ok(None);
    }
    let name = if raw_name.is_empty() {
        paths::file_name(&path).to_owned()
    } else {
        raw_name
    };
    let kind = {
        let trimmed = raw_kind.trim();
        if trimmed.is_empty() {
            if folder {
                "文件夹".to_owned()
            } else {
                file_kind_label(&path)
            }
        } else {
            trimmed.to_owned()
        }
    };
    Ok(Some(EntryRecord {
        n,
        key,
        path,
        name,
        folder,
        kind,
        bytes: u64::try_from(bytes.max(0)).unwrap_or(0),
    }))
}

fn node_from_record(volume: &str, online: bool, record: &EntryRecord) -> RelationNode {
    RelationNode {
        volume: volume.to_owned(),
        key: record.key.clone(),
        path: record.path.clone(),
        name: record.name.clone(),
        folder: record.folder,
        kind: record.kind.clone(),
        bytes: record.bytes,
        online,
        missing: false,
    }
}

/// 当前在线、代次有效、无索引错误且有已发布 head 的卷；`preferred` 匹配的卷排最前。
fn indexed_volumes<'a>(
    conn: &Connection,
    snapshot: &'a Snapshot,
    preferred: Option<&str>,
) -> Result<Vec<IndexedVolume<'a>>> {
    let mut out: Vec<IndexedVolume<'a>> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for disk in &snapshot.volumes {
        if !disk.online || disk.generation <= 0 || disk.index_error.is_some() {
            continue;
        }
        if !seen.insert(ci_key(&disk.id)) {
            continue;
        }
        let generation = index_sql::head(conn, &disk.id)?;
        if generation == 0 {
            continue;
        }
        out.push(IndexedVolume { disk, generation });
    }
    if let Some(want) = preferred
        && !want.is_empty()
    {
        out.sort_by_key(|vol| !ci_eq(&vol.disk.id, want));
    }
    Ok(out)
}

fn select_by_key(
    conn: &Connection,
    generation: i64,
    key: &str,
    folder: Option<bool>,
) -> Result<Vec<EntryRecord>> {
    let sql = node_select(
        "INDEXED BY by_identity",
        "e.g=?1 AND e.k=?2 AND e.k<>'' AND (?3 IS NULL OR e.folder=?3) ORDER BY e.n",
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let folder_filter: Option<i64> = folder.map(i64::from);
    let mut rows = stmt.query(params![generation, key, folder_filter])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        if let Some(record) = row_to_record(row)? {
            out.push(record);
        }
    }
    Ok(out)
}

/// 在当前在线卷中按目录路径精确查文件夹条目：返回 `(卷 Id, 条目)`。
fn lookup_folder(
    conn: &Connection,
    online: &[IndexedVolume<'_>],
    path: &str,
) -> Result<Option<(String, EntryRecord)>> {
    let sql = node_select(
        "INDEXED BY by_directory",
        "e.g=?1 AND e.folder=1 AND e.dir=?2 COLLATE NOCASE AND e.k<>'' AND e.skip IS NULL \
         ORDER BY e.n LIMIT 1",
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    for vol in online {
        if !paths::inside(path, &vol.disk.root) {
            continue;
        }
        let found: Option<EntryRecord> = stmt
            .query_row(params![vol.generation, path], row_to_record)
            .optional()?
            .flatten();
        if let Some(record) = found {
            return Ok(Some((vol.disk.id.clone(), record)));
        }
    }
    Ok(None)
}

/// 在当前在线卷中按父目录路径 + 文件名精确查文件条目：返回 `(卷 Id, 条目)`。
fn lookup_file(
    conn: &Connection,
    online: &[IndexedVolume<'_>],
    path: &str,
) -> Result<Option<(String, EntryRecord)>> {
    let Some(parent) = paths::directory_name(path) else {
        return Ok(None);
    };
    let name = paths::file_name(path);
    if parent.is_empty() || name.is_empty() {
        return Ok(None);
    }
    // 先经 by_directory 取父目录条目号，再经 by_parent 在该目录的直接子项中按名称查找；
    // 两步都是索引范围扫描（优化器不会自动为路径等值选这两个索引）。
    let parent_sql = "SELECT n FROM entry INDEXED BY by_directory \
                      WHERE g=?1 AND folder=1 AND dir=?2 COLLATE NOCASE AND k<>'' AND skip IS NULL \
                      ORDER BY n LIMIT 1";
    let file_sql = format!(
        "SELECT {NODE_COLUMNS} FROM entry e INDEXED BY by_parent \
         LEFT JOIN entry p ON p.g=e.g AND p.n=e.p \
         LEFT JOIN decision d ON d.g=e.g AND d.t=e.bill \
         WHERE e.g=?1 AND e.p=?2 AND e.folder=0 AND e.name=?3 COLLATE NOCASE \
           AND e.k<>'' AND e.skip IS NULL ORDER BY e.n LIMIT 1"
    );
    let mut parent_stmt = conn.prepare_cached(parent_sql)?;
    let mut file_stmt = conn.prepare_cached(&file_sql)?;
    for vol in online {
        if !paths::inside(path, &vol.disk.root) {
            continue;
        }
        let parent_no: Option<i64> = parent_stmt
            .query_row(params![vol.generation, parent], |row| row.get(0))
            .optional()?;
        let Some(parent_no) = parent_no else {
            continue;
        };
        let found: Option<EntryRecord> = file_stmt
            .query_row(params![vol.generation, parent_no, name], row_to_record)
            .optional()?
            .flatten();
        if let Some(record) = found {
            return Ok(Some((vol.disk.id.clone(), record)));
        }
    }
    Ok(None)
}

fn lookup_node_in(
    conn: &Connection,
    online: &[IndexedVolume<'_>],
    norm_path: &str,
) -> Result<Option<RelationNode>> {
    if !paths::is_drive_path(norm_path) {
        return Ok(None);
    }
    if let Some((volume, record)) = lookup_folder(conn, online, norm_path)? {
        return Ok(Some(node_from_record(&volume, true, &record)));
    }
    if let Some((volume, record)) = lookup_file(conn, online, norm_path)? {
        return Ok(Some(node_from_record(&volume, true, &record)));
    }
    Ok(None)
}

struct CenterRecord {
    record: EntryRecord,
    generation: i64,
    volume: String,
}

fn center_invalid() -> SpacelumeError {
    SpacelumeError::InvalidData("该位置已变化或未在索引中，请刷新后重试。".to_owned())
}

fn resolve_center(
    conn: &Connection,
    snapshot: &Snapshot,
    volume: &str,
    key: &str,
    path: &str,
) -> Result<CenterRecord> {
    if volume.trim().is_empty() || key.is_empty() || !paths::is_drive_path(path) {
        return Err(center_invalid());
    }
    let Some(disk) = snapshot.drive(volume) else {
        return Err(center_invalid());
    };
    if !disk.online || disk.generation <= 0 || disk.index_error.is_some() {
        return Err(center_invalid());
    }
    let generation = index_sql::head(conn, &disk.id)?;
    if generation == 0 {
        return Err(center_invalid());
    }
    let records = select_by_key(conn, generation, key, None)?;
    if let Some(record) = records
        .into_iter()
        .find(|record| paths::same(&record.path, path))
    {
        return Ok(CenterRecord {
            record,
            generation,
            volume: disk.id.clone(),
        });
    }
    Err(center_invalid())
}

// ---------------------------------------------------------------------------
// 同一应用/游戏位置（程序归属）
// ---------------------------------------------------------------------------

/// 仅接受正常状态的应用位置：空、待扫描、索引实测、索引中未核实。
fn root_status_usable(status: &str) -> bool {
    let text = status.trim();
    text.is_empty() || matches!(text, "待扫描" | "索引实测" | "索引中未核实")
}

fn parse_app_locations(conn: &Connection, snapshot: &Snapshot) -> Result<Vec<ParsedApp>> {
    let mut online = indexed_volumes(conn, snapshot, None)?;
    let mut out = Vec::new();
    for app in &snapshot.apps {
        if app.offline || app.roots.is_empty() {
            continue;
        }
        let mut locations: Vec<AppLocation> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for root in &app.roots {
            if root.manual
                || root.historical
                || root.requires_review
                || !root_status_usable(&root.status)
            {
                continue;
            }
            let normalized = paths::normalize(&root.path);
            if !paths::is_drive_path(&normalized) || normalized.chars().count() <= 3 {
                continue;
            }
            let vol_id = root.vol_id.trim();
            if !vol_id.is_empty() {
                online.sort_by_key(|vol| !ci_eq(&vol.disk.id, vol_id));
            }
            let Some((volume, record)) = lookup_folder(conn, &online, &normalized)? else {
                continue;
            };
            let node = node_from_record(&volume, true, &record);
            if !seen.insert(node_key(&node)) {
                continue;
            }
            let role = Info::clean(&root.role, 30);
            locations.push(AppLocation {
                role,
                root_path: node.path.clone(),
                node,
            });
        }
        if locations.is_empty() {
            continue;
        }
        let cleaned_name = Info::clean(&app.name, 60);
        let label = if cleaned_name.is_empty() {
            None
        } else {
            Some(cleaned_name)
        };
        out.push(ParsedApp { label, locations });
    }
    Ok(out)
}

/// 主位置：角色含「本体」优先，其次字节数大者，再次路径字典序小者。
fn main_location_index(locations: &[AppLocation]) -> Option<usize> {
    locations
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let a_body = !a.role.contains("本体");
            let b_body = !b.role.contains("本体");
            a_body
                .cmp(&b_body)
                .then_with(|| b.node.bytes.cmp(&a.node.bytes))
                .then_with(|| ci_cmp(&a.node.path, &b.node.path))
        })
        .map(|(index, _)| index)
}

fn same_app_reason(label: Option<&str>) -> String {
    match label {
        Some(name) if !name.is_empty() => format!("同一应用“{name}”的位置"),
        _ => "同一应用的位置".to_owned(),
    }
}

fn inside_app_reason(label: Option<&str>, role: &str) -> String {
    let mut text = match label {
        Some(name) if !name.is_empty() => format!("位于应用“{name}”的位置"),
        _ => "位于该应用的位置".to_owned(),
    };
    let role = role.trim();
    if !role.is_empty() {
        text.push('（');
        text.push_str(role);
        text.push('）');
    }
    text
}

fn apply_program_links(
    map: &mut HashMap<String, RelationHit>,
    center: &RelationNode,
    apps: &[ParsedApp],
) {
    for app in apps {
        let Some(main_idx) = main_location_index(&app.locations) else {
            continue;
        };
        if let Some(center_idx) = app
            .locations
            .iter()
            .position(|location| same_node(&location.node, center))
        {
            let reason = same_app_reason(app.label.as_deref());
            for (index, location) in app.locations.iter().enumerate() {
                if index == center_idx {
                    continue;
                }
                let incoming = if center_idx == main_idx {
                    false
                } else if index == main_idx {
                    true
                } else {
                    continue;
                };
                let hit = RelationHit {
                    node: location.node.clone(),
                    relation_type: PROGRAM_RELATION.to_owned(),
                    reason: reason.clone(),
                    source: location.root_path.clone(),
                    incoming,
                    action: AUTO_ACTION.to_owned(),
                    uncertain: false,
                    missing: false,
                };
                insert_auto_hit(map, center, hit);
            }
            continue;
        }
        let Some(matched) = app
            .locations
            .iter()
            .filter(|location| paths::inside(&center.path, &location.root_path))
            .max_by_key(|location| location.root_path.chars().count())
        else {
            continue;
        };
        let Some(main) = app.locations.get(main_idx) else {
            continue;
        };
        if same_node(&main.node, center) || paths::same(&main.node.path, &center.path) {
            continue;
        }
        let hit = RelationHit {
            node: main.node.clone(),
            relation_type: PROGRAM_RELATION.to_owned(),
            reason: inside_app_reason(app.label.as_deref(), &matched.role),
            source: matched.root_path.clone(),
            incoming: false,
            action: AUTO_ACTION.to_owned(),
            uncertain: false,
            missing: false,
        };
        insert_auto_hit(map, center, hit);
    }
}

// ---------------------------------------------------------------------------
// 自动关联合并与理由合并
// ---------------------------------------------------------------------------

fn identity_of(volume: &str, key: &str) -> String {
    format!("{volume}|{key}")
}

fn folded_identity(volume: &str, key: &str) -> String {
    ci_key(&identity_of(volume, key))
}

fn node_key(node: &RelationNode) -> String {
    folded_identity(&node.volume, &node.key)
}

fn identity_eq(av: &str, ak: &str, bv: &str, bk: &str) -> bool {
    ci_eq(av, bv) && ci_eq(ak, bk)
}

fn same_node(a: &RelationNode, b: &RelationNode) -> bool {
    identity_eq(&a.volume, &a.key, &b.volume, &b.key)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    text.chars().take(max_chars).collect()
}

/// 合并理由：去重子串，按分隔符追加，总长不超过 `max_chars`（按 Unicode 标量计）。
fn append_reason(into: &mut String, addition: &str, separator: &str, max_chars: usize) {
    let add = addition.trim();
    if add.is_empty() {
        return;
    }
    let current_len = into.chars().count();
    if current_len >= max_chars {
        return;
    }
    if into.contains(add) {
        return;
    }
    if !into.is_empty() && add.contains(into.as_str()) {
        *into = truncate_chars(add, max_chars);
        return;
    }
    if into.is_empty() {
        *into = truncate_chars(add, max_chars);
        return;
    }
    let sep_len = separator.chars().count();
    if current_len + sep_len >= max_chars {
        return;
    }
    let remaining = max_chars - current_len - sep_len;
    let clipped = truncate_chars(add, remaining);
    if clipped.is_empty() {
        return;
    }
    into.push_str(separator);
    into.push_str(&clipped);
}

/// 插入或合并自动命中：同一节点只保留一条；`程序归属` 优先作为类型；方向与来源保留先出现者；
/// 理由去重合并；任一证据确定则 `uncertain=false`。
fn insert_auto_hit(
    map: &mut HashMap<String, RelationHit>,
    center: &RelationNode,
    hit: RelationHit,
) {
    if same_node(&hit.node, center) || paths::same(&hit.node.path, &center.path) {
        return;
    }
    if hit.node.volume.is_empty() || hit.node.key.is_empty() {
        return;
    }
    let key = node_key(&hit.node);
    if let Some(existing) = map.get_mut(&key) {
        if hit.relation_type == PROGRAM_RELATION && existing.relation_type != PROGRAM_RELATION {
            existing.relation_type = hit.relation_type.clone();
        }
        if existing.source.is_empty() && !hit.source.is_empty() {
            existing.source = hit.source.clone();
        }
        existing.uncertain = existing.uncertain && hit.uncertain;
        append_reason(&mut existing.reason, &hit.reason, "；", MAX_REASON_CHARS);
        return;
    }
    map.insert(key, hit);
}

// ---------------------------------------------------------------------------
// 文档解析准备（持连接）
// ---------------------------------------------------------------------------

fn direct_documents(
    conn: &Connection,
    generation: i64,
    center_entry_no: i64,
    limit: usize,
) -> Result<(Vec<String>, bool)> {
    let sql = format!(
        "SELECT e.name, p.dir FROM entry e JOIN entry p ON p.g=e.g AND p.n=e.p \
         WHERE e.g=?1 AND e.p=?2 AND e.folder=0 AND e.skip IS NULL AND e.bill>0 AND e.k<>'' \
           AND {} \
         ORDER BY e.name COLLATE NOCASE, e.n LIMIT ?3",
        reference_name_filter()
    );
    let sql_limit = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(params![generation, center_entry_no, sql_limit])?;
    let mut out: Vec<String> = Vec::new();
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let dir: Option<String> = row.get(1)?;
        let Some(dir) = dir else {
            continue;
        };
        let path = paths::combine(&dir, &name);
        if paths::is_drive_path(&path) {
            out.push(path);
        }
    }
    let exceeded = out.len() > limit;
    if exceeded {
        out.truncate(limit);
    }
    Ok((out, exceeded))
}

fn reverse_candidates(
    conn: &Connection,
    snapshot: &Snapshot,
    center: &RelationNode,
    limit: usize,
) -> Result<(Vec<String>, bool)> {
    let center_parent = paths::directory_name(&center.path).unwrap_or("");
    let online = indexed_volumes(conn, snapshot, Some(&center.volume))?;
    let filter = reference_name_filter();
    // 同父目录：按 `by_parent(g,p,n)` 范围扫描，按行号顺序返回（与目录扫描顺序一致）。
    let same_parent_sql = format!(
        "SELECT e.name, p.dir FROM entry e INDEXED BY by_parent JOIN entry p ON p.g=e.g AND p.n=e.p \
         WHERE e.g=?1 AND e.p=?2 AND e.folder=0 AND e.skip IS NULL AND e.bill>0 AND e.k<>'' AND e.logical>0 \
           AND {filter} ORDER BY e.n"
    );
    // 其余位置：`by_reference_doc(g,name COLLATE NOCASE,n)` 部分索引按名称顺序扫描，
    // 触及剩余配额即停（LIMIT），避免全表扫描和临时排序。
    let other_sql = format!(
        "SELECT e.name, p.dir FROM entry e INDEXED BY by_reference_doc \
         JOIN entry p ON p.g=e.g AND p.n=e.p \
         WHERE e.g=?1 AND e.folder=0 AND e.skip IS NULL AND e.bill>0 AND e.k<>'' AND e.logical>0 \
           AND e.p<>?2 AND {filter} ORDER BY e.name COLLATE NOCASE, e.n LIMIT ?3"
    );
    let parent_sql = "SELECT n FROM entry WHERE g=?1 AND folder=1 AND dir=?2 COLLATE NOCASE \
                      ORDER BY n LIMIT 1";
    let mut out: Vec<String> = Vec::new();
    let mut exceeded = false;
    for vol in &online {
        let parent_no: Option<i64> = if center_parent.is_empty() {
            None
        } else {
            conn.query_row(parent_sql, params![vol.generation, center_parent], |row| {
                row.get(0)
            })
            .optional()?
        };
        if let Some(parent) = parent_no {
            let mut stmt = conn.prepare_cached(&same_parent_sql)?;
            let mut rows = stmt.query(params![vol.generation, parent])?;
            while let Some(row) = rows.next()? {
                if push_reverse_candidate(&mut out, row.get(0)?, row.get(1)?, limit) {
                    exceeded = true;
                    break;
                }
            }
            if exceeded {
                break;
            }
        }
        let remaining = limit.saturating_sub(out.len());
        let sql_limit = i64::try_from(remaining.saturating_add(1)).unwrap_or(i64::MAX);
        let mut stmt = conn.prepare_cached(&other_sql)?;
        let mut rows = stmt.query(params![vol.generation, parent_no.unwrap_or(-1), sql_limit])?;
        while let Some(row) = rows.next()? {
            if push_reverse_candidate(&mut out, row.get(0)?, row.get(1)?, limit) {
                exceeded = true;
                break;
            }
        }
        if exceeded {
            break;
        }
    }
    if out.len() > limit {
        out.truncate(limit);
        exceeded = true;
    }
    Ok((out, exceeded))
}

/// 追加一个反向候选路径（目录为空或非盘符路径跳过）；返回 `true` 表示超过上限。
fn push_reverse_candidate(
    out: &mut Vec<String>,
    name: String,
    dir: Option<String>,
    limit: usize,
) -> bool {
    if let Some(dir) = dir {
        let path = paths::combine(&dir, &name);
        if paths::is_drive_path(&path) {
            out.push(path);
            return out.len() > limit;
        }
    }
    false
}

fn prepare(
    conn: &Connection,
    snapshot: &Snapshot,
    volume: &str,
    key: &str,
    path: &str,
) -> Result<Prepared> {
    let center_record = resolve_center(conn, snapshot, volume, key, path)?;
    let center = node_from_record(&center_record.volume, true, &center_record.record);
    let apps = parse_app_locations(conn, snapshot)?;
    let mut limited = false;
    let mut forward_docs: Vec<String> = Vec::new();
    if center.folder {
        let (docs, exceeded) = direct_documents(
            conn,
            center_record.generation,
            center_record.record.n,
            MAX_DIRECT_DOCS,
        )?;
        if exceeded {
            limited = true;
        }
        forward_docs = docs;
    } else if references::supports_references(&center.path) {
        forward_docs.push(center.path.clone());
    }
    let (reverse_docs, exceeded) = reverse_candidates(conn, snapshot, &center, MAX_SCAN_DOCS)?;
    if exceeded {
        limited = true;
    }
    Ok(Prepared {
        center,
        apps,
        forward_docs,
        reverse_docs,
        limited,
    })
}

// ---------------------------------------------------------------------------
// 文档解析（不持数据库连接）
// ---------------------------------------------------------------------------

fn path_key(path: &str) -> String {
    ci_key(path.trim_end_matches('\\'))
}

fn reverse_matches_center(center: &RelationNode, doc_path: &str, hint: &ReferenceHint) -> bool {
    let raw = hint.path.trim();
    if raw.is_empty() {
        return false;
    }
    let norm = paths::normalize(raw);
    if norm.is_empty() || !paths::is_drive_path(&norm) {
        return false;
    }
    if paths::same(&norm, doc_path) {
        return false;
    }
    if center.folder {
        paths::inside(&norm, &center.path)
    } else {
        paths::same(&norm, &center.path)
    }
}

fn scan_documents(prepared: &Prepared) -> ScanResult {
    let mut state = ScanState {
        center: &prepared.center,
        started: Instant::now(),
        sources: 0,
        skipped: 0,
        limited: false,
        hints_used: 0,
        forward: Vec::new(),
        reverse: Vec::new(),
    };
    let mut visited: HashSet<String> = HashSet::new();
    for doc in &prepared.forward_docs {
        if !visited.insert(path_key(doc)) {
            continue;
        }
        if !state.parse_document(doc, DocRole::Forward) {
            break;
        }
    }
    for doc in &prepared.reverse_docs {
        if !visited.insert(path_key(doc)) {
            continue;
        }
        if !state.within_budget() {
            state.limited = true;
            break;
        }
        if !state.parse_document(doc, DocRole::Reverse) {
            break;
        }
    }
    ScanResult {
        forward: state.forward,
        reverse: state.reverse,
        sources: state.sources,
        skipped: state.skipped,
        limited: state.limited,
    }
}

// ---------------------------------------------------------------------------
// 人工规则与结果构建
// ---------------------------------------------------------------------------

fn link_table_exists(conn: &Connection) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='link_choices'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

fn load_link_docs(conn: &Connection, center: &RelationNode) -> Result<Vec<LinkDoc>> {
    let identity = identity_of(&center.volume, &center.key);
    let mut stmt = conn.prepare_cached(
        "SELECT doc FROM link_choices WHERE a=?1 COLLATE NOCASE OR b=?1 COLLATE NOCASE ORDER BY a, b",
    )?;
    let mut rows = stmt.query(params![identity])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let raw: Option<String> = row.get(0)?;
        let Some(raw) = raw else {
            continue;
        };
        if let Ok(doc) = serde_json::from_str::<LinkDoc>(&raw) {
            out.push(doc);
        }
    }
    Ok(out)
}

fn normalized_label<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    }
}

fn push_unmatched(list: &mut Vec<String>, message: String) {
    if list.len() >= MAX_UNMATCHED {
        return;
    }
    let cleaned = Info::clean(&message, 120);
    if cleaned.is_empty() {
        return;
    }
    if list.iter().any(|existing| {
        existing == &cleaned || existing.contains(&cleaned) || cleaned.contains(existing.as_str())
    }) {
        return;
    }
    list.push(cleaned);
}

fn lookup_cached(
    conn: &Connection,
    online: &[IndexedVolume<'_>],
    cache: &mut HashMap<String, Option<RelationNode>>,
    raw_path: &str,
) -> Result<Option<RelationNode>> {
    let norm = paths::normalize(raw_path);
    if norm.is_empty() || !paths::is_drive_path(&norm) {
        return Ok(None);
    }
    let key = path_key(&norm);
    if let Some(found) = cache.get(&key) {
        return Ok(found.clone());
    }
    let found = lookup_node_in(conn, online, &norm)?;
    cache.insert(key, found.clone());
    Ok(found)
}

/// 解析人工规则保存的目标：身份仍在当前在线索引即用当前节点（路径一致者优先，移动后取首条）；
/// 否则构造缺失节点（保留上次路径/类型/卷在线状态，`missing=true`）。
fn resolve_saved_node(
    conn: &Connection,
    snapshot: &Snapshot,
    saved: &SavedRelationNode,
) -> Result<(RelationNode, bool)> {
    if !saved.volume.trim().is_empty()
        && !saved.key.is_empty()
        && let Some(disk) = snapshot.drive(&saved.volume)
        && disk.online
        && disk.generation > 0
        && disk.index_error.is_none()
    {
        let generation = index_sql::head(conn, &disk.id)?;
        if generation > 0 {
            let records = select_by_key(conn, generation, &saved.key, Some(saved.folder))?;
            let chosen = records
                .iter()
                .find(|record| paths::same(&record.path, &saved.path))
                .or_else(|| records.first());
            if let Some(record) = chosen {
                return Ok((node_from_record(&disk.id, true, record), false));
            }
        }
    }
    let online = snapshot
        .drive(&saved.volume)
        .is_some_and(|disk| disk.online);
    let saved_kind = Info::clean(&saved.kind, 40);
    let kind = if saved_kind.is_empty() {
        if saved.folder {
            "文件夹".to_owned()
        } else {
            "文件".to_owned()
        }
    } else {
        saved_kind
    };
    let path = saved.path.clone();
    let name = paths::file_name(&path).to_owned();
    Ok((
        RelationNode {
            volume: saved.volume.clone(),
            key: saved.key.clone(),
            path,
            name,
            folder: saved.folder,
            kind,
            bytes: 0,
            online,
            missing: true,
        },
        true,
    ))
}

fn apply_rule(
    conn: &Connection,
    snapshot: &Snapshot,
    center: &RelationNode,
    rule: &LinkDoc,
    hits: &mut HashMap<String, RelationHit>,
    hidden: &mut Vec<RelationHit>,
) -> Result<()> {
    let action = rule.action.trim();
    if !matches!(action, MANUAL_ACTION | CONFIRM_ACTION | HIDE_ACTION) {
        return Ok(());
    }
    let from_is_center = identity_eq(
        &rule.from.volume,
        &rule.from.key,
        &center.volume,
        &center.key,
    );
    let to_is_center = identity_eq(&rule.to.volume, &rule.to.key, &center.volume, &center.key);
    let other = match (from_is_center, to_is_center) {
        (true, false) => &rule.to,
        (false, true) => &rule.from,
        _ => return Ok(()),
    };
    if other.volume.trim().is_empty() || other.key.is_empty() {
        return Ok(());
    }
    let key = folded_identity(&other.volume, &other.key);
    let auto = hits.get(&key).cloned();
    let (node, missing_flag) = if let Some(existing) = &auto {
        (existing.node.clone(), existing.missing)
    } else {
        resolve_saved_node(conn, snapshot, other)?
    };
    if same_node(&node, center) || paths::same(&node.path, &center.path) {
        return Ok(());
    }
    let cleaned = Info::clean(&rule.reason, MAX_LINK_REASON_CHARS);
    let base = if !cleaned.is_empty() {
        cleaned
    } else if action == HIDE_ACTION {
        DEFAULT_HIDE_REASON.to_owned()
    } else {
        DEFAULT_MANUAL_REASON.to_owned()
    };
    let mut reason = base;
    if matches!(action, MANUAL_ACTION | CONFIRM_ACTION)
        && let Some(existing) = &auto
    {
        let auto_reason = existing.reason.trim();
        if !auto_reason.is_empty() && !reason.contains(auto_reason) {
            let addition = format!("原始依据  {auto_reason}");
            append_reason(&mut reason, &addition, "\n", MAX_REASON_CHARS);
        }
    }
    let relation_type = auto
        .as_ref()
        .map(|hit| hit.relation_type.clone())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| MANUAL_RELATION.to_owned());
    let source = auto
        .as_ref()
        .map(|hit| hit.source.clone())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| MANUAL_SOURCE.to_owned());
    let incoming = auto.as_ref().is_some_and(|hit| hit.incoming);
    let hit = RelationHit {
        node,
        relation_type,
        reason,
        source,
        incoming,
        action: action.to_owned(),
        uncertain: false,
        missing: missing_flag,
    };
    if action == HIDE_ACTION {
        hits.remove(&key);
        hidden.push(hit);
    } else {
        hits.insert(key, hit);
    }
    Ok(())
}

fn action_rank(action: &str) -> u8 {
    if matches!(action, MANUAL_ACTION | CONFIRM_ACTION) {
        0
    } else {
        1
    }
}

/// 稳定排序：缺失、待核实后置；同卷优先；可见项 `manual`/`confirm` 优先；再按路径/名称/卷/身份。
fn sort_hits(hits: &mut [RelationHit], center: &RelationNode, manual_priority: bool) {
    hits.sort_by(|a, b| {
        let a_cross = !ci_eq(&a.node.volume, &center.volume);
        let b_cross = !ci_eq(&b.node.volume, &center.volume);
        a.missing
            .cmp(&b.missing)
            .then_with(|| a.uncertain.cmp(&b.uncertain))
            .then_with(|| a_cross.cmp(&b_cross))
            .then_with(|| {
                if manual_priority {
                    action_rank(&a.action).cmp(&action_rank(&b.action))
                } else {
                    Ordering::Equal
                }
            })
            .then_with(|| ci_cmp(&a.node.path, &b.node.path))
            .then_with(|| ci_cmp(&a.node.name, &b.node.name))
            .then_with(|| ci_cmp(&a.node.volume, &b.node.volume))
            .then_with(|| ci_cmp(&a.node.key, &b.node.key))
    });
}

fn build_graph(
    conn: &Connection,
    snapshot: &Snapshot,
    prepared: &Prepared,
    scan: &ScanResult,
    limited: bool,
) -> Result<RelationGraph> {
    let center = &prepared.center;
    let online = indexed_volumes(conn, snapshot, Some(&center.volume))?;
    let mut hits: HashMap<String, RelationHit> = HashMap::new();
    apply_program_links(&mut hits, center, &prepared.apps);
    let mut cache: HashMap<String, Option<RelationNode>> = HashMap::new();
    let mut missing: u32 = 0;
    let mut unmatched: Vec<String> = Vec::new();

    for evidence in &scan.forward {
        let hint = &evidence.hint;
        let ref_type = normalized_label(&hint.reference_type, "引用");
        let raw = hint.path.trim();
        if raw.is_empty() {
            missing = missing.saturating_add(1);
            push_unmatched(&mut unmatched, format!("{ref_type}：未提供本机路径"));
            continue;
        }
        let norm = paths::normalize(raw);
        if norm.is_empty() || !paths::is_drive_path(&norm) {
            missing = missing.saturating_add(1);
            push_unmatched(&mut unmatched, format!("{ref_type}：本机路径无效"));
            continue;
        }
        let Some(node) = lookup_cached(conn, &online, &mut cache, raw)? else {
            missing = missing.saturating_add(1);
            let name = paths::file_name(&norm);
            let message = if name.is_empty() {
                format!("{ref_type}：目标未在当前索引中找到")
            } else {
                format!("{ref_type}：目标未在当前索引中找到（{name}）")
            };
            push_unmatched(&mut unmatched, message);
            continue;
        };
        if same_node(&node, center)
            || paths::same(&node.path, &center.path)
            || paths::same(&node.path, &evidence.source)
        {
            continue;
        }
        let field = normalized_label(&hint.field, "引用记录");
        let hit = RelationHit {
            node,
            relation_type: ref_type.to_owned(),
            reason: format!("{field} 记录了此引用"),
            source: evidence.source.clone(),
            incoming: false,
            action: AUTO_ACTION.to_owned(),
            uncertain: false,
            missing: false,
        };
        insert_auto_hit(&mut hits, center, hit);
    }

    for evidence in &scan.reverse {
        let Some(node) = lookup_cached(conn, &online, &mut cache, &evidence.doc_path)? else {
            continue;
        };
        if same_node(&node, center) || paths::same(&node.path, &center.path) {
            continue;
        }
        let hint = &evidence.hint;
        let ref_type = normalized_label(&hint.reference_type, "引用");
        let field = normalized_label(&hint.field, "引用记录");
        let reason = if center.folder {
            format!("{field} 引用了中心中的文件")
        } else {
            format!("{field} 引用了此文件")
        };
        let hit = RelationHit {
            node: node.clone(),
            relation_type: ref_type.to_owned(),
            reason,
            source: node.path.clone(),
            incoming: true,
            action: AUTO_ACTION.to_owned(),
            uncertain: false,
            missing: false,
        };
        insert_auto_hit(&mut hits, center, hit);
    }

    let rules = if link_table_exists(conn)? {
        load_link_docs(conn, center)?
    } else {
        Vec::new()
    };
    let mut hidden_hits: Vec<RelationHit> = Vec::new();
    for rule in &rules {
        apply_rule(conn, snapshot, center, rule, &mut hits, &mut hidden_hits)?;
    }

    let mut items: Vec<RelationHit> = hits.into_values().collect();
    sort_hits(&mut items, center, true);
    sort_hits(&mut hidden_hits, center, false);
    Ok(RelationGraph {
        center: center.clone(),
        items,
        hidden: hidden_hits,
        sources: scan.sources,
        skipped: scan.skipped,
        limited,
        missing,
        unmatched,
    })
}

// ---------------------------------------------------------------------------
// 公共 API
// ---------------------------------------------------------------------------

/// 读取中心的一层关联图。
///
/// 中心必须能在当前在线卷索引中按 `(volume, key)` 核对到，且重建路径与 `path` 不区分大小写一致，
/// 否则返回中文 `InvalidData`。快照读取、索引查询与文件解析均只读；不写库、不写日志、不联网。
pub fn get_relations(
    store: &ReadStore,
    volume: &str,
    key: &str,
    path: &str,
) -> Result<RelationGraph> {
    let snapshot = store.read_snapshot()?;
    let prepared = store.with_conn(|conn| prepare(conn, &snapshot, volume, key, path))?;
    let scan = scan_documents(&prepared);
    let limited = prepared.limited || scan.limited;
    store.with_conn(|conn| build_graph(conn, &snapshot, &prepared, &scan, limited))
}

fn changed_error() -> SpacelumeError {
    SpacelumeError::InvalidData("关联对象已变化，请刷新后重试。".to_owned())
}

fn validate_ref(reference: &RelationRef) -> Result<()> {
    if reference.volume.trim().is_empty()
        || reference.key.trim().is_empty()
        || !paths::is_drive_path(&reference.path)
    {
        return Err(SpacelumeError::InvalidData(
            "请选择两个不同且身份明确的对象。".to_owned(),
        ));
    }
    Ok(())
}

fn same_ref(a: &RelationRef, b: &RelationRef) -> bool {
    identity_eq(&a.volume, &a.key, &b.volume, &b.key) || paths::same(&a.path, &b.path)
}

fn pair_ids(center: &RelationRef, other: &RelationRef) -> (String, String) {
    let first = identity_of(&center.volume, &center.key);
    let second = identity_of(&other.volume, &other.key);
    if first <= second {
        (first, second)
    } else {
        (second, first)
    }
}

/// 按 `(volume, key, folder)` 核对引用对象：卷在线、代次有效、有 head，且重建路径与 `path` 一致。
fn resolve_ref(
    conn: &Connection,
    snapshot: &Snapshot,
    reference: &RelationRef,
) -> Result<Option<RelationNode>> {
    let Some(disk) = snapshot.drive(&reference.volume) else {
        return Ok(None);
    };
    if !disk.online || disk.generation <= 0 || disk.index_error.is_some() {
        return Ok(None);
    }
    let generation = index_sql::head(conn, &disk.id)?;
    if generation == 0 {
        return Ok(None);
    }
    let records = select_by_key(conn, generation, &reference.key, Some(reference.folder))?;
    let Some(record) = records
        .iter()
        .find(|record| paths::same(&record.path, &reference.path))
    else {
        return Ok(None);
    };
    Ok(Some(node_from_record(&disk.id, true, record)))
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

/// 写入或删除人工关联规则（只写自有数据库 `link_choices` 表）。
///
/// - `action`：`manual`（依据必须非空）、`confirm`（依据可空，空时用「已核实关联。」）、
///   `hide`（依据可空，空时用「已由你排除。」）、`reset`（按排序后的 `(volume|key)` 删除规则）；
/// - 依据经 [`Info::clean`] 清洗（去除控制字符与双向覆盖符、去首尾空白）并截断到 180 个字符；
/// - 非 `reset` 必须在当前在线索引核对 `center` 与 `other`（卷、身份键、目录位、路径），否则返回
///   「关联对象已变化，请刷新后重试。」；
/// - 同一对对象（排序后的 `volume|key`）写入一行，重复写入覆盖旧规则；`reset` 不核对索引、
///   记录不存在也返回成功；写入在 `BEGIN IMMEDIATE` 事务内完成，失败回滚。
pub fn set_relation_link(
    store: &Store,
    center: &RelationRef,
    other: &RelationRef,
    action: &str,
    reason: &str,
) -> Result<()> {
    let act = action.trim();
    if !matches!(
        act,
        MANUAL_ACTION | CONFIRM_ACTION | HIDE_ACTION | RESET_ACTION
    ) {
        return Err(SpacelumeError::InvalidData("不支持的关联操作。".to_owned()));
    }
    validate_ref(center)?;
    validate_ref(other)?;
    if same_ref(center, other) {
        return Err(SpacelumeError::InvalidData(
            "请选择两个不同的对象。".to_owned(),
        ));
    }
    let cleaned_reason = Info::clean(reason, MAX_LINK_REASON_CHARS);
    let stored_reason = match act {
        MANUAL_ACTION => {
            if cleaned_reason.is_empty() {
                return Err(SpacelumeError::InvalidData("请填写关联依据。".to_owned()));
            }
            Some(cleaned_reason)
        }
        CONFIRM_ACTION => Some(if cleaned_reason.is_empty() {
            DEFAULT_CONFIRM_SET_REASON.to_owned()
        } else {
            cleaned_reason
        }),
        HIDE_ACTION => Some(if cleaned_reason.is_empty() {
            DEFAULT_HIDE_REASON.to_owned()
        } else {
            cleaned_reason
        }),
        _ => None,
    };
    let (a, b) = pair_ids(center, other);
    if act == RESET_ACTION {
        store.begin_immediate()?;
        let result = store.with_conn(|conn| {
            conn.execute(
                "DELETE FROM link_choices WHERE a=?1 AND b=?2",
                params![a, b],
            )?;
            Ok(())
        });
        return finish_write(store, result);
    }
    let Some(stored_reason) = stored_reason else {
        return Err(SpacelumeError::InvalidData("不支持的关联操作。".to_owned()));
    };
    store.begin_immediate()?;
    let result = (|| -> Result<()> {
        let snapshot = store.read_snapshot()?;
        let doc_json = store.with_conn(|conn| {
            let center_node = resolve_ref(conn, &snapshot, center)?.ok_or_else(changed_error)?;
            let other_node = resolve_ref(conn, &snapshot, other)?.ok_or_else(changed_error)?;
            let doc = LinkDoc {
                from: SavedRelationNode {
                    volume: center.volume.clone(),
                    key: center.key.clone(),
                    path: center_node.path.clone(),
                    folder: center_node.folder,
                    kind: center_node.kind.clone(),
                },
                to: SavedRelationNode {
                    volume: other.volume.clone(),
                    key: other.key.clone(),
                    path: other_node.path.clone(),
                    folder: other_node.folder,
                    kind: other_node.kind.clone(),
                },
                action: act.to_owned(),
                reason: stored_reason.clone(),
                at: now_ticks(),
            };
            Info::json(&doc)
        })?;
        store.with_conn(|conn| {
            conn.execute(
                "INSERT OR REPLACE INTO link_choices(a,b,doc) VALUES(?1,?2,?3)",
                params![a, b, doc_json],
            )?;
            Ok(())
        })
    })();
    finish_write(store, result)
}

mod cache;

#[cfg(test)]
mod tests;
