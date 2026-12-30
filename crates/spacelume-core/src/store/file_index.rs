//! 单卷索引发布（`update`）、发布副本/索引恢复（`restore_publication`/`restore`）、输入指纹
//! （`input_stamp`）与写者互斥。
//!
//! 发布流程（`docs/architecture.md` §5）：只有 [`Store`] 一个连接；
//! `scan` 新代（不可见）→ 写 `entry` → 分类（`assign`）→ 记账（`account`）→ 同事务写
//! `scan.checked/stamp/rev/doc`、`head`、`dirty`、`publication` → 提交 → 保存主快照。
//!
//! 约定：
//! - 建索引与清理操作直接在本连接上执行；新库创建时已有全部索引，不延迟到首次全量扫描后建索引
//!   （少一次全量排序）。
//! - 不在扫描中途提交：新代在 `head` 发布前不可见，单事务失败整体回滚
//!   （代价：大扫描事务更长、WAL 更大；后续性能调优时可再评估）。
//! - `restore` 的账目守恒校验以 [`super::accounting::verify_volume_ledger`] 内联；图标匹配与
//!   历史趋势不执行。
//! - 单库同时保存偏好与快照，损坏时不能自动新建副本而不丢元数据；打开时拒绝并提示备份
//!   （见 [`Store::open`]），不做自动损坏重建。
//! - `ChangeFeed::capture()` 的版本号以 `Vec<(String, i64)>` 保存并交 `ChangeFeed::confirm`。
//! - `UpdateRequest` 承载全部可选参数；目录读取器由调用方以 [`TreeSource`] 注入
//!   （本文件不依赖 `scan/`）。
//! - 写者互斥通过 [`Store::lock_writer`]（可取消的进程内租约）。
//! - `Cursor` 取值：`full && test_root == None` 时调用 `ChangeJournal::current`
//!   （失败/不可读时回退 `(0,0)`），否则沿用快照游标或 `replayed`
//!   （要求同日志 ID 且 `Next >= Cursor`）。

use std::time::Instant;

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{Result, SpacelumeError};
use crate::model::app_purpose::AppPurpose;
use crate::model::ci::{CiMap, CiSet, ci_eq};
use crate::model::models::{Info, Preference, ProgressInfo, Snapshot, Volume};
use crate::model::paths;
use crate::win::ntfs;
use crate::win::{CancelToken, ChangeFeed, JournalCursor, PackageCatalog};

use super::accounting::account;
use super::db::{Store, invalid_data, io_other, recoverable};
use super::index_reconciler::TreeSource;
use super::index_sql::{drop_old, head as sql_head, mark_dirty as sql_mark_dirty};
use super::index_writes::EntryRow;

mod events;
mod generation;
mod plan;
mod publish;
mod restore;
mod write_phase;

use events::ScanEvents;
use generation::start_generation;
use plan::{prepare_update_plan, reuse_published_totals};
use publish::{cleanup_update_temp, finalize_update_result, publish_update};
use restore::{ahead_of, restore_publication, store_back};
use write_phase::{
    apply_volume_changes, prepare_write_phase, refresh_target_volume, refresh_volume_facts,
    run_assign_phase, settle_target_ledger,
};

/// 索引已提交但主库快照未同步时的恢复警告文案。
pub const RECOVERY_WARNING: &str =
    "索引已提交，主库快照未同步。已保留恢复副本，请检查可用空间后刷新。";

/// 本机索引所在盘至少剩 64 MiB。
pub fn check_storage(directory: &str) -> Result<()> {
    let volume = ntfs::volume_at(directory)?;
    require_space(volume.available)
}

/// 校验可用空间下限（64 MiB）。
pub fn require_space(available: i64) -> Result<()> {
    if available < 64 * 1024 * 1024 {
        return Err(io_other(
            "本机索引所在盘剩余空间不足 64 MiB，暂停更新并保留上次已发布结果。",
        ));
    }
    Ok(())
}

fn cs_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

/// 卷输入指纹（分类器版本 + 人工规则修订 + 本卷相关应用/位置与全部应用已知信息的稳定摘要）。
pub fn input_stamp(
    source: &Snapshot,
    id: &str,
    prefs: &CiMap<Preference>,
    revision: i64,
) -> String {
    let mut evidence: Vec<String> = Vec::new();
    let mut known: Vec<String> = Vec::with_capacity(source.apps.len());
    for a in &source.apps {
        let purpose = AppPurpose::resolve(a, prefs.get(&a.id)).name;
        known.push(format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}",
            a.id,
            a.name,
            a.exe,
            a.publisher,
            a.package_family,
            a.version,
            cs_bool(a.offline),
            cs_bool(a.only_manual),
            purpose
        ));
        for r in &a.roots {
            if r.vol_id == id && !r.from_index && !r.historical && !r.requires_review {
                evidence.push(format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    a.id, a.name, r.path, r.role, r.confirmed_identity, a.steam_id, purpose
                ));
            }
        }
    }
    evidence.sort_by(|a, b| crate::model::ci::ci_cmp(a, b));
    known.sort_by(|a, b| crate::model::ci::ci_cmp(a, b));
    let payload = format!("{}\n{}", evidence.join("\n"), known.join("\n"));
    format!(
        "{}-{}-{}",
        crate::classify::CLASSIFIER_EDITION,
        revision,
        Info::id(&payload)
    )
}

/// `Store::update` 的请求参数集合。
pub struct UpdateRequest<'a> {
    /// 目标卷 Id（`Volume.Id`，大小写不敏感匹配）。
    pub volume: &'a str,
    /// 应用级偏好（分类器输入）。
    pub preferences: &'a CiMap<Preference>,
    /// 取消令牌。
    pub token: &'a CancelToken,
    /// 进度回调（~220ms 节流由本函数与 `Assign` 负责）。
    pub progress: Option<&'a dyn Fn(ProgressInfo)>,
    /// 是否强制全量重扫。
    pub full: bool,
    /// 外部提供的待核对路径。
    pub changed: &'a [String],
    /// 测试/合成根目录覆盖。
    pub test_root: Option<&'a str>,
    /// 只更新归属（不枚举文件、不改写快照游标/水位）。
    pub metadata_only: bool,
    /// 快照与索引不同步时是否允许自动转全量。
    pub allow_rebuild: bool,
    /// 本次读取到的已注册 WinRT 包（`PackageCatalog`）。
    pub registered: Option<&'a PackageCatalog>,
    /// 分类区域（`ClassificationAreas`）。
    pub areas: Option<&'a crate::classify::ClassificationAreas>,
    /// 变更监听器（全量扫描期间的 dirty 捕获与提交确认）。
    pub feed: Option<&'a ChangeFeed>,
    /// USN 重放得到的新游标（`ChangeJournal::replay` 的 `Some(cursor)`）。
    pub replayed: Option<JournalCursor>,
}

impl<'a> UpdateRequest<'a> {
    /// 最小必填参数（其余取默认值：`full=false`、无进度/外部变更/监听等）。
    pub fn new(
        volume: &'a str,
        preferences: &'a CiMap<Preference>,
        token: &'a CancelToken,
    ) -> Self {
        Self {
            volume,
            preferences,
            token,
            progress: None,
            full: false,
            changed: &[],
            test_root: None,
            metadata_only: false,
            allow_rebuild: true,
            registered: None,
            areas: None,
            feed: None,
            replayed: None,
        }
    }
}

/// 指定卷/代的修订号；`generation == disk.generation` 时还要求本轮完整扫描起始时间一致。
pub fn scan_revision(conn: &Connection, disk: &Volume, generation: i64) -> Result<i64> {
    let full = if generation == disk.generation {
        disk.last_full
    } else {
        0
    };
    let rev: Option<i64> = conn
        .query_row(
            "SELECT coalesce((SELECT rev FROM scan WHERE g=?1 AND vol=?2 AND (?3=0 OR full=?3)),-1)",
            params![generation, disk.id, full],
            |r| r.get(0),
        )
        .optional()?;
    Ok(rev.unwrap_or(-1))
}

impl Store {
    /// 卷当前已发布代的 head。
    pub fn head(&self, volume: &str) -> Result<i64> {
        self.with_conn(|conn| sql_head(conn, volume))
    }

    /// 标记待核对目录：路径规范化 + 仅盘符路径 + CI 去重。
    pub fn mark_dirty(&self, volume: &str, paths: &[String], seq: i64) -> Result<()> {
        self.with_conn(|conn| sql_mark_dirty(conn, volume, paths, seq))
    }

    /// 待核对目录。
    pub fn pending_dirty(&self, volume: &str) -> Result<Vec<String>> {
        self.with_conn(|conn| super::index_sql::pending(conn, volume))
    }

    /// 跳过原因 TOP24。
    pub fn issues(&self, generation: i64) -> Result<Vec<String>> {
        self.with_conn(|conn| super::index_sql::issues(conn, generation))
    }

    /// 清理不在 head 的非当前代索引。
    pub fn drop_old(&self, volume: &str, token: &CancelToken) -> Result<()> {
        self.with_conn(|conn| drop_old(conn, volume, token))
    }

    /// 清理所有不在 `head` 的过期索引代（发布新代后旧 head、失败/被取消的不可见代遗留）。
    ///
    /// 需要写者互斥：删除分批事务必须与其它写事务串行；调用方用取消令牌中断时，
    /// 已删除的批次保留，剩余部分由下次清理继续。
    pub fn drop_obsolete_generations(&self, token: &CancelToken) -> Result<()> {
        let _lease = self.lock_writer(token)?;
        let volumes: Vec<String> = self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT vol FROM scan WHERE g NOT IN (SELECT g FROM head) ORDER BY vol",
            )?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            Ok(out)
        })?;
        for volume in volumes {
            token.check()?;
            self.with_conn(|conn| drop_old(conn, &volume, token))?;
        }
        Ok(())
    }

    /// 清理快照已不再包含的无主卷在索引库里的全部残留：
    /// `head` / `dirty` / `review_log` + 该卷所有代的 `entry`/`roll`/`package_root`/`decision`/`scan`。
    /// `keep` 是当前快照里的卷 Id 集合（大小写不敏感）；同盘符交替插拔的其它盘虽然离线
    /// （`online=false`）仍留在快照里，其缓存行与游标保留不动，重插后可复用增量。
    /// 分批删除遵循 [`drop_old`] 的取消语义：清理中途被取消时下次扫描会再次发现并清理。
    pub fn retain_volumes(&self, keep: &CiSet, token: &CancelToken) -> Result<()> {
        token.check()?;
        let stale: Vec<String> = self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT vol FROM scan UNION SELECT vol FROM head UNION SELECT vol FROM dirty \
                 UNION SELECT vol FROM review_log",
            )?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            let mut out: Vec<String> = Vec::new();
            for row in rows {
                let volume = row?;
                if !keep.contains(&volume) && !out.iter().any(|seen| ci_eq(seen, &volume)) {
                    out.push(volume);
                }
            }
            Ok(out)
        })?;
        for volume in stale {
            self.forget_volume(&volume, token)?;
        }
        Ok(())
    }

    /// 彻底移除单卷的索引记录（仅供 [`retain_volumes`] 使用；该卷已不在快照中，不触碰用户文件）。
    fn forget_volume(&self, volume: &str, token: &CancelToken) -> Result<()> {
        token.check()?;
        self.with_conn(|conn| {
            conn.execute("DELETE FROM head WHERE vol=?1", params![volume])?;
            conn.execute("DELETE FROM dirty WHERE vol=?1", params![volume])?;
            conn.execute("DELETE FROM review_log WHERE vol=?1", params![volume])?;
            Ok(())
        })?;
        // head 已移除 → drop_old 会把该卷所有代（含原 head 代）按批删除。
        self.with_conn(|conn| drop_old(conn, volume, token))
    }

    /// `TreeSource::populate` 的批量写入辅助：一个短事务插入一批 `entry`。任一行失败整批回滚。
    pub fn insert_entry_batch(&self, generation: i64, rows: &[EntryRow]) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        self.with_conn(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            let body = super::index_writes::insert_entries(conn, generation, rows);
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
        })
    }

    /// 启动时按单库索引校正快照（补 `publication` 恢复副本、逐卷核对 head/修订，必要时按索引
    /// 重算该卷并重建应用根）；任何不可恢复的读取失败降级为「索引不可读，保留上次快照」并加警告。
    ///
    /// 失败时用 `tracing::warn!` 记录错误码/消息（不写完整路径）后降级为保留上次快照。
    pub fn restore(&self, data: &mut Snapshot) {
        if let Err(err) = self.restore_inner(data) {
            tracing::warn!(error = %err, "索引恢复失败，保留上次快照");
            for v in data.volumes.iter_mut().filter(|v| v.generation != 0) {
                v.index_error = Some("索引不可读，保留上次快照".to_owned());
            }
            data.warnings
                .push("文件索引不可用，可在设置中重建。偏好与操作记录不受影响。".to_owned());
        }
    }

    fn restore_inner(&self, data: &mut Snapshot) -> Result<()> {
        if !self.exists() {
            for v in data.volumes.iter_mut().filter(|x| x.generation != 0) {
                v.index_error = Some("缺少索引，需重新核对".to_owned());
            }
            return Ok(());
        }
        self.with_conn(|conn| {
            restore_publication(conn, data)?;
            let mut recovering: Option<Snapshot> = None;
            let count = data.volumes.len();
            for i in 0..count {
                let mut v = match &recovering {
                    Some(rec) => rec.volumes[i].clone(),
                    None => data.volumes[i].clone(),
                };
                let g = sql_head(conn, &v.id)?;
                if g == 0 {
                    if v.generation != 0 {
                        v.index_error = Some("缺少索引，需重新核对".to_owned());
                    } else {
                        let unchecked: i64 = conn.query_row(
                            "SELECT count(*) FROM scan WHERE vol=?1 AND checked=0",
                            params![v.id],
                            |r| r.get(0),
                        )?;
                        if unchecked > 0 {
                            v.index_error = Some("上次索引未完成，请按 F5 补齐".to_owned());
                            v.needs_check = true;
                        }
                    }
                    store_back(&mut recovering, data, i, v);
                    continue;
                }
                let rev = scan_revision(conn, &v, g)?;
                if rev < 0 || ahead_of(&v, g, rev) {
                    v.needs_check = true;
                    v.index_error = Some(
                        if rev < 0 {
                            "扫描批次不符，请重新核对"
                        } else {
                            "索引早于上次快照，请重新核对"
                        }
                        .to_owned(),
                    );
                    store_back(&mut recovering, data, i, v);
                    continue;
                }
                if g != v.generation || rev != v.revision {
                    let doc: Option<String> = conn
                        .query_row("SELECT doc FROM scan WHERE g=?1", params![g], |r| r.get(0))
                        .optional()?;
                    let saved: Volume = match doc {
                        Some(text) => Info::read::<Volume>(&text)?,
                        None => return Err(SpacelumeError::InvalidData(String::new())),
                    };
                    if !super::snapshot_json::valid_volume(&saved)
                        || saved.id != v.id
                        || saved.generation != g
                        || saved.revision != rev
                        || scan_revision(conn, &saved, g)? != rev
                    {
                        return Err(SpacelumeError::InvalidData(String::new()));
                    }
                    if recovering.is_none() {
                        recovering = Some(data.copy());
                    }
                    let rec = recovering.as_mut().ok_or_else(|| invalid_data(""))?;
                    {
                        let v = &mut rec.volumes[i];
                        v.index_error = None;
                        v.generation = g;
                        v.revision = rev;
                        v.whole = true;
                        v.sweep_time = saved.sweep_time;
                        v.journal = saved.journal;
                        v.cursor = saved.cursor;
                        v.packages = saved.packages.as_ref().map(|p| p.copy());
                        v.changes = saved.changes.as_ref().map(|c| c.copy());
                        v.footprint = saved.footprint.as_ref().map(|f| f.copy());
                        v.last_measured_used = saved.last_measured_used;
                        v.last_measured_reserve = saved.last_measured_reserve;
                        v.deferred_folders = saved.deferred_folders;
                        v.last_full = saved.last_full;
                        v.index_root = saved.index_root.clone();
                        v.rules_version = saved.rules_version.clone();
                        v.scan_workers = saved.scan_workers;
                        v.last_scope_count = saved.last_scope_count;
                        v.last_incremental = saved.last_incremental;
                    }
                    account(conn, g, rec, i, false)?;
                    v = rec.volumes[i].clone();
                }
                v.needs_check = true;
                v.check_note = "需要补充核对".to_owned();
                v.change_count = conn.query_row(
                    "SELECT count(*) FROM dirty WHERE vol=?1",
                    params![v.id],
                    |r| r.get::<_, i64>(0),
                )? as i32;
                if !paths::same(&paths::root_of(&v.index_root), &v.root) && v.online {
                    v.index_error = Some("盘符已变更，请重新核对".to_owned());
                }
                store_back(&mut recovering, data, i, v);
            }
            if let Some(rec) = recovering {
                data.volumes = rec.volumes;
                data.apps = rec.apps;
            }
            Ok(())
        })
    }

    /// 写入/更新单卷索引并发布快照。
    ///
    /// 错误语义：
    /// - 缺少目标卷/无效测试根/索引需重建而调用方不允许 → `Io`；
    /// - 分类/记账不一致 → `InvalidData`（保留上一版，事务回滚）；
    /// - 取消 → `Io(Interrupted)`（`win::is_cancelled_error` 识别）；
    /// - 主库快照保存失败（SQLite/可恢复错误）→ 结果照常返回并在 `warnings` 追加
    ///   [`RECOVERY_WARNING`]（`publication` 表留有与 head 同代同修订的恢复副本）。
    pub fn update(
        &self,
        source: &Snapshot,
        tree: &mut dyn TreeSource,
        req: &UpdateRequest<'_>,
    ) -> Result<Snapshot> {
        let _lease = self.lock_writer(req.token)?;
        if let Some(feed) = req.feed
            && !ci_eq(feed.volume(), req.volume)
        {
            return Err(io_other("监听磁盘与扫描目标不符。"));
        }
        let mut events: Option<ScanEvents<'_>> = if req.feed.is_none() || req.metadata_only {
            None
        } else {
            req.feed.map(|feed| ScanEvents::new(self, feed))
        };
        req.token.check()?;
        let timer = Instant::now();
        let mut result = source.copy();
        let mut plan = prepare_update_plan(self, source, &result, req)?;
        start_generation(self, tree, req, &mut result, &mut plan)?;
        req.token.check()?;
        let during: Option<Vec<String>> = if plan.full {
            match events.as_mut() {
                Some(ev) => Some(ev.capture(plan.now)?),
                None => None,
            }
        } else {
            None
        };
        // 新代全量扫描已完成并提交不可见代；此处开始正式写事务。
        self.begin_immediate()?;
        let mut pending_snapshot: Option<String> = None;
        let body: Result<()> = (|| -> Result<()> {
            let deferred = prepare_write_phase(self, tree, req, &mut result, &plan, &during)?;
            // 文件监视器常在同一次保存后重复通知。仍需枚举并核对身份，只有已发布的同一版账目完全不变才复用。
            let reuse = {
                let target = &result.volumes[plan.target_idx];
                reuse_published_totals(self, target, &plan, req)?
            };
            if !reuse {
                run_assign_phase(self, source, &mut result, &plan, req)?;
            }
            refresh_target_volume(self, tree, req, &mut result, &plan)?;
            settle_target_ledger(self, source, &mut result, &plan, req, tree, reuse)?;
            refresh_volume_facts(self, &mut result, &plan, req, &deferred)?;
            apply_volume_changes(self, source, &mut result, &plan, req)?;
            finalize_update_result(self, source, &mut result, &plan, req, timer)?;
            pending_snapshot = Some(publish_update(self, &mut result, &plan, req, &deferred)?);
            Ok(())
        })();
        match body {
            Ok(()) => {
                // 单库常驻连接：临时触发器/表必须在提交前清掉（见 volume_changes 模块头）。
                if let Err(err) = self.with_conn(|conn| cleanup_update_temp(conn)) {
                    self.rollback();
                    return Err(err);
                }
                if let Err(err) = self.commit() {
                    self.rollback();
                    return Err(err);
                }
            }
            Err(err) => {
                self.rollback();
                if let Err(cleanup) = self.with_conn(|conn| cleanup_update_temp(conn)) {
                    tracing::debug!(error = %cleanup, "失败路径清理更新临时对象失败");
                }
                return Err(err);
            }
        }
        if let Some(ev) = events.as_mut() {
            ev.published();
        }
        if let Some(snapshot) = pending_snapshot {
            match self.save_snapshot_json(&snapshot, req.token) {
                Ok(()) => {}
                Err(err) if crate::win::is_cancelled_error(&err) => return Err(err),
                Err(err) if matches!(err, SpacelumeError::Sqlite(_)) || recoverable(&err) => {
                    tracing::warn!(error = %err, "主库快照保存失败，已保留发布副本");
                    result.warnings.push(RECOVERY_WARNING.to_owned());
                }
                Err(err) => return Err(err),
            }
        }
        Ok(result)
    }
}
