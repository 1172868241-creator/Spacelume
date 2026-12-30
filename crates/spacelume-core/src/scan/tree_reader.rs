//! 真实文件树读取器：实现 M3 `store::TreeSource`（遍历中的行用 [`EntryRow`] 表示）。
//!
//! 行为约定：
//! - 目录枚举、属性读取、文件名与文件 ID 一律走 `win::ntfs` 的安全只读封装（不跟随重解析点、
//!   不触发云占位）；本模块无 `unsafe`。
//! - 属性读取的跳过/排除口径：链接/脱机/云占位、本程序数据库、
//!   `.WSM-<guid>.part` 未提交暂存、卷根下的 `$Recycle.Bin`/`System Volume Information`；
//!   单个项目读取失败只记入 `skip` 原因、不中断整卷。
//! - 全量遍历采用显式栈深度优先：先处理父目录的直接子项，再把未跳过的子目录压栈；
//!   子目录展开失败（非根）时追加一条只带 `id`/`skip` 的行，由 `populate` 写成
//!   `UPDATE entry SET skip=...`。
//! - `populate` 的生产者/消费者：生产者按 8192 行一批交给有界队列（3 批），
//!   消费者逐批落库并每 ~220ms 回报进度；取消或写库失败时生产者停止，已写入的批次保留
//!   （新代在 `head` 发布前不可见，失败整体由上层丢弃/重建）。
//! - 批写：`populate` 使用 `Store::insert_entry_batch`，每个 8192 行批次一个短事务提交
//!   （事务更短、更小；新代发布语义不变）。子目录展开失败的 skip 更新对 `entry` 表逐条
//!   `UPDATE`。
//! - `read_marker` 的读取方式：先 `ntfs::open_with` 复核身份与最终路径，再用 std
//!   `File::open("\\\\?\\...")` 读有限正文（`OwnedHandle` 不能直接转成 `std::fs::File`，且
//!   本模块禁止 `unsafe`），读完后 `ntfs::fact` 复核身份/大小未变；可观察条件（只认
//!   `rail_files\rail_game_identify.json`、大小 2..=65536、单链接、未加密、严格 UTF-8、
//!   `game_id > 0` → `rail:<id>`）。
//!   可在 `win/` 补「按句柄只读小文件」封装以消除这次二次打开。
//! - 属性读取用 `std::thread::scope` 在同目录内并行（行号分配、SQLite 写入仍在单线程
//!   顺序完成）。

use std::io::Read;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::{Duration, Instant};

use rusqlite::params;
use serde_json::Value;

use crate::error::{Result, SpacelumeError};
use crate::model::ci::{ci_eq, ends_with_ci, starts_with_ci};
use crate::model::models::{ProgressInfo, Volume};
use crate::model::paths;
use crate::store::db::io_other;
use crate::store::index_reconciler::TreeSource;
use crate::store::index_writes::EntryRow;
use crate::store::{Store, check_storage};
use crate::win::ntfs::{self, DiskItem, FileFact};
use crate::win::{CancelToken, NtfsBatch, VolumeInfo};

/// 批量属性读取的行数（每块交给同目录并行核验，块越大线程创建越少）。
const BATCH_ROWS: usize = 2048;
/// 生产者交给消费者的批次行数。
const POPULATE_ROWS: usize = 8192;
/// 有界队列容量（批数）。
const POPULATE_QUEUE: usize = 3;
/// 并行属性读取的最小项数。
const PARALLEL_MIN: usize = 48;

/// `win::VolumeInfo` → `model::Volume`。
///
/// 只填平台读数；`index_root`/`rules_version` 等快照字段保持默认值。
pub fn volume_from_info(info: &VolumeInfo) -> Volume {
    Volume {
        id: info.id.clone(),
        root: info.root.clone(),
        label: info.label.clone(),
        format: info.format.clone(),
        online: info.online,
        removable: info.removable,
        total: info.total,
        free: info.free,
        available: info.available,
        cluster: info.cluster,
        last_seen: info.last_seen,
        capacity: info.capacity.clone(),
        journal: info.journal,
        cursor: info.cursor,
        generation: info.generation,
        ..Volume::default()
    }
}

/// 真实文件树读取器；遍历中的行用 [`EntryRow`] 表示。
pub struct TreeReader {
    disk: Volume,
    root: String,
    data: String,
    token: CancelToken,
    next: i64,
    verify_final_paths: bool,
    sequential: bool,
    batch_metadata: bool,
    /// 全量扫描期间的批量预读器。
    metadata: Option<NtfsBatch>,
    root_key: String,
}

impl TreeReader {
    /// 创建读取器并校验目标卷与根目录身份（`root` 必须位于该卷、不在数据目录内且为目录），
    /// 记录根身份键。
    pub fn new(
        disk: &Volume,
        root: &str,
        data: &str,
        token: CancelToken,
        last_id: i64,
    ) -> Result<Self> {
        let root = ntfs::normalize(root);
        let volume_matches = ntfs::volume_at(&root)
            .map(|v| v.id == disk.id)
            .unwrap_or(false);
        if !disk.supported()
            || !ntfs::inside(&root, &disk.root)
            || ntfs::safe_parents(&root, false).is_err()
            || !volume_matches
            || ntfs::inside(&root, data)
        {
            return Err(io_other("目标卷不可核对。"));
        }
        let fact = ntfs::fact(&root)?;
        if !fact.folder() {
            return Err(io_other("索引范围必须为目录。"));
        }
        let root_key = fact.tag_key();
        Ok(Self {
            disk: disk.clone(),
            root,
            data: data.to_owned(),
            token,
            next: last_id,
            verify_final_paths: false,
            sequential: false,
            batch_metadata: false,
            metadata: None,
            root_key,
        })
    }

    /// 并行度：顺序/可移动/需核验最终路径时为 1；否则 CPU 核数 / 4，限制在 1..=4。
    fn worker_parallelism(&self) -> i32 {
        if self.sequential || self.disk.removable || self.verify_final_paths {
            1
        } else {
            let cpus = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1);
            i32::try_from(cpus / 4).unwrap_or(1).clamp(1, 4)
        }
    }

    /// 增量对账用的目录子项读取：`previous_count >= 1024` 且可并行时启用同目录批并行读取
    /// （`NtfsBatch{refresh=true}`）。
    fn read_children(&mut self, folder: &EntryRow, previous_count: usize) -> Result<Vec<EntryRow>> {
        let parallel = self.worker_parallelism();
        let workers = if previous_count >= 1024 && parallel > 1 {
            Some(parallel)
        } else {
            None
        };
        self.collect_children(folder, workers, true)
    }

    /// 全量遍历用的子项读取：只用 `populate` 设置的批量预读器，不做增量 refresh 批读。
    fn walk_children(&mut self, parent: &EntryRow) -> Result<Vec<EntryRow>> {
        let parallel = self.worker_parallelism();
        let workers = if parallel > 1 { Some(parallel) } else { None };
        self.collect_children(parent, workers, false)
    }

    fn collect_children(
        &mut self,
        folder: &EntryRow,
        workers: Option<i32>,
        allow_refresh: bool,
    ) -> Result<Vec<EntryRow>> {
        let mut metadata = self.metadata.take();
        let result = self.collect_children_core(folder, workers, allow_refresh, &mut metadata);
        self.metadata = metadata;
        result
    }

    fn collect_children_core(
        &mut self,
        folder: &EntryRow,
        workers: Option<i32>,
        allow_refresh: bool,
        full_metadata: &mut Option<NtfsBatch>,
    ) -> Result<Vec<EntryRow>> {
        self.token.check()?;
        let Some(dir) = folder.directory.clone() else {
            return Err(io_other("目录边界已变化。"));
        };
        if ntfs::safe_parents(&dir, false).is_err() {
            return Err(io_other("目录边界已变化。"));
        }
        // 批量预读的元数据容器：
        // - 全量由 `populate` 放入 `self.metadata`（refresh=false）；
        // - 增量大目录（previous_count>=1024）由本次调用临时建 `NtfsBatch{refresh=true}`。
        let mut local_metadata: Option<NtfsBatch> = None;
        if allow_refresh
            && full_metadata.is_none()
            && workers.is_some()
            && !self.verify_final_paths
            && self.disk.supported()
        {
            let mut batch = NtfsBatch::new();
            batch.refresh = true;
            local_metadata = Some(batch);
        }
        let mut items: Vec<DiskItem> = Vec::new();
        let mut from_metadata = false;
        if !self.verify_final_paths
            && let Some(meta) = full_metadata.as_mut().or(local_metadata.as_mut())
            && let Some(found) = meta.try_read(&dir, &folder.key, &self.token)?
        {
            items = found;
            from_metadata = true;
        }
        if !from_metadata {
            if ntfs::try_tag(&dir) != folder.key {
                return Err(io_other("目录边界已变化。"));
            }
            items = ntfs::enumerate(&dir)?;
        }
        let metadata_ref: Option<&NtfsBatch> = full_metadata.as_ref().or(local_metadata.as_ref());
        let verify = self.verify_final_paths;
        let data = self.data.clone();
        let disk_root = self.disk.root.clone();
        let stop = self.token.clone();
        let lanes = usize::try_from(workers.unwrap_or(1).clamp(1, 5)).unwrap_or(1);
        let parallel = lanes > 1 && items.len() >= PARALLEL_MIN && !verify;
        let mut rows: Vec<EntryRow> = Vec::with_capacity(items.len());
        let mut start = 0usize;
        while start < items.len() {
            stop.check()?;
            let end = (start + BATCH_ROWS).min(items.len());
            let chunk = &items[start..end];
            let inspected: Vec<EntryRow> = if parallel {
                parallel_inspect(chunk, &data, &disk_root, verify, metadata_ref, lanes, &stop)?
            } else {
                let mut out = Vec::with_capacity(chunk.len());
                for item in chunk {
                    stop.check()?;
                    out.push(inspect_one(item, &data, &disk_root, verify, metadata_ref)?);
                }
                out
            };
            for mut row in inspected {
                row.id = self.alloc_id();
                row.parent = folder.id;
                row.depth = folder.depth + 1;
                rows.push(row);
            }
            start = end;
        }
        // 批读成功时复用保留的目录句柄复核身份，省去一次重新打开；无句柄时回退按路径核对。
        let same = if from_metadata {
            match full_metadata
                .as_ref()
                .or(local_metadata.as_ref())
                .and_then(|meta| meta.parent_matches_key(&folder.key))
            {
                Some(same) => same,
                None => ntfs::try_tag(&dir) == folder.key,
            }
        } else {
            ntfs::try_tag(&dir) == folder.key
        };
        if !same {
            return Err(io_other("枚举期间目录已变化。"));
        }
        Ok(rows)
    }

    /// 显式栈深度优先遍历：先接受根，再逐个接受子项并把未跳过的目录压栈；
    /// 单目录展开失败时补一条只带 `id`/`skip` 的更新行。
    fn walk_accept(
        &mut self,
        stop: &CancelToken,
        accept: &mut dyn FnMut(EntryRow) -> bool,
    ) -> Result<()> {
        let fact = ntfs::fact(&self.root)?;
        let mut top = EntryRow::from_fact(&self.root, &fact, None);
        top.id = self.alloc_id();
        top.parent = 0;
        top.depth = 0;
        let top_id = top.id;
        if !accept(top.clone()) {
            return Ok(());
        }
        let mut todo: Vec<EntryRow> = vec![top];
        while let Some(parent) = todo.pop() {
            stop.check()?;
            match self.walk_children(&parent) {
                Ok(children) => {
                    for item in children {
                        stop.check()?;
                        let descend = item.folder() && item.skip.is_none();
                        let keep = accept(item.clone());
                        if descend {
                            todo.push(item);
                        }
                        if !keep {
                            return Ok(());
                        }
                    }
                }
                Err(err) if is_expected_error(&err) && parent.id != top_id => {
                    // 子目录展开失败：追加一条只带 id 与 skip 的更新行。
                    let update = EntryRow {
                        id: parent.id,
                        skip: Some(reason(&err)),
                        ..EntryRow::default()
                    };
                    if !accept(update) {
                        return Ok(());
                    }
                }
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }

    fn walk_and_send(&mut self, stop: &CancelToken, tx: &SyncSender<Vec<EntryRow>>) -> Result<()> {
        let mut rows: Vec<EntryRow> = Vec::with_capacity(POPULATE_ROWS);
        let mut closed = false;
        let mut accept = |row: EntryRow| -> bool {
            rows.push(row);
            if rows.len() < POPULATE_ROWS {
                return true;
            }
            let batch = std::mem::take(&mut rows);
            if tx.send(batch).is_err() {
                closed = true;
                return false;
            }
            true
        };
        let result = self.walk_accept(stop, &mut accept);
        drop(accept);
        if result.is_ok()
            && !closed
            && !rows.is_empty()
            && tx.send(std::mem::take(&mut rows)).is_err()
        {
            // 接收端已退出时发送失败：写库错误/取消已由消费端记录，由上层优先返回。
            return result;
        }
        result
    }
}

/// 复核根目录身份后返回最新卷读数。
fn check_volume_of(reader: &TreeReader) -> Result<Volume> {
    let now = ntfs::volume_at(&reader.root)?;
    if now.id != reader.disk.id
        || ntfs::safe_parents(&reader.root, false).is_err()
        || ntfs::fact(&reader.root)?.tag_key() != reader.root_key
    {
        return Err(io_other("核对期间磁盘或根目录已被替换。"));
    }
    Ok(volume_from_info(&now))
}

/// 全量写入索引：生产者线程遍历并分批发送行，消费端分批写库并回报进度。
fn populate_tree(
    reader: &mut TreeReader,
    store: &Store,
    generation: i64,
    progress: Option<&dyn Fn(ProgressInfo)>,
) -> Result<()> {
    let token = reader.token.clone();
    let disk_name = reader.disk.name().to_owned();
    let data = reader.data.clone();
    let with_metadata = reader.batch_metadata && !reader.sequential && !reader.verify_final_paths;
    let (tx, rx) = sync_channel::<Vec<EntryRow>>(POPULATE_QUEUE);
    let producer_token = token.clone();
    let (store_error, producer_result) = std::thread::scope(|scope| {
        let handle = scope.spawn(move || -> Result<()> {
            if with_metadata {
                reader.metadata = Some(NtfsBatch::new());
            }
            let result = reader.walk_and_send(&producer_token, &tx);
            reader.metadata = None;
            // 闭包拥有 tx：线程结束即关闭发送端，消费端 rx.recv() 才能收到 Disconnected 退出。
            result
        });
        let mut progress_timer = Instant::now();
        let mut space_timer = Instant::now();
        let mut files: i64 = 0;
        let mut bytes: i64 = 0;
        let mut store_error: Option<SpacelumeError> = None;
        while let Ok(rows) = rx.recv() {
            if !data.is_empty() && space_timer.elapsed() >= Duration::from_millis(1500) {
                if let Err(err) = check_storage(&data) {
                    store_error = Some(err);
                    break;
                }
                space_timer = Instant::now();
            }
            let mut inserts: Vec<EntryRow> = Vec::with_capacity(rows.len());
            let mut skip_updates: Vec<EntryRow> = Vec::new();
            for row in rows {
                if row.name.is_empty() {
                    skip_updates.push(row);
                    continue;
                }
                if let Some(amount) = row.bytes {
                    files = files.saturating_add(1);
                    bytes = bytes.saturating_add(amount);
                }
                inserts.push(row);
            }
            if !skip_updates.is_empty()
                && let Err(err) = store.with_conn(|conn| {
                    let mut stmt =
                        conn.prepare_cached("UPDATE entry SET skip=?3 WHERE g=?1 AND n=?2")?;
                    for row in &skip_updates {
                        stmt.execute(params![generation, row.id, row.skip])?;
                    }
                    Ok(())
                })
            {
                store_error = Some(err);
                break;
            }
            if !inserts.is_empty()
                && let Err(err) = store.insert_entry_batch(generation, &inserts)
            {
                store_error = Some(err);
                break;
            }
            if progress_timer.elapsed() >= Duration::from_millis(220) {
                if let Some(report) = progress {
                    report(ProgressInfo {
                        stage: "建立文件索引".to_owned(),
                        detail: format!("{disk_name}  ·  正在读取属性，尚未去重"),
                        count: files,
                        bytes,
                        ..ProgressInfo::default()
                    });
                }
                progress_timer = Instant::now();
            }
        }
        drop(rx);
        let producer_result = match handle.join() {
            Ok(result) => result,
            Err(_) => Err(io_other("扫描线程异常终止。")),
        };
        (store_error, producer_result)
    });
    if let Some(err) = store_error {
        return Err(err);
    }
    producer_result?;
    token.check()?;
    Ok(())
}

impl TreeSource for TreeReader {
    fn disk(&self) -> &Volume {
        &self.disk
    }

    fn root(&self) -> &str {
        &self.root
    }

    fn data(&self) -> &str {
        &self.data
    }

    fn token(&self) -> &CancelToken {
        &self.token
    }

    fn next(&self) -> i64 {
        self.next
    }

    fn set_next(&mut self, value: i64) {
        self.next = value;
    }

    fn parallelism(&self) -> i32 {
        self.worker_parallelism()
    }

    fn set_sequential(&mut self, value: bool) {
        self.sequential = value;
    }

    fn sequential(&self) -> bool {
        self.sequential
    }

    fn set_batch_metadata(&mut self, value: bool) {
        self.batch_metadata = value;
    }

    fn verify_final_paths(&mut self, value: bool) {
        self.verify_final_paths = value;
    }

    fn children(&mut self, folder: &EntryRow, previous_count: usize) -> Result<Vec<EntryRow>> {
        self.read_children(folder, previous_count)
    }

    fn check_volume(&mut self) -> Result<Volume> {
        check_volume_of(self)
    }

    fn populate(
        &mut self,
        store: &Store,
        generation: i64,
        progress: Option<&dyn Fn(ProgressInfo)>,
    ) -> Result<()> {
        populate_tree(self, store, generation, progress)
    }
}

/// 预期内的单文件/目录读取失败（记 skip，不中断整卷）。
fn is_expected_error(err: &SpacelumeError) -> bool {
    match err {
        SpacelumeError::Win32 { .. } | SpacelumeError::InvalidData(_) => true,
        SpacelumeError::Io(io) => io.kind() != std::io::ErrorKind::Interrupted,
        _ => false,
    }
}

/// 跳过原因文案（按错误码/IO 错误映射为固定中文）。
fn reason(err: &SpacelumeError) -> String {
    match err {
        SpacelumeError::Win32 { code: 5, .. } => "没有访问权限".to_owned(),
        SpacelumeError::Win32 { code: 32, .. } => "文件正被占用".to_owned(),
        SpacelumeError::Win32 { code: 33, .. } => "文件已锁定".to_owned(),
        SpacelumeError::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => {
            "没有访问权限".to_owned()
        }
        _ => "无法读取或正在变化".to_owned(),
    }
}

/// `.WSM-<32 位十六进制 GUID>.part` 未提交暂存文件名判定。
fn is_staging_part(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.len() != 42 || !starts_with_ci(name, ".WSM-") || !ends_with_ci(name, ".part") {
        return false;
    }
    bytes[5..37].iter().all(|b| b.is_ascii_hexdigit())
}

/// 刚确认过的文件事实：行骨架 `row` 与用于读取 marker 的 `FileFact`。
struct Inspected {
    row: EntryRow,
    fact: FileFact,
}

/// 重试用事实的检查步骤：
/// 先走批读 `batch_fact` + `metadata.confirm(name, candidate)` 快速路径；
/// 否则打开句柄核对最终路径（`verify_final_paths`）、读完整事实、校验类型。
fn inspect_fact(
    item: &DiskItem,
    name: &str,
    verify_final_paths: bool,
    metadata: Option<&NtfsBatch>,
) -> Result<Inspected> {
    if !verify_final_paths
        && let Some(meta) = metadata
        && let Some(candidate) = item.batch_fact.as_ref()
        && meta.confirm(name, candidate)
    {
        return Ok(Inspected {
            row: EntryRow::from_fact(&item.path, candidate, Some(name)),
            fact: candidate.clone(),
        });
    }
    let handle = ntfs::open(&item.path)?;
    if verify_final_paths && !ntfs::same(&ntfs::final_name(&handle)?, &item.path) {
        return Err(io_other("受限位置最终路径不符。"));
    }
    let fact = ntfs::fact_handle(&handle, &item.path)?;
    if fact.folder() != item.directory() {
        return Err(io_other("目录项类型已变化。"));
    }
    let row = EntryRow::from_fact(&item.path, &fact, Some(name));
    Ok(Inspected { row, fact })
}

/// 返回带 `skip` 或完整属性的行骨架（`id`/`parent`/`depth` 尚未分配）。
/// 取消（`Io(Interrupted)`）向上传播；其它预期内错误变成 `skip` 行。
fn inspect_one(
    item: &DiskItem,
    data: &str,
    disk_root: &str,
    verify_final_paths: bool,
    metadata: Option<&NtfsBatch>,
) -> Result<EntryRow> {
    let name = if item.name.is_empty() {
        paths::file_name(&item.path).to_owned()
    } else {
        item.name.clone()
    };
    let mut skip: Option<String> = None;
    if item.indirect() {
        skip = Some("链接、脱机文件或云占位".to_owned());
    } else if ntfs::same(&item.path, data) {
        skip = Some("本程序数据库".to_owned());
    } else if is_staging_part(&name) {
        skip = Some("本程序未提交的暂存项目".to_owned());
    } else if item.directory()
        && paths::directory_name(&item.path).is_some_and(|parent| ci_eq(parent, disk_root))
        && (ci_eq(&name, "$Recycle.Bin") || ci_eq(&name, "System Volume Information"))
    {
        skip = Some("系统保留或回收站".to_owned());
    }
    if skip.is_none() {
        match inspect_fact(item, &name, verify_final_paths, metadata) {
            Ok(mut inspected) => {
                if !inspected.fact.folder() {
                    inspected.row.marker = read_marker(&item.path, &inspected.fact);
                }
                return Ok(inspected.row);
            }
            Err(err) if is_expected_error(&err) => skip = Some(reason(&err)),
            Err(err) => return Err(err),
        }
    }
    Ok(EntryRow {
        name,
        flags: i64::from(item.flags),
        directory: item.directory().then(|| item.path.clone()),
        skip,
        ..EntryRow::default()
    })
}

/// 同目录并行属性读取：按 `lanes` 切片并行 `inspect_one`，结果仍按原 `items` 顺序拼接。
fn parallel_inspect(
    items: &[DiskItem],
    data: &str,
    disk_root: &str,
    verify: bool,
    metadata: Option<&NtfsBatch>,
    lanes: usize,
    stop: &CancelToken,
) -> Result<Vec<EntryRow>> {
    let len = items.len();
    let lanes = lanes.max(1).min(len.max(1));
    let gathered: Result<Vec<Vec<EntryRow>>> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(lanes);
        for lane in 0..lanes {
            let start = len * lane / lanes;
            let end = len * (lane + 1) / lanes;
            let chunk = &items[start..end];
            let meta = metadata;
            handles.push(scope.spawn(move || -> Result<Vec<EntryRow>> {
                let mut out = Vec::with_capacity(chunk.len());
                for item in chunk {
                    stop.check()?;
                    out.push(inspect_one(item, data, disk_root, verify, meta)?);
                }
                Ok(out)
            }));
        }
        let mut joined: Vec<Vec<EntryRow>> = Vec::with_capacity(handles.len());
        for handle in handles {
            match handle.join() {
                Ok(Ok(rows)) => joined.push(rows),
                Ok(Err(err)) => return Err(err),
                Err(_) => return Err(io_other("部分目录属性无法读取。")),
            }
        }
        Ok(joined)
    });
    let mut out = Vec::with_capacity(len);
    for mut lane_rows in gathered? {
        out.append(&mut lane_rows);
    }
    Ok(out)
}

/// 只读取已核验目录内的 `rail_files\rail_game_identify.json`（≤64 KiB），
/// 解析 `game_id` 为 `rail:<id>` 标记。
fn read_marker(path: &str, fact: &FileFact) -> Option<String> {
    if !ends_with_ci(path, "\\rail_files\\rail_game_identify.json") {
        return None;
    }
    if !(2..=65536).contains(&fact.size) || fact.links != 1 || (fact.flags & ntfs::ENCRYPTED) != 0 {
        return None;
    }
    // 只查父链（includeFile=false），不含文件自身。
    if ntfs::safe_parents(path, false).is_err() {
        return None;
    }
    let handle = ntfs::open_with(
        path,
        ntfs::READ_DATA | ntfs::READ_ATTRIBUTES,
        ntfs::SHARE_READ,
    )
    .ok()?;
    let current = ntfs::fact_handle(&handle, path).ok()?;
    if current.tag_key() != fact.tag_key() || !ntfs::same(&ntfs::final_name(&handle).ok()?, path) {
        return None;
    }
    let expected = usize::try_from(fact.size).ok()?;
    let mut file = std::fs::File::open(format!("\\\\?\\{path}")).ok()?;
    let mut bytes = vec![0u8; expected];
    let mut offset = 0usize;
    while offset < bytes.len() {
        let got = file.read(&mut bytes[offset..]).ok()?;
        if got == 0 {
            return None;
        }
        offset += got;
    }
    // 读取结束后复核身份与大小未变（本模块不能用 unsafe 由句柄直接读正文，走第二次打开）。
    let after = ntfs::fact(path).ok()?;
    if after.tag_key() != fact.tag_key() || after.size != fact.size {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let text = text.trim_start_matches('\u{feff}');
    if text.chars().count() > 65536 {
        return None;
    }
    let doc: Value = serde_json::from_str(text).ok()?;
    if json_depth(&doc) > 8 {
        return None;
    }
    let Value::Object(map) = doc else {
        return None;
    };
    let value = map.get("game_id")?;
    let id = match value {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => {
            if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
                text.parse::<u64>().ok()
            } else {
                None
            }
        }
        _ => None,
    }?;
    if id > 0 {
        Some(format!("rail:{id}"))
    } else {
        None
    }
}

/// JSON 最大嵌套深度（上限 8）。
fn json_depth(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(json_depth).max().unwrap_or(0),
        Value::Object(map) => 1 + map.values().map(json_depth).max().unwrap_or(0),
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
