//! `spacelume-cli mcp`：stdio MCP 服务器（按行分隔的 JSON-RPC 2.0）。
//!
//! 规范见 `docs/architecture.md` §6：
//! - stdout **只**输出协议消息（每行一条 JSON + `\n` 并立即 flush）；诊断只走 stderr；
//! - 查询工具每次调用都用 [`ReadStore::open`] 新开只读连接（`SQLITE_OPEN_READ_ONLY` +
//!   `query_only=ON`），能立即看到 `rescan` 后的新数据；绝不写 DB、绝不访问用户磁盘；
//! - 唯一写工具 [`rescan`]：独立的读写连接（[`Store::open`]）刷新 Spacelume 自家数据库
//!   （只写自家 DB，不删除、不移动、不修改任何用户文件）；写锁被占返回错误文本「正在扫描中」。
//!
//! 错误分层（统一口径）：
//! - 协议层（JSON-RPC `error`）：`-32700` 解析失败（非法 JSON / 非 UTF-8 行）、`-32600` 无效请求
//!   （非对象、`jsonrpc` 不是 `"2.0"`、`method` 缺失或非字符串、`id` 类型非法）、`-32601` 未知方法、
//!   `-32602` `initialize` / `tools/call` 的 params 结构不合法（如 `tools/call` 缺 `name`、
//!   `arguments` 不是对象）、`-32603` 内部错误（响应序列化失败时的静态兜底）；
//! - 工具层（`tools/call` 的 `result`）：未知工具、工具参数缺失/类型错误/校验失败、业务错误
//!   （含数据库缺失/为空）一律 `result: {"content":[{"type":"text","text":"中文错误"}],"isError":true}`；
//! - 无 `id` 的通知（含 `notifications/initialized` 与未知通知）一律不回复。

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value, json};
use spacelume_core::Result as CoreResult;
use spacelume_core::ipc::ScanDoneEvent;
use spacelume_core::query::{self, AppListQuery, FileListQuery};
use spacelume_core::scan::{ScanEngineConfig, ScanRequest, scan_blocking_once};
use spacelume_core::store::{ReadStore, Store};

use crate::write_stderr_line;

/// 客户端未传 `protocolVersion` 时回退的 MCP 协议版本。
const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// 响应序列化失败时的静态 `-32603` 兜底（不能 panic，也不能静默不回复）。
const INTERNAL_ERROR_FALLBACK: &str = concat!(
    r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32603,"#,
    r#""message":"内部错误：响应序列化失败。"}}"#
);

const INSTRUCTIONS: &str = "Spacelume 是只读的 Windows 磁盘空间分析器。查询工具只用只读连接读取本机 spacelume.db，不会写入数据库，也不会修改任何用户文件；唯一会写入的工具是 rescan：它用独立的读写连接刷新 Spacelume 自家的索引库（只刷新索引，不删除、不移动、不修改任何用户文件）。所有大小字段单位均为字节（bytes）。";

/// rescan 执行器：`(数据库路径, 是否全量)`。生产用 [`real_rescan`]；单测注入假实现，绝不真扫盘。
type RescanRunner = fn(&Path, bool) -> CoreResult<ScanDoneEvent>;

/// 启动生产 stdio MCP 服务器（stdin 逐行读取 → stdout 逐行响应）。
pub(crate) fn serve_stdio(db_path: Option<PathBuf>) -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    serve(stdin.lock(), stdout.lock(), db_path, real_rescan)
}

/// MCP `rescan` 的真实实现：打开（必要时创建）自家数据库，用独立读写连接经核心扫描编排刷新。
/// 这是 MCP 唯一会写入的路径：只写 Spacelume 自家 DB（项目根目录下的 `date\spacelume.db`）。
fn real_rescan(db_path: &Path, full: bool) -> CoreResult<ScanDoneEvent> {
    let store = Store::open(db_path)?;
    let outcome = scan_blocking_once(&store, ScanRequest::rescan(full), ScanEngineConfig::real())?;
    Ok(outcome.done)
}

/// 服务器状态：数据库路径解析结果 + 注入的 rescan 执行器 + 是否已收到 `initialize`。
struct Server {
    db_path: Option<PathBuf>,
    rescan: RescanRunner,
    initialized: bool,
}

impl Server {
    fn new(db_path: Option<PathBuf>, rescan: RescanRunner) -> Self {
        Self {
            db_path,
            rescan,
            initialized: false,
        }
    }

    /// 处理一行（已去掉行尾换行）：解析失败 → `-32700`；通知不回复 → `None`。
    fn handle_line(&mut self, line: &str) -> Option<Value> {
        let message: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(err) => {
                return Some(error_response(
                    Value::Null,
                    PARSE_ERROR,
                    &format!("解析错误：{err}"),
                ));
            }
        };
        self.handle_message(message)
    }

    fn handle_message(&mut self, message: Value) -> Option<Value> {
        let Value::Object(object) = message else {
            return Some(error_response(
                Value::Null,
                INVALID_REQUEST,
                "无效请求：每行必须是一条 JSON-RPC 对象消息。",
            ));
        };
        let has_id = object.contains_key("id");
        let id = object.get("id").cloned();
        if let Some(id_value) = &id
            && !(id_value.is_string() || id_value.is_number() || id_value.is_null())
        {
            return Some(error_response(
                Value::Null,
                INVALID_REQUEST,
                "无效请求：id 必须是字符串、数字或 null。",
            ));
        }
        let reply_id = id.unwrap_or(Value::Null);
        if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Some(error_response(
                reply_id,
                INVALID_REQUEST,
                "无效请求：jsonrpc 必须为 \"2.0\"。",
            ));
        }
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            return Some(error_response(
                reply_id,
                INVALID_REQUEST,
                "无效请求：缺少字符串类型的 method。",
            ));
        };
        // 通知（没有 id 字段，包括 notifications/initialized 与未知通知）：一律不回复。
        if !has_id {
            return None;
        }
        let params = object.get("params");
        match method {
            "initialize" => match self.initialize(params) {
                Ok(result) => Some(success_response(reply_id, result)),
                Err(detail) => Some(error_response(
                    reply_id,
                    INVALID_PARAMS,
                    &format!("无效参数：{detail}"),
                )),
            },
            "ping" => Some(success_response(reply_id, json!({}))),
            "tools/list" => Some(success_response(
                reply_id,
                json!({ "tools": tool_definitions() }),
            )),
            "tools/call" => match self.tools_call(params) {
                Ok(result) => Some(success_response(reply_id, result)),
                Err(detail) => Some(error_response(
                    reply_id,
                    INVALID_PARAMS,
                    &format!("无效参数：{detail}"),
                )),
            },
            other => Some(error_response(
                reply_id,
                METHOD_NOT_FOUND,
                &format!("未知方法：{other}"),
            )),
        }
    }

    /// `initialize`：协议版本与客户端请求一致（未传回退 [`DEFAULT_PROTOCOL_VERSION`]），并记录初始化状态。
    fn initialize(&mut self, params: Option<&Value>) -> Result<Value, String> {
        let protocol_version = match params {
            None | Some(Value::Null) => None,
            Some(Value::Object(map)) => match map.get("protocolVersion") {
                None | Some(Value::Null) => None,
                Some(Value::String(value)) if !value.trim().is_empty() => Some(value.clone()),
                Some(Value::String(_)) => None,
                Some(_) => return Err("protocolVersion 必须是字符串。".to_owned()),
            },
            Some(_) => return Err("initialize 的 params 必须是对象。".to_owned()),
        };
        if self.initialized {
            // 状态被真实读取：重复握手只提示到 stderr，不污染 stdout 协议流。
            write_stderr_line("spacelume mcp：收到重复的 initialize 请求，已按新请求重新初始化。");
        }
        self.initialized = true;
        Ok(json!({
            "protocolVersion": protocol_version
                .unwrap_or_else(|| DEFAULT_PROTOCOL_VERSION.to_owned()),
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "spacelume",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "instructions": INSTRUCTIONS,
        }))
    }

    /// `tools/call`：只做协议层结构校验并分发；返回 `Err(detail)` 表示 JSON-RPC `-32602`。
    /// 工具级失败（未知工具、参数不合法、业务错误）由 [`Server::invoke_tool`] 的 `Err(text)`
    /// 包装成 `result.isError = true`，不是 JSON-RPC error。
    fn tools_call(&self, params: Option<&Value>) -> Result<Value, String> {
        let Some(Value::Object(map)) = params else {
            return Err(
                "tools/call 需要对象类型的 params（包含 name 与可选的 arguments）。".to_owned(),
            );
        };
        let Some(name) = map.get("name").and_then(Value::as_str) else {
            return Err("tools/call 的 params.name 必须是字符串。".to_owned());
        };
        let empty = Map::new();
        let arguments = match map.get("arguments") {
            None | Some(Value::Null) => &empty,
            Some(Value::Object(arguments)) => arguments,
            Some(_) => return Err("tools/call 的 params.arguments 必须是对象。".to_owned()),
        };
        Ok(match self.invoke_tool(name, arguments) {
            Ok(text) => tool_ok(&text),
            Err(message) => tool_error(&message),
        })
    }

    /// 执行一个工具：`Ok(JSON 文本)` 或 `Err(中文错误文本)`（由调用方包成 `isError: true`）。
    fn invoke_tool(&self, name: &str, args: &Map<String, Value>) -> Result<String, String> {
        match name {
            "get_overview" => self.query_text(query::get_overview),
            "list_disks" => self.query_text(query::list_disks),
            "get_disk" => {
                let drive = arg_string(args, "drive")?
                    .ok_or_else(|| "缺少必填参数：drive（盘符，如 F:）。".to_owned())?;
                if drive.trim().is_empty() {
                    return Err("参数 drive 不能为空（盘符，如 F:）。".to_owned());
                }
                self.query_text(|store| query::get_disk(store, &drive))
            }
            "list_apps" => {
                let query_text = arg_string(args, "query")?;
                let kind = arg_string(args, "kind")?;
                let sort = arg_string(args, "sort")?;
                let limit = arg_limit(args)?;
                let value = self.with_read_store(|store| {
                    let options = AppListQuery {
                        query: query_text.as_deref(),
                        kind: kind.as_deref(),
                        sort: sort.as_deref(),
                        limit,
                    };
                    query::list_apps_query(store, &options)
                })?;
                pretty(&value)
            }
            "get_app" => {
                let id = arg_string(args, "id")?;
                let name = arg_string(args, "name")?;
                let lookup = app_lookup_key(id.as_deref(), name.as_deref())?;
                self.query_text(|store| query::get_app(store, &lookup))
            }
            "list_categories" => self.query_text(query::list_categories),
            "get_history" => {
                let days = match arg_u64(args, "days")? {
                    None => 30,
                    Some(value) => {
                        u32::try_from(value).map_err(|_| "参数 days 超出可表示范围。".to_owned())?
                    }
                };
                self.query_text(|store| spacelume_core::history::get_history(store, days))
            }
            "list_files" => {
                let root = arg_string(args, "root")?;
                let min_bytes = arg_u64(args, "min_bytes")?;
                let sort = arg_string(args, "sort")?;
                let limit = arg_limit(args)?;
                let offset = arg_usize(args, "offset")?;
                let value = self.with_read_store(|store| {
                    let options = FileListQuery {
                        root: root.as_deref(),
                        min_bytes,
                        sort: sort.as_deref(),
                        limit,
                        offset,
                    };
                    query::list_files_query(store, &options)
                })?;
                pretty(&value)
            }
            "list_clean_candidates" => self.query_text(query::list_clean_candidates),
            "rescan" => {
                let full = arg_bool(args, "full")?.unwrap_or(false);
                let Some(path) = self.db_path.as_deref() else {
                    return Err(
                        "尚未扫描：无法确定应用数据目录（项目内 date 目录），无法执行扫描。"
                            .to_owned(),
                    );
                };
                let done = (self.rescan)(path, full).map_err(|err| crate::scan_error_text(&err))?;
                pretty(&done)
            }
            other => Err(format!("未知工具：{other}")),
        }
    }

    /// 每次查询新开只读连接，保证能看到 `rescan` 之后的新数据；错误文本保持中文（缺库/空库
    /// 均包含「尚未扫描」）。
    fn with_read_store<T>(
        &self,
        fetch: impl FnOnce(&ReadStore) -> CoreResult<T>,
    ) -> Result<T, String> {
        let path = self
            .db_path
            .as_deref()
            .ok_or_else(|| "尚未扫描：无法确定应用数据目录（项目内 date 目录）。".to_owned())?;
        let store = crate::open_existing_read_store(path)?;
        fetch(&store).map_err(|err| err.to_string())
    }

    fn query_text<T: Serialize>(
        &self,
        fetch: impl FnOnce(&ReadStore) -> CoreResult<T>,
    ) -> Result<String, String> {
        let value = self.with_read_store(fetch)?;
        pretty(&value)
    }
}

/// 逐行读取（字节级，容忍 CRLF / 空行 / 末尾无换行 / 非 UTF-8 行）→ 分发 → 写一行 JSON 并 flush。
/// 读取或写出 I/O 失败时返回 `Err`（协议流已无法继续）；EOF 正常返回 `Ok(())`。
fn serve<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    db_path: Option<PathBuf>,
    rescan: RescanRunner,
) -> io::Result<()> {
    let mut server = Server::new(db_path, rescan);
    let mut buffer: Vec<u8> = Vec::new();
    loop {
        buffer.clear();
        let read = reader.read_until(b'\n', &mut buffer)?;
        if read == 0 {
            break;
        }
        trim_line_ending(&mut buffer);
        let response = match std::str::from_utf8(&buffer) {
            Ok(line) if line.trim().is_empty() => None,
            Ok(line) => server.handle_line(line),
            Err(_) => Some(error_response(
                Value::Null,
                PARSE_ERROR,
                "解析错误：输入不是有效的 UTF-8 文本。",
            )),
        };
        if let Some(response) = response {
            write_response(&mut writer, &response)?;
        }
    }
    Ok(())
}

/// 只去掉行尾的 `\n` / `\r`（容忍 CRLF 与末尾无换行；不触碰 JSON 正文）。
fn trim_line_ending(buffer: &mut Vec<u8>) {
    while matches!(buffer.last().copied(), Some(b'\n' | b'\r')) {
        buffer.pop();
    }
}

fn write_response<W: Write>(writer: &mut W, response: &Value) -> io::Result<()> {
    match serde_json::to_string(response) {
        Ok(text) => writer.write_all(text.as_bytes())?,
        // 内部错误：响应无法序列化时回退为静态 -32603 响应（stdout 仍只有合法 JSON-RPC）。
        Err(_) => writer.write_all(INTERNAL_ERROR_FALLBACK.as_bytes())?,
    }
    writer.write_all(b"\n")?;
    writer.flush()
}

fn success_response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}

fn tool_ok(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }] })
}

fn tool_error(text: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": true,
    })
}

fn pretty<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string_pretty(value).map_err(|err| format!("序列化结果失败：{err}"))
}

/// 读取可选字符串参数：缺失或 `null` → `None`；非字符串 → 工具级中文错误。
fn arg_string(args: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("参数 {key} 必须是字符串。")),
    }
}

/// 读取可选非负整数参数（仅接受 JSON 非负整数；负数、浮点、字符串等一律拒绝）。
fn arg_u64(args: &Map<String, Value>, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("参数 {key} 必须是非负整数。")),
        Some(_) => Err(format!("参数 {key} 必须是非负整数。")),
    }
}

fn arg_usize(args: &Map<String, Value>, key: &str) -> Result<Option<usize>, String> {
    match arg_u64(args, key)? {
        None => Ok(None),
        Some(value) => usize::try_from(value)
            .map(Some)
            .map_err(|_| format!("参数 {key} 超出可表示范围。")),
    }
}

fn arg_bool(args: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("参数 {key} 必须是布尔值。")),
    }
}

/// `limit`：正整数（与 inputSchema 的 `minimum: 1` 一致；`0`、负数、浮点、字符串均报错）。
fn arg_limit(args: &Map<String, Value>) -> Result<Option<usize>, String> {
    match arg_usize(args, "limit")? {
        Some(0) => Err("参数 limit 必须大于 0。".to_owned()),
        other => Ok(other),
    }
}

/// `get_app` 的查询键：`id` 与 `name` 至少提供一个非空字符串；两者都有时优先 `id`。
fn app_lookup_key(id: Option<&str>, name: Option<&str>) -> Result<String, String> {
    if let Some(id) = id.map(str::trim).filter(|value| !value.is_empty()) {
        return Ok(id.to_owned());
    }
    if let Some(name) = name.map(str::trim).filter(|value| !value.is_empty()) {
        return Ok(name.to_owned());
    }
    Err("缺少参数：id 或 name 至少提供一个非空字符串（两者都有时优先 id）。".to_owned())
}

/// `tools/list` 的工具表：名称/入参与 `docs/architecture.md` §6 完全一致，共 10 个工具（9 个只读查询 + `rescan`）。
fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "get_overview",
            "description": "读取最近一次扫描的空间总览（只读）：扫描时间、在线磁盘数、总容量/已用/剩余字节、应用与游戏数量、位置数量，以及各分类占用（bytes/pct/color）。",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "list_disks",
            "description": "列出数据库中记录的磁盘（只读）：盘符、卷标、文件系统、总容量/已用/剩余字节、使用率与状态（online/offline）。",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "get_disk",
            "description": "查询单块磁盘的详情及该盘分类拆分（只读）。drive 可为盘符（F、F:、F:\\）或卷标识；找不到该盘时返回错误文本。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "drive": {
                        "type": "string",
                        "minLength": 1,
                        "description": "盘符（如 F: 或 F）或卷标识"
                    }
                },
                "required": ["drive"]
            }
        }),
        json!({
            "name": "list_apps",
            "description": "列出归并后的应用与游戏（只读）。query 大小写不敏感地匹配中文名、英文文件夹名与位置路径；kind 过滤类型；sort 排序（size 按占用字节降序、name 按名称升序）；limit 限制返回条数。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "按中文名 / 英文文件夹名 / 位置路径过滤"
                    },
                    "kind": {
                        "type": "string",
                        "enum": ["应用", "游戏"],
                        "description": "只列应用或只列游戏"
                    },
                    "sort": {
                        "type": "string",
                        "enum": ["size", "name"],
                        "description": "排序方式：size 按占用字节降序（默认），name 按名称升序"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "最多返回条数（正整数；不填为不限）"
                    }
                }
            }
        }),
        json!({
            "name": "get_app",
            "description": "查看单个应用/游戏的详情与各位置路径（只读）。id 与 name 至少提供一个非空字符串，两者都提供时优先使用 id；服务端按核心口径先用该值匹配实体 id，再匹配中文名。都缺失或为空时返回错误文本。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "实体 id（如 steam:2358720）；与 name 同时提供时优先使用"
                    },
                    "name": {
                        "type": "string",
                        "description": "中文展示名（仅在未提供非空 id 时使用）"
                    }
                }
            }
        }),
        json!({
            "name": "list_categories",
            "description": "列出固定 13 个分类的占用汇总（只读）：照片、视频、音乐、其他已用、游戏、项目、文档、应用、Windows 系统、AI 模型、数据文件、备份与归档、下载；含 0 字节类别，按字节降序、并列按色板顺序。",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "get_history",
            "description": "读取空间占用的历史变化（只读）：按分类、一级目录、应用返回基线与最新的字节增减。历史快照在每次成功扫描后自动记录（同一 UTC 日覆盖、无变化不新增、90 天外按月保留），只存聚合数字、不存文件名与文件列表。days 为时间窗口（7、30 或 90，默认 30），其他值返回中文错误。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "days": {
                        "type": "integer",
                        "enum": [7, 30, 90],
                        "default": 30,
                        "description": "时间窗口（天）：7、30 或 90，默认 30"
                    }
                }
            }
        }),
        json!({
            "name": "list_files",
            "description": "列出已计入索引的文件（只读）。root 限定盘符绝对路径及其子目录；min_bytes 只保留不小于该字节数的文件；sort 默认 size 降序；limit 默认 100、范围 1..=1000；offset 默认 0。返回 { total, items:[{ path, bytes, mtime }] }，mtime 为 Unix 秒。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "root": {
                        "type": "string",
                        "description": "限定根路径（盘符绝对路径，如 F:\\ 或 F:\\Downloads）"
                    },
                    "min_bytes": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "文件大小下限（字节）"
                    },
                    "sort": {
                        "type": "string",
                        "enum": ["size", "mtime", "path"],
                        "description": "排序字段：size（默认，降序）、mtime（降序）、path（升序）"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 1000,
                        "default": 100,
                        "description": "页大小（1..=1000，默认 100）"
                    },
                    "offset": {
                        "type": "integer",
                        "minimum": 0,
                        "default": 0,
                        "description": "分页偏移（默认 0）"
                    }
                }
            }
        }),
        json!({
            "name": "list_clean_candidates",
            "description": "列出清理名单候选（只读）：[{ path, bytes, note }]（note 为 临时/缓存、旧安装包、下载大文件、大文件 等）。只读列出，不删除、不移动任何文件。",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        }),
        json!({
            "name": "rescan",
            "description": "唯一会写入的工具：用独立的读写连接重新扫描并刷新 Spacelume 自家索引库（项目根目录下的 date\\spacelume.db），不删除、不移动、不修改任何用户文件。full 为 true 时强制全量，默认 false 为增量刷新。同步执行到完成后返回 { elapsed_ms, scanned, failed:[{ drive, error }] }；若其他进程正持有写锁，返回错误文本「正在扫描中」。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "full": {
                        "type": "boolean",
                        "default": false,
                        "description": "是否强制全量扫描（默认 false，即增量刷新）"
                    }
                }
            }
        }),
    ]
}

#[cfg(test)]
mod tests;
