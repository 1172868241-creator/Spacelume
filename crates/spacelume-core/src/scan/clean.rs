//! 清理名单候选规则 + 选中项导出 CSV（M4）。
//!
//! 行为真源：`docs/scope.md` §4.5.1（规则表与阈值）、`docs/architecture.md` §6/§7
//! （`list_clean_candidates` / `export_clean_list`）、`docs/design.md` §3.6。
//!
//! # 规则口径（写死；阈值集中在下方常量区，改前先改 `docs/scope.md` §4.5.1 规则表与单测）
//!
//! 同一路径只出一条候选，优先级 **C2 > C3 > C4 > C1**：
//!
//! | 编号 | 命中条件 | `note` |
//! |---|---|---|
//! | C2 | 文件位于临时/缓存类祖先目录，且 `bytes >= 20 MiB`；不看分类 | `临时 / 缓存` |
//! | C3 | 位于下载（分类为下载，或祖先目录段为 `Downloads`/`下载`），扩展名为 `.exe/.msi/.zip/.7z/.rar/.iso`（大小写不敏感），且修改时间严格早于 180 天前 | `旧安装包` |
//! | C4 | **仅**分类为「下载」（不认目录名），且 `bytes >= 100 MiB` | `下载大文件` |
//! | C1 | 其它用户文件：`bytes >= 100 MiB`，固定分类不属于 `Windows 系统`/`应用`/`游戏`/`其他已用`，且不在**当前系统盘**根下的 `Windows`、`Program Files*`、`ProgramData` 之下 | `大文件` |
//!
//! - **目录名**：只检查文件所在目录的祖先目录段（不含盘符/根、不含文件名本身），
//!   按 `\` 与 `/` 分段，Windows 语义大小写不敏感；不含盘符名（`C:\` 根不是目录名）。
//! - **临时/缓存类目录**（C2）：祖先目录段名含 `Temp`、`Cache`（`.cache` 已被 `Cache` 覆盖）
//!   或中文 `缓存`（子串、大小写不敏感）；或命中 [`is_package_cache_dir`] 的 pip/npm 缓存段名
//!   （见该函数注释与测试）。
//! - **位于下载**：C3 看 `Kind::category(decision.kind) == 下载`，或任一祖先目录段名等于
//!   `Downloads` / `下载`（整段精确匹配、大小写不敏感，`MyDownloads` 不算）；C4 只认分类
//!   （目录名 `Downloads`/`下载` 但分类不是下载的 ≥100 MiB 文件不触发 C4，按后续规则落到 C1
//!   或不出）。`docs/scope.md` §4.5.1：C3 的括号回退不推广到 C4。
//! - **系统路径排除**（仅 C1）：整条路径在**当前系统盘**（运行时按 `SystemDrive` →
//!   `SystemRoot`/`WINDIR` 解析盘符，缺省 `C:`；不写死 C 盘，见 [`current_system_drive`]）根下的
//!   `Windows`（含子路径）、以 `Program Files` 开头的目录（`Program Files`、`Program Files (x86)`、
//!   `Program Files (Arm)` 等）或 `ProgramData` 之下；按第一级目录段边界判断
//!   （`<系统盘>:\Windows.old`、`<系统盘>:\ProgramData2` 不算）。其他盘符的同名目录不排除
//!   （如系统盘为 `C:` 时的 `D:\Windows`，或系统盘为 `D:` 时的 `C:\Windows`——可能是旧安装或用户数据），
//!   也不排除整个系统盘。C2/C3/C4 不受该排除影响。
//! - **分类**：分类过滤的展示名统一走 [`Kind::category`]（原始索引值 → 固定 13 类；`待确认`、
//!   `共享占用`、`占用差额`/空/未知 → `其他已用`）。
//! - **时间基准**：C3 的“早于 180 天前”以 **调用 [`list_candidates`] 时的当前系统时间**
//!   （`SystemTime::now()` 的 Unix 秒，向下取整）为基准，不使用快照 `scanned_at`；测试通过
//!   [`classify_entries`] 注入固定 `now_unix_secs`。条目修改时间取 `entry.changed`
//!   （FILETIME 100ns 刻度）换算的 Unix 秒（`div_euclid`，向下取整）。边界：恰好 180 天前
//!   **不命中**（严格 `<`），早 1 秒命中。
//! - **大小边界**：`>= 20 MiB` / `>= 100 MiB` 命中（恰好阈值命中）；`MiB = 1024 * 1024`。
//! - **仅当前在线卷**：只取快照里 `online=true` 的卷的当前 `head` 代；离线卷（含同盘符另一块盘的缓存）
//!   不产生清理候选；`folder = 0`、`skip IS NULL`、`bill > 0` 的普通
//!   已计费文件（与 `ReadStore::charged_files` 同一 FROM/JOIN/WHERE 口径）；同一实体的硬链接
//!   别名 `bill = 0`，不会被列出/重复计数；不读取磁盘文件、不做实时身份核对，列表就是 DB 快照。
//! - **排序**：按 `bytes` 降序；同大小按规范 `path` 的 `ci_cmp`（大小写不敏感）升序；若仍相等
//!   按原始 `path` 字节序升序（结果确定、可预测）。去重按归一化路径（`paths::normalize` 后
//!   再大小写不敏感），同路径重复条目以先出现者为准。
//!
//! # 导出 CSV（`docs/architecture.md` §7）
//!
//! `export_csv` 只读 DB 元数据，只写用户指定的 `save_path`（从不触碰候选文件本身）。
//! - `selected` 为空、`save_path` 非绝对路径/为空/是已存在目录/父目录不存在、任一选中路径
//!   归一后不在当前候选内 → 中文 `InvalidData` 错误，不创建/不覆盖任何文件。
//! - 匹配用 `paths::normalize`（盘符绝对路径、`\`/`/` 等价、盘符大写、解析 `.`/`..`、去尾随
//!   分隔符）再交给 `CiMap` 做大小写不敏感比较；输出用候选的规范 `path`/`bytes`/`note`。
//! - 输出顺序按当前候选列表顺序（与列表显示一致），不按勾选顺序；重复勾选同一路径只出一行。
//! - 文件内容与前端 `frontend/src/lib/data.ts` 的 `buildCleanCsv` 示例保持同一格式：
//!   UTF-8 BOM（`\u{feff}`，只写一次）+ 表头 `路径,大小(GiB),说明`；每条记录
//!   `"path",size,"note"`（`path`/`note` 恒用双引号包裹，字段内的 `"` 写成 `""`；逗号、
//!   CR/LF 原样保留在引号内；Windows 反斜杠不转义）；记录之间以 `\r\n` 分隔，最后一条记录后
//!   不再追加行尾（RFC 4180 允许）。
//! - 大小 GiB = `bytes as f64 / 1024^3`，`format!("{:.2}", ...)` 保留 2 位小数（Rust 的
//!   就近舍入、ties-to-even；如 0.125 GiB → `0.12`、0.375 GiB → `0.38`）。
//! - 写入采用“同目录唯一临时文件 → 写全 → flush/sync → `rename` 覆盖目标”的原子替换；
//!   任何失败都清理自己创建的临时文件并返回错误，已有目标文件不会被改坏/截断，不留下半截文件。
//!
//! # 分层结构
//! 1. 纯函数规则层：[`classify_entries`]（输入合成/DB 条目 + `now`，不依赖 DB、时钟、文件系统）；
//! 2. DB 读取层：[`list_candidates`]（只读 [`ReadStore`] 快照）；
//! 3. CSV 导出层：[`export_csv`]（校验 → 选取 → [`render_csv`] → 原子写）。

mod cache_folders;
pub use cache_folders::list_cache_folders;

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::classify::Kind;
use crate::error::{Result, SpacelumeError};
use crate::model::ci::{CiMap, ci_cmp, ci_eq, contains_ci, starts_with_ci};
use crate::model::paths;
use crate::query::CleanCandidate;
use crate::store::ReadStore;

// ---------------------------------------------------------------------------
// 常量区（`docs/scope.md` §4.5.1：改阈值前先改规则表与对应单测）
// ---------------------------------------------------------------------------

/// 1 MiB = 1024 × 1024 字节。
const MIB: u64 = 1024 * 1024;
/// 1 GiB = 1024 MiB；仅用于 CSV 的 GiB 展示换算。
const GIB: u64 = 1024 * MIB;

/// C2：临时/缓存类目录下文件的最小大小（`>=` 命中）。
const CACHE_MIN_BYTES: u64 = 20 * MIB;
/// C4 / C1：大文件最小大小（`>=` 命中）。
const LARGE_MIN_BYTES: u64 = 100 * MIB;

/// C3：旧安装包的年龄阈值（天）；严格早于“现在 − 该天数”才命中。
const OLD_INSTALLER_AGE_DAYS: i64 = 180;
/// 每天的秒数。
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
/// C3：年龄阈值（秒）。
const OLD_INSTALLER_AGE_SECS: i64 = OLD_INSTALLER_AGE_DAYS * SECONDS_PER_DAY;

/// C3：旧安装包扩展名（含前导点；比较时大小写不敏感）。
const OLD_INSTALLER_EXTENSIONS: [&str; 6] = [".exe", ".msi", ".zip", ".7z", ".rar", ".iso"];

/// C2 命中的缓存目录名：祖先目录段名含这些子串（大小写不敏感；`.cache` 已含于 `cache`）。
const CACHE_DIR_KEYWORDS: [&str; 3] = ["temp", "cache", "缓存"];

/// pip/npm 缓存目录：这些祖先目录段的**整段名**（大小写不敏感）视为缓存目录。
///
/// 覆盖常见形式：`pip`、`pip-cache`、`pip_cache`、`pipcache`、`npm-cache`、`npm_cache`、
/// `npmcache`、`_cacache`（npm 内容寻址缓存目录，`npm-cache\_cacache` 的 `npm-cache`
/// 与 `_cacache` 两段各自命中）。另有 [`is_package_cache_dir`] 中的 `pip\cache` /
/// `npm\cache` / `npm\_cacache` 两段组合。只按完整段名或明确相邻组合判断，**不在整条路径上
/// 做 `pip`/`npm` 子串搜索**：`...\pipeline\...`、`...\pip-docs\...`、`...\npmlogs\...` 不算。
const PACKAGE_CACHE_DIR_NAMES: [&str; 8] = [
    "pip",
    "pip-cache",
    "pip_cache",
    "pipcache",
    "npm-cache",
    "npm_cache",
    "npmcache",
    "_cacache",
];

/// C1 排除的固定分类展示名：`Windows 系统` / `应用` / `游戏` / `其他已用`。
const C1_EXCLUDED_CATEGORIES: [&str; 4] = [
    Kind::CATEGORY_WINDOWS_SYSTEM,
    Kind::CATEGORY_APPS,
    Kind::CATEGORY_GAMES,
    Kind::CATEGORY_OTHER_USED,
];

/// C1 系统路径排除：仅当前系统盘第一级目录段等于该名称（含全部子路径）。
const C1_EXCLUDED_SYSTEM_ROOT_DIRS: [&str; 2] = ["Windows", "ProgramData"];
/// C1 系统路径排除：仅当前系统盘第一级目录段以该前缀开头（`Program Files*`）。
const C1_PROGRAM_FILES_PREFIX: &str = "Program Files";

/// 候选 `note` 文案（`docs/scope.md` §4.5.1 四个固定值）。
const NOTE_TEMP_CACHE: &str = "临时 / 缓存";
const NOTE_OLD_INSTALLER: &str = "旧安装包";
const NOTE_DOWNLOAD_LARGE: &str = "下载大文件";
const NOTE_LARGE: &str = "大文件";

/// 导出 CSV 表头（`docs/architecture.md` §7 / `docs/design.md` §3.6）。
const CSV_HEADER: &str = "路径,大小(GiB),说明";
/// CSV 记录分隔符（RFC 4180 常见形态）。
const CSV_RECORD_SEPARATOR: &str = "\r\n";
/// UTF-8 BOM（U+FEFF；UTF-8 字节为 EF BB BF）。
const UTF8_BOM: char = '\u{feff}';

/// FILETIME 每刻度 = 100ns。
const FILETIME_TICKS_PER_SECOND: i64 = 10_000_000;
/// FILETIME 纪元（1601-01-01 UTC）与 Unix 纪元（1970-01-01 UTC）之间的秒差。
const FILETIME_UNIX_EPOCH_SECS: i64 = 11_644_473_600;

// ---------------------------------------------------------------------------
// 纯函数规则层
// ---------------------------------------------------------------------------

/// 规则层的合成/DB 条目（已具备“普通已计费文件”资格；资格由 SQL 与调用方保证）。
#[derive(Debug, Clone, PartialEq, Eq)]
struct EntryFacts {
    /// 规范完整路径（父目录 `p.dir` + 文件名）。
    path: String,
    /// 计费字节（`entry.bytes`）。
    bytes: u64,
    /// 原始分类索引值（`decision.kind`；未知/空 → `其他已用`）。
    category: String,
    /// 修改时间：Unix 秒（`entry.changed` 换算；未知用 `i64::MAX` 表示“不旧”）。
    modified_unix_secs: i64,
}

/// Windows 路径分段结果（纯字符串，仅用于规则判断）。
#[derive(Debug, Clone, PartialEq, Eq)]
struct PathParts<'a> {
    /// 盘符（仅当路径以 `X:` 开头；小写 ASCII；根/盘符本身不算目录名）。
    drive: Option<u8>,
    /// 祖先目录段（不含盘符/根、不含文件名）。
    dirs: Vec<&'a str>,
}

/// 按 `\` 与 `/` 拆 Windows 路径；检查目录名时只看 `dirs`（祖先目录段），不含文件名。
fn split_path(path: &str) -> PathParts<'_> {
    let bytes = path.as_bytes();
    let (drive, rest) = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        (Some(bytes[0].to_ascii_lowercase()), &path[2..])
    } else {
        (None, path)
    };
    let segments: Vec<&str> = rest
        .split(['\\', '/'])
        .filter(|segment| !segment.is_empty())
        .collect();
    let dirs = match segments.split_last() {
        Some((_, head)) => head.to_vec(),
        None => Vec::new(),
    };
    PathParts { drive, dirs }
}

/// C2：目录段名是否属临时/缓存类（`Temp`/`Cache`/`缓存` 子串，大小写不敏感）。
fn is_temp_or_cache_dir_name(name: &str) -> bool {
    CACHE_DIR_KEYWORDS
        .iter()
        .any(|keyword| contains_ci(name, keyword))
}

/// C2 的 pip/npm 缓存目录判定（按祖先目录段的完整名称或明确相邻组合，大小写不敏感）。
///
/// - 单段整名命中 [`PACKAGE_CACHE_DIR_NAMES`]：`pip`、`pip-cache`、`pip_cache`、`pipcache`、
///   `npm-cache`、`npm_cache`、`npmcache`、`_cacache`（如 `pip\Cache`、`npm-cache\_cacache`）；
/// - 明确相邻组合：`pip\cache`、`npm\cache`、`npm\_cacache`（`pip\cache` 也会被通用 `Cache`
///   规则命中；组合分支把 pip/npm 缓存布局显式写出来）；
/// - 不做整条路径的子串搜索：`pipeline`、`pip-docs`、`npmlogs` 之类的段名不命中。
fn is_package_cache_dir(dirs: &[&str]) -> bool {
    for (index, dir) in dirs.iter().enumerate() {
        if PACKAGE_CACHE_DIR_NAMES
            .iter()
            .any(|candidate| ci_eq(dir, candidate))
        {
            return true;
        }
        if let Some(next) = dirs.get(index + 1)
            && (ci_eq(dir, "pip") || ci_eq(dir, "npm") || ci_eq(dir, "npm-cache"))
            && (ci_eq(next, "cache") || ci_eq(next, "_cacache") || ci_eq(next, "cacache"))
        {
            return true;
        }
    }
    false
}

/// C2：文件是否位于临时/缓存类祖先目录（`Temp`/`Cache`/`缓存` 子串或 pip/npm 缓存目录段）。
fn is_in_temp_or_cache_directory(parts: &PathParts<'_>) -> bool {
    parts
        .dirs
        .iter()
        .any(|name| is_temp_or_cache_dir_name(name))
        || is_package_cache_dir(&parts.dirs)
}

/// 分类是否为「下载」（经固定分类映射，兼容原始索引值 `下载与安装包` 与展示名 `下载`）。
fn is_download_category(category: &str) -> bool {
    Kind::category(category) == Kind::CATEGORY_DOWNLOADS
}

/// C3 的「位于下载」：分类为下载，或祖先目录链中有整段名为 `Downloads`/`下载` 的目录。
///
/// 仅 C3 使用；C4 只认分类（[`is_download_category`]），不认目录名。
fn is_in_download_directory_or_category(category: &str, parts: &PathParts<'_>) -> bool {
    is_download_category(category)
        || parts
            .dirs
            .iter()
            .any(|name| ci_eq(name, "Downloads") || ci_eq(name, "下载"))
}

/// C3：文件名扩展名是否在旧安装包列表内（大小写不敏感；只看最后一段的最后一个 `.` 之后）。
fn has_old_installer_extension(path: &str) -> bool {
    let extension = paths::extension(path);
    OLD_INSTALLER_EXTENSIONS
        .iter()
        .any(|candidate| extension.eq_ignore_ascii_case(candidate))
}

/// 修改时间是否严格早于 `now - OLD_INSTALLER_AGE_SECS`（恰好 180 天前不算；未来时间不算）。
fn is_older_than_installer_threshold(modified_unix_secs: i64, now_unix_secs: i64) -> bool {
    now_unix_secs.saturating_sub(modified_unix_secs) > OLD_INSTALLER_AGE_SECS
}

/// C1：是否在当前系统盘（`system_drive` 为小写 ASCII 盘符）的系统目录下
/// （`<盘>:\Windows`、`<盘>:\Program Files*`、`<盘>:\ProgramData`，含子路径）。
///
/// 只看 `system_drive` 对应的盘（盘符不区分大小写）第一级祖先目录段；其他盘符不排除；
/// `<盘>:\Windows.old`、`<盘>:\ProgramData2` 等不同目录名不排除。
fn is_system_drive_system_path(parts: &PathParts<'_>, system_drive: u8) -> bool {
    if parts.drive != Some(system_drive) {
        return false;
    }
    let Some(first) = parts.dirs.first() else {
        return false;
    };
    C1_EXCLUDED_SYSTEM_ROOT_DIRS
        .iter()
        .any(|name| ci_eq(first, name))
        || starts_with_ci(first, C1_PROGRAM_FILES_PREFIX)
}

/// 解析系统盘盘符（小写 ASCII）：优先 `SystemDrive`（`D:` 或 `D`），否则取 `SystemRoot`/`WINDIR`
/// 的盘符（`E:\Windows`），都非法/缺失时回退 `C`。纯函数便于单测注入环境值。
fn system_drive_from_values(
    system_drive: Option<&std::ffi::OsStr>,
    system_root: Option<&std::ffi::OsStr>,
    windir: Option<&std::ffi::OsStr>,
) -> u8 {
    fn parse_system_drive(value: &std::ffi::OsStr) -> Option<u8> {
        let text = value.to_str()?.trim();
        let bytes = text.as_bytes();
        let first = *bytes.first()?;
        if !first.is_ascii_alphabetic() {
            return None;
        }
        match bytes.get(1) {
            None | Some(b':') => Some(first.to_ascii_lowercase()),
            _ => None,
        }
    }
    fn parse_system_root(value: &std::ffi::OsStr) -> Option<u8> {
        let text = value.to_str()?.trim();
        let bytes = text.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            Some(bytes[0].to_ascii_lowercase())
        } else {
            None
        }
    }

    system_drive
        .and_then(parse_system_drive)
        .or_else(|| system_root.and_then(parse_system_root))
        .or_else(|| windir.and_then(parse_system_root))
        .unwrap_or(b'c')
}

/// 当前系统盘盘符（小写 ASCII）。`SystemDrive`/`SystemRoot`/`WINDIR` 均由系统设置，读取不到时回退 C。
fn current_system_drive() -> u8 {
    let system_drive = std::env::var_os("SystemDrive");
    let system_root = std::env::var_os("SystemRoot");
    let windir = std::env::var_os("WINDIR");
    system_drive_from_values(
        system_drive.as_deref(),
        system_root.as_deref(),
        windir.as_deref(),
    )
}

/// 单条条目按 **C2 > C3 > C4 > C1** 判定，返回命中规则的 `note`；都不命中返回 `None`。
fn classify_entry(
    entry: &EntryFacts,
    now_unix_secs: i64,
    system_drive: u8,
) -> Option<&'static str> {
    let parts = split_path(&entry.path);

    // C2：临时/缓存类目录 ≥ 20 MiB；不看分类，也不受 C1 的系统路径排除影响。
    if entry.bytes >= CACHE_MIN_BYTES && is_in_temp_or_cache_directory(&parts) {
        return Some(NOTE_TEMP_CACHE);
    }

    let in_download_directory_or_category =
        is_in_download_directory_or_category(&entry.category, &parts);

    // C3：位于下载（分类为下载，或祖先目录段为 Downloads/下载）+ 旧安装包扩展名
    //     + 修改时间严格早于 180 天前（无大小下限）。
    if in_download_directory_or_category
        && has_old_installer_extension(&entry.path)
        && is_older_than_installer_threshold(entry.modified_unix_secs, now_unix_secs)
    {
        return Some(NOTE_OLD_INSTALLER);
    }

    // C4：仅分类为下载且 ≥ 100 MiB（优先于 C1；按 scope 原文，不认目录名回退）。
    if is_download_category(&entry.category) && entry.bytes >= LARGE_MIN_BYTES {
        return Some(NOTE_DOWNLOAD_LARGE);
    }

    // C1：其它用户文件 ≥ 100 MiB，排除四类分类与当前系统盘的系统目录。
    let category = Kind::category(&entry.category);
    if entry.bytes >= LARGE_MIN_BYTES
        && !C1_EXCLUDED_CATEGORIES.contains(&category)
        && !is_system_drive_system_path(&parts, system_drive)
    {
        return Some(NOTE_LARGE);
    }

    None
}

/// 路径的归一化匹配键：盘符绝对路径经 `paths::normalize` 规整（`/`→`\`、盘符大写、`.`/`..`、
/// 尾随分隔符）后交给 `CiMap` 做大小写不敏感比较；非盘符绝对路径返回 `None`（不参与候选）。
fn path_key(path: &str) -> Option<String> {
    let normalized = paths::normalize(path);
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

/// 纯函数规则层：对已筛选的条目列表应用 §4.5.1 规则表并输出候选。
///
/// - 同一路径（归一后大小写不敏感）只出一回，重复条目以先出现者为准；
/// - 输出按 `bytes` 降序；同大小按规范 `path` 的 `ci_cmp` 升序；再相同按原始 `path` 升序。
/// - `now_unix_secs` 由调用方注入（`list_candidates` 传当前系统时间；测试传固定值）；
/// - `system_drive` 由调用方注入当前系统盘盘符（`list_candidates` 取 [`current_system_drive`]；
///   测试传 `b'c'` 或 `b'd'` 覆盖非 C 盘系统盘场景）。
fn classify_entries(
    entries: &[EntryFacts],
    now_unix_secs: i64,
    system_drive: u8,
) -> Vec<CleanCandidate> {
    let mut seen: CiMap<()> = CiMap::new();
    let mut out: Vec<CleanCandidate> = Vec::new();
    for entry in entries {
        let Some(key) = path_key(&entry.path) else {
            continue;
        };
        if seen.insert(&key, ()).is_some() {
            continue;
        }
        if let Some(note) = classify_entry(entry, now_unix_secs, system_drive) {
            out.push(CleanCandidate {
                path: entry.path.clone(),
                bytes: entry.bytes,
                note: note.to_owned(),
            });
        }
    }
    out.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| ci_cmp(&a.path, &b.path))
            .then_with(|| a.path.cmp(&b.path))
    });
    out
}

// ---------------------------------------------------------------------------
// DB 读取层（只读快照；不访问用户磁盘文件）
// ---------------------------------------------------------------------------

/// 当前系统时间的 Unix 秒（向下取整）；时钟早于 Unix 纪元时回退 0。
fn current_unix_secs() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

/// Unix 秒 → FILETIME（100ns 刻度，1601-01-01 UTC 起）；饱和运算防御异常时间。
fn unix_secs_to_filetime(unix_secs: i64) -> i64 {
    unix_secs
        .saturating_add(FILETIME_UNIX_EPOCH_SECS)
        .saturating_mul(FILETIME_TICKS_PER_SECOND)
}

/// FILETIME（100ns 刻度）→ Unix 秒（向下取整）。
fn filetime_to_unix_secs(filetime: i64) -> i64 {
    filetime
        .saturating_sub(FILETIME_UNIX_EPOCH_SECS.saturating_mul(FILETIME_TICKS_PER_SECOND))
        .div_euclid(FILETIME_TICKS_PER_SECOND)
}

/// 从只读连接加载“规则表可能命中”的计费文件元数据（`charged_files` 的 FROM/JOIN/WHERE 口径）：
///
/// - `entry e JOIN entry p`（父目录，路径 = `p.dir` + `e.name`）+ `JOIN head h`（仅当前 head 代）
///   + `LEFT JOIN decision d ON d.g=e.g AND d.t=e.bill`（实际计费归属的分类）；
/// - `folder = 0 AND skip IS NULL AND bill > 0`：普通、未跳过、主记账（非硬链接重复别名）文件。
///
/// SQL 只做“不漏”的粗筛，最终判定仍由 [`classify_entries`] 统一完成：
/// - 所有 `bytes >= 20 MiB` 的计费文件（C2/C4/C1 的最小门槛是 20 MiB）；
/// - 或 `changed` 早于 180 天前且小写文件名以六个旧安装包扩展名结尾的文件（C3 无大小下限）。
///
/// 这样既不会把全量计费小文件读进内存，也不会漏掉下载目录里小于 20 MiB 的旧安装包。
fn load_entry_facts(
    conn: &Connection,
    now_unix_secs: i64,
    online_volumes: &[String],
) -> Result<Vec<EntryFacts>> {
    if online_volumes.is_empty() {
        return Ok(Vec::new());
    }
    let cutoff_unix_secs = now_unix_secs.saturating_sub(OLD_INSTALLER_AGE_SECS);
    let cutoff_filetime = unix_secs_to_filetime(cutoff_unix_secs);
    let min_bytes = i64::try_from(CACHE_MIN_BYTES).unwrap_or(i64::MAX);
    let placeholders = (0..online_volumes.len())
        .map(|offset| format!("?{}", offset + 3))
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT e.name, e.bytes, e.changed, p.dir, d.kind \
FROM entry e \
JOIN entry p ON p.g = e.g AND p.n = e.p \
JOIN head h ON h.g = e.g AND h.vol COLLATE NOCASE IN ({placeholders}) \
LEFT JOIN decision d ON d.g = e.g AND d.t = e.bill \
WHERE e.folder = 0 AND e.skip IS NULL AND e.bill > 0 \
  AND (e.bytes >= ?1 \
       OR (e.changed < ?2 AND (lower(e.name) LIKE '%.exe' OR lower(e.name) LIKE '%.msi' \
           OR lower(e.name) LIKE '%.zip' OR lower(e.name) LIKE '%.7z' \
           OR lower(e.name) LIKE '%.rar' OR lower(e.name) LIKE '%.iso')))"
    );
    let mut values: Vec<rusqlite::types::Value> = vec![
        rusqlite::types::Value::Integer(min_bytes),
        rusqlite::types::Value::Integer(cutoff_filetime),
    ];
    values.extend(
        online_volumes
            .iter()
            .map(|volume| rusqlite::types::Value::Text(volume.clone())),
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(rusqlite::params_from_iter(values.iter()))?;
    let mut entries: Vec<EntryFacts> = Vec::new();
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let bytes: Option<i64> = row.get(1)?;
        let changed: Option<i64> = row.get(2)?;
        let dir: Option<String> = row.get(3)?;
        let kind: Option<String> = row.get(4)?;
        let (Some(bytes), Some(dir)) = (bytes, dir) else {
            continue;
        };
        let Ok(bytes) = u64::try_from(bytes) else {
            continue;
        };
        let modified_unix_secs = match changed {
            Some(filetime) => filetime_to_unix_secs(filetime),
            None => i64::MAX,
        };
        entries.push(EntryFacts {
            path: paths::combine(&dir, &name),
            bytes,
            category: kind.unwrap_or_default(),
            modified_unix_secs,
        });
    }
    Ok(entries)
}

/// 清理名单候选（`list_clean_candidates` 底层）：只读 DB 快照，按 `docs/scope.md` §4.5.1 规则表
/// 输出候选；时间基准为调用时的系统时间，不访问/修改任何用户磁盘文件。
pub fn list_candidates(store: &ReadStore) -> Result<Vec<CleanCandidate>> {
    let now_unix_secs = current_unix_secs();
    let snapshot = store.read_snapshot()?;
    let online_volumes: Vec<String> = snapshot
        .volumes
        .iter()
        .filter(|volume| volume.online)
        .map(|volume| volume.id.clone())
        .collect();
    let entries = store.with_conn(|conn| load_entry_facts(conn, now_unix_secs, &online_volumes))?;
    Ok(classify_entries(
        &entries,
        now_unix_secs,
        current_system_drive(),
    ))
}

// ---------------------------------------------------------------------------
// CSV 导出层
// ---------------------------------------------------------------------------

/// 校验 `save_path`（不创建目录、不写文件）：绝对路径、非空、非已存在目录、父目录存在且为目录。
fn validate_save_path(save_path: &Path) -> Result<()> {
    if save_path.as_os_str().is_empty() {
        return Err(SpacelumeError::InvalidData("保存路径不能为空。".to_owned()));
    }
    if !save_path.is_absolute() {
        return Err(SpacelumeError::InvalidData(
            "保存路径必须是绝对路径。".to_owned(),
        ));
    }
    if save_path.file_name().is_none() {
        return Err(SpacelumeError::InvalidData("保存路径无效。".to_owned()));
    }
    match fs::metadata(save_path) {
        Ok(metadata) if metadata.is_dir() => {
            return Err(SpacelumeError::InvalidData(
                "保存路径不能是文件夹。".to_owned(),
            ));
        }
        // 已存在的普通文件：允许覆盖（前端保存框确认后传入）。
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(SpacelumeError::Io(err)),
    }
    let Some(parent) = save_path.parent() else {
        return Err(SpacelumeError::InvalidData(
            "保存路径缺少父目录。".to_owned(),
        ));
    };
    if parent.as_os_str().is_empty() {
        return Err(SpacelumeError::InvalidData(
            "保存路径缺少父目录。".to_owned(),
        ));
    }
    match fs::metadata(parent) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Err(SpacelumeError::InvalidData(
                "保存路径的父目录不是文件夹。".to_owned(),
            ));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(SpacelumeError::InvalidData(
                "保存路径的父目录不存在。".to_owned(),
            ));
        }
        Err(err) => return Err(SpacelumeError::Io(err)),
    }
    Ok(())
}

/// 校验每个勾选路径都是当前候选（归一后大小写/斜杠不敏感匹配），并按候选顺序返回要导出的行。
///
/// 任一勾选路径不在当前候选中 → 中文 `InvalidData` 错误（不做部分导出）；输出用候选规范
/// `path`/`bytes`/`note`，重复勾选只出一行，顺序按候选列表（不按勾选顺序）。
fn select_candidates(
    candidates: &[CleanCandidate],
    selected: &[String],
) -> Result<Vec<CleanCandidate>> {
    let mut candidate_keys: CiMap<()> = CiMap::new();
    for candidate in candidates {
        if let Some(key) = path_key(&candidate.path) {
            candidate_keys.insert(&key, ());
        }
    }
    let mut wanted: CiMap<()> = CiMap::new();
    for selected_path in selected {
        let Some(key) = path_key(selected_path) else {
            return Err(SpacelumeError::InvalidData(format!(
                "所选清理项不在当前清理名单中：{selected_path}"
            )));
        };
        if !candidate_keys.contains_key(&key) {
            return Err(SpacelumeError::InvalidData(format!(
                "所选清理项不在当前清理名单中：{selected_path}"
            )));
        }
        wanted.insert(&key, ());
    }
    Ok(candidates
        .iter()
        .filter(|candidate| path_key(&candidate.path).is_some_and(|key| wanted.contains_key(&key)))
        .cloned()
        .collect())
}

/// CSV 字段：恒以双引号包裹，字段内 `"` 写成 `""`；逗号、CR/LF 保留在引号内；
/// Windows 反斜杠不转义。与前端 `buildCleanCsv` 的 `csvCell` 同口径。
fn csv_field(field: &str) -> String {
    let mut out = String::with_capacity(field.len() + 2);
    out.push('"');
    for ch in field.chars() {
        if ch == '"' {
            out.push_str("\"\"");
        } else {
            out.push(ch);
        }
    }
    out.push('"');
    out
}

/// 大小 GiB（`bytes / 1024^3`），`{:.2}` 保留 2 位小数（Rust 就近舍入、ties-to-even）。
fn format_gib(bytes: u64) -> String {
    format!("{:.2}", bytes as f64 / GIB as f64)
}

/// 生成清理名单 CSV 文本（UTF-8，含开头 BOM；记录间 `\r\n`，最后一条后不追加行尾）。
///
/// 与 `frontend/src/lib/data.ts::buildCleanCsv` 输出一致的形态：
/// `\u{feff}路径,大小(GiB),说明\r\n"path",size,"note"\r\n...`。
/// `export_csv` 拒绝空选择，不会写“只有表头”的文件；本函数对空切片仍返回 BOM + 表头供单测。
fn render_csv(candidates: &[CleanCandidate]) -> String {
    let mut out = String::new();
    out.push(UTF8_BOM);
    out.push_str(CSV_HEADER);
    for candidate in candidates {
        out.push_str(CSV_RECORD_SEPARATOR);
        out.push_str(&csv_field(&candidate.path));
        out.push(',');
        out.push_str(&format_gib(candidate.bytes));
        out.push(',');
        out.push_str(&csv_field(&candidate.note));
    }
    out
}

/// 同目录唯一临时文件的自增序号（配合进程号与 `create_new` 防止重名）。
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 在 `parent` 下创建一个新的唯一临时文件；重名（`AlreadyExists`）时换序号重试。
fn create_temp_file(parent: &Path) -> Result<(PathBuf, File)> {
    for _ in 0..8 {
        let serial = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_path = parent.join(format!(
            ".spacelume-export-{}-{serial}.tmp",
            std::process::id()
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => return Ok((temp_path, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(SpacelumeError::Io(err)),
        }
    }
    Err(SpacelumeError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "无法创建导出临时文件。",
    )))
}

/// 清理失败路径上自己创建的临时文件；清理本身失败只记录固定的事件标签与 IO 错误文本
/// （不写路径/文件名，遵守日志脱敏），不覆盖要返回的原始错误。
fn discard_temp_file(temp_path: &Path) {
    if let Err(err) = fs::remove_file(temp_path) {
        tracing::warn!(kind = "export-temp-cleanup", error = %err, "清理导出临时文件失败");
    }
}

/// 原子写入：同目录临时文件写全 + flush + sync → `rename` 覆盖 `save_path`。
///
/// 任何一步失败都只清理自己创建的临时文件并返回错误；`rename` 成功前不触碰已有目标文件，
/// 因此不会把用户已有文件改坏或留下半截 CSV。
fn write_atomically(save_path: &Path, bytes: &[u8]) -> Result<()> {
    let Some(parent) = save_path.parent() else {
        return Err(SpacelumeError::InvalidData(
            "保存路径缺少父目录。".to_owned(),
        ));
    };
    let (temp_path, mut file) = create_temp_file(parent)?;
    let written = file
        .write_all(bytes)
        .and_then(|()| file.flush())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(err) = written {
        discard_temp_file(&temp_path);
        return Err(SpacelumeError::Io(err));
    }
    if let Err(err) = fs::rename(&temp_path, save_path) {
        discard_temp_file(&temp_path);
        return Err(SpacelumeError::Io(err));
    }
    Ok(())
}

/// 导出勾选的清理候选为 CSV（`export_clean_list` 底层）。
///
/// - `selected`：前端勾选的候选路径（绝对路径；大小写/`\` 与 `/` 差异按 [`path_key`] 归一）；
///   为空 → `InvalidData("请先选择要导出的清理项。")`；任一不在当前 [`list_candidates`] 结果中 →
///   `InvalidData("所选清理项不在当前清理名单中：…")`，不导出任何内容。
/// - `save_path`：前端保存对话框拿到的绝对路径；空/相对/已存在目录/父目录不存在（不创建目录）→
///   中文 `InvalidData` 错误。校验通过后才写；只写这一个文件，不读取/修改候选文件本身。
/// - 输出用候选规范 `path`/`bytes`/`note`，候选列表顺序，格式见 [`render_csv`]。
pub fn export_csv(store: &ReadStore, selected: &[String], save_path: &Path) -> Result<()> {
    if selected.is_empty() {
        return Err(SpacelumeError::InvalidData(
            "请先选择要导出的清理项。".to_owned(),
        ));
    }
    validate_save_path(save_path)?;
    let candidates = list_candidates(store)?;
    let rows = select_candidates(&candidates, selected)?;
    let csv = render_csv(&rows);
    write_atomically(save_path, csv.as_bytes())
}

#[cfg(test)]
mod tests;
