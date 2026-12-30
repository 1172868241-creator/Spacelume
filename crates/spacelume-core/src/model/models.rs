//! 核心模型与 DTO：磁盘读数、包覆盖统计、卷修订对比、本应用占用、卷、应用位置、
//! 已安装应用、目录锚点、应用级偏好、快照与扫描进度。
//!
//! 数据约定（`docs/architecture.md` §11）：
//! - 可空 `string` → `String`（缺省空串）或 `Option<String>`（null 有语义时，如 `index_error`）；
//! - 时间/ticks 统一用 `i64`（100ns tick，自 0001-01-01 UTC 起），字段名/注释标明；
//! - JSON 字段名用 snake_case，反序列化区分大小写；v1 不读旧库/旧快照（`scope.md` §3）。
//! - 不参与 JSON 的字段用 `#[serde(skip)]`，反序列化时保持默认值。
//!
//! 范围（已砍功能相关，理由见 `docs/scope.md` §3）：
//! - 不含 `PrivateSpace` 隐私保护位置与历史趋势（`SpaceHistory`，v1 不建表）相关字段；
//! - 不含图标/缩略图字段与完整字素簇逻辑（`badge()` 为近似）；
//! - 不含 `Portable`/`DefaultData`/`Version` 等安装形态信息（数据目录见
//!   `architecture.md` §5.1）；本地时区格式化（`Time`/`Day`）留给展示层/查询层。

use sha2::{Digest, Sha256};

use super::ci::{ci_cmp, ci_eq, starts_with_ci};
use super::disk_breakdown::StoragePart;
use super::paths;
use crate::error::SpacelumeError;
use serde::{Deserialize, Serialize};

/// 静态工具：标题、稳定 ID、字节/时长格式化、文本清洗、错误短消息、JSON 读写。
///
/// 不含 `Portable`/`DefaultData`/`Version` 等安装形态信息；本地时区格式化交展示层
/// （模型时间统一为 ticks）。
pub struct Info;

impl Info {
    /// 产品名。
    pub const TITLE: &'static str = crate::APP_NAME;
    /// 更名前的应用名（仅用于识别更名前的本应用数据）。
    pub const LEGACY_TITLE: &'static str = "Windows 空间管理器";

    /// 稳定 ID：`SHA256(UTF8(value 大写))` 前 16 字节的小写 hex。
    pub fn id(value: &str) -> String {
        let mut hash = Sha256::new();
        hash.update(value.to_uppercase().as_bytes());
        let digest = hash.finalize();
        let mut out = String::with_capacity(32);
        for byte in digest.iter().take(16) {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }

    /// 字节数格式化：`None` → `"未核实"`；单位仍为 B 时用千分位整数；否则 `digits > 1` 用 `0.##`，
    /// 默认 `0.#`（最多 1 位小数，去掉尾随 0）。
    pub fn bytes(length: Option<i64>, digits: i32) -> String {
        let Some(len) = length else {
            return "未核实".to_owned();
        };
        const UNITS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
        let mut n = len as f64;
        let mut i = 0usize;
        while n.abs() >= 1024.0 && i < UNITS.len() - 1 {
            n /= 1024.0;
            i += 1;
        }
        let text = if i == 0 {
            group_thousands(n.round() as i64)
        } else if digits > 1 {
            trim_decimal(format!("{n:.2}"))
        } else {
            trim_decimal(format!("{n:.1}"))
        };
        format!("{text} {}", UNITS[i])
    }

    /// 带符号字节格式化：正数加 `+`。
    pub fn signed(b: i64) -> String {
        let prefix = if b > 0 { "+" } else { "" };
        format!("{prefix}{}", Self::bytes(Some(b), 1))
    }

    pub fn duration(ms: i64) -> String {
        if ms > 0 && ms < 1000 {
            return "不到 1 秒".to_owned();
        }
        let s = ms.max(0) / 1000;
        if s < 60 {
            return format!("{s} 秒");
        }
        if s < 3600 {
            let m = s / 60;
            let rem = s % 60;
            return if rem == 0 {
                format!("{m} 分")
            } else {
                format!("{m} 分 {rem} 秒")
            };
        }
        let h = s / 3600;
        let rem = s % 3600;
        if rem < 60 {
            format!("{h} 时")
        } else {
            format!("{h} 时 {} 分", rem / 60)
        }
    }

    /// 文本清洗：去控制字符与双向覆盖符（U+202E/U+202D）、去首尾空白、截断到 `max`。
    ///
    /// 截断按 Unicode 标量计数，不会把代理对切成孤立代理。
    pub fn clean(s: &str, max: usize) -> String {
        if s.trim().is_empty() {
            return String::new();
        }
        let filtered: String = s
            .chars()
            .filter(|c| !c.is_control() && *c != '\u{202e}' && *c != '\u{202d}')
            .collect();
        let trimmed = filtered.trim();
        trimmed.chars().take(max).collect()
    }

    /// 把错误换成简短中文。
    pub fn short_error(e: &SpacelumeError) -> String {
        match e {
            SpacelumeError::Io(io) => match io.kind() {
                std::io::ErrorKind::NotFound => "找不到该文件".to_owned(),
                std::io::ErrorKind::PermissionDenied => "没有访问权限".to_owned(),
                _ => Self::clean(&io.to_string(), 340),
            },
            SpacelumeError::InvalidData(msg)
            | SpacelumeError::Unsupported(msg)
            | SpacelumeError::NotFound(msg) => Self::clean(msg, 340),
            other => Self::clean(&other.to_string(), 340),
        }
    }

    /// JSON 序列化：中文不转义、无缩进；字段名用 snake_case（v1 不读旧库）。
    ///
    /// 失败返回 `Result`；嵌套深度由 serde_json 默认（128）约束。
    pub fn json<T: Serialize>(item: &T) -> Result<String, SpacelumeError> {
        serde_json::to_string(item)
            .map_err(|e| SpacelumeError::InvalidData(format!("JSON 内容无法写入：{e}")))
    }

    /// JSON 反序列化：空白串 → 「JSON 内容为空。」；解析失败 → 「JSON 内容无法读取。」。
    ///
    /// 字段名区分大小写，不接受旧 PascalCase 文档（v1 不读旧库）。
    pub fn read<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, SpacelumeError> {
        if json.trim().is_empty() {
            return Err(SpacelumeError::InvalidData("JSON 内容为空。".to_owned()));
        }
        serde_json::from_str(json)
            .map_err(|_| SpacelumeError::InvalidData("JSON 内容无法读取。".to_owned()))
    }
}

fn group_thousands(value: i64) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if negative {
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

fn trim_decimal(mut s: String) -> String {
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s
}

/// 容量读数 DTO（由 `win::disk_capacity` 填充）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskCapacity {
    pub caller_total: i64,
    pub reserved: Option<i64>,
    pub storage_reserve: Option<i64>,
    pub file_system_used: Option<i64>,
    pub caller_only: bool,
    pub native: bool,
    pub note: String,
}

impl DiskCapacity {
    /// 深拷贝。
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

/// 当前账户 WinRT 包覆盖统计（M3 填充）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PackageCoverage {
    /// 100ns tick（自 0001-01-01 UTC 起）。
    pub checked_at: i64,
    pub registered: i32,
    pub unreadable: i32,
    pub incomplete: bool,
    pub covered: i32,
    pub supplemental: i32,
    pub bytes: i64,
    pub files: i64,
}

impl PackageCoverage {
    /// 深拷贝。
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

/// 修订对比汇总（纯数据；对比计算由存储层提供）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VolumeChanges {
    pub from_generation: i64,
    pub from_revision: i64,
    /// 100ns tick（自 0001-01-01 UTC 起）。
    pub compared_at: i64,
    pub mode: String,
    pub new_files: i64,
    pub new_bytes: i64,
    pub gone_files: i64,
    pub gone_bytes: i64,
    pub moved: i64,
    pub reassigned: i64,
    pub reassigned_bytes: i64,
    pub resized: i64,
    pub resized_bytes: i64,
    pub covered_files: i64,
    pub covered_bytes: i64,
    pub reserved_change: Option<i64>,
    pub used_change: Option<i64>,
    pub pending_change: i64,
    pub scope_change: i64,
    pub comparable: bool,
}

impl VolumeChanges {
    /// 深拷贝。
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

/// 本应用自身数据目录占用（`ManagerFootprint`）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ManagerFootprint {
    pub at: i64,
    pub main: i64,
    pub index: i64,
    pub journals: i64,
    pub archives: i64,
    pub historical: i64,
    pub skipped: i32,
    pub already_counted: i64,
}

impl ManagerFootprint {
    /// 额外占用：`main + index + journals + archives + historical - already_counted`。
    ///
    /// 溢出或结果为负时返回 `None`（不 panic）。
    pub fn additional(&self) -> Option<i64> {
        let total = self
            .main
            .checked_add(self.index)?
            .checked_add(self.journals)?
            .checked_add(self.archives)?
            .checked_add(self.historical)?
            .checked_sub(self.already_counted)?;
        (total >= 0).then_some(total)
    }

    /// 深拷贝。
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

/// 卷模型：身份、容量读数、包覆盖/变化/占用、扫描状态与分类拆分。
///
/// 不含 `PrivateSpace` 隐私保护位置与历史趋势（`SpaceHistory`）相关字段；时间字段用 ticks 语义。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Volume {
    pub generation: i64,
    pub scan_workers: i32,
    pub journal: i64,
    pub cursor: i64,
    pub revision: i64,
    pub last_full: i64,
    pub capacity: Option<DiskCapacity>,
    pub packages: Option<PackageCoverage>,
    pub changes: Option<VolumeChanges>,
    pub footprint: Option<ManagerFootprint>,
    pub last_measured_used: Option<i64>,
    pub last_measured_reserve: Option<i64>,
    pub pending_bytes: i64,
    pub conflict_bytes: i64,
    pub unresolved_games: i64,
    pub deferred_folders: i32,
    pub index_root: String,
    pub rules_version: String,
    #[serde(skip)]
    pub needs_check: bool,
    #[serde(skip)]
    pub connection_pending: bool,
    #[serde(skip)]
    pub check_note: String,
    #[serde(skip)]
    pub change_count: i32,
    pub last_incremental: i64,
    pub last_scope_count: i32,
    #[serde(skip)]
    pub index_error: Option<String>,
    pub breakdown: Vec<StoragePart>,
    pub id: String,
    pub root: String,
    pub label: String,
    pub format: String,
    pub online: bool,
    pub removable: bool,
    pub total: i64,
    pub free: i64,
    pub available: i64,
    pub cluster: i64,
    pub last_seen: i64,
    /// 上次扫描/清理时间；100ns tick（自 0001-01-01 UTC 起），0 表示无。
    pub sweep_time: i64,
    pub shared: i64,
    pub shared_count: i64,
    pub other: i64,
    pub skipped: i64,
    pub measured: i64,
    pub files: i64,
    pub whole: bool,
    pub scan_error: Option<String>,
}

impl Volume {
    /// `generation == 0 && whole` 时视为旧版卷记录。
    pub fn legacy(&self) -> bool {
        self.generation == 0 && self.whole
    }

    /// 整卷容量是否已知（`capacity.caller_only != true`）。
    pub fn whole_volume_known(&self) -> bool {
        self.capacity.as_ref().map(|c| c.caller_only) != Some(true)
    }

    /// 整卷容量已知且 `generation > 0` 时的差值：`used - measured`，否则 `None`。
    pub fn difference(&self) -> Option<i64> {
        if self.whole_volume_known() && self.generation > 0 {
            Some(self.used() - self.measured)
        } else {
            None
        }
    }

    /// 已用空间：`total - (whole_volume_known ? free : available)`，下限 0。
    pub fn used(&self) -> i64 {
        let sub = if self.whole_volume_known() {
            self.free
        } else {
            self.available
        };
        self.total.saturating_sub(sub).max(0)
    }

    /// 展示名：卷根去除尾随 `\`；根为空时 `"?"`。
    pub fn name(&self) -> &str {
        if self.root.is_empty() {
            "?"
        } else {
            self.root.trim_end_matches('\\')
        }
    }

    /// 展示文本：在线为「名称  可用空间 可用」，离线为「名称  已离线」。
    pub fn text(&self) -> String {
        if self.online {
            format!(
                "{}  {} 可用",
                self.name(),
                Info::bytes(Some(self.available), 1)
            )
        } else {
            format!("{}  已离线", self.name())
        }
    }

    /// 是否支持变更跟踪：在线、未在等待连接、且文件系统为 NTFS（大小写不敏感）。
    pub fn supported(&self) -> bool {
        self.online && !self.connection_pending && ci_eq(&self.format, "NTFS")
    }

    /// 是否允许变更跟踪：`supported()` 且不是可移动磁盘。
    pub fn can_change(&self) -> bool {
        self.supported() && !self.removable
    }

    /// 深拷贝（包括容量读数、包覆盖、变化、占用与分类拆分）。
    pub fn copy(&self) -> Self {
        self.clone()
    }

    /// 用 `now` 更新容量与挂载相关的可变字段。
    pub fn adopt_space(&mut self, now: &Volume) {
        self.capacity = now.capacity.clone();
        self.label = now.label.clone();
        self.root = now.root.clone();
        self.format = now.format.clone();
        self.total = now.total;
        self.free = now.free;
        self.available = now.available;
        self.cluster = now.cluster;
        self.online = now.online;
        self.last_seen = now.last_seen;
        self.removable = now.removable;
    }
}

/// 应用位置（根）的扫描与归属信息。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RootInfo {
    pub path: String,
    pub vol_id: String,
    pub role: String,
    pub source: String,
    pub manual: bool,
    pub from_index: bool,
    pub source_path: String,
    pub confirmed_identity: String,
    pub requires_review: bool,
    pub bytes: Option<i64>,
    pub logical: i64,
    pub count: i64,
    pub skip: i64,
    pub link_count: i64,
    pub status: String,
    pub scanned: i64,
    pub historical: bool,
}

impl Default for RootInfo {
    fn default() -> Self {
        Self {
            path: String::new(),
            vol_id: String::new(),
            role: "应用本体".to_owned(),
            source: String::new(),
            manual: false,
            from_index: false,
            source_path: String::new(),
            confirmed_identity: String::new(),
            requires_review: false,
            bytes: None,
            logical: 0,
            count: 0,
            skip: 0,
            link_count: 0,
            status: "待扫描".to_owned(),
            scanned: 0,
            historical: false,
        }
    }
}

impl RootInfo {
    /// 深拷贝（字段均为值/字符串，Clone 即深拷贝）。
    pub fn copy(&self) -> Self {
        self.clone()
    }

    /// 大小展示文本（`Info::bytes(bytes, 1)`）。
    pub fn size(&self) -> String {
        Info::bytes(self.bytes, 1)
    }

    /// 盘符：路径超过 2 个字符时取前 2 个字符，否则 `"位置未知"`。
    pub fn drive(&self) -> String {
        if self.path.chars().count() > 2 {
            self.path.chars().take(2).collect()
        } else {
            "位置未知".to_owned()
        }
    }

    /// 清空测量值并恢复待扫描。
    pub fn reset(&mut self) {
        self.bytes = None;
        self.count = 0;
        self.logical = 0;
        self.link_count = 0;
        self.skip = 0;
        self.status = "待扫描".to_owned();
        self.historical = false;
        self.scanned = 0;
    }
}

/// 已安装应用/游戏条目：身份、来源、位置与估算大小。
///
/// 不含图标/缩略图字段；`badge()` 近似为「首字符大写」。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Installed {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub kind: String,
    pub source: String,
    pub exe: String,
    pub package_family: String,
    pub steam_id: String,
    pub note: String,
    pub estimate: Option<i64>,
    pub roots: Vec<RootInfo>,
    pub keys: Vec<String>,
    pub discovered: i64,
    pub only_manual: bool,
    pub offline: bool,
    pub background: bool,
}

impl Default for Installed {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            publisher: String::new(),
            version: String::new(),
            kind: "桌面应用".to_owned(),
            source: String::new(),
            exe: String::new(),
            package_family: String::new(),
            steam_id: String::new(),
            note: String::new(),
            estimate: None,
            roots: Vec::new(),
            keys: Vec::new(),
            discovered: 0,
            only_manual: false,
            offline: false,
            background: false,
        }
    }
}

impl Installed {
    /// 展示字形：取名称首字符大写，空名 → `"?"`。
    ///
    /// 只取首字符（不按完整字素簇，组合字符与 ZWJ emoji 只取第一个标量）；
    /// 仅用于 UI 字形徽章（没有可用本机图标或图片加载失败时的兜底；图标解析见 `artwork`）。
    pub fn badge(&self) -> String {
        if self.name.is_empty() {
            return "?".to_owned();
        }
        self.name
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect::<String>())
            .unwrap_or_else(|| "?".to_owned())
    }

    /// 深拷贝（Roots/Keys 各自复制）。
    pub fn copy(&self) -> Self {
        self.clone()
    }

    /// 选出符合条件的位置：`volume` 为空或与位置卷匹配；默认排除历史位置，`history = true` 时包含。
    pub fn selected<'a>(
        &'a self,
        volume: Option<&'a str>,
        history: bool,
    ) -> impl Iterator<Item = &'a RootInfo> + 'a {
        let want = volume.unwrap_or("");
        self.roots.iter().filter(move |x| {
            (want.is_empty() || ci_eq(&x.vol_id, want)) && (history || !x.historical)
        })
    }

    /// 指定卷（或全部卷）且满足 `history` 规则的已知字节合计；无任何已知字节 → `None`。
    pub fn size_on<'a>(&'a self, volume: Option<&'a str>, history: bool) -> Option<i64> {
        let mut total = 0i64;
        let mut found = false;
        for r in self.selected(volume, history) {
            if let Some(bytes) = r.bytes {
                total = total.saturating_add(bytes);
                found = true;
            }
        }
        found.then_some(total)
    }

    /// 所选位置是否存在缺口：跳过字节、字节未知、历史位置或角色为「已知主程序」。
    pub fn has_gap<'a>(&'a self, volume: Option<&'a str>) -> bool {
        self.selected(volume, true)
            .any(|r| r.skip > 0 || r.bytes.is_none() || r.historical || r.role == "已知主程序")
    }

    /// 是否位于该卷：`volume` 为空或任一位置在该卷上。
    pub fn on(&self, volume: &str) -> bool {
        volume.is_empty() || self.roots.iter().any(|r| ci_eq(&r.vol_id, volume))
    }
}

/// 目录锚点：位置、卷与所属实体的对应关系。
///
/// 捕获在存储层完成：`store::db::capture_anchor` 用 `win::ntfs`
/// 的安全只读函数校验并生成锚点；本类型只承载数据。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderAnchor {
    pub path: String,
    pub volume: String,
    pub entity: String,
}

impl FolderAnchor {
    /// 深拷贝。
    pub fn copy(&self) -> Self {
        self.clone()
    }

    /// 在线卷 + 盘符路径 → 卷当前根 + 原路径尾巴；卷不在线或路径非盘符绝对路径 → `None`。
    pub fn mapped(&self, volumes: &[Volume]) -> Option<String> {
        let disk = volumes
            .iter()
            .find(|v| v.online && ci_eq(&v.id, &self.volume))?;
        if !paths::is_drive_path(&self.path) {
            return None;
        }
        Some(format!("{}{}", disk.root, &self.path[3..]))
    }
}

/// 应用级偏好（手动位置/标签/排除等）。
///
/// 注：`portable` 是手动位置偏好字段，与安装形态无关。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preference {
    pub id: String,
    pub tags: String,
    pub keep: bool,
    pub excluded: bool,
    pub always: bool,
    pub portable: bool,
    pub manual_name: String,
    pub manual_exe: String,
    pub process_link: Option<FolderAnchor>,
    pub folders: Vec<String>,
    pub anchors: Vec<FolderAnchor>,
}

impl Preference {
    /// 移除 Folders 中已不存在的锚点，并为新增位置调用 `capture` 捕获锚点。
    ///
    /// `capture` 由调用方注入（实现见 `store::db::capture_anchor`）；失败以 `Result` 返回。
    pub fn bind_added<F>(&mut self, mut capture: F) -> Result<(), SpacelumeError>
    where
        F: FnMut(&str) -> Result<FolderAnchor, SpacelumeError>,
    {
        self.anchors
            .retain(|a| self.folders.iter().any(|f| paths::same(&a.path, f)));
        for f in &self.folders {
            if !self.anchors.iter().any(|a| paths::same(&a.path, f)) {
                let anchor = capture(f)?;
                self.anchors.push(anchor);
            }
        }
        Ok(())
    }

    /// 标签列表：按 `, ， ; ； 、 \r \n` 切分（丢弃空段）→ `Info::clean(x, 35)` → 去空 →
    /// 大小写不敏感去重（保序）→ 最多 20 个。
    pub fn tag_list(&self) -> Vec<String> {
        let mut seen = super::ci::CiSet::new();
        let mut out = Vec::new();
        for piece in self
            .tags
            .split([',', '，', ';', '；', '、', '\r', '\n'])
            .filter(|x| !x.is_empty())
        {
            let cleaned = Info::clean(piece, 35);
            if cleaned.is_empty() || !seen.insert(&cleaned) {
                continue;
            }
            out.push(cleaned);
            if out.len() == 20 {
                break;
            }
        }
        out
    }

    /// 深拷贝（Folders/ProcessLink/Anchors）。
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

/// 磁盘空间快照：卷列表、已安装应用、保存时间与警告。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Snapshot {
    pub volumes: Vec<Volume>,
    pub apps: Vec<Installed>,
    /// 100ns tick（自 0001-01-01 UTC 起）。
    pub saved: i64,
    pub duration_ms: i64,
    pub warnings: Vec<String>,
    pub whole: bool,
    pub discovery_only: bool,
}

impl Snapshot {
    /// 保存时间戳：`saved > 0` 时返回该 ticks，否则 `None`。
    pub fn stamp(&self) -> Option<i64> {
        (self.saved > 0).then_some(self.saved)
    }

    /// 深拷贝（Volumes/Apps/Warnings）。
    pub fn copy(&self) -> Self {
        self.clone()
    }

    /// 按应用 id（不区分大小写）取首个。
    pub fn get(&self, id: &str) -> Option<&Installed> {
        self.apps.iter().find(|a| ci_eq(id, &a.id))
    }

    /// 按卷 id（不区分大小写）取首个。
    pub fn drive(&self, id: &str) -> Option<&Volume> {
        self.volumes.iter().find(|a| ci_eq(id, &a.id))
    }

    /// 用当前实际卷列表刷新快照的在线状态、容量读数与位置历史标记。
    ///
    /// 不涉及历史趋势汇总（`SpaceHistory` 不在范围内）；路径比较与卷根用 `model::paths`
    /// 的纯函数。
    ///
    /// 卷身份以 `id`（卷 GUID + 序列号）为准，盘符只是当前挂载点：同一盘符（`root`）可先后
    /// 被多个卷复用（如两块移动硬盘轮流插成 G:），每个卷的缓存与索引按 Id 独立保留在快照/索引库中，
    /// 仅当前实际挂载的卷 `online=true`；未连接的卷标 `online=false` 保留缓存，重插回来可复用增量。
    /// 快照中允许同一盘符存在多条卷记录（一个在线 + 多个离线缓存），由查询层只展示/统计当前在线卷，
    /// 并隐藏被在线卷遮蔽的离线缓存，避免同名 `G:` 重复或新旧数据混淆。
    pub fn refresh_online(&mut self, actual: &[Volume]) {
        for disk in &mut self.volumes {
            disk.connection_pending = false;
            let now = actual.iter().find(|d| ci_eq(&d.id, &disk.id));
            match now {
                None => disk.online = false,
                Some(now) => {
                    let was_online = disk.online;
                    disk.adopt_space(now);
                    if disk.generation > 0
                        && !disk.index_root.is_empty()
                        && !paths::same(&paths::root_of(&disk.index_root), &disk.root)
                    {
                        disk.index_error = Some("盘符已变更，请重新核对".to_owned());
                        disk.needs_check = true;
                    } else if !was_online && disk.generation > 0 {
                        disk.needs_check = true;
                        disk.check_note = "磁盘重新连接，显示上次结果".to_owned();
                    }
                }
            }
        }
        for disk in actual {
            if self.drive(&disk.id).is_none() {
                self.volumes.push(disk.copy());
            }
        }
        for app in &mut self.apps {
            for root in &mut app.roots {
                let disk = self.volumes.iter().find(|d| ci_eq(&d.id, &root.vol_id));
                let Some(disk) = disk else {
                    root.historical = true;
                    continue;
                };
                if !disk.online {
                    root.historical = true;
                    continue;
                }
                if root.path.chars().count() >= 3 && !starts_with_ci(&root.path, &disk.root) {
                    root.historical = true;
                }
            }
        }
        // 稳定排序：在线优先，其次按根路径（大小写不敏感）。
        self.volumes.sort_by(|a, b| {
            b.online
                .cmp(&a.online)
                .then_with(|| ci_cmp(&a.root, &b.root))
        });
    }
}

/// 扫描/发现进度回报。
///
/// `caption` 缺省为空串（展示层按空串处理）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProgressInfo {
    pub stage: String,
    pub detail: String,
    pub caption: String,
    pub count: i64,
    pub bytes: i64,
    pub progress: Option<f64>,
}

#[cfg(test)]
mod tests;
