//! `crates/spacelume-cli/src/mcp.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use rusqlite::params;
use serde_json::Value;
use spacelume_core::SpacelumeError;
use spacelume_core::ipc::ScanFailure;
use spacelume_core::model::{Installed, Snapshot, Volume};
use spacelume_core::scan::busy_error;
use spacelume_core::win::CancelToken;

/// 测试用临时目录：只在 `%TEMP%` 下创建；`Drop` 时清理。
struct TempDir {
    raw: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let raw = std::env::temp_dir().join(format!(
            "spacelume-cli-mcp-test-{}-{}-{}",
            std::process::id(),
            seq,
            tag
        ));
        std::fs::create_dir_all(&raw).expect("创建测试临时目录");
        Self { raw }
    }

    fn db_path(&self) -> PathBuf {
        self.raw.join("spacelume.db")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // 仅清理本测试在 %TEMP% 下创建的合成目录。
        if let Err(err) = std::fs::remove_dir_all(&self.raw) {
            eprintln!("清理 MCP 测试临时目录失败：{err}");
        }
    }
}

/// 在临时目录内给出一个尚未创建任何父目录的数据库路径（临时目录本身会随 guard 清理）。
fn missing_db_path_in_temp(tag: &str) -> (TempDir, PathBuf) {
    let guard = TempDir::new(tag);
    let path = guard.raw.join("nested").join("spacelume.db");
    (guard, path)
}

/// 调用会进入扫描的测试专用占位实现：若被意外调用会先记录下来（断言它没被调用）。
static UNEXPECTED_RESCAN: AtomicBool = AtomicBool::new(false);

fn record_unexpected_rescan(_path: &Path, _full: bool) -> CoreResult<ScanDoneEvent> {
    UNEXPECTED_RESCAN.store(true, Ordering::SeqCst);
    Err(SpacelumeError::Unsupported(
        "测试中不应调用真实扫描".to_owned(),
    ))
}

fn ok_rescan(_path: &Path, _full: bool) -> CoreResult<ScanDoneEvent> {
    Ok(ScanDoneEvent {
        elapsed_ms: 42,
        scanned: 7,
        failed: vec![ScanFailure {
            drive: "G:".to_owned(),
            error: "读取失败".to_owned(),
        }],
    })
}

fn busy_rescan(_path: &Path, _full: bool) -> CoreResult<ScanDoneEvent> {
    Err(busy_error())
}

fn locked_rescan(_path: &Path, _full: bool) -> CoreResult<ScanDoneEvent> {
    Err(SpacelumeError::Sqlite("database is locked".to_owned()))
}

fn missing_rescan(_path: &Path, _full: bool) -> CoreResult<ScanDoneEvent> {
    Err(SpacelumeError::NotFound("测试用缺库错误".to_owned()))
}

/// 通过内存 reader/writer 跑一整段会话，返回解析后的响应行（stdout 的每一行）。
fn run_session(input: &str, db_path: Option<PathBuf>, rescan: RescanRunner) -> Vec<Value> {
    let mut output: Vec<u8> = Vec::new();
    serve(Cursor::new(input.as_bytes()), &mut output, db_path, rescan)
        .expect("内存会话不应有 I/O 错误");
    let text = String::from_utf8(output).expect("stdout 应为 UTF-8");
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("stdout 每行必须是合法 JSON"))
        .collect()
}

fn call_tool(name: &str, arguments: Value) -> String {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": name, "arguments": arguments }
    });
    format!("{request}\n")
}

/// 取 tools/call 的 text 内容与 isError 标志。
fn tool_payload(response: &Value) -> (String, bool) {
    let result = &response["result"];
    assert_eq!(result["content"][0]["type"], "text", "{response}");
    let text = result["content"][0]["text"]
        .as_str()
        .expect("content[0].text 应为字符串")
        .to_owned();
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    (text, is_error)
}

#[test]
fn initialize_echoes_protocol_version_and_reports_server_info() {
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","clientInfo":{"name":"test-client","version":"0.1"}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":"two","method":"initialize","params":{}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"method":"initialize"}"#,
        "\n"
    );
    let responses = run_session(input, None, record_unexpected_rescan);
    assert_eq!(responses.len(), 3, "{responses:?}");

    let first = &responses[0];
    assert_eq!(first["jsonrpc"], "2.0");
    assert_eq!(first["id"], 1);
    let result = &first["result"];
    assert_eq!(result["protocolVersion"], "2025-03-26");
    assert_eq!(result["capabilities"], json!({ "tools": {} }));
    assert_eq!(result["serverInfo"]["name"], "spacelume");
    assert_eq!(result["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    let instructions = result["instructions"]
        .as_str()
        .expect("instructions 应为字符串");
    assert!(instructions.contains("只读"), "{instructions}");
    assert!(instructions.contains("rescan"), "{instructions}");

    // 未传 protocolVersion → 默认版本；id 为字符串时原样回显。
    assert_eq!(responses[1]["id"], "two");
    assert_eq!(
        responses[1]["result"]["protocolVersion"],
        DEFAULT_PROTOCOL_VERSION
    );
    assert_eq!(
        responses[2]["result"]["protocolVersion"],
        DEFAULT_PROTOCOL_VERSION
    );

    // protocolVersion 类型错误 → -32602 无效参数。
    let bad = run_session(
        r#"{"jsonrpc":"2.0","id":9,"method":"initialize","params":{"protocolVersion":123}}"#,
        None,
        record_unexpected_rescan,
    );
    assert_eq!(bad.len(), 1);
    assert_eq!(bad[0]["error"]["code"], -32602, "{bad:?}");
    assert!(
        bad[0]["error"]["message"]
            .as_str()
            .expect("错误消息")
            .contains("protocolVersion")
    );
}

#[test]
fn notifications_get_no_response_and_ping_returns_empty_object() {
    let input = concat!(
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":5}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"unknown/notification"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":8,"method":"ping","params":{}}"#,
        "\n"
    );
    let responses = run_session(input, None, record_unexpected_rescan);
    assert_eq!(responses.len(), 2, "通知不应产生任何响应：{responses:?}");
    assert_eq!(
        responses[0],
        json!({ "jsonrpc": "2.0", "id": 7, "result": {} })
    );
    assert_eq!(
        responses[1],
        json!({ "jsonrpc": "2.0", "id": 8, "result": {} })
    );
}

#[test]
fn tools_list_contains_exactly_the_ten_architecture_tools() {
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
        "\n"
    );
    let responses = run_session(input, None, record_unexpected_rescan);
    assert_eq!(responses.len(), 2);
    let tools = responses[0]["result"]["tools"]
        .as_array()
        .expect("tools 应为数组");
    assert_eq!(
        responses[1]["result"]["tools"],
        responses[0]["result"]["tools"]
    );

    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().expect("name 应为字符串"))
        .collect();
    assert_eq!(
        names,
        vec![
            "get_overview",
            "list_disks",
            "get_disk",
            "list_apps",
            "get_app",
            "list_categories",
            "get_history",
            "list_files",
            "list_clean_candidates",
            "rescan",
        ]
    );
    // 工具表里绝不出现删/移用户文件的工具。
    for forbidden in [
        "delete",
        "remove",
        "move",
        "rename",
        "trash",
        "clean_now",
        "export",
    ] {
        assert!(
            names.iter().all(|name| !name.contains(forbidden)),
            "不应包含危险工具：{forbidden}"
        );
    }

    for tool in tools {
        let name = tool["name"].as_str().expect("name");
        assert!(
            tool["description"]
                .as_str()
                .is_some_and(|text| !text.is_empty()),
            "{name} 缺少 description"
        );
        assert_eq!(
            tool["inputSchema"]["type"], "object",
            "{name} 的 inputSchema.type"
        );
        assert!(
            tool["inputSchema"]["properties"].is_object(),
            "{name} 的 inputSchema.properties"
        );
    }

    let by_name = |name: &str| -> &Value {
        tools
            .iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("缺少工具 {name}"))
    };

    // get_disk：drive 必填字符串。
    let schema = &by_name("get_disk")["inputSchema"];
    assert_eq!(schema["required"], json!(["drive"]));
    assert_eq!(schema["properties"]["drive"]["type"], "string");

    // list_apps：query/kind/sort/limit，枚举与最小值。
    let schema = &by_name("list_apps")["inputSchema"];
    let props = &schema["properties"];
    assert_eq!(props["query"]["type"], "string");
    assert_eq!(props["kind"]["enum"], json!(["应用", "游戏"]));
    assert_eq!(props["sort"]["enum"], json!(["size", "name"]));
    assert_eq!(props["limit"]["type"], "integer");
    assert_eq!(props["limit"]["minimum"], 1);
    assert!(schema.get("required").is_none(), "list_apps 无必填参数");

    // get_app：id/name 均可选（运行时校验至少一个）。
    let schema = &by_name("get_app")["inputSchema"];
    assert_eq!(schema["properties"]["id"]["type"], "string");
    assert_eq!(schema["properties"]["name"]["type"], "string");
    assert!(
        schema.get("required").is_none(),
        "get_app 的 required 由运行时校验"
    );

    // get_history：days 可选整数，枚举 7/30/90，默认 30。
    let schema = &by_name("get_history")["inputSchema"];
    assert_eq!(schema["properties"]["days"]["type"], "integer");
    assert_eq!(schema["properties"]["days"]["enum"], json!([7, 30, 90]));
    assert_eq!(schema["properties"]["days"]["default"], 30);
    assert!(schema.get("required").is_none(), "get_history 无必填参数");

    // list_files：root/min_bytes/sort/limit/offset。
    let schema = &by_name("list_files")["inputSchema"];
    let props = &schema["properties"];
    assert_eq!(props["root"]["type"], "string");
    assert_eq!(props["min_bytes"]["type"], "integer");
    assert_eq!(props["min_bytes"]["minimum"], 0);
    assert_eq!(props["sort"]["enum"], json!(["size", "mtime", "path"]));
    assert_eq!(props["limit"]["type"], "integer");
    assert_eq!(props["limit"]["minimum"], 1);
    assert_eq!(props["limit"]["maximum"], 1000);
    assert_eq!(props["offset"]["type"], "integer");
    assert_eq!(props["offset"]["minimum"], 0);

    // rescan：full 可选布尔，默认 false。
    let schema = &by_name("rescan")["inputSchema"];
    assert_eq!(schema["properties"]["full"]["type"], "boolean");
    assert_eq!(schema["properties"]["full"]["default"], false);

    // 无参工具：get_overview / list_disks / list_categories / list_clean_candidates。
    for name in [
        "get_overview",
        "list_disks",
        "list_categories",
        "list_clean_candidates",
    ] {
        let schema = &by_name(name)["inputSchema"];
        assert_eq!(schema["properties"], json!({}), "{name} 应为无参");
        assert!(schema.get("required").is_none(), "{name} 无必填参数");
    }
}

#[test]
fn protocol_errors_use_expected_jsonrpc_codes_and_keep_serving() {
    let input = concat!(
        "not json at all\n",
        "\n",
        "   \r\n",
        "[1,2,3]\n",
        r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":true,"method":"ping"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"method":"no/such/method"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":4,"method":"ping"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"get_overview"}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"arguments":{}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"get_overview","arguments":[]}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":8,"method":"tools/call"}"#,
        "\r\n",
    );
    let responses = run_session(input, None, record_unexpected_rescan);
    // 13 条输入：2 条空行无响应，其余 11 条各一条响应。
    assert_eq!(responses.len(), 11, "{responses:?}");

    // 0: 非法 JSON → -32700，id 为 null。
    assert_eq!(responses[0]["error"]["code"], -32700, "{responses:?}");
    assert_eq!(responses[0]["id"], Value::Null);
    assert!(
        responses[0]["error"]["message"]
            .as_str()
            .expect("消息")
            .contains("解析错误")
    );
    // 1: 非对象 → -32600。
    assert_eq!(responses[1]["error"]["code"], -32600, "{responses:?}");
    assert_eq!(responses[1]["id"], Value::Null);
    // 2: jsonrpc 版本错误 → -32600，id 回显。
    assert_eq!(responses[2]["error"]["code"], -32600, "{responses:?}");
    assert_eq!(responses[2]["id"], 1);
    // 3: 缺 method → -32600。
    assert_eq!(responses[3]["error"]["code"], -32600, "{responses:?}");
    assert_eq!(responses[3]["id"], 2);
    // 4: id 为布尔 → -32600，id 为 null。
    assert_eq!(responses[4]["error"]["code"], -32600, "{responses:?}");
    assert_eq!(responses[4]["id"], Value::Null);
    // 5: 未知方法 → -32601。
    assert_eq!(
        responses[5]["error"]["code"], METHOD_NOT_FOUND,
        "{responses:?}"
    );
    assert_eq!(responses[5]["id"], 3);
    assert!(
        responses[5]["error"]["message"]
            .as_str()
            .expect("消息")
            .contains("no/such/method")
    );
    // 6: 非法请求之后服务器继续工作，ping 正常。
    assert_eq!(
        responses[6],
        json!({ "jsonrpc": "2.0", "id": 4, "result": {} })
    );
    // 7: 查询工具在 db_path=None 时是工具级错误（isError），不是 JSON-RPC error。
    assert!(responses[7].get("error").is_none(), "{responses:?}");
    let (text, is_error) = tool_payload(&responses[7]);
    assert!(is_error, "{responses:?}");
    assert!(text.contains("尚未扫描"), "{text}");
    // 8..10: tools/call 的 params 结构不合法 → -32602。
    for response in &responses[8..11] {
        assert_eq!(response["error"]["code"], -32602, "{responses:?}");
    }
}

#[test]
fn invalid_utf8_line_returns_parse_error_and_last_line_without_newline_is_processed() {
    let mut input: Vec<u8> = Vec::new();
    input.extend_from_slice(&[0xff, 0xfe, b'\n']);
    input.extend_from_slice(br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#); // 末尾无换行
    let mut output: Vec<u8> = Vec::new();
    serve(
        Cursor::new(input),
        &mut output,
        None,
        record_unexpected_rescan,
    )
    .expect("内存会话");
    let text = String::from_utf8(output).expect("stdout 为 UTF-8");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    let first: Value = serde_json::from_str(lines[0]).expect("第一行 JSON");
    assert_eq!(first["error"]["code"], -32700, "{first}");
    assert_eq!(first["id"], Value::Null);
    let second: Value = serde_json::from_str(lines[1]).expect("第二行 JSON");
    assert_eq!(second["result"], json!({}));
    assert_eq!(second["id"], 1);
}

#[test]
fn query_tools_without_database_return_not_scanned_tool_errors() {
    let (guard, path) = missing_db_path_in_temp("missing");
    assert!(!path.exists());
    let input = [
        call_tool("get_overview", json!({})),
        call_tool("list_disks", json!({})),
        call_tool("get_disk", json!({ "drive": "F:" })),
        call_tool(
            "list_apps",
            json!({ "query": "微信", "kind": "应用", "sort": "size", "limit": 10 }),
        ),
        call_tool("get_app", json!({ "id": "steam:2358720" })),
        call_tool("list_categories", json!({})),
        call_tool("get_history", json!({})),
        call_tool(
            "list_files",
            json!({ "root": "F:\\", "min_bytes": 0, "limit": 5, "offset": 0 }),
        ),
        call_tool("list_clean_candidates", json!({})),
    ]
    .concat();
    let responses = run_session(&input, Some(path.clone()), record_unexpected_rescan);
    assert_eq!(responses.len(), 9, "{responses:?}");
    for response in &responses {
        assert!(
            response.get("error").is_none(),
            "缺库应是工具级错误：{response}"
        );
        let (text, is_error) = tool_payload(response);
        assert!(is_error, "{response}");
        assert!(
            text.contains("尚未扫描"),
            "错误文本应包含「尚未扫描」：{text}"
        );
    }
    // 查询工具绝不创建数据库或目录。
    assert!(!guard.raw.join("nested").exists(), "缺库查询不应创建目录");
}

#[test]
fn query_tools_on_empty_database_return_not_scanned() {
    let guard = TempDir::new("empty");
    let path = guard.db_path();
    {
        // 用核心 Store 在临时目录里建一个空库（测试合成数据，不碰真实 LOCALAPPDATA）。
        let store = Store::open(&path).expect("创建临时空库");
        drop(store);
    }
    assert!(path.exists(), "空库应已创建");
    let input = [
        call_tool("get_overview", json!({})),
        call_tool("list_apps", json!({})),
        call_tool("list_files", json!({})),
        call_tool("get_disk", json!({ "drive": "F:" })),
    ]
    .concat();
    let responses = run_session(&input, Some(path), record_unexpected_rescan);
    assert_eq!(responses.len(), 4, "{responses:?}");
    for response in &responses {
        let (text, is_error) = tool_payload(response);
        assert!(is_error, "空库应是工具级错误：{response}");
        assert!(
            text.contains("尚未扫描"),
            "空库错误应包含「尚未扫描」：{text}"
        );
    }
}

#[test]
fn unknown_tool_and_argument_type_errors_are_tool_level_errors() {
    UNEXPECTED_RESCAN.store(false, Ordering::SeqCst);
    let input = [
        call_tool("no_such_tool", json!({})),
        call_tool("get_disk", json!({})),
        call_tool("get_disk", json!({ "drive": 5 })),
        call_tool("get_disk", json!({ "drive": "  " })),
        call_tool("list_apps", json!({ "limit": "10" })),
        call_tool("list_apps", json!({ "limit": -1 })),
        call_tool("list_apps", json!({ "limit": 1.5 })),
        call_tool("list_apps", json!({ "limit": 0 })),
        call_tool("list_apps", json!({ "kind": 3 })),
        call_tool("get_app", json!({})),
        call_tool("get_app", json!({ "id": "  ", "name": "" })),
        call_tool("get_app", json!({ "name": 7 })),
        call_tool("list_files", json!({ "min_bytes": -5 })),
        call_tool("list_files", json!({ "offset": "0" })),
        call_tool("list_files", json!({ "sort": 1 })),
        call_tool("rescan", json!({ "full": "yes" })),
    ]
    .concat();
    let responses = run_session(&input, None, record_unexpected_rescan);
    assert_eq!(responses.len(), 16, "{responses:?}");
    for (index, response) in responses.iter().enumerate() {
        assert!(
            response.get("error").is_none(),
            "工具参数错误应是工具级错误：{response}"
        );
        let (text, is_error) = tool_payload(response);
        assert!(is_error, "第 {index} 条应 isError=true：{response}");
        assert!(!text.is_empty(), "第 {index} 条错误文本不应为空");
    }
    let (unknown_text, _) = tool_payload(&responses[0]);
    assert!(
        unknown_text.contains("未知工具：no_such_tool"),
        "{unknown_text}"
    );
    let expected_fragments = [
        "drive",
        "drive",
        "drive",
        "limit",
        "limit",
        "limit",
        "limit",
        "kind",
        "id 或 name",
        "id 或 name",
        "name",
        "min_bytes",
        "offset",
        "sort",
        "full",
    ];
    for (response, fragment) in responses[1..].iter().zip(expected_fragments) {
        let (text, _) = tool_payload(response);
        assert!(
            text.contains(fragment),
            "错误文本应提到「{fragment}」：{text}"
        );
    }
    assert!(
        !UNEXPECTED_RESCAN.load(Ordering::SeqCst),
        "参数校验失败的 rescan 不应调用扫描执行器"
    );
}

#[test]
fn rescan_success_returns_scan_done_json_via_tool_result() {
    let (guard, path) = missing_db_path_in_temp("rescan-ok");
    let input = [
        call_tool("rescan", json!({})),
        call_tool("rescan", json!({ "full": true })),
        call_tool("rescan", json!({ "full": null, "arguments": "ignored" })),
    ]
    .concat();
    let responses = run_session(&input, Some(path.clone()), ok_rescan);
    assert_eq!(responses.len(), 3, "{responses:?}");
    for response in &responses {
        assert!(response.get("error").is_none(), "{response}");
        let (text, is_error) = tool_payload(response);
        assert!(!is_error, "rescan 成功不应标记 isError：{response}");
        let value: Value = serde_json::from_str(&text).expect("rescan 文本应为 JSON");
        assert_eq!(value["elapsed_ms"], 42);
        assert_eq!(value["scanned"], 7);
        assert_eq!(value["failed"][0]["drive"], "G:");
        assert_eq!(value["failed"][0]["error"], "读取失败");
    }
    // 注入的假 rescan 不会写盘：确认测试确实没有触碰任何文件或数据库。
    assert!(!guard.raw.join("nested").exists());
}

#[test]
fn rescan_maps_busy_lock_and_other_errors_to_tool_error_text() {
    let (guard, path) = missing_db_path_in_temp("rescan-err");

    // busy_error（「正在扫描中」）→ 精确文本。
    let busy = run_session(
        &call_tool("rescan", json!({})),
        Some(path.clone()),
        busy_rescan,
    );
    assert_eq!(busy.len(), 1, "{busy:?}");
    let (text, is_error) = tool_payload(&busy[0]);
    assert!(is_error);
    assert_eq!(text, "正在扫描中");

    // SQLite database is locked（is_busy_error）同样映射为「正在扫描中」。
    let locked = run_session(
        &call_tool("rescan", json!({ "full": true })),
        Some(path.clone()),
        locked_rescan,
    );
    let (text, is_error) = tool_payload(&locked[0]);
    assert!(is_error);
    assert_eq!(text, "正在扫描中");

    // 其它错误保留 core 的中文 Display 文本。
    let other = run_session(&call_tool("rescan", json!({})), Some(path), missing_rescan);
    let (text, is_error) = tool_payload(&other[0]);
    assert!(is_error);
    assert!(
        text.contains("未找到") && text.contains("测试用缺库错误"),
        "{text}"
    );
    assert!(!guard.raw.join("nested").exists(), "假 rescan 不应写盘");
}

#[test]
fn rescan_without_database_location_returns_not_scanned_without_scanning() {
    UNEXPECTED_RESCAN.store(false, Ordering::SeqCst);
    let responses = run_session(
        &call_tool("rescan", json!({})),
        None,
        record_unexpected_rescan,
    );
    assert_eq!(responses.len(), 1, "{responses:?}");
    let (text, is_error) = tool_payload(&responses[0]);
    assert!(is_error);
    assert!(text.contains("尚未扫描"), "{text}");
    assert!(
        !UNEXPECTED_RESCAN.load(Ordering::SeqCst),
        "缺少数据库路径时不应调用扫描执行器"
    );
}

#[test]
fn multiple_requests_in_one_stream_keep_order_and_ids() {
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#,
        "\r\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\r\n",
        r#"{"jsonrpc":"2.0","id":"b","method":"ping"}"#,
        "\r\n",
        r#"{"jsonrpc":"2.0","id":"c","method":"tools/list"}"#,
        "\r\n",
        r#"{"jsonrpc":"2.0","id":"d","method":"ping"}"#,
        "\r\n"
    );
    let responses = run_session(input, None, record_unexpected_rescan);
    let ids: Vec<&str> = responses
        .iter()
        .map(|response| response["id"].as_str().expect("id 应为字符串"))
        .collect();
    assert_eq!(ids, vec!["a", "b", "c", "d"]);
    assert_eq!(responses[0]["result"]["serverInfo"]["name"], "spacelume");
    assert_eq!(responses[1]["result"], json!({}));
    assert!(
        responses[2]["result"]["tools"]
            .as_array()
            .is_some_and(|tools| tools.len() == 10)
    );
    assert_eq!(responses[3]["result"], json!({}));
}

#[test]
fn app_lookup_key_prefers_non_empty_id_then_name() {
    assert_eq!(
        app_lookup_key(Some("steam:1"), Some("某游戏")).expect("id 优先"),
        "steam:1"
    );
    assert_eq!(
        app_lookup_key(Some("  "), Some("微信")).expect("空 id 退回 name"),
        "微信"
    );
    assert_eq!(
        app_lookup_key(None, Some(" 微信 ")).expect("name 去空白"),
        "微信"
    );
    let err = app_lookup_key(None, None).expect_err("两者都缺应报错");
    assert!(err.contains("id 或 name"), "{err}");
    let err = app_lookup_key(Some(" "), Some("")).expect_err("两者都空应报错");
    assert!(err.contains("id 或 name"), "{err}");
}

/// 合成数据 fixture（只在 `%TEMP%` 临时目录里建库写行）：一个卷 F: + 决策/汇总/文件行 + 快照。
/// 不调用扫描引擎，不触碰真实磁盘或真实 `%LOCALAPPDATA%`。
fn build_synthetic_db(db_path: &Path) {
    {
        let store = Store::open(db_path).expect("建立合成库 schema");
        drop(store);
    }
    {
        let conn = rusqlite::Connection::open(db_path).expect("打开合成库写 fixture");
        conn.execute_batch("BEGIN IMMEDIATE;").expect("开始事务");
        conn.execute(
            "INSERT INTO scan(g,vol,root,full) VALUES(1,'VOL-F','F:\\',1)",
            [],
        )
        .expect("插入 scan");
        conn.execute("INSERT INTO head(vol,g) VALUES('VOL-F',1)", [])
            .expect("插入 head");
        // (t, kind, owner, title, role, origin, bytes)
        type DecisionRow = (
            i64,
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            i64,
        );
        let decisions: [DecisionRow; 6] = [
            (
                101,
                "游戏",
                "steam:2358720",
                "黑神话：悟空",
                "游戏本体",
                "F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong",
                1000,
            ),
            (
                102,
                "应用",
                "msix:Tencent.WeChat_abc",
                "微信",
                "应用本体",
                "F:\\WeChat Files",
                700,
            ),
            (
                103,
                "应用",
                "msix:Tencent.WeChat_abc",
                "微信",
                "应用数据",
                "F:\\WeChatCache",
                100,
            ),
            (
                104,
                "应用",
                "local-app:JianyingPro",
                "剪映专业版",
                "应用本体",
                "F:\\JianyingPro Drafts",
                400,
            ),
            (105, "文档", "location:abc", "文档", "文档", "F:\\Docs", 300),
            (
                107,
                "系统",
                "windows",
                "Windows",
                "系统文件",
                "F:\\Windows",
                150,
            ),
        ];
        for (t, kind, owner, title, role, origin, bytes) in decisions {
            conn.execute(
                "INSERT INTO decision(t,g,kind,owner,title,role,why,related,origin) VALUES(?1,1,?2,?3,?4,?5,'依据','',?6)",
                params![t, kind, owner, title, role, origin],
            )
            .expect("插入 decision");
            conn.execute(
                "INSERT INTO roll(g,n,t,bytes,logical,files) VALUES(1,1,?1,?2,?2,1)",
                params![t, bytes],
            )
            .expect("插入 roll");
        }
        // 目录项：根 + 子目录；计费文件 changed 为 Windows FILETIME 刻度。
        let filetime = |secs: i64| (secs + 11_644_473_600) * 10_000_000;
        conn.execute(
            "INSERT INTO entry(g,n,p,depth,name,k,folder,dir,bytes,logical,changed,links,flags,skip,marker,tag,bill,search_alias) VALUES(1,1,0,0,'F:','rootkey',1,'F:\\',NULL,NULL,0,1,16,NULL,NULL,0,0,'')",
            [],
        )
        .expect("插入根目录 entry");
        conn.execute(
            "INSERT INTO entry(g,n,p,depth,name,k,folder,dir,bytes,logical,changed,links,flags,skip,marker,tag,bill,search_alias) VALUES(1,2,1,1,'Media','mediakey',1,'F:\\Media',NULL,NULL,0,1,16,NULL,NULL,0,0,'')",
            [],
        )
        .expect("插入子目录 entry");
        // (n, p, name, bytes, changed_unix, skip, bill)
        type FileRow = (i64, i64, &'static str, i64, i64, Option<&'static str>, i64);
        let files: [FileRow; 7] = [
            (11, 2, "a.txt", 100, 1_700_000_300, None, 105),
            (12, 2, "b.mp4", 4000, 1_700_000_100, None, 101),
            (13, 2, "c.bin", 5000, 1_700_000_200, None, 101),
            (14, 2, "empty.txt", 0, 1_700_000_400, None, 105),
            (15, 1, "rootfile.log", 300, 1_700_000_050, None, 105),
            (
                16,
                2,
                "skip.mp4",
                9999,
                1_700_000_600,
                Some("没有访问权限"),
                101,
            ),
            (17, 2, "uncounted.mp4", 8888, 1_700_000_700, None, 0),
        ];
        for (n, p, name, bytes, changed, skip, bill) in files {
            conn.execute(
                "INSERT INTO entry(g,n,p,depth,name,k,folder,dir,bytes,logical,changed,links,flags,skip,marker,tag,bill,search_alias) VALUES(1,?1,?2,2,?3,?4,0,NULL,?5,?5,?6,1,0,?7,NULL,?8,?8,'')",
                params![
                    n,
                    p,
                    name,
                    format!("k{n}"),
                    bytes,
                    filetime(changed),
                    skip,
                    bill
                ],
            )
            .expect("插入文件 entry");
        }
        conn.execute_batch("COMMIT;").expect("提交 fixture 事务");
    }
    let mut volume = Volume {
        id: "VOL-F".to_owned(),
        root: "F:\\".to_owned(),
        label: "新加卷".to_owned(),
        format: "NTFS".to_owned(),
        online: true,
        total: 10_000,
        free: 4_000,
        available: 4_000,
        generation: 1,
        revision: 1,
        index_root: "F:\\".to_owned(),
        whole: true,
        ..Volume::default()
    };
    volume.sweep_time = 639_000_000_000_000_000;
    let installed = Installed {
        id: "steam:2358720".to_owned(),
        name: "黑神话：悟空".to_owned(),
        kind: "Steam 游戏".to_owned(),
        ..Installed::default()
    };
    let snapshot = Snapshot {
        volumes: vec![volume],
        apps: vec![installed],
        saved: 639_000_000_000_000_000,
        ..Snapshot::default()
    };
    let store = Store::open(db_path).expect("重新打开合成库以保存快照");
    let token = CancelToken::new();
    store
        .save_snapshot(&snapshot, &token)
        .expect("保存合成快照");
}

#[test]
fn query_tools_return_real_data_from_synthetic_database() {
    let guard = TempDir::new("synthetic");
    let path = guard.db_path();
    build_synthetic_db(&path);

    let calls: [(&str, Value); 12] = [
        ("get_overview", json!({})),
        ("list_disks", json!({})),
        ("get_disk", json!({ "drive": "F:" })),
        ("list_apps", json!({ "kind": "游戏" })),
        (
            "list_apps",
            json!({ "query": "微信", "sort": "name", "limit": 5 }),
        ),
        ("get_app", json!({ "name": "微信" })),
        ("get_app", json!({ "id": "steam:2358720", "name": "微信" })),
        ("list_categories", json!({})),
        (
            "list_files",
            json!({ "sort": "size", "limit": 2, "offset": 0 }),
        ),
        (
            "list_files",
            json!({ "root": "F:\\Media", "min_bytes": 1000 }),
        ),
        ("list_clean_candidates", json!({})),
        ("get_history", json!({})),
    ];
    let input: String = calls
        .iter()
        .map(|(name, args)| call_tool(name, args.clone()))
        .collect();
    let responses = run_session(&input, Some(path), record_unexpected_rescan);
    assert_eq!(responses.len(), calls.len(), "{responses:?}");

    let payload = |index: usize| -> Value {
        let (text, is_error) = tool_payload(&responses[index]);
        assert!(!is_error, "工具 {} 不应失败：{text}", calls[index].0);
        serde_json::from_str(&text)
            .unwrap_or_else(|err| panic!("工具 {} 的文本应为 JSON：{err}\n{text}", calls[index].0))
    };

    // get_overview：与 core 查询口径一致（F 卷：used = 10_000 - 4_000 = 6000）。
    let overview = payload(0);
    assert_eq!(overview["drives_online"], 1);
    assert_eq!(overview["used_bytes"], 6000);
    assert_eq!(overview["total_bytes"], 10_000);
    assert_eq!(overview["free_bytes"], 4000);
    assert_eq!(overview["apps_count"], 3);
    assert_eq!(overview["locations_count"], 4);
    assert_eq!(overview["scanned_at"], "2025-11-29T08:00:00Z");
    let categories = overview["categories"].as_array().expect("categories 数组");
    assert_eq!(categories.len(), 13);
    assert_eq!(categories[0]["name"], "应用");
    assert_eq!(categories[0]["bytes"], 1200);
    assert_eq!(categories[0]["color"], "#ff7ab8");
    assert_eq!(categories[1]["name"], "游戏");
    assert_eq!(categories[1]["bytes"], 1000);

    // list_disks
    let disks = payload(1);
    assert_eq!(disks.as_array().expect("磁盘数组").len(), 1);
    assert_eq!(disks[0]["drive"], "F:");
    assert_eq!(disks[0]["name"], "新加卷");
    assert_eq!(disks[0]["fs"], "NTFS");
    assert_eq!(disks[0]["total_bytes"], 10_000);
    assert_eq!(disks[0]["used_bytes"], 6000);
    assert_eq!(disks[0]["free_bytes"], 4000);
    assert_eq!(disks[0]["state"], "online");
    assert_eq!(disks[0]["pct"], 60.0);

    // get_disk：磁盘字段平铺 + 非零分类（字节降序）
    let disk = payload(2);
    assert_eq!(disk["drive"], "F:");
    let disk_categories = disk["categories"].as_array().expect("分类拆分数组");
    let disk_pairs: Vec<(&str, i64)> = disk_categories
        .iter()
        .map(|category| {
            (
                category["name"].as_str().expect("分类名"),
                category["bytes"].as_i64().expect("分类字节"),
            )
        })
        .collect();
    assert_eq!(
        disk_pairs,
        vec![
            ("应用", 1200),
            ("游戏", 1000),
            ("文档", 300),
            ("Windows 系统", 150)
        ]
    );

    // list_apps kind=游戏
    let games = payload(3);
    assert_eq!(games.as_array().expect("应用数组").len(), 1);
    assert_eq!(games[0]["id"], "steam:2358720");
    assert_eq!(games[0]["name"], "黑神话：悟空");
    assert_eq!(games[0]["kind"], "游戏");
    assert_eq!(games[0]["folder_name"], "BlackMythWukong");
    assert_eq!(games[0]["bytes"], 1000);
    assert_eq!(games[0]["locations"][0]["drive"], "F:");
    assert_eq!(games[0]["locations"][0]["bytes"], 1000);
    assert_eq!(
        games[0]["locations"][0]["path"],
        "F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong"
    );

    // list_apps query=微信（跨两处位置合并为 800 字节）
    let wechat_list = payload(4);
    assert_eq!(wechat_list.as_array().expect("应用数组").len(), 1);
    assert_eq!(wechat_list[0]["name"], "微信");
    assert_eq!(wechat_list[0]["bytes"], 800);
    assert_eq!(
        wechat_list[0]["locations"]
            .as_array()
            .expect("位置数组")
            .len(),
        2
    );

    // get_app name=微信
    let wechat = payload(5);
    assert_eq!(wechat["id"], "msix:Tencent.WeChat_abc");
    assert_eq!(wechat["name"], "微信");
    assert_eq!(wechat["kind"], "应用");
    assert_eq!(wechat["bytes"], 800);
    let locations = wechat["locations"].as_array().expect("位置数组");
    assert_eq!(locations.len(), 2);
    assert_eq!(locations[0]["path"], "F:\\WeChat Files");
    assert_eq!(locations[0]["drive"], "F:");
    assert_eq!(locations[0]["bytes"], 700);
    assert_eq!(locations[1]["path"], "F:\\WeChatCache");
    assert_eq!(locations[1]["bytes"], 100);

    // get_app：id 与 name 同时提供时优先 id
    let by_id = payload(6);
    assert_eq!(by_id["id"], "steam:2358720");
    assert_eq!(by_id["name"], "黑神话：悟空");

    // list_categories 与 overview.categories 相同
    let listed_categories = payload(7);
    assert_eq!(listed_categories, overview["categories"]);

    // list_files：size 降序分页（total 是匹配总数；跳过项/未计费项不出现）
    let files = payload(8);
    assert_eq!(files["total"], 5);
    let items = files["items"].as_array().expect("items 数组");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["bytes"], 5000);
    assert_eq!(items[0]["mtime"], 1_700_000_200);
    assert!(
        items[0]["path"].as_str().expect("path").ends_with("c.bin"),
        "{}",
        items[0]["path"]
    );
    assert_eq!(items[1]["bytes"], 4000);
    assert!(
        items[1]["path"].as_str().expect("path").ends_with("b.mp4"),
        "{}",
        items[1]["path"]
    );

    // list_files：root + min_bytes 过滤
    let filtered = payload(9);
    assert_eq!(filtered["total"], 2);
    let filtered_items = filtered["items"].as_array().expect("items 数组");
    assert_eq!(filtered_items.len(), 2);
    assert!(filtered_items.iter().all(|item| {
        item["bytes"].as_u64().is_some_and(|bytes| bytes >= 1000)
            && item["path"]
                .as_str()
                .is_some_and(|path| path.starts_with("F:\\Media"))
    }));

    // list_clean_candidates：成功读取即返回 JSON 数组
    let clean = payload(10);
    assert!(
        clean.is_array(),
        "list_clean_candidates 应返回数组：{clean}"
    );

    // get_history：合成库没有扫描历史快照，返回空报告（days 默认 30）。
    let history = payload(11);
    assert_eq!(history["days"], 30);
    assert!(history["latest"].is_null(), "{history}");
    assert!(history["baseline"].is_null(), "{history}");
    assert_eq!(history["points"], json!([]));
    assert_eq!(history["categories"], json!([]));
    assert_eq!(history["directories"], json!([]));
    assert_eq!(history["apps"], json!([]));
}

#[test]
fn get_history_tool_reports_snapshots_and_validates_days() {
    let guard = TempDir::new("history-tool");
    let path = guard.db_path();
    build_synthetic_db(&path);
    {
        let store = Store::open(&path).expect("打开合成库写连接");
        assert!(
            spacelume_core::history::record_snapshot(&store, 1_798_632_000)
                .expect("记录合成历史快照")
        );
    }
    let input = [
        call_tool("get_history", json!({})),
        call_tool("get_history", json!({ "days": 7 })),
        call_tool("get_history", json!({ "days": 90 })),
        call_tool("get_history", json!({ "days": 15 })),
        call_tool("get_history", json!({ "days": "30" })),
        call_tool("get_history", json!({ "days": -1 })),
    ]
    .concat();
    let responses = run_session(&input, Some(path), record_unexpected_rescan);
    assert_eq!(responses.len(), 6, "{responses:?}");
    for (index, expected_days) in [(0usize, 30u64), (1, 7), (2, 90)] {
        let (text, is_error) = tool_payload(&responses[index]);
        assert!(!is_error, "get_history 应成功：{text}");
        let value: Value = serde_json::from_str(&text)
            .unwrap_or_else(|err| panic!("get_history 文本应为 JSON：{err}\n{text}"));
        assert_eq!(value["days"], expected_days);
        assert!(value["latest"].is_object(), "{value}");
        assert_eq!(value["baseline"], value["latest"]);
        assert_eq!(value["points"].as_array().map(Vec::len), Some(1));
        assert_eq!(value["latest"]["day"], "2026-12-30");
        assert_eq!(value["latest"]["captured_at"], 1_798_632_000);
        assert!(
            value["categories"]
                .as_array()
                .is_some_and(|items| items.len() == 13)
        );
        assert!(value["directories"].is_array(), "{value}");
        assert!(value["apps"].is_array(), "{value}");
    }
    let (text15, is_error) = tool_payload(&responses[3]);
    assert!(is_error);
    assert!(
        text15.contains("不支持的时间范围：15（应为 7、30 或 90 天）"),
        "{text15}"
    );
    let (text_str, is_error) = tool_payload(&responses[4]);
    assert!(is_error);
    assert!(text_str.contains("参数 days 必须是非负整数"), "{text_str}");
    let (text_neg, is_error) = tool_payload(&responses[5]);
    assert!(is_error);
    assert!(text_neg.contains("参数 days 必须是非负整数"), "{text_neg}");
}

#[test]
fn cli_query_subcommands_succeed_with_synthetic_database() {
    use crate::{Command, execute_with_database};

    let guard = TempDir::new("cli-subcommands");
    let path = guard.db_path();
    build_synthetic_db(&path);

    // 每个查询子命令都经 `execute_with_database` 走「只读打开 → core 查询 → JSON/中文文本」
    // 真实路径：输出注入内存缓冲（生产为 stdout 锁），合成库在 %TEMP%，不触碰真实 LOCALAPPDATA。
    let commands = vec![
        Command::Overview { json: false },
        Command::Overview { json: true },
        Command::Disks { json: false },
        Command::Disks { json: true },
        Command::Disk {
            drive: "F:".to_owned(),
            json: false,
        },
        Command::Disk {
            drive: "F".to_owned(),
            json: true,
        },
        Command::Categories { json: false },
        Command::Categories { json: true },
        Command::Apps {
            query: None,
            kind: None,
            sort: None,
            limit: None,
            json: false,
        },
        Command::Apps {
            query: Some("微信".to_owned()),
            kind: Some("应用".to_owned()),
            sort: Some("size".to_owned()),
            limit: Some(10),
            json: true,
        },
        Command::Apps {
            query: None,
            kind: Some("游戏".to_owned()),
            sort: Some("name".to_owned()),
            limit: Some(1),
            json: false,
        },
        Command::App {
            id: "微信".to_owned(),
            json: false,
        },
        Command::App {
            id: "steam:2358720".to_owned(),
            json: true,
        },
        Command::Files {
            root: None,
            min_bytes: None,
            sort: Some("size".to_owned()),
            limit: 10,
            offset: 0,
            json: true,
        },
        Command::Files {
            root: Some("F:\\Media".to_owned()),
            min_bytes: Some(1000),
            sort: Some("mtime".to_owned()),
            limit: 10,
            offset: 0,
            json: false,
        },
        Command::Files {
            root: None,
            min_bytes: None,
            sort: Some("path".to_owned()),
            limit: 50,
            offset: 100,
            json: false,
        },
        Command::Clean { json: false },
        Command::Clean { json: true },
        Command::History {
            days: 30,
            json: false,
        },
        Command::History {
            days: 7,
            json: true,
        },
        Command::History {
            days: 90,
            json: false,
        },
    ];
    let mut sink: Vec<u8> = Vec::new();
    for command in commands {
        let debug = format!("{command:?}");
        let outcome = execute_with_database(command, Some(path.clone()), &mut sink);
        assert!(
            matches!(outcome, Ok(0)),
            "查询子命令应成功且退出码为 0：{debug} → {outcome:?}"
        );
        assert!(!sink.is_empty(), "查询子命令应产生输出：{debug}");
        sink.clear();
    }

    // 参数校验 / 业务错误：友好中文文本来自 core（limit=0 为 CLI 前置校验）。
    let error_cases = vec![
        (
            Command::Apps {
                query: None,
                kind: Some("PDF".to_owned()),
                sort: None,
                limit: None,
                json: false,
            },
            "不支持的 kind",
        ),
        (
            Command::Apps {
                query: None,
                kind: None,
                sort: Some("bogus".to_owned()),
                limit: None,
                json: false,
            },
            "不支持的排序方式",
        ),
        (
            Command::Apps {
                query: None,
                kind: None,
                sort: None,
                limit: Some(0),
                json: true,
            },
            "--limit 必须大于 0。",
        ),
        (
            Command::Files {
                root: None,
                min_bytes: None,
                sort: Some("name".to_owned()),
                limit: 10,
                offset: 0,
                json: false,
            },
            "不支持的排序方式",
        ),
        (
            Command::Files {
                root: None,
                min_bytes: None,
                sort: None,
                limit: 0,
                offset: 0,
                json: false,
            },
            "--limit 必须大于 0。",
        ),
        (
            Command::Files {
                root: None,
                min_bytes: None,
                sort: None,
                limit: 5000,
                offset: 0,
                json: true,
            },
            "limit 必须在 1..=1000 之间",
        ),
        (
            Command::Files {
                root: Some("relative\\path".to_owned()),
                min_bytes: None,
                sort: None,
                limit: 10,
                offset: 0,
                json: false,
            },
            "root 必须是盘符绝对路径",
        ),
        (
            Command::App {
                id: "不存在的应用".to_owned(),
                json: true,
            },
            "找不到应用",
        ),
        (
            Command::Disk {
                drive: "Z:".to_owned(),
                json: true,
            },
            "找不到该磁盘",
        ),
        (
            Command::History {
                days: 15,
                json: true,
            },
            "不支持的时间范围：15",
        ),
    ];
    for (command, expected) in error_cases {
        let debug = format!("{command:?}");
        let err = execute_with_database(command, Some(path.clone()), &mut sink)
            .expect_err("参数/业务错误应返回中文错误");
        assert!(
            err.contains(expected),
            "错误应包含「{expected}」：{debug} → {err}"
        );
        assert!(sink.is_empty(), "错误时不应向 stdout 写任何内容：{debug}");
    }

    // 缺库 / 未设置数据库位置：查询子命令统一「尚未扫描」，且不创建任何文件。
    let missing_guard = TempDir::new("cli-subcommands-missing");
    let missing_path = missing_guard.db_path();
    for command in [
        Command::Overview { json: true },
        Command::Apps {
            query: None,
            kind: None,
            sort: None,
            limit: None,
            json: true,
        },
        Command::Files {
            root: None,
            min_bytes: None,
            sort: None,
            limit: 10,
            offset: 0,
            json: true,
        },
        Command::Clean { json: true },
        Command::History {
            days: 30,
            json: true,
        },
    ] {
        let err = execute_with_database(command, Some(missing_path.clone()), &mut sink)
            .expect_err("缺库应报错");
        assert!(err.contains("尚未扫描"), "{err}");
        assert!(sink.is_empty(), "缺库时 stdout 应为空");
    }
    let err = execute_with_database(Command::Overview { json: true }, None, &mut sink)
        .expect_err("未设置数据库位置应报错");
    assert!(err.contains("尚未扫描"), "{err}");
    assert!(sink.is_empty(), "未设置数据库位置时 stdout 应为空");
    assert!(!missing_path.exists(), "查询不应创建数据库");
}

#[test]
fn cli_query_output_formats_on_synthetic_database() {
    use crate::{Command, execute_with_database};

    let guard = TempDir::new("cli-output");
    let path = guard.db_path();
    build_synthetic_db(&path);

    // 执行一个查询子命令：返回退出码与「stdout」文本（内存缓冲；生产写 stdout 锁）。
    let run = |command: Command| -> (u8, String) {
        let mut buffer: Vec<u8> = Vec::new();
        let debug = format!("{command:?}");
        let code = execute_with_database(command, Some(path.clone()), &mut buffer)
            .unwrap_or_else(|err| panic!("查询子命令应成功：{debug} → {err}"));
        let text = String::from_utf8(buffer).expect("stdout 应为 UTF-8");
        (code, text)
    };
    let parse_json = |what: &str, text: &str| -> Value {
        let trimmed = text.trim();
        assert!(
            trimmed.starts_with('{') || trimmed.starts_with('['),
            "{what} 的 --json 输出必须以 JSON 起头（stdout 不得混入日志）：{text}"
        );
        serde_json::from_str::<Value>(trimmed)
            .unwrap_or_else(|err| panic!("{what} 的 --json 输出必须整体是合法 JSON：{err}\n{text}"))
    };

    // overview：--json 为纯 DTO JSON；人类文本带中文标签与格式化大小。
    let (code, text) = run(Command::Overview { json: true });
    assert_eq!(code, 0);
    let overview_json = parse_json("overview", &text);
    assert_eq!(overview_json["apps_count"], 3);
    assert_eq!(overview_json["locations_count"], 4);
    assert_eq!(overview_json["used_bytes"], 6000);
    assert!(
        overview_json["categories"]
            .as_array()
            .is_some_and(|categories| categories.len() == 13)
    );
    let (code, text) = run(Command::Overview { json: false });
    assert_eq!(code, 0);
    assert!(text.contains("Spacelume 空间总览"), "{text}");
    assert!(text.contains("应用与游戏：3 个（4 个位置）"), "{text}");
    assert!(text.contains("已用：5.9 KiB（6000 字节）"), "{text}");
    assert!(text.contains("游戏：1000 B（16.7%）"), "{text}");
    assert!(
        !text.trim_start().starts_with('{'),
        "人类文本不应是 JSON：{text}"
    );

    // disks / disk
    let (code, text) = run(Command::Disks { json: true });
    assert_eq!(code, 0);
    let disks_json = parse_json("disks", &text);
    assert_eq!(disks_json.as_array().expect("磁盘数组").len(), 1);
    assert_eq!(disks_json[0]["drive"], "F:");
    assert_eq!(disks_json[0]["state"], "online");
    let (code, text) = run(Command::Disks { json: false });
    assert_eq!(code, 0);
    assert!(
        text.contains("F: 新加卷 [NTFS] 在线：已用 5.9 KiB / 总计 9.8 KiB，剩余 3.9 KiB（60.0%）"),
        "{text}"
    );

    let (code, text) = run(Command::Disk {
        drive: "F:".to_owned(),
        json: true,
    });
    assert_eq!(code, 0);
    let disk_json = parse_json("disk", &text);
    assert_eq!(disk_json["drive"], "F:");
    assert_eq!(disk_json["categories"][0]["name"], "应用");
    assert_eq!(disk_json["categories"][0]["bytes"], 1200);
    let (code, text) = run(Command::Disk {
        drive: "F".to_owned(),
        json: false,
    });
    assert_eq!(code, 0);
    assert!(text.contains("分类拆分：\n  应用：1.2 KiB"), "{text}");
    assert!(text.contains("  游戏：1000 B"), "{text}");

    // categories
    let (code, text) = run(Command::Categories { json: true });
    assert_eq!(code, 0);
    let categories_json = parse_json("categories", &text);
    assert_eq!(categories_json, overview_json["categories"]);
    let (code, text) = run(Command::Categories { json: false });
    assert_eq!(code, 0);
    assert!(text.contains("分类占用（共 13 类）："), "{text}");
    assert!(text.contains("应用：1.2 KiB（20.0%）"), "{text}");

    // apps：过滤 + JSON；人类文本列名称/类型/大小/文件夹/id/位置。
    let (code, text) = run(Command::Apps {
        query: Some("微信".to_owned()),
        kind: Some("应用".to_owned()),
        sort: Some("size".to_owned()),
        limit: Some(10),
        json: true,
    });
    assert_eq!(code, 0);
    let apps_json = parse_json("apps", &text);
    assert_eq!(apps_json.as_array().expect("应用数组").len(), 1);
    assert_eq!(apps_json[0]["name"], "微信");
    assert_eq!(apps_json[0]["kind"], "应用");
    assert_eq!(apps_json[0]["bytes"], 800);
    let (code, text) = run(Command::Apps {
        query: None,
        kind: Some("游戏".to_owned()),
        sort: Some("name".to_owned()),
        limit: Some(1),
        json: false,
    });
    assert_eq!(code, 0);
    assert!(text.contains("应用与游戏（共 1 个）："), "{text}");
    assert!(text.contains("黑神话：悟空 [游戏] 1000 B"), "{text}");
    assert!(text.contains("文件夹：BlackMythWukong"), "{text}");
    assert!(text.contains("id：steam:2358720"), "{text}");
    assert!(
        text.contains("F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong"),
        "{text}"
    );
    let (code, text) = run(Command::Apps {
        query: None,
        kind: None,
        sort: None,
        limit: None,
        json: false,
    });
    assert_eq!(code, 0);
    assert!(text.contains("应用与游戏（共 3 个）："), "{text}");

    // app：按 id（JSON）与按中文名（文本）
    let (code, text) = run(Command::App {
        id: "steam:2358720".to_owned(),
        json: true,
    });
    assert_eq!(code, 0);
    let app_json = parse_json("app", &text);
    assert_eq!(app_json["id"], "steam:2358720");
    assert_eq!(app_json["name"], "黑神话：悟空");
    assert_eq!(
        app_json["locations"][0]["path"],
        "F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong"
    );
    let (code, text) = run(Command::App {
        id: "微信".to_owned(),
        json: false,
    });
    assert_eq!(code, 0);
    assert!(text.contains("名称：微信"), "{text}");
    assert!(text.contains("类型：应用"), "{text}");
    assert!(text.contains("id：msix:Tencent.WeChat_abc"), "{text}");
    assert!(text.contains("总占用：800 B（800 字节）"), "{text}");
    assert!(text.contains("- F: 700 B  F:\\WeChat Files"), "{text}");

    // files：分页 JSON 与过滤后的人类文本
    let (code, text) = run(Command::Files {
        root: None,
        min_bytes: None,
        sort: Some("size".to_owned()),
        limit: 10,
        offset: 0,
        json: true,
    });
    assert_eq!(code, 0);
    let files_json = parse_json("files", &text);
    assert_eq!(files_json["total"], 5);
    assert_eq!(files_json["items"][0]["bytes"], 5000);
    assert!(
        files_json["items"][0]["path"]
            .as_str()
            .is_some_and(|p| p.ends_with("c.bin")),
        "{text}"
    );
    let (code, text) = run(Command::Files {
        root: Some("F:\\Media".to_owned()),
        min_bytes: Some(1000),
        sort: Some("mtime".to_owned()),
        limit: 10,
        offset: 0,
        json: false,
    });
    assert_eq!(code, 0);
    assert!(text.contains("共 2 个文件，本页 2 条："), "{text}");
    assert!(text.contains("F:\\Media\\c.bin"), "{text}");
    let (code, text) = run(Command::Files {
        root: None,
        min_bytes: None,
        sort: Some("path".to_owned()),
        limit: 50,
        offset: 100,
        json: false,
    });
    assert_eq!(code, 0);
    assert_eq!(text.trim(), "共 5 个文件，本页无条目。");

    // clean：JSON 数组 / 人类文本（明确只读、不删除）
    let (code, text) = run(Command::Clean { json: true });
    assert_eq!(code, 0);
    let clean_json = parse_json("clean", &text);
    assert!(clean_json.is_array(), "{text}");
    let (code, text) = run(Command::Clean { json: false });
    assert_eq!(code, 0);
    assert!(text.contains("不会删除任何文件"), "{text}");

    // history：无快照时 JSON 为空报告、人类文本给出基线提示。
    let (code, text) = run(Command::History {
        days: 30,
        json: true,
    });
    assert_eq!(code, 0);
    let history_json = parse_json("history", &text);
    assert_eq!(history_json["days"], 30);
    assert!(history_json["latest"].is_null(), "{history_json}");
    assert!(history_json["baseline"].is_null(), "{history_json}");
    assert_eq!(history_json["points"], json!([]));
    let (code, text) = run(Command::History {
        days: 30,
        json: false,
    });
    assert_eq!(code, 0);
    assert!(text.contains("还没有历史快照"), "{text}");

    // 记录一份快照后：JSON 返回单份基线；人类文本列出分类变化。
    {
        let store = Store::open(&path).expect("打开合成库写连接");
        assert!(
            spacelume_core::history::record_snapshot(&store, 1_798_632_000)
                .expect("记录合成历史快照")
        );
    }
    let (code, text) = run(Command::History {
        days: 30,
        json: true,
    });
    assert_eq!(code, 0);
    let history_json = parse_json("history", &text);
    assert_eq!(history_json["days"], 30);
    assert_eq!(history_json["points"].as_array().map(Vec::len), Some(1));
    assert_eq!(history_json["latest"], history_json["baseline"]);
    assert_eq!(history_json["latest"]["day"], "2026-12-30");
    assert_eq!(
        history_json["categories"].as_array().map(Vec::len),
        Some(13)
    );
    let (code, text) = run(Command::History {
        days: 7,
        json: false,
    });
    assert_eq!(code, 0);
    assert!(text.contains("空间变化（近 7 天，共 1 份快照）"), "{text}");
    assert!(text.contains("分类变化："), "{text}");
    assert!(text.contains("合计变化：0 B"), "{text}");
}
