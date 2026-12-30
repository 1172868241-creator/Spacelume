//! 单用户本地数据库（`meta` / `preferences` / `review_log` / 快照）与连接管理。
//!
//! # 单库与连接
//! 全部状态存于单库 `<项目根>\date\spacelume.db`（`docs/architecture.md` §5）。[`Store`]
//! 持有唯一写入连接；[`ReadStore`] 是只读连接（`SQLITE_OPEN_READ_ONLY` + `query_only=ON`），
//! 供查询/MCP 使用。
//!
//! # 不在存储范围内的功能（`docs/scope.md` §4.4）
//! - 搬移与使用历史类表：`filetags`（文件标签及搬移收尾逻辑）、`jobs`/`jobparts`/`counts`/
//!   `cover`/`gaps`、`ai_cache`（合集/成员与后续人工关联表由 `collections`/`relations` 模块使用，
//!   存于同一自有库，不属于文件索引表）；
//! - 备份事务栈（服务 Operations/升级，不在范围内）；
//! - 动效开关属于 UI 设置，真源是 `settings.json`，不存 DB。
//!
//! # 打开与运行约定
//! - 当前库版本为 `user_version = 1`；打开既有库时校验 `user_version == 1`、
//!   `PRAGMA quick_check == "ok"` 与必需表结构，不符则**拒绝打开且不改写文件**（不迁移、不备份）。
//! - 打开前调用 [`crate::win::check_database_path`]：`Ok(true)` 读写打开已有库，`Ok(false)` 读写创建，
//!   `Err` 直接拒绝。父目录不存在时先创建（自家数据目录）。
//! - `busy_timeout=6000`；写入连接启用 `secure_delete=ON`、`journal_mode=WAL`、`synchronous=FULL`、
//!   `wal_autocheckpoint=2048`、`journal_size_limit=16MiB`、`cache_size=-32768`、`temp_store=FILE`。
//! - 连接串行化：本类型内部 `Mutex<Connection>`；`Store` 可廉价克隆（共享同一连接与状态），
//!   所有 SQL 都在锁内执行。
//! - 快照恢复语义见 [`read_snapshot`](Store::read_snapshot)。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::Duration;

use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::error::{Result, SpacelumeError};
use crate::model::ci::{CiMap, CiSet};
use crate::model::models::{FolderAnchor, Preference, Snapshot};
use crate::model::paths;
use crate::model::startup_state::StartupState;
use crate::win::CancelToken;

use super::index_sql;
use super::snapshot_json::{self, decode_snapshot};

/// 默认数据库文件名（位于数据目录 `date\` 内）。
pub const DB_FILE_NAME: &str = "spacelume.db";

/// 数据目录名（位于项目根目录下；本地运行数据，不入库）。
pub const DATA_DIR_NAME: &str = "date";

/// 数据目录覆盖环境变量：非空时直接作为数据目录（特殊部署/调试用，路径建议绝对路径）。
pub const DATA_DIR_ENV: &str = "SPACELUME_DATA_DIR";

/// 当前 schema 版本号（单库从 1 起算）。
pub const SCHEMA_VERSION: i64 = 1;

/// 可恢复/可降级的错误判定。
///
/// 覆盖本模块会吞下并降级的错误类别：`Io`（非取消）、`Win32`、`InvalidData`、
/// `NotFound`。SQLite 错误、`Unsupported` 与取消错误不在此列，必须向上传播。
pub(crate) fn recoverable(err: &SpacelumeError) -> bool {
    match err {
        SpacelumeError::Io(e) => e.kind() != std::io::ErrorKind::Interrupted,
        SpacelumeError::Win32 { .. }
        | SpacelumeError::InvalidData(_)
        | SpacelumeError::NotFound(_) => true,
        _ => false,
    }
}

/// 从 `path`（可执行文件或目录）向上查找工程根：同时存在 `Cargo.toml` 与
/// `crates/spacelume-core/Cargo.toml` 的目录（最多向上 8 层）。
fn project_root_for(path: &Path) -> Option<PathBuf> {
    path.ancestors().take(8).find_map(|dir| {
        (dir.join("Cargo.toml").is_file()
            && dir
                .join("crates")
                .join("spacelume-core")
                .join("Cargo.toml")
                .is_file())
        .then(|| dir.to_path_buf())
    })
}

/// 去掉 Windows 逐字路径前缀 `\\?\`（`current_exe` 可能返回该形式）。
fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix("\\\\?\\") {
        if let Some(unc) = rest.strip_prefix("UNC\\") {
            return PathBuf::from(format!("\\\\{unc}"));
        }
        return PathBuf::from(rest);
    }
    path
}

/// 按解析顺序确定数据目录（纯逻辑 + 对给定路径的存在性检查；供 [`default_data_directory`] 与单测使用）：
/// 1. `env_override` 非空 → 直接使用该目录；
/// 2. `exe` 向上找到工程根 → `<工程根>\date`（开发构建与测试可执行文件均可命中）；
/// 3. `cwd` 向上找到工程根 → `<工程根>\date`（可执行文件被复制到别处时仍能指向项目）；
/// 4. 兜底：可执行文件所在目录下的 `date\`。
pub(super) fn resolve_data_directory(
    env_override: Option<std::ffi::OsString>,
    exe: Option<&Path>,
    cwd: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(dir) = env_override.filter(|value| !value.is_empty()) {
        return Some(strip_verbatim_prefix(PathBuf::from(dir)));
    }
    if let Some(root) = exe.and_then(project_root_for) {
        return Some(strip_verbatim_prefix(root.join(DATA_DIR_NAME)));
    }
    if let Some(root) = cwd.and_then(project_root_for) {
        return Some(strip_verbatim_prefix(root.join(DATA_DIR_NAME)));
    }
    exe.and_then(Path::parent)
        .map(|dir| strip_verbatim_prefix(dir.join(DATA_DIR_NAME)))
}

/// 数据目录：默认是项目根目录下的 `date\`（本地运行数据，不入库）。
///
/// 解析顺序见 [`resolve_data_directory`]；环境变量 `SPACELUME_DATA_DIR` 可显式覆盖。
/// 不读取、不写入 `%LOCALAPPDATA%`。
pub fn default_data_directory() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let cwd = std::env::current_dir().ok();
    resolve_data_directory(
        std::env::var_os(DATA_DIR_ENV),
        exe.as_deref(),
        cwd.as_deref(),
    )
}

/// 默认数据库路径：`<数据目录>\spacelume.db`（默认即项目根下 `date\spacelume.db`）。
pub fn default_database_path() -> Option<PathBuf> {
    default_data_directory().map(|dir| dir.join(DB_FILE_NAME))
}

/// 取消错误之外，构造 `Io` 错误（中文提示文案）。
pub(crate) fn io_other(message: &str) -> SpacelumeError {
    SpacelumeError::Io(std::io::Error::other(message.to_owned()))
}

/// 构造 `InvalidData` 错误。
pub(crate) fn invalid_data(message: &str) -> SpacelumeError {
    SpacelumeError::InvalidData(message.to_owned())
}

impl From<rusqlite::Error> for SpacelumeError {
    fn from(value: rusqlite::Error) -> Self {
        SpacelumeError::Sqlite(value.to_string())
    }
}

/// 尽力回滚当前事务（错误只记 debug 日志：调用方已在错误路径上，不能覆盖原始错误）。
pub(crate) fn rollback_quietly(conn: &Connection) {
    if let Err(err) = conn.execute_batch("ROLLBACK") {
        tracing::debug!(error = %err, "回滚事务失败（可能已无活动事务）");
    }
}

/// 回滚并释放命名保存点；清理本身失败时记 debug 日志（原始错误由调用方返回）。
pub(crate) fn release_savepoint_after_error(conn: &Connection, savepoint: &str) {
    if let Err(err) = conn.execute_batch(&format!("ROLLBACK TO {savepoint}; RELEASE {savepoint};"))
    {
        tracing::debug!(error = %err, savepoint = %savepoint, "回滚保存点失败");
    }
}

/// SQLite 错误是否为写锁被占（`SQLITE_BUSY`/`SQLITE_LOCKED`）。供 M4/M5 映射「正在扫描中」。
pub fn is_busy_error(err: &SpacelumeError) -> bool {
    match err {
        SpacelumeError::Sqlite(message) => {
            let lower = message.to_ascii_lowercase();
            lower.contains("database is locked")
                || lower.contains("database table is locked")
                || lower.contains("database is busy")
                || lower.contains("schema is locked")
        }
        _ => false,
    }
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| SpacelumeError::InvalidData("数据库路径不是有效的 UTF-8 文本。".to_owned()))
}

struct StoreInner {
    conn: Mutex<Connection>,
    /// `None` 表示内存库（测试用）。
    file: Option<PathBuf>,
    directory: Option<PathBuf>,
    fallback_snapshot: AtomicBool,
    damaged_preferences: Mutex<Option<CiSet>>,
    unknown_preference_owner: AtomicBool,
    /// 进程内写者互斥。
    writer: Mutex<()>,
}

impl Drop for StoreInner {
    fn drop(&mut self) {
        // 连接关闭前尽力回写 WAL（被动检查点，失败不抛）。
        if let Ok(conn) = self.conn.lock()
            && self.file.is_some()
            && let Err(err) = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE)")
        {
            tracing::debug!(error = %err, "关闭数据库时被动检查点失败（已忽略）");
        }
    }
}

/// 写入/主连接：全部写操作的公共句柄。
#[derive(Clone)]
pub struct Store {
    inner: Arc<StoreInner>,
}

impl Store {
    /// 打开（或创建）指定路径的 `spacelume.db`。
    ///
    /// 打开前调用 `win::check_database_path`；新建库写入完整 v1 schema；既有库校验
    /// `user_version`、`quick_check` 与结构后打开，不符拒绝且不改写用户数据。
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let text = path_text(&path)?;
        let existed = crate::win::check_database_path(text)?;
        let flags = if existed {
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
        };
        let conn = Connection::open_with_flags(text, flags)?;
        if let Err(err) = Self::prepare_write_connection(&conn, existed) {
            drop(conn);
            return Err(err);
        }
        Ok(Self::from_parts(
            conn,
            Some(path.clone()),
            path.parent().map(Path::to_path_buf),
        ))
    }

    /// 打开仅存在于内存中的库（测试/合成数据用，不触碰真实数据目录）。
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.busy_timeout(Duration::from_millis(6000))?;
        conn.execute_batch(
            "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA cache_size=-32768; PRAGMA temp_store=FILE;",
        )?;
        conn.execute_batch("PRAGMA synchronous=FULL; PRAGMA secure_delete=ON;")?;
        index_sql::initialize_schema(&conn)?;
        Ok(Self::from_parts(conn, None, None))
    }

    fn from_parts(conn: Connection, file: Option<PathBuf>, directory: Option<PathBuf>) -> Self {
        Self {
            inner: Arc::new(StoreInner {
                conn: Mutex::new(conn),
                file,
                directory,
                fallback_snapshot: AtomicBool::new(false),
                damaged_preferences: Mutex::new(None),
                unknown_preference_owner: AtomicBool::new(false),
                writer: Mutex::new(()),
            }),
        }
    }

    fn prepare_write_connection(conn: &Connection, existed: bool) -> Result<()> {
        conn.busy_timeout(Duration::from_millis(6000))?;
        conn.execute_batch(
            "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA cache_size=-32768; PRAGMA temp_store=FILE;",
        )?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if existed {
            if version != SCHEMA_VERSION {
                return Err(SpacelumeError::InvalidData(format!(
                    "数据库版本不符（期望 {SCHEMA_VERSION}，实际 {version}）：不兼容旧版或其他程序的数据，已停止打开。"
                )));
            }
            let check: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            if check != "ok" {
                return Err(SpacelumeError::InvalidData(format!(
                    "数据库完整性校验失败：{check}。已保留原文件，请先备份。"
                )));
            }
            if !index_sql::schema_complete(conn)? {
                return Err(SpacelumeError::InvalidData(
                    "数据库结构不完整或与当前版本不符，已停止打开。".to_owned(),
                ));
            }
            Self::enable_wal(conn)?;
            index_sql::ensure_schema_objects(conn)?;
        } else {
            let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            let count: i64 = conn.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'",
                [],
                |r| r.get(0),
            )?;
            if version != 0 || count != 0 {
                return Err(SpacelumeError::InvalidData(
                    "同名数据文件缺少有效版本标识，未写入。请先核对数据目录。".to_owned(),
                ));
            }
            Self::enable_wal(conn)?;
            index_sql::initialize_schema(conn)?;
        }
        Ok(())
    }

    fn enable_wal(conn: &Connection) -> Result<()> {
        let mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") && !mode.eq_ignore_ascii_case("memory") {
            tracing::warn!(mode = %mode, "数据库未能启用 WAL 模式");
        }
        conn.execute_batch(
            "PRAGMA synchronous=FULL; PRAGMA wal_autocheckpoint=2048; PRAGMA journal_size_limit=16777216; PRAGMA secure_delete=ON;",
        )?;
        Ok(())
    }

    /// 数据库文件路径（内存库为 `None`）。
    pub fn path(&self) -> Option<&Path> {
        self.inner.file.as_deref()
    }

    /// 数据目录（内存库为 `None`）。日志只记卷/数量，不把完整路径写进日志。
    pub fn directory_path(&self) -> Option<&Path> {
        self.inner.directory.as_deref()
    }

    /// 当前数据库文件名（内存库为 [`DB_FILE_NAME`]）。
    pub fn file_name(&self) -> String {
        self.inner
            .file
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or(DB_FILE_NAME)
            .to_owned()
    }

    /// 能打开写入连接即索引存在（文件或内存库）。
    pub fn exists(&self) -> bool {
        self.inner.file.as_ref().is_none_or(|p| p.is_file())
    }

    pub(crate) fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>> {
        self.inner
            .conn
            .lock()
            .map_err(|_| SpacelumeError::Sqlite("数据库连接锁已失效（内部状态异常）。".to_owned()))
    }

    /// 在写连接上执行一段操作（内部使用；同一连接锁内串行）。
    pub(crate) fn with_conn<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let mut guard = self.lock_conn()?;
        f(&mut guard)
    }

    /// 取得进程内写者租约：拿不到时按 40ms 间隔重试并响应取消。
    pub(crate) fn lock_writer(&self, token: &CancelToken) -> Result<MutexGuard<'_, ()>> {
        loop {
            token.check()?;
            match self.inner.writer.try_lock() {
                Ok(guard) => return Ok(guard),
                Err(TryLockError::Poisoned(_)) => {
                    return Err(SpacelumeError::Sqlite("写入互斥锁已失效。".to_owned()));
                }
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(40)),
            }
        }
    }

    /// 开启显式写事务（`BEGIN IMMEDIATE`，赶在 `busy_timeout=6000` 内重试）。只允许单写者调用。
    pub(crate) fn begin_immediate(&self) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            Ok(())
        })
    }

    pub(crate) fn commit(&self) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute_batch("COMMIT")?;
            Ok(())
        })
    }

    pub(crate) fn rollback(&self) {
        if let Ok(conn) = self.lock_conn() {
            rollback_quietly(&conn);
        }
    }

    /// 写 `meta`。
    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT OR REPLACE INTO meta(k,v) VALUES(?1,?2)",
                params![key, value],
            )?;
            Ok(())
        })
    }

    /// 读 `meta`（不存在或非文本时用回退值）。
    pub fn get(&self, key: &str, fallback: &str) -> Result<String> {
        self.with_conn(|conn| get_meta(conn, key, fallback))
    }

    /// 读布尔值：值等于 `"1"` 为真。
    pub fn flag(&self, key: &str, fallback: bool) -> Result<bool> {
        Ok(self.get(key, if fallback { "1" } else { "0" })? == "1")
    }

    /// 写布尔值（`"1"`/`"0"`）。
    pub fn toggle(&self, key: &str, value: bool) -> Result<()> {
        self.set(key, if value { "1" } else { "0" })
    }

    /// 读数值：无法解析为 i64 时回退。
    pub fn number(&self, key: &str, fallback: i64) -> Result<i64> {
        let text = self.get(key, "")?;
        Ok(text.parse::<i64>().unwrap_or(fallback))
    }

    /// `PRAGMA quick_check` 的结果文本。
    pub fn integrity(&self) -> Result<String> {
        self.with_conn(|conn| {
            let text: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            Ok(text)
        })
    }

    /// 读取 `meta.snapshot`；不可读时回退上一份 `meta.previousSnapshot` 并插入一条警告。
    /// 两条记录都不存在才返回空快照。
    pub fn read_snapshot(&self) -> Result<Snapshot> {
        let (snapshot, fell_back) = self.with_conn(|conn| read_snapshot_from(conn))?;
        if fell_back {
            self.inner.fallback_snapshot.store(true, Ordering::SeqCst);
        }
        Ok(snapshot)
    }

    /// 序列化并保存快照。
    pub fn save_snapshot(&self, now: &Snapshot, token: &CancelToken) -> Result<()> {
        token.check()?;
        let json = snapshot_json::write_snapshot(now)?;
        self.save_snapshot_json(&json, token)
    }

    /// 先把既有 `snapshot` 挪到 `previousSnapshot`（刚从上一份回退恢复时不再覆盖），再写新快照。
    pub fn save_snapshot_json(&self, json: &str, token: &CancelToken) -> Result<()> {
        token.check()?;
        let fallback = self.inner.fallback_snapshot.load(Ordering::SeqCst);
        self.with_conn(|conn| {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            let body = (|| -> Result<()> {
                token.check()?;
                if !fallback {
                    conn.execute(
                        "INSERT OR REPLACE INTO meta(k,v) SELECT 'previousSnapshot',v FROM meta WHERE k='snapshot'",
                        [],
                    )?;
                }
                conn.execute(
                    "INSERT OR REPLACE INTO meta(k,v) VALUES('snapshot',?1)",
                    params![json],
                )?;
                token.check()?;
                Ok(())
            })();
            match body {
                Ok(()) => {
                    conn.execute_batch("COMMIT")?;
                    Ok(())
                }
                Err(err) => {
                    rollback_quietly(conn);
                    Err(err)
                }
            }
        })?;
        self.inner.fallback_snapshot.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// 读取应用级偏好；异常记录隔离为 `excluded=true` 并计入 `damaged`（不借用其他应用的目录）。
    pub fn preferences(&self) -> Result<CiMap<Preference>> {
        let state = self.with_conn(|conn| read_preferences_conn(conn))?;
        if let Ok(mut damaged) = self.inner.damaged_preferences.lock() {
            *damaged = Some(state.damaged);
        }
        self.inner
            .unknown_preference_owner
            .store(state.unknown, Ordering::SeqCst);
        Ok(state.map)
    }

    /// 该应用当前记录是否被判为损坏。
    pub fn preference_damaged(&self, id: &str) -> Result<bool> {
        {
            let damaged = self.inner.damaged_preferences.lock().map_err(|_| {
                SpacelumeError::Sqlite("偏好状态锁已失效（内部状态异常）。".to_owned())
            })?;
            if let Some(set) = damaged.as_ref() {
                return Ok(set.contains(id));
            }
        }
        // 首次调用：先加载偏好并填充损坏集合（返回值本身不用，状态已在 Store 内缓存）。
        self.preferences()?;
        let damaged =
            self.inner.damaged_preferences.lock().map_err(|_| {
                SpacelumeError::Sqlite("偏好状态锁已失效（内部状态异常）。".to_owned())
            })?;
        Ok(damaged.as_ref().is_some_and(|set| set.contains(id)))
    }

    /// 是否存在损坏的偏好记录。
    pub fn has_damaged_preferences(&self) -> bool {
        if self.inner.unknown_preference_owner.load(Ordering::SeqCst) {
            return true;
        }
        self.inner
            .damaged_preferences
            .lock()
            .ok()
            .and_then(|d| d.as_ref().map(|set| !set.is_empty()))
            .unwrap_or(false)
    }

    /// 是否存在无法归属到已知应用的偏好记录。
    pub fn has_unknown_preference_owner(&self) -> bool {
        self.inner.unknown_preference_owner.load(Ordering::SeqCst)
    }

    /// 保存应用级偏好：损坏的既有记录拒绝覆盖；重新绑定新增目录锚点（`Preference::bind_added`），
    /// 规整标签文本后写回。
    pub fn save_preference(&self, p: &mut Preference) -> Result<()> {
        if !valid_preference_id(&p.id) {
            return Err(invalid_data("未识别应用"));
        }
        if self.preference_damaged(&p.id)? {
            return Err(invalid_data(
                "这条应用偏好异常，已保留原记录。请先核对备份。",
            ));
        }
        p.bind_added(capture_anchor)?;
        p.tags = p.tag_list().join("，");
        let doc = crate::model::models::Info::json(p)?;
        self.with_conn(|conn| {
            conn.execute(
                "INSERT OR REPLACE INTO preferences(app,doc) VALUES(?1,?2)",
                params![p.id, doc],
            )?;
            Ok(())
        })
    }

    /// 删除应用级偏好（损坏记录拒绝删除）。
    pub fn remove_preference(&self, id: &str) -> Result<()> {
        if !valid_preference_id(id) {
            return Err(invalid_data("未识别应用"));
        }
        if self.preference_damaged(id)? {
            return Err(invalid_data(
                "这条应用偏好异常，已保留原记录。请先核对备份。",
            ));
        }
        self.with_conn(|conn| {
            conn.execute("DELETE FROM preferences WHERE app=?1", params![id])?;
            Ok(())
        })
    }

    /// 启动顺序（`model/startup_state.rs` 文档）：读快照 → 恢复/校正索引 → 读偏好 →
    /// `unresolved_jobs=false`（v1 无搬移任务表）。
    pub fn load_startup(&self) -> Result<StartupState> {
        let mut data = self.read_snapshot()?;
        self.restore(&mut data);
        let preferences = self.preferences()?;
        Ok(StartupState::new(data, preferences, false))
    }
}

/// 读 `meta` 文本值（非文本/NULL 用回退值）。
pub(crate) fn get_meta(conn: &Connection, key: &str, fallback: &str) -> Result<String> {
    let value: Option<Value> = conn
        .query_row("SELECT v FROM meta WHERE k=?1", params![key], |r| r.get(0))
        .optional()?;
    Ok(match value {
        Some(Value::Text(text)) => text,
        _ => fallback.to_owned(),
    })
}

/// 连接级快照读取实现；第二个返回值表示是否走了上一份恢复。
pub(crate) fn read_snapshot_from(conn: &Connection) -> Result<(Snapshot, bool)> {
    let raw: Option<Value> = conn
        .query_row("SELECT v FROM meta WHERE k='snapshot'", [], |r| r.get(0))
        .optional()?;
    let raw_is_null = matches!(raw, None | Some(Value::Null));
    if raw_is_null {
        let previous_exists = conn
            .query_row("SELECT 1 FROM meta WHERE k='previousSnapshot'", [], |_| {
                Ok(())
            })
            .optional()?
            .is_some();
        if !previous_exists {
            return Ok((Snapshot::default(), false));
        }
    }
    let decoded: Result<Snapshot> = match &raw {
        Some(Value::Text(doc)) if !doc.trim().is_empty() => decode_snapshot(doc),
        _ => Err(invalid_data("本机快照内容缺失。")),
    };
    match decoded {
        Ok(snapshot) => Ok((snapshot, false)),
        Err(error) if recoverable(&error) => {
            // 回退上一份完整结果；没有可恢复副本时给出错误提示。
            let previous = get_meta(conn, "previousSnapshot", "")?;
            if previous.is_empty() {
                return Err(SpacelumeError::InvalidData(
                    "本机快照格式异常。数据库仍保留，请先备份后进行修复。".to_owned(),
                ));
            }
            let mut restored = decode_snapshot(&previous)?;
            restored.warnings.insert(
                0,
                "本次快照不可读，已恢复上一份完整结果。建议重新扫描。".to_owned(),
            );
            Ok((restored, true))
        }
        Err(error) => Err(error),
    }
}

fn valid_preference_id(id: &str) -> bool {
    !id.trim().is_empty() && !id.contains('\0')
}

struct PreferenceState {
    map: CiMap<Preference>,
    damaged: CiSet,
    unknown: bool,
}

fn read_preference(id: &str, doc: &str) -> Option<Preference> {
    if doc.is_empty() {
        return None;
    }
    let Ok(p) = crate::model::models::Info::read::<Preference>(doc) else {
        return None;
    };
    if p.id != id || !p.folders.iter().all(|f| paths::is_drive_path(f)) {
        return None;
    }
    Some(p)
}

/// 连接级偏好读取实现（不修改缓存）。
fn read_preferences_conn(conn: &Connection) -> Result<PreferenceState> {
    let mut map: CiMap<Preference> = CiMap::new();
    let mut damaged: CiSet = CiSet::new();
    let mut unknown = false;
    let mut stmt = conn.prepare("SELECT app,doc FROM preferences")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let id_value: Value = row.get(0)?;
        let doc_value: Value = row.get(1)?;
        let id = match id_value {
            Value::Text(id) if valid_preference_id(&id) => id,
            // 表结构允许 NULL/二进制主键：不能把任何这类记录当作某个已知应用。
            _ => {
                unknown = true;
                continue;
            }
        };
        let doc = match doc_value {
            Value::Text(text) => text,
            _ => String::new(),
        };
        // 重复记录（大小写不敏感）不再读取正文，直接按损坏隔离并覆盖。
        let parsed = if map.contains_key(&id) {
            None
        } else {
            read_preference(&id, &doc)
        };
        let p = match parsed {
            Some(p) => p,
            None => {
                damaged.insert(&id);
                Preference {
                    id: id.clone(),
                    excluded: true,
                    ..Preference::default()
                }
            }
        };
        map.insert(&id, p);
    }
    Ok(PreferenceState {
        map,
        damaged,
        unknown,
    })
}

/// 捕获新增目录锚点：偏好的 `bind_added` 需要以此校验并生成锚点，使用 `win::ntfs` 的安全只读函数。
/// 安全父级/本机 NTFS 卷校验失败返回 `Io` 错误（原因 /「关联位置需要本机 NTFS 卷」）；
/// 打开句柄后最终路径与选择路径不符 → `Io`「实际位置与选择的路径不符」。
fn capture_anchor(path: &str) -> Result<FolderAnchor> {
    use crate::win::ntfs;
    if let Err(err) = ntfs::safe_parents(path, true) {
        let reason = match &err {
            SpacelumeError::InvalidData(msg) => msg.clone(),
            SpacelumeError::Win32 { code, .. } => ntfs::message(*code),
            other => other.to_string(),
        };
        return Err(io_other(&reason));
    }
    let disk = ntfs::volume_at(path)?;
    if !disk.supported() {
        return Err(io_other("关联位置需要本机 NTFS 卷"));
    }
    let handle = ntfs::open(path)?;
    if !paths::same(&ntfs::final_name(&handle)?, path) {
        return Err(io_other("实际位置与选择的路径不符"));
    }
    let fact = ntfs::fact_handle(&handle, path)?;
    Ok(FolderAnchor {
        path: path.to_owned(),
        volume: disk.id,
        entity: fact.tag_key(),
    })
}

/// 只读连接：`SQLITE_OPEN_READ_ONLY`、`query_only=ON`、可选 `mmap_size`。
///
/// 打开后立即开启一个 `BEGIN DEFERRED` 读事务并保持到连接关闭（一次查询内的分页/计数/搜索读到同一快照）。
///
/// 约定：
/// - 单库始终带 `search_alias` 列，不做列缺失时的 `ALTER`/回退；
/// - `user_version` 必须为 1，否则拒绝读取；
/// - 只读热路径（MCP 每次查询）不重复执行全库 `quick_check`（把检查留给写连接打开时与
///   [`ReadStore::integrity`]），避免大库每次查询都全表扫描。
pub struct ReadStore {
    conn: Mutex<Connection>,
    path: PathBuf,
    fallback_snapshot: AtomicBool,
}

impl ReadStore {
    /// 以只读方式打开已有数据库（不存在返回 `NotFound("尚未扫描：…")`）。
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let text = path_text(&path)?;
        // 只读打开时，数据库或其父目录链尚未创建（首次运行、从未扫描）统一按「尚未扫描」返回
        // NotFound：先检查路径是否存在，再调用 check_database_path，避免父目录缺失被误报为
        // 文件系统故障（Io）。只读检查不创建任何目录；其它 IO 错误仍原样传播。
        if !path.try_exists()? {
            return Err(SpacelumeError::NotFound(
                "尚未扫描：本机数据库不存在。".to_owned(),
            ));
        }
        let existed = crate::win::check_database_path(text)?;
        if !existed {
            return Err(SpacelumeError::NotFound(
                "尚未扫描：本机数据库不存在。".to_owned(),
            ));
        }
        let conn = Connection::open_with_flags(
            text,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let init = (|| -> Result<()> {
            conn.busy_timeout(Duration::from_millis(6000))?;
            conn.execute_batch(
                "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA query_only=ON;",
            )?;
            let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
            if version != SCHEMA_VERSION {
                return Err(SpacelumeError::InvalidData(format!(
                    "数据库版本不符（期望 {SCHEMA_VERSION}，实际 {version}）：无法作为只读索引打开。"
                )));
            }
            try_enable_mmap(&conn, &path);
            conn.execute_batch("BEGIN DEFERRED")?;
            Ok(())
        })();
        if let Err(err) = init {
            drop(conn);
            return Err(err);
        }
        Ok(Self {
            conn: Mutex::new(conn),
            path,
            fallback_snapshot: AtomicBool::new(false),
        })
    }

    /// 数据库文件路径。
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn lock_conn(&self) -> Result<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| SpacelumeError::Sqlite("只读数据库连接锁已失效。".to_owned()))
    }

    pub(crate) fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let guard = self.lock_conn()?;
        f(&guard)
    }

    /// schema 固定含 `search_alias` 列。
    pub fn has_alias(&self) -> bool {
        true
    }

    /// `by_search_size` 是否存在且属于 `entry`。
    pub fn has_search_index(&self) -> Result<bool> {
        self.with_conn(index_sql::has_search_index)
    }

    /// 与写连接相同口径的完整性快速检查。
    pub fn integrity(&self) -> Result<String> {
        self.with_conn(|conn| {
            let text: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            Ok(text)
        })
    }

    /// 只读取 `meta` 文本。
    pub fn get(&self, key: &str, fallback: &str) -> Result<String> {
        self.with_conn(|conn| get_meta(conn, key, fallback))
    }

    /// 只读取 `meta` 数值。
    pub fn number(&self, key: &str, fallback: i64) -> Result<i64> {
        Ok(self.get(key, "")?.parse::<i64>().unwrap_or(fallback))
    }

    /// 只读读取上次快照（含上一份回退语义）。
    pub fn read_snapshot(&self) -> Result<Snapshot> {
        let (snapshot, fell_back) = self.with_conn(read_snapshot_from)?;
        if fell_back {
            self.fallback_snapshot.store(true, Ordering::SeqCst);
        }
        Ok(snapshot)
    }

    /// 只读读取当前应用级偏好（不缓存损坏状态）。
    pub fn preferences(&self) -> Result<CiMap<Preference>> {
        Ok(self.with_conn(read_preferences_conn)?.map)
    }
}

/// 大库在固定磁盘 NTFS 上尽力开 mmap；任何失败都忽略（继续使用普通页面缓存）。
fn try_enable_mmap(conn: &Connection, path: &Path) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.len() < 16 * 1024 * 1024 {
        return;
    }
    let ok = crate::win::ntfs::volume_at(&path.to_string_lossy())
        .map(|v| crate::model::ci::ci_eq(&v.format, "NTFS") && !v.removable)
        .unwrap_or(false);
    if ok && let Err(err) = conn.query_row("PRAGMA mmap_size=536870912", [], |r| r.get::<_, i64>(0))
    {
        tracing::debug!(error = %err, "只读连接启用 mmap 失败，继续用普通页缓存");
    }
}
