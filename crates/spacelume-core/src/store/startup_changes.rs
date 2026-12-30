//! 日志不可读时的启动抽查（`Store::spot_changes`）。
//!
//! 约定：
//! - 永不声明整卷同步，只抽查浅层（`depth<=2`，LIMIT 96）与目录游标页（384 条/页，多读 1 条判满页）；
//! - 预算 850 ms / 结果上限 12 个目录；目录身份（`k`）变化 → 记其父目录（根变化则要求手动核对），
//!   变更时间（`changed`）变化 → 记目录自身；
//! - 游标（`meta` 键 `auditCursor.<卷Id>` 与 `auditCursor.<卷Id>.resume` 偏好开关）记录检查进度，
//!   上次优先项耗尽预算时优先检查游标位置（`resume` 开关切换）；
//! - 抽查结果写入 `dirty`（`mark_dirty`，`seq=now`）。
//! - 在 `Store` 连接上做只读查询后调用 `mark_dirty`；`elapsedMs` 回调（测试计时注入）为
//!   `Option<&dyn Fn() -> i64>`。

use std::collections::HashSet;
use std::time::Instant;

use rusqlite::Connection;

use crate::error::{Result, SpacelumeError};
use crate::model::ci::CiSet;
use crate::model::models::Volume;
use crate::model::paths;
use crate::win::ntfs::{self, FileFact, now_ticks};
use crate::win::{CancelToken, is_cancelled_error};

use super::db::{Store, invalid_data};
use super::index_queries::active_generation;

type SpotRow = (i64, String, String, i64);

fn sql_rows(conn: &Connection, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Result<Vec<SpotRow>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params, |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn is_missing(path: &str) -> bool {
    matches!(
        ntfs::file_attributes(path),
        Err(SpacelumeError::Win32 { code, .. }) if code == 2 || code == 3
    )
}

/// 一次抽查的只读上下文（卷、数据目录、取消令牌、耗时读数）。
struct SpotContext<'a> {
    disk: &'a Volume,
    data_dir: &'a str,
    token: &'a CancelToken,
    elapsed: &'a dyn Fn() -> i64,
}

/// 抽查的累积状态（命中路径、去重集合、已查行号）。
struct SpotState {
    result: Vec<String>,
    seen: CiSet,
    checked_ids: HashSet<i64>,
}

impl SpotState {
    fn new() -> Self {
        Self {
            result: Vec::new(),
            seen: CiSet::new(),
            checked_ids: HashSet::new(),
        }
    }

    fn add(&mut self, path: String) {
        if self.seen.insert(&path) {
            self.result.push(path);
        }
    }

    /// 核对单行对应的真实目录；可恢复错误保留既有读数（返回 `Ok(())`），取消/根目录异常向上传播。
    fn evaluate(
        &mut self,
        id: i64,
        path: &str,
        key: &str,
        changed: i64,
        ctx: &SpotContext<'_>,
    ) -> Result<()> {
        if ntfs::safe_parents(path, true).is_err() {
            if !paths::same(path, &ctx.disk.index_root)
                && is_missing(path)
                && let Some(parent) = paths::directory_name(path)
            {
                self.add(parent.to_owned());
            }
            return Ok(());
        }
        let handle = ntfs::open(path)?;
        let now: FileFact = ntfs::fact_handle(&handle, path)?;
        if !now.folder() || !ntfs::same(&ntfs::final_name(&handle)?, path) {
            return Ok(());
        }
        if now.tag_key() != key {
            if id == 1 {
                return Err(invalid_data("原索引根的身份变化，需要手动核对。"));
            }
            if let Some(parent) = paths::directory_name(path) {
                self.add(parent.to_owned());
            }
        } else if now.changed != changed {
            self.add(path.to_owned());
        }
        Ok(())
    }

    /// 核对一行：已查过或不可核对返回 `true`；
    /// 预算/结果数用尽返回 `false`（停止本轮）；否则核对并把变化记入自身。
    fn check(&mut self, row: &SpotRow, ctx: &SpotContext<'_>) -> Result<bool> {
        ctx.token.check()?;
        let (id, path, key, changed) = (row.0, row.1.as_str(), row.2.as_str(), row.3);
        if self.checked_ids.contains(&id) {
            return Ok(true);
        }
        if (ctx.elapsed)() >= 850 || self.result.len() >= 12 {
            return Ok(false);
        }
        self.checked_ids.insert(id);
        if !paths::inside(path, &ctx.disk.index_root) || paths::inside(path, ctx.data_dir) {
            return Ok(true);
        }
        match self.evaluate(id, path, key, changed, ctx) {
            Ok(()) => Ok(true),
            Err(err) if is_cancelled_error(&err) || id == 1 => Err(err),
            // 可恢复错误（根目录除外）保留受限位置的既有读数。
            Err(_) => Ok(true),
        }
    }
}

impl Store {
    /// 日志不可读时抽查卷内目录变化，返回需要标脏的路径列表。
    pub fn spot_changes(
        &self,
        disk: &Volume,
        token: &CancelToken,
        elapsed_ms: Option<&dyn Fn() -> i64>,
    ) -> Result<Vec<String>> {
        let volume_ok = self.exists()
            && disk.supported()
            && disk.generation > 0
            && disk.index_error.is_none()
            && paths::same(&paths::root_of(&disk.index_root), &disk.root)
            && ntfs::safe_parents(&disk.index_root, true).is_ok()
            && ntfs::volume_at(&disk.index_root)
                .map(|v| v.id == disk.id)
                .unwrap_or(false);
        if !volume_ok {
            return Ok(Vec::new());
        }
        let data_dir = self
            .directory_path()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let g = self.with_conn(|conn| active_generation(conn, disk))?;
        let prefix = format!("auditCursor.{}", disk.id);
        let start = self.number(&prefix, 0)?.max(0);
        const PAGE_SIZE: usize = 384;
        let priority: Vec<SpotRow> = self.with_conn(|conn| {
            sql_rows(
                conn,
                "SELECT n,dir,k,changed FROM entry INDEXED BY by_level WHERE g=?1 AND folder=1 AND depth<=2
AND skip IS NULL AND k<>'' AND changed>0 ORDER BY depth,n LIMIT 96",
                &[&g],
            )
        })?;
        // 多读一个目录辨认正好满页的末页，不将前两组的条数加入 OFFSET。
        let page: Vec<SpotRow> = self.with_conn(|conn| {
            sql_rows(
                conn,
                "SELECT n,dir,k,changed FROM entry INDEXED BY by_level WHERE g=?1 AND folder=1 AND skip IS NULL
AND k<>'' AND changed>0 ORDER BY depth,n LIMIT ?2 OFFSET ?3",
                &[&g, &(PAGE_SIZE as i64 + 1), &start],
            )
        })?;
        let mut state = SpotState::new();
        let watch = Instant::now();
        let elapsed = || {
            elapsed_ms
                .map(|f| f())
                .unwrap_or_else(|| i64::try_from(watch.elapsed().as_millis()).unwrap_or(i64::MAX))
        };
        let ctx = SpotContext {
            disk,
            data_dir: &data_dir,
            token,
            elapsed: &elapsed,
        };
        // 上次优先项耗尽了预算时，先查游标位置，避免同一批深层目录长期得不到检查。
        let mut consumed: usize = 0;
        let resume = format!("{prefix}.resume");
        let page_first = self.flag(&resume, false)?;
        if !page.is_empty() && page_first && state.check(&page[0], &ctx)? {
            consumed += 1;
        }
        for row in &priority {
            if !state.check(row, &ctx)? {
                break;
            }
        }
        while consumed < page.len() && consumed < PAGE_SIZE && state.check(&page[consumed], &ctx)? {
            consumed += 1;
        }
        token.check()?;
        if !state.result.is_empty() {
            self.mark_dirty(&disk.id, &state.result, now_ticks())?;
        }
        token.check()?;
        let next = if consumed == page.len() {
            0
        } else {
            start + i64::try_from(consumed).unwrap_or(0)
        };
        self.set(&prefix, &next.to_string())?;
        let stalled = consumed == 0 && !page.is_empty();
        if page_first != stalled {
            self.toggle(&resume, stalled)?;
        }
        Ok(state.result)
    }
}
