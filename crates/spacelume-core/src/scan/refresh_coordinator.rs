//! 刷新请求模型与合并队列（`RefreshOrigin`/`RefreshOutcome`/`ScanRequest`/
//! `RefreshCoordinator`），以及逐卷发布时的快照合并
//! （`for_volume`/`preserve_other_volumes`/`complete_missing`）。
//!
//! 行为约定：
//! - `RefreshOrigin` 位标志与 `manual`/`full`/`operation`/`automatic`/`resume`/`priority` 口径
//!   见各谓词；
//! - `add`：同卷（或通配 `*`）请求合并 `origin`/`paths`；`OPERATION` 来源的路径进入 `objects`
//!   （不折叠父目录），其它来源进入 `paths`；路径先 `normalize` 并只保留盘符路径；
//!   加入 `*` 请求时吸收所有无 `confirmed_roots` 的待处理请求；
//! - `add_confirmed`：已确认多盘范围（`volume Id → root`）的请求独立排队；范围完全相同的待处理请求
//!   合并（`full` 时把来源**替换**为 `FULL_SCAN`，不更新序号）；
//! - `take`：按 `priority` 取（稳定排序语义：同优先级取先入队者）。
//! - `ScanRequest` 公开给 M5/M6 构造，`sequence` 由 `RefreshCoordinator` 分配。
//!   `confirmed_roots` 用 `CiMap<String>`，`objects`/`paths` 用保留原始大小写的
//!   `Vec<String>` + CI 去重（`CiSet::iter` 会返回大写键，路径需要保留原始大小写）。
//! - `complete_missing` 为同步闭包版本（`RefreshOutcome`）：只认本次 dispatch 的结果，
//!   离线/重连/同盘符新设备不算成功。

use crate::error::{Result, SpacelumeError};
use crate::model::ci::{CiMap, CiSet, ci_eq};
use crate::model::models::{RootInfo, Snapshot, Volume};
use crate::model::paths;
use crate::win::ntfs;

/// 刷新来源位标志。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefreshOrigin(u8);

impl RefreshOrigin {
    /// 监听器触发的自动刷新。
    pub const WATCHER: Self = Self(1);
    /// 目录页触发的刷新。
    pub const DIRECTORY: Self = Self(2);
    /// 文件操作触发的刷新（对象路径按 `objects` 处理）。
    pub const OPERATION: Self = Self(4);
    /// 用户手动刷新。
    pub const USER: Self = Self(8);
    /// 强制完整重扫。
    pub const FULL_SCAN: Self = Self(16);
    /// 启动后恢复索引（补充核对）。
    pub const RESUME: Self = Self(32);

    /// 空标志。
    pub const fn empty() -> Self {
        Self(0)
    }

    /// 原始位值。
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// 并集。
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// 是否包含全部 `other` 位。
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// 是否没有任何位。
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// 是否为手动刷新（`USER` 或 `FULL_SCAN` 位置位）。
    pub const fn manual(self) -> bool {
        self.contains(Self::USER) || self.contains(Self::FULL_SCAN)
    }

    /// 是否为强制完整重扫（`FULL_SCAN` 位置位）。
    pub const fn full(self) -> bool {
        self.contains(Self::FULL_SCAN)
    }

    /// 是否由文件操作触发（`OPERATION` 位置位）。
    pub const fn operation(self) -> bool {
        self.contains(Self::OPERATION)
    }

    /// 是否为自动刷新（不含 `WATCHER` 与 `RESUME` 位）。
    pub const fn automatic(self) -> bool {
        (self.0 & !(Self::WATCHER.0 | Self::RESUME.0)) == 0
    }

    /// 是否为启动后恢复核对（`RESUME` 位置位）。
    pub const fn resume(self) -> bool {
        self.contains(Self::RESUME)
    }

    /// 队列优先级：手动 0，文件操作 1，其它 2。
    pub const fn priority(self) -> u8 {
        if self.manual() {
            0
        } else if self.operation() {
            1
        } else {
            2
        }
    }
}

impl std::ops::BitOr for RefreshOrigin {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl std::ops::BitOrAssign for RefreshOrigin {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// 一次刷新（或补齐）的结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshOutcome {
    /// 被取消。
    Cancelled,
    /// 失败（至少一块盘失败）。
    Failed,
    /// 磁盘已断开或盘符变化，范围不成立。
    Offline,
    /// 完成。
    Completed,
}

/// 一次刷新请求。
///
/// 外部调用方一般用 [`ScanRequest::rescan`]/[`ScanRequest::all`]/[`ScanRequest::for_drive`] 构造；
/// `sequence` 由 [`RefreshCoordinator`] 填。
#[derive(Clone, Debug)]
pub struct ScanRequest {
    /// 目标卷：`"*"` 表示全部在线卷；否则为卷 Id（`Volume.id`）或盘符（`F` / `F:`）。
    pub volume: String,
    /// 刷新来源位标志。
    pub origin: RefreshOrigin,
    /// 已确认的多盘范围（卷 Id → 卷根）；`None` 表示普通请求。
    pub confirmed_roots: Option<CiMap<String>>,
    /// 待核对目录（监听事件/目录操作；扫描前归并到可信目录）。
    pub paths: Vec<String>,
    /// 具体对象路径（`OPERATION` 来源；执行前折叠到父目录）。
    pub objects: Vec<String>,
    /// 是否重新发现应用/包（`None` = `origin.manual()` 时发现）。
    pub discover: Option<bool>,
    /// 测试/合成扫描根（卷 Id → 目录；对应 `UpdateRequest.test_root`）。
    pub test_roots: CiMap<String>,
    /// 队列合并序号。
    pub sequence: i64,
}

impl Default for ScanRequest {
    fn default() -> Self {
        Self {
            volume: "*".to_owned(),
            origin: RefreshOrigin::USER,
            confirmed_roots: None,
            paths: Vec::new(),
            objects: Vec::new(),
            discover: None,
            test_roots: CiMap::new(),
            sequence: 0,
        }
    }
}

impl ScanRequest {
    /// 全部在线卷的请求（`volume = "*"`）。
    pub fn all(origin: RefreshOrigin) -> Self {
        Self {
            origin,
            ..Self::default()
        }
    }

    /// 单个卷（卷 Id 或盘符）的请求。
    pub fn for_volume(volume: &str, origin: RefreshOrigin) -> Self {
        Self {
            volume: volume.to_owned(),
            origin,
            ..Self::default()
        }
    }

    /// 指定盘符的单卷请求。
    pub fn for_drive(drive: &str, origin: RefreshOrigin) -> Self {
        Self::for_volume(&normalize_drive_spec(drive), origin)
    }

    /// 全部在线卷的强制完整重扫（`*` + `FULL_SCAN`）。
    pub fn full() -> Self {
        Self::all(RefreshOrigin::FULL_SCAN)
    }

    /// `rescan(full)`：全部在线卷；`full=true` 强制全量，否则手动增量刷新。
    pub fn rescan(full: bool) -> Self {
        if full {
            Self::all(RefreshOrigin::FULL_SCAN)
        } else {
            Self::all(RefreshOrigin::USER)
        }
    }

    /// 启动/后台恢复核对（`RefreshOrigin::RESUME`）：全部在线卷、非手动、不跑发现；
    /// 各卷走「USN replay 成功 → 增量；不可读 → spot_changes 抽查；无变化则跳过」。
    /// 供 M6 的自动后台刷新定时器使用。
    pub fn resume() -> Self {
        Self::all(RefreshOrigin::RESUME)
    }

    /// 指定盘符的 `scan --drive X [--full]`。
    pub fn drive(drive: &str, full: bool) -> Self {
        Self::for_drive(
            drive,
            if full {
                RefreshOrigin::FULL_SCAN
            } else {
                RefreshOrigin::USER
            },
        )
    }

    /// 添加变更路径（按 `origin` 是否含 `OPERATION` 决定进入 `objects` 或 `paths`）。
    pub fn with_paths(mut self, paths: &[String]) -> Self {
        if self.origin.operation() {
            self.objects.extend(paths.iter().cloned());
        } else {
            self.paths.extend(paths.iter().cloned());
        }
        self
    }

    /// 覆盖某卷的合成扫描根（测试用 `UpdateRequest.test_root`）。
    pub fn with_test_root(mut self, volume_id: &str, root: &str) -> Self {
        self.test_roots.insert(volume_id, root.to_owned());
        self
    }

    /// 是否为手动刷新请求。
    pub fn manual(&self) -> bool {
        self.origin.manual()
    }

    /// 是否为强制完整重扫。
    pub fn full_scan(&self) -> bool {
        self.origin.full()
    }

    /// 是否覆盖该卷。
    pub fn covers(&self, disk: &Volume) -> bool {
        if !disk.supported() || disk.id.is_empty() {
            return false;
        }
        match &self.confirmed_roots {
            Some(roots) => roots
                .get(&disk.id)
                .is_some_and(|root| ci_eq(root, &disk.root)),
            None => {
                self.volume == "*"
                    || ci_eq(&self.volume, &disk.id)
                    || drive_matches(&self.volume, &disk.root)
            }
        }
    }
}

/// 把 `F` / `f:` 规范成 `F:`；无法识别为盘符时原样返回（当作卷 Id）。
pub fn normalize_drive_spec(text: &str) -> String {
    let trimmed = text.trim();
    let bare = trimmed.strip_suffix(':').unwrap_or(trimmed);
    let mut chars = bare.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(letter), None, None) if letter.is_ascii_alphabetic() => {
            format!("{}:", letter.to_ascii_uppercase())
        }
        _ => trimmed.to_owned(),
    }
}

fn drive_matches(spec: &str, root: &str) -> bool {
    let normalized = normalize_drive_spec(spec);
    normalized.len() == 2 && root.len() >= 2 && ci_eq(&normalized, &root[..2])
}

fn push_unique(list: &mut Vec<String>, value: &str) {
    if !list.iter().any(|x| ci_eq(x, value)) {
        list.push(value.to_owned());
    }
}

fn extend_unique(list: &mut Vec<String>, values: &[String]) {
    for value in values {
        push_unique(list, value);
    }
}

fn merge_test_roots(target: &mut CiMap<String>, source: &CiMap<String>) {
    for (key, value) in source.iter() {
        target.insert(key, value.clone());
    }
}

/// 待核对/对象路径的规范化：`normalize` 后只保留盘符路径（去重、保留原始大小写）。
fn normalized_paths(paths: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in paths {
        let p = ntfs::normalize(raw);
        if paths::is_drive_path(&p) {
            push_unique(&mut out, &p);
        }
    }
    out
}

/// 刷新请求合并队列。
#[derive(Clone, Debug, Default)]
pub struct RefreshCoordinator {
    pending: Vec<ScanRequest>,
    sequence: i64,
}

impl RefreshCoordinator {
    /// 新建空队列。
    pub fn new() -> Self {
        Self::default()
    }

    /// 待处理请求数。
    pub fn count(&self) -> usize {
        self.pending.len()
    }

    /// 是否没有待处理请求。
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// 合并请求并入队，返回本次（或合并组）的序号。
    pub fn add(&mut self, request: ScanRequest) -> Result<i64> {
        if request.volume.trim().is_empty() {
            return Err(SpacelumeError::InvalidData("需要卷标识".to_owned()));
        }
        let request_paths = normalized_paths(&request.paths);
        let request_objects = normalized_paths(&request.objects);
        let existing = self.pending.iter().position(|x| {
            x.confirmed_roots.is_none() && (ci_eq(&x.volume, &request.volume) || x.volume == "*")
        });
        let idx = match existing {
            Some(idx) => idx,
            None => {
                let mut fresh = ScanRequest {
                    volume: request.volume.clone(),
                    origin: RefreshOrigin::empty(),
                    confirmed_roots: None,
                    paths: Vec::new(),
                    objects: Vec::new(),
                    discover: None,
                    test_roots: CiMap::new(),
                    sequence: 0,
                };
                if request.volume == "*" {
                    // 加入 "*" 请求时，所有没有 confirmed_roots 的待处理请求都并入这一条。
                    let mut absorbed: Vec<ScanRequest> = Vec::new();
                    let mut kept: Vec<ScanRequest> = Vec::new();
                    for item in self.pending.drain(..) {
                        if item.confirmed_roots.is_none() {
                            absorbed.push(item);
                        } else {
                            kept.push(item);
                        }
                    }
                    self.pending = kept;
                    for item in absorbed {
                        fresh.origin |= item.origin;
                        extend_unique(&mut fresh.paths, &item.paths);
                        extend_unique(&mut fresh.objects, &item.objects);
                        if let Some(value) = item.discover {
                            fresh.discover = Some(fresh.discover.unwrap_or(false) || value);
                        }
                        merge_test_roots(&mut fresh.test_roots, &item.test_roots);
                    }
                }
                self.pending.push(fresh);
                self.pending.len() - 1
            }
        };
        let entry = &mut self.pending[idx];
        entry.origin |= request.origin;
        entry.sequence = {
            self.sequence += 1;
            self.sequence
        };
        if let Some(value) = request.discover {
            entry.discover = Some(value);
        }
        merge_test_roots(&mut entry.test_roots, &request.test_roots);
        if request.origin.operation() {
            extend_unique(&mut entry.objects, &request_paths);
            extend_unique(&mut entry.objects, &request_objects);
        } else {
            extend_unique(&mut entry.paths, &request_paths);
            extend_unique(&mut entry.objects, &request_objects);
        }
        Ok(entry.sequence)
    }

    /// 指定卷与来源的便捷入队形式。
    pub fn add_volume(
        &mut self,
        volume: &str,
        origin: RefreshOrigin,
        paths: Option<&[String]>,
    ) -> Result<i64> {
        let mut request = ScanRequest::for_volume(volume, origin);
        if let Some(paths) = paths {
            request = request.with_paths(paths);
        }
        self.add(request)
    }

    /// 已确认多盘范围与任何普通刷新分开排队；范围完全相同的待处理请求会合并。
    pub fn add_confirmed(&mut self, roots: &CiMap<String>, full: bool) -> Result<i64> {
        if roots.is_empty() {
            return Err(SpacelumeError::InvalidData(
                "需要已确认的磁盘范围".to_owned(),
            ));
        }
        let same = self.pending.iter().position(|r| {
            r.confirmed_roots.as_ref().is_some_and(|existing| {
                existing.len() == roots.len()
                    && roots
                        .iter()
                        .all(|(key, value)| existing.get(key).is_some_and(|v| ci_eq(v, value)))
            })
        });
        if let Some(idx) = same {
            let entry = &mut self.pending[idx];
            if full {
                entry.origin = RefreshOrigin::FULL_SCAN;
            }
            return Ok(entry.sequence);
        }
        self.sequence += 1;
        let request = ScanRequest {
            volume: "*".to_owned(),
            origin: if full {
                RefreshOrigin::FULL_SCAN
            } else {
                RefreshOrigin::USER
            },
            confirmed_roots: Some(roots.clone()),
            paths: Vec::new(),
            objects: Vec::new(),
            discover: None,
            test_roots: CiMap::new(),
            sequence: self.sequence,
        };
        let seq = request.sequence;
        self.pending.push(request);
        Ok(seq)
    }

    /// 取优先级最高的待处理请求（同优先级按入队顺序）。
    pub fn take(&mut self) -> Option<ScanRequest> {
        if self.pending.is_empty() {
            return None;
        }
        let mut best = 0usize;
        for (idx, item) in self.pending.iter().enumerate().skip(1) {
            let best_priority = self.pending[best].origin.priority();
            if item.origin.priority() < best_priority {
                best = idx;
            }
        }
        Some(self.pending.remove(best))
    }

    /// 补齐缺失卷：`start` 中需要补齐（支持且 `generation == 0` 或 `index_error` 非空）的卷
    /// 依次交给 `dispatch`。只认本次 dispatch 的结果；卷不在、不再支持、根路径不符或同盘符的
    /// 新设备都不算成功。
    pub fn complete_missing(
        start: &Snapshot,
        current: &dyn Fn(&str) -> Option<Volume>,
        dispatch: &mut dyn FnMut(&Volume) -> RefreshOutcome,
    ) -> RefreshOutcome {
        let targets: Vec<(String, String)> = start
            .volumes
            .iter()
            .filter(|v| v.supported() && (v.generation == 0 || v.index_error.is_some()))
            .map(|v| (v.id.clone(), v.root.clone()))
            .collect();
        for (id, root) in targets {
            let Some(disk) = current(&id) else {
                return RefreshOutcome::Offline;
            };
            if !disk.supported() || !ci_eq(&disk.root, &root) {
                return RefreshOutcome::Offline;
            }
            let outcome = dispatch(&disk);
            if outcome != RefreshOutcome::Completed {
                return outcome;
            }
        }
        RefreshOutcome::Completed
    }

    /// 除 `active` 外的卷用上次成功发布的 `committed` 数据替换（保留已发布根与读数；
    /// 盘符变化时采纳新读数并要求重新核对）。
    pub fn for_volume(committed: &Snapshot, discovered: &Snapshot, active: &str) -> Snapshot {
        let mut next = discovered.copy();
        for prior in committed.volumes.iter().filter(|v| !ci_eq(&v.id, active)) {
            let Some(pos) = next.volumes.iter().position(|v| ci_eq(&v.id, &prior.id)) else {
                continue;
            };
            let current_online = next.volumes[pos].online;
            let current_root = next.volumes[pos].root.clone();
            let mut copy = prior.copy();
            if !current_online {
                copy.online = false;
            } else if !ci_eq(&copy.root, &current_root) {
                copy.adopt_space(&next.volumes[pos]);
                if copy.generation > 0 {
                    copy.needs_check = true;
                    copy.index_error = Some("盘符已变更，请重新核对".to_owned());
                }
            }
            next.volumes[pos] = copy;
        }
        Self::preserve_other_volumes(committed, next, Some(active))
    }

    /// 未活动且（`Whole` 或 `Generation > 0`）的卷，其应用根只使用上次成功发布的副本
    /// （新发现里同卷的根被移除，上次的根拷回；磁盘离线或根路径与当前卷根不符标 `historical`）。
    pub fn preserve_other_volumes(
        previous: &Snapshot,
        mut next: Snapshot,
        active: Option<&str>,
    ) -> Snapshot {
        let mut keep: CiSet = CiSet::new();
        for volume in &previous.volumes {
            if active.is_none_or(|a| !ci_eq(&volume.id, a))
                && (volume.whole || volume.generation > 0)
            {
                keep.insert(&volume.id);
            }
        }
        for app in &mut next.apps {
            app.roots.retain(|r| !keep.contains(&r.vol_id));
        }
        for old in &previous.apps {
            let copy: Vec<RootInfo> = old
                .roots
                .iter()
                .filter(|r| keep.contains(&r.vol_id))
                .map(RootInfo::copy)
                .collect();
            if copy.is_empty() {
                continue;
            }
            let target_idx = match next.apps.iter().position(|a| ci_eq(&a.id, &old.id)) {
                Some(idx) => idx,
                None => {
                    let mut target = old.copy();
                    target.roots.clear();
                    next.apps.push(target);
                    next.apps.len() - 1
                }
            };
            for mut root in copy {
                let ok = match next.volumes.iter().find(|d| ci_eq(&d.id, &root.vol_id)) {
                    Some(disk) => disk.online && ci_eq(&paths::root_of(&root.path), &disk.root),
                    None => false,
                };
                if !ok {
                    root.historical = true;
                }
                next.apps[target_idx].roots.push(root);
            }
        }
        next
    }
}

#[cfg(test)]
mod tests;
