//! Spacelume 命令行入口：只读查询子命令 + `scan`（写自家 DB）+ stdio MCP 服务器（`mcp`）。
//!
//! 行为与边界见 `docs/architecture.md` §6/§10、`docs/milestones.md` M5：
//! - 查询子命令与 MCP 查询工具只用 [`ReadStore`]（`SQLITE_OPEN_READ_ONLY` + `query_only=ON`），
//!   不写数据库、不访问用户磁盘；
//! - `scan` 与 MCP `rescan` 是唯一会写的位置：经 `spacelume-core` 的扫描编排只写 Spacelume 自家
//!   数据库（项目根目录下的 `date\spacelume.db`），不删除、不移动、不修改任何用户文件；
//! - `--json` 时 stdout 只输出纯 JSON；进度与诊断一律走 stderr。

mod mcp;
mod render;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use serde::Serialize;
use spacelume_core::SpacelumeError;
use spacelume_core::history;
use spacelume_core::query::{self, AppListQuery, FileListQuery};
use spacelume_core::scan::{
    BUSY_MESSAGE, ScanEngineConfig, ScanEvent, ScanObserver, ScanRequest, is_scanning_error,
    scan_blocking_once,
};
use spacelume_core::store::{ReadStore, Store, default_database_path};

const EXIT_OK: u8 = 0;
const EXIT_FAILURE: u8 = 1;

/// Spacelume 磁盘空间分析器命令行：只读查询与索引扫描。
#[derive(Debug, Parser)]
#[command(name = "spacelume-cli", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// 扫描磁盘并更新索引库（只写 Spacelume 自家数据库，不修改用户文件）
    Scan {
        /// 强制全量扫描
        #[arg(long)]
        full: bool,
        /// 只扫描指定盘符（如 F:）
        #[arg(long)]
        drive: Option<String>,
    },
    /// 输出空间总览
    Overview {
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 列出磁盘
    Disks {
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 查看单块磁盘的详情与该盘分类拆分
    Disk {
        /// 盘符（如 F: 或 F）
        drive: String,
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 列出应用与游戏
    Apps {
        /// 按中文名 / 英文文件夹名 / 位置路径过滤
        #[arg(long)]
        query: Option<String>,
        /// 只列应用或游戏
        #[arg(long)]
        kind: Option<String>,
        /// 排序方式（size / name）
        #[arg(long)]
        sort: Option<String>,
        /// 最多返回条数（正整数；不填为不限）
        #[arg(long)]
        limit: Option<usize>,
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 查看单个应用/游戏详情
    App {
        /// 应用 id 或名称
        id: String,
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 列出分类汇总
    Categories {
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 列出文件
    Files {
        /// 限定根路径（盘符绝对路径）
        #[arg(long)]
        root: Option<String>,
        /// 最小字节数
        #[arg(long)]
        min_bytes: Option<u64>,
        /// 排序字段（size / mtime / path）
        #[arg(long)]
        sort: Option<String>,
        /// 条数上限（1..=1000）
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// 偏移
        #[arg(long, default_value_t = 0)]
        offset: usize,
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 输出清理名单候选（只读，不删除任何文件）
    Clean {
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 输出纯缓存文件夹候选（只读，不删除任何文件）
    CacheFolders {
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 查看空间占用的历史变化（只读；分类/一级目录/应用的增减）
    History {
        /// 时间窗口（天）：7、30 或 90
        #[arg(long, default_value_t = 30)]
        days: u32,
        /// 输出 JSON
        #[arg(long)]
        json: bool,
    },
    /// 启动 stdio MCP 服务器
    Mcp,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match execute(cli.command) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            write_stderr_line(&message);
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

fn execute(command: Command) -> Result<u8, String> {
    let stdout = io::stdout();
    let mut out = stdout.lock();
    execute_with_database(command, default_database_path(), &mut out)
}

/// 与 [`execute`] 相同，但数据库路径由调用方注入（生产传 `default_database_path()`；
/// 单测传 `%TEMP%` 下的合成库，绝不触碰真实 `date` 数据目录），结果写入给定的输出流
/// （生产为 stdout 锁；单测传内存缓冲以断言 `--json` 的 stdout 只含纯 JSON）。
fn execute_with_database(
    command: Command,
    db_path: Option<PathBuf>,
    out: &mut dyn Write,
) -> Result<u8, String> {
    match command {
        Command::Scan { full, drive } => run_scan(full, drive.as_deref(), db_path.as_deref(), out),
        Command::Overview { json } => {
            let store = open_read_store(db_path.as_deref())?;
            let overview = query::get_overview(&store).map_err(|err| err.to_string())?;
            emit_output(json, &overview, render::render_overview, out)
        }
        Command::Disks { json } => {
            let store = open_read_store(db_path.as_deref())?;
            let disks = query::list_disks(&store).map_err(|err| err.to_string())?;
            emit_output(
                json,
                &disks,
                |items| render::render_disks(items.as_slice()),
                out,
            )
        }
        Command::Disk { drive, json } => {
            let store = open_read_store(db_path.as_deref())?;
            let detail = query::get_disk(&store, &drive).map_err(|err| err.to_string())?;
            emit_output(json, &detail, render::render_disk, out)
        }
        Command::Apps {
            query: text,
            kind,
            sort,
            limit,
            json,
        } => {
            if limit == Some(0) {
                return Err("--limit 必须大于 0。".to_owned());
            }
            let store = open_read_store(db_path.as_deref())?;
            let options = AppListQuery {
                query: text.as_deref(),
                kind: kind.as_deref(),
                sort: sort.as_deref(),
                limit,
            };
            let apps = query::list_apps_query(&store, &options).map_err(|err| err.to_string())?;
            emit_output(
                json,
                &apps,
                |items| render::render_apps(items.as_slice()),
                out,
            )
        }
        Command::App { id, json } => {
            let store = open_read_store(db_path.as_deref())?;
            let app = query::get_app(&store, &id).map_err(|err| err.to_string())?;
            emit_output(json, &app, render::render_app, out)
        }
        Command::Categories { json } => {
            let store = open_read_store(db_path.as_deref())?;
            let categories = query::list_categories(&store).map_err(|err| err.to_string())?;
            emit_output(
                json,
                &categories,
                |items| render::render_categories(items.as_slice()),
                out,
            )
        }
        Command::Files {
            root,
            min_bytes,
            sort,
            limit,
            offset,
            json,
        } => {
            if limit == 0 {
                return Err("--limit 必须大于 0。".to_owned());
            }
            let store = open_read_store(db_path.as_deref())?;
            let options = FileListQuery {
                root: root.as_deref(),
                min_bytes,
                sort: sort.as_deref(),
                limit: Some(limit),
                offset: Some(offset),
            };
            let page = query::list_files_query(&store, &options).map_err(|err| err.to_string())?;
            emit_output(json, &page, render::render_files, out)
        }
        Command::Clean { json } => {
            let store = open_read_store(db_path.as_deref())?;
            let candidates = query::list_clean_candidates(&store).map_err(|err| err.to_string())?;
            emit_output(
                json,
                &candidates,
                |items| render::render_clean(items.as_slice()),
                out,
            )
        }
        Command::CacheFolders { json } => {
            let store = open_read_store(db_path.as_deref())?;
            let folders = query::list_cache_folders(&store).map_err(|err| err.to_string())?;
            emit_output(
                json,
                &folders,
                |items| render::render_cache_folders(items.as_slice()),
                out,
            )
        }
        Command::History { days, json } => {
            let store = open_read_store(db_path.as_deref())?;
            let report = history::get_history(&store, days).map_err(|err| err.to_string())?;
            emit_output(json, &report, render::render_history, out)
        }
        Command::Mcp => run_mcp(db_path),
    }
}

/// 打开给定位置的只读连接；未确定数据库位置时给出「尚未扫描」中文提示。
fn open_read_store(db_path: Option<&Path>) -> Result<ReadStore, String> {
    let path =
        db_path.ok_or_else(|| "尚未扫描：无法确定应用数据目录（项目内 date 目录）。".to_owned())?;
    open_existing_read_store(path)
}

/// 以只读方式打开**已存在**的数据库（`ReadStore::open`：`SQLITE_OPEN_READ_ONLY` + `query_only=ON`）。
///
/// 先做一次只读的路径存在性检查：`ReadStore::open` 内部的 `check_database_path` 在父目录链
/// 尚不存在（例如从未扫描过、项目内 `date\` 还没创建）时会先返回「无法核实数据库
/// 位置」的 `Io` 错误，而不是 `NotFound("尚未扫描…")`。查询入口统一把「主库不存在」映射为
/// 包含「尚未扫描」的中文提示；其它错误（版本不符、损坏等）原样保留 core 的中文 `Display`。
/// 这里只做只读检查，不创建文件/目录、不写数据库、不扫描用户磁盘。
pub(crate) fn open_existing_read_store(path: &Path) -> Result<ReadStore, String> {
    match path.try_exists() {
        Ok(false) => Err("尚未扫描：本机数据库不存在，请先执行一次磁盘扫描。".to_owned()),
        Ok(true) => ReadStore::open(path).map_err(|err| err.to_string()),
        Err(err) => Err(format!("无法检查本机数据库位置：{err}")),
    }
}

/// 向给定输出流写查询结果：`--json` 输出纯 JSON；否则输出中文人类文本。
fn emit_output<T: Serialize>(
    as_json: bool,
    value: &T,
    render: impl FnOnce(&T) -> String,
    out: &mut dyn Write,
) -> Result<u8, String> {
    let text = if as_json {
        to_pretty_json(value)?
    } else {
        render(value)
    };
    write_line(out, &text)?;
    Ok(EXIT_OK)
}

fn to_pretty_json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string_pretty(value).map_err(|err| format!("序列化输出失败：{err}"))
}

fn write_line(out: &mut dyn Write, text: &str) -> Result<(), String> {
    writeln!(out, "{text}").map_err(|err| format!("写入标准输出失败：{err}"))?;
    out.flush()
        .map_err(|err| format!("刷新标准输出失败：{err}"))
}

/// 向 stderr 写一行诊断/进度；stderr 不可写时无法再报告，静默忽略且绝不 panic。
pub(crate) fn write_stderr_line(message: &str) {
    let mut stderr = io::stderr().lock();
    if writeln!(stderr, "{message}").is_err() {
        // stderr 已不可写（例如被重定向到已关闭的管道）：无法再报告，也不应让扫描失败。
    }
}

/// 扫描相关错误 → 面向用户的文本：写锁被占用统一为精确的「正在扫描中」，其它保留中文 Display。
pub(crate) fn scan_error_text(err: &SpacelumeError) -> String {
    if is_scanning_error(err) {
        BUSY_MESSAGE.to_owned()
    } else {
        err.to_string()
    }
}

/// `spacelume-cli scan [--full] [--drive X]`：写自家 DB（唯一允许写的 DB），不修改用户文件。
fn run_scan(
    full: bool,
    drive: Option<&str>,
    db_path: Option<&Path>,
    out: &mut dyn Write,
) -> Result<u8, String> {
    if drive.is_some_and(|spec| spec.trim().is_empty()) {
        return Err("--drive 不能为空（盘符示例：F:）。".to_owned());
    }
    let path =
        db_path.ok_or_else(|| "无法确定应用数据目录（项目内 date 目录），无法扫描。".to_owned())?;
    // 进度只写 stderr；core 的 ProgressThrottle 已按卷节流（约每 200ms 一条 + 终态立即发出）。
    let observer: ScanObserver = Arc::new(move |event: ScanEvent| {
        if let ScanEvent::Progress(progress) = event {
            write_stderr_line(&render::render_progress(&progress));
        }
    });
    let config = ScanEngineConfig::real().with_observer(observer);
    let store = Store::open(path).map_err(|err| scan_error_text(&err))?;
    let request = match drive {
        Some(spec) => ScanRequest::drive(spec, full),
        None => ScanRequest::rescan(full),
    };
    let outcome =
        scan_blocking_once(&store, request, config).map_err(|err| scan_error_text(&err))?;
    write_line(
        out,
        &render::render_scan_done(&outcome.done, outcome.cancelled),
    )?;
    if outcome.cancelled {
        write_stderr_line("扫描已取消：结果可能不完整。");
        return Ok(EXIT_FAILURE);
    }
    for failure in &outcome.done.failed {
        write_stderr_line(&format!("扫描失败：{}：{}", failure.drive, failure.error));
    }
    if outcome.done.failed.is_empty() {
        Ok(EXIT_OK)
    } else {
        Ok(EXIT_FAILURE)
    }
}

/// `spacelume-cli mcp`：stdio MCP 服务器；stdout 只输出协议消息（不打印欢迎语/横幅）。
fn run_mcp(db_path: Option<PathBuf>) -> Result<u8, String> {
    match mcp::serve_stdio(db_path) {
        Ok(()) => Ok(EXIT_OK),
        Err(err) => Err(format!("MCP 服务器异常退出：{err}")),
    }
}

#[cfg(test)]
mod tests;
