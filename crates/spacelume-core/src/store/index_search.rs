//! 跨盘搜索：应用/分类对象命中 + 文件/目录名子串命中。
//!
//! 约定：
//! - 不做隐私空间过滤，`SearchVisibility` 恒返回空条件。
//! - 索引建表即含 `search_alias` 与 `by_search_size` 覆盖索引，不注册 SQLite 自定义函数；
//!   `name_match` 直接按别名/名称做 `LIKE` 匹配：
//!   `CASE WHEN e.search_alias IS NULL OR e.search_alias='' THEN e.name ELSE e.search_alias END LIKE ?`
//!   （基本名别名恒为空串、`e.name LIKE` 为 ASCII 大小写不敏感；非基本名别名即折叠键）。
//! - [`ReadStore`] 的连接由 `Mutex<Connection>` 保护，单次搜索在其连接锁内完成
//!   （并发搜索串行化，且各自是一致读快照）。
//! - 取消通过 [`CancelToken`] 进行（取消返回 `Io(Interrupted)`）。

use rusqlite::types::Value;
use rusqlite::{Connection, params_from_iter};

use crate::error::Result;
use crate::model::ci::{CiMap, CiSet};
use crate::model::index_pages::{AnalysisPage, AnalysisRow, NavFrame};
use crate::model::models::{Preference, Snapshot, Volume};
use crate::model::paths;
use crate::model::search_order::SearchOrder;
use crate::model::search_text::SearchText;
use crate::win::CancelToken;

use super::db::{ReadStore, invalid_data};
use super::index_queries::active_generation;
use super::index_sql::{group_thousands, has_search_index};
use super::search_visibility::SearchVisibility;

/// 构造名称匹配条件。
///
/// `param` 是 `LIKE` 模式占位符（如 `?4`）；`escape` 为真时加 `ESCAPE '\'`。
pub fn name_match(param: &str, escape: bool) -> String {
    let clause = if escape { " ESCAPE '\\'" } else { "" };
    format!(
        "CASE WHEN e.search_alias IS NULL OR e.search_alias='' THEN e.name LIKE {param}{clause} ELSE e.search_alias LIKE {param}{clause} END"
    )
}

/// 搜索应用/分类对象与文件/目录名：应用/分类命中在前（`SearchOrder::objects`），
/// 文件/目录名子串命中在后，两者合并分页（`Total` / `Items` / `Note` / `CanAccelerate`）。
pub fn search_conn(
    conn: &Connection,
    f: &NavFrame,
    snapshot: &Snapshot,
    prefs: &CiMap<Preference>,
    token: &CancelToken,
) -> Result<AnalysisPage> {
    token.check()?;
    let mut output = AnalysisPage {
        note: "查找应用、游戏、项目、文件夹及文件。每项标注所在磁盘。".to_owned(),
        ..AnalysisPage::default()
    };
    let query = SearchText::key(f.query.trim());
    if query.is_empty() {
        return Ok(output);
    }
    if f.size < 1 || f.page < 0 {
        return Err(invalid_data("搜索分页参数超出范围。"));
    }
    let hits = SearchOrder::objects(f, snapshot, prefs, &query, &|| token.is_cancelled())
        .map_err(|_| crate::win::cancelled_error())?;
    let offset = i64::from(f.page) * i64::from(f.size);
    if offset < hits.len() as i64 {
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        if let Some(rest) = hits.get(start..) {
            output
                .items
                .extend(rest.iter().take(f.size as usize).cloned());
        }
    }
    output.total = i32::try_from(hits.len()).unwrap_or(i32::MAX);
    let mut disks: Vec<&Volume> = Vec::new();
    let mut seen_disks = CiSet::new();
    for v in snapshot
        .volumes
        .iter()
        .filter(|v| v.generation > 0 && v.index_error.is_none())
    {
        if seen_disks.insert(&v.id) {
            disks.push(v);
        }
    }
    token.check()?;
    // 文件名不可能包含 NUL，不能让 SQLite 把查询截成前缀。
    if disks.is_empty() || query.contains('\0') {
        return Ok(output);
    }
    let mut args: Vec<Value> = vec![
        Value::Text(query.clone()),
        Value::Integer(0),
        Value::Integer(0),
    ];
    let pattern_at = args.len() + 1;
    args.push(Value::Text(SearchText::pattern(&query)));
    let escape = query.contains('%') || query.contains('_') || query.contains('\\');
    let matcher = name_match(&format!("?{pattern_at}"), escape);
    let indexed = has_search_index(conn)?;
    let mut pages: Vec<String> = Vec::new();
    let mut counts: Vec<String> = Vec::new();
    for disk in disks {
        token.check()?;
        let g_at = args.len() + 1;
        let g = active_generation(conn, disk)?;
        args.push(Value::Integer(g));
        // 隐私筛选不启用：SearchVisibility 恒返回空串（保留调用点以统一 SQL 拼接）。
        let visible = SearchVisibility::where_clause(conn, disk, &format!("?{g_at}"), &mut args);
        for folder in [false, true] {
            let table = if folder {
                " INDEXED BY by_level"
            } else if indexed {
                " INDEXED BY by_search_size"
            } else {
                ""
            };
            let where_clause = format!(
                " FROM entry e{table} WHERE e.g=?{g_at} AND e.n>1 AND e.skip IS NULL AND e.k<>'' AND e.folder={} AND {matcher}{visible}",
                if folder { 1 } else { 0 }
            );
            let bytes = if folder {
                "(SELECT sum(bytes) FROM roll WHERE g=e.g AND e.n=e.n)"
            } else {
                "e.bytes"
            };
            let title = if f.by_name {
                ",e.name COLLATE NOCASE title"
            } else {
                ""
            };
            pages.push(format!(
                "SELECT e.g g,e.n n,{bytes} amount{title}{where_clause}"
            ));
            counts.push(format!("SELECT count(*) c{where_clause}"));
        }
    }

    // 同一读事务固定 head、修订、可见数和当前页。深页先计数，末尾可反向读取。
    fn count_rows(conn: &Connection, counts: &[String], args: &[Value]) -> Result<i64> {
        let sql = format!("SELECT sum(c) FROM ({})", counts.join(" UNION ALL "));
        let total: Option<i64> =
            conn.query_row(&sql, params_from_iter(args.iter()), |r| r.get(0))?;
        Ok(total.unwrap_or(0))
    }
    let take = f.size - i32::try_from(output.items.len()).unwrap_or(i32::MAX);
    let mut skip = (offset - hits.len() as i64).max(0);
    let mut rows: i64 = if take <= 0 || skip >= 4096 {
        count_rows(conn, &counts, &args)?
    } else {
        -1
    };
    if take > 0 && (rows < 0 || skip < rows) {
        let mut seen: i32 = 0;
        let mut reverse = false;
        let mut take_n = take;
        if rows >= 0 {
            let slice = SearchOrder::slice(rows, skip, take)?;
            reverse = slice.reverse;
            skip = slice.skip;
            take_n = slice.take;
        }
        let limit_value = if rows < 0 {
            i64::from(take) + 1
        } else {
            i64::from(take_n)
        };
        if let Some(slot) = args.get_mut(1) {
            *slot = Value::Integer(limit_value);
        }
        if let Some(slot) = args.get_mut(2) {
            *slot = Value::Integer(skip);
        }
        let forward = if f.by_name {
            "title,g,n"
        } else {
            "amount DESC,g,n"
        };
        let backward = if f.by_name {
            "title DESC,g DESC,n DESC"
        } else {
            "amount,g DESC,n DESC"
        };
        let outer_order = if f.by_name {
            "hit.title COLLATE NOCASE"
        } else {
            "hit.amount DESC"
        };
        let sql = format!(
            "WITH matches AS MATERIALIZED ({union} ORDER BY {direction} LIMIT ?2 OFFSET ?3)
SELECT h.vol,e.name,e.k,e.folder,ifnull(e.dir,p.dir),hit.amount,
 e.logical,d.kind,d.owner,d.role,d.why,d.related,e.bill
 FROM matches hit CROSS JOIN head h ON h.g=hit.g CROSS JOIN entry e ON e.g=hit.g AND e.n=hit.n
 LEFT JOIN entry p ON p.g=e.g AND p.n=e.p LEFT JOIN decision d ON d.t=CASE WHEN e.bill=0 THEN e.tag ELSE e.bill END
 ORDER BY {outer_order},hit.g,hit.n",
            union = pages.join(" UNION ALL "),
            direction = if reverse { backward } else { forward },
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut r = stmt.query(params_from_iter(args.iter()))?;
        while let Some(row) = r.next()? {
            seen += 1;
            if seen > take_n {
                continue;
            }
            let disk_id: String = row.get(0)?;
            let Some(disk) = snapshot.drive(&disk_id) else {
                return Err(invalid_data("搜索结果指向未知磁盘。"));
            };
            let dir = row.get::<_, i64>(3)? != 0;
            let name: String = row.get(1)?;
            let key: String = row.get(2)?;
            let dir_col: Option<String> = row.get(4)?;
            let dir_col = dir_col.unwrap_or_default();
            let path = if dir {
                dir_col
            } else {
                paths::combine(&dir_col, &name)
            };
            let bytes: Option<i64> = row.get(5)?;
            let logical: Option<i64> = row.get(6)?;
            let column = |i: usize| -> Result<String> {
                Ok(row.get::<_, Option<String>>(i)?.unwrap_or_default())
            };
            let category = column(7)?;
            let owner = column(8)?;
            let db_role = column(9)?;
            let why = column(10)?;
            let related = column(11)?;
            let bill: i64 = row.get(12)?;
            let role = format!(
                "{} · {}{}",
                disk.name(),
                if !disk.online { "离线 · " } else { "" },
                if dir {
                    "文件夹".to_owned()
                } else if bill == 0 {
                    "硬链接 · 未重复计入".to_owned()
                } else {
                    db_role
                }
            );
            output.items.push(AnalysisRow {
                volume: disk.id.clone(),
                name,
                directory: dir,
                key,
                path,
                bytes,
                logical,
                category,
                owner,
                role,
                reason: why,
                related,
                ..AnalysisRow::default()
            });
        }
        if rows < 0 && seen <= take_n && (seen != 0 || skip == 0) {
            rows = skip + i64::from(seen);
        }
    }
    if rows < 0 {
        rows = count_rows(conn, &counts, &args)?;
    }
    token.check()?;
    let total = (i64::try_from(hits.len()).unwrap_or(i64::MAX)).saturating_add(rows);
    output.total = i32::try_from(total.min(i64::from(i32::MAX))).unwrap_or(i32::MAX);
    output.note = format!(
        "跨盘搜索 · {} 个应用或分类对象，{} 个文件或目录。搜索结果按路径展示，不参与容量合计。",
        hits.len(),
        group_thousands(rows)
    );
    // search_alias 始终写入，匹配不走回退；仅在缺少 by_search_size 索引时提示可加速。
    output.can_accelerate = !indexed;
    if output.can_accelerate {
        output
            .note
            .push_str("可用“加速搜索”更新旧索引，无需重新扫描磁盘。");
    }
    Ok(output)
}

impl ReadStore {
    /// 搜索的只读入口（无隐私过滤）。
    pub fn search(
        &self,
        frame: &NavFrame,
        snapshot: &Snapshot,
        prefs: &CiMap<Preference>,
        token: &CancelToken,
    ) -> Result<AnalysisPage> {
        self.with_conn(|conn| search_conn(conn, frame, snapshot, prefs, token))
    }
}
