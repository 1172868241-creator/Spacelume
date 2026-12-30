//! `crates/spacelume-cli/src/main.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use clap::CommandFactory;
use spacelume_core::query::Overview;

#[test]
fn command_definition_is_valid() {
    Cli::command().debug_assert();
}

#[test]
fn scan_defaults_and_flags_parse() {
    let cli = Cli::try_parse_from(["spacelume-cli", "scan"]).expect("解析 scan 默认值");
    assert!(
        matches!(
            cli.command,
            Command::Scan {
                full: false,
                drive: None
            }
        ),
        "scan 默认应为增量全盘：{:?}",
        cli.command
    );

    let cli = Cli::try_parse_from(["spacelume-cli", "scan", "--full", "--drive", "F:"])
        .expect("解析 scan 参数");
    match cli.command {
        Command::Scan { full, drive } => {
            assert!(full);
            assert_eq!(drive.as_deref(), Some("F:"));
        }
        other => panic!("应为 Scan：{other:?}"),
    }
}

#[test]
fn simple_query_commands_parse() {
    let cli = Cli::try_parse_from(["spacelume-cli", "overview"]).expect("解析 overview");
    assert!(matches!(cli.command, Command::Overview { json: false }));

    let cli =
        Cli::try_parse_from(["spacelume-cli", "overview", "--json"]).expect("解析 overview --json");
    assert!(matches!(cli.command, Command::Overview { json: true }));

    let cli = Cli::try_parse_from(["spacelume-cli", "disks"]).expect("解析 disks");
    assert!(matches!(cli.command, Command::Disks { json: false }));

    let cli = Cli::try_parse_from(["spacelume-cli", "disks", "--json"]).expect("解析 disks --json");
    assert!(matches!(cli.command, Command::Disks { json: true }));

    let cli = Cli::try_parse_from(["spacelume-cli", "disk", "F:", "--json"]).expect("解析 disk");
    match cli.command {
        Command::Disk { drive, json } => {
            assert_eq!(drive, "F:");
            assert!(json);
        }
        other => panic!("应为 Disk：{other:?}"),
    }

    let cli = Cli::try_parse_from(["spacelume-cli", "categories"]).expect("解析 categories");
    assert!(matches!(cli.command, Command::Categories { json: false }));

    let cli = Cli::try_parse_from(["spacelume-cli", "categories", "--json"])
        .expect("解析 categories --json");
    assert!(matches!(cli.command, Command::Categories { json: true }));

    let cli = Cli::try_parse_from(["spacelume-cli", "clean"]).expect("解析 clean");
    assert!(matches!(cli.command, Command::Clean { json: false }));

    let cli = Cli::try_parse_from(["spacelume-cli", "clean", "--json"]).expect("解析 clean --json");
    assert!(matches!(cli.command, Command::Clean { json: true }));
    let cli = Cli::try_parse_from(["spacelume-cli", "cache-folders"]).expect("解析 cache-folders");
    assert!(matches!(cli.command, Command::CacheFolders { json: false }));
    let cli = Cli::try_parse_from(["spacelume-cli", "cache-folders", "--json"])
        .expect("解析 cache-folders --json");
    assert!(matches!(cli.command, Command::CacheFolders { json: true }));

    let cli = Cli::try_parse_from(["spacelume-cli", "history"]).expect("解析 history 默认值");
    assert!(matches!(
        cli.command,
        Command::History {
            days: 30,
            json: false
        }
    ));
    let cli = Cli::try_parse_from(["spacelume-cli", "history", "--days", "7", "--json"])
        .expect("解析 history 参数");
    match cli.command {
        Command::History { days, json } => {
            assert_eq!(days, 7);
            assert!(json);
        }
        other => panic!("应为 History：{other:?}"),
    }

    let cli = Cli::try_parse_from(["spacelume-cli", "mcp"]).expect("解析 mcp");
    assert!(matches!(cli.command, Command::Mcp));
}

#[test]
fn apps_parse_filters_sort_limit_and_defaults() {
    let cli = Cli::try_parse_from(["spacelume-cli", "apps"]).expect("解析 apps 默认值");
    match cli.command {
        Command::Apps {
            query,
            kind,
            sort,
            limit,
            json,
        } => {
            assert!(query.is_none());
            assert!(kind.is_none());
            assert!(sort.is_none());
            assert!(limit.is_none());
            assert!(!json);
        }
        other => panic!("应为 Apps：{other:?}"),
    }

    let cli = Cli::try_parse_from([
        "spacelume-cli",
        "apps",
        "--query",
        "微信",
        "--kind",
        "应用",
        "--sort",
        "name",
        "--limit",
        "10",
        "--json",
    ])
    .expect("解析 apps 参数");
    match cli.command {
        Command::Apps {
            query,
            kind,
            sort,
            limit,
            json,
        } => {
            assert_eq!(query.as_deref(), Some("微信"));
            assert_eq!(kind.as_deref(), Some("应用"));
            assert_eq!(sort.as_deref(), Some("name"));
            assert_eq!(limit, Some(10));
            assert!(json);
        }
        other => panic!("应为 Apps：{other:?}"),
    }
}

#[test]
fn app_parse_requires_id_and_accepts_json() {
    let cli =
        Cli::try_parse_from(["spacelume-cli", "app", "steam:2358720", "--json"]).expect("解析 app");
    match cli.command {
        Command::App { id, json } => {
            assert_eq!(id, "steam:2358720");
            assert!(json);
        }
        other => panic!("应为 App：{other:?}"),
    }

    let cli = Cli::try_parse_from(["spacelume-cli", "app", "微信"]).expect("解析 app 名称");
    assert!(matches!(cli.command, Command::App { id, json: false } if id == "微信"));
}

#[test]
fn files_parse_defaults_and_all_options() {
    let cli = Cli::try_parse_from(["spacelume-cli", "files"]).expect("解析 files 默认值");
    match cli.command {
        Command::Files {
            root,
            min_bytes,
            sort,
            limit,
            offset,
            json,
        } => {
            assert!(root.is_none());
            assert!(min_bytes.is_none());
            assert!(sort.is_none());
            assert_eq!(limit, 50);
            assert_eq!(offset, 0);
            assert!(!json);
        }
        other => panic!("应为 Files：{other:?}"),
    }

    let cli = Cli::try_parse_from([
        "spacelume-cli",
        "files",
        "--root",
        "F:\\Downloads",
        "--min-bytes",
        "1024",
        "--sort",
        "mtime",
        "--limit",
        "20",
        "--offset",
        "5",
        "--json",
    ])
    .expect("解析 files 参数");
    match cli.command {
        Command::Files {
            root,
            min_bytes,
            sort,
            limit,
            offset,
            json,
        } => {
            assert_eq!(root.as_deref(), Some("F:\\Downloads"));
            assert_eq!(min_bytes, Some(1024));
            assert_eq!(sort.as_deref(), Some("mtime"));
            assert_eq!(limit, 20);
            assert_eq!(offset, 5);
            assert!(json);
        }
        other => panic!("应为 Files：{other:?}"),
    }
}

#[test]
fn invalid_arguments_are_rejected_by_clap_with_exit_code_two() {
    let cases: &[&[&str]] = &[
        &["spacelume-cli"],
        &["spacelume-cli", "bogus"],
        &["spacelume-cli", "scan", "--unknown"],
        &["spacelume-cli", "app"],
        &["spacelume-cli", "apps", "--limit", "abc"],
        &["spacelume-cli", "files", "--limit", "-1"],
        &["spacelume-cli", "files", "--min-bytes=-5"],
        &["spacelume-cli", "disks", "--json=maybe"],
        &["spacelume-cli", "disk"],
        &["spacelume-cli", "history", "--days", "abc"],
        &["spacelume-cli", "history", "--days", "-1"],
    ];
    for args in cases {
        let err = Cli::try_parse_from(args.iter().copied()).expect_err("应被 clap 拒绝");
        assert_eq!(err.exit_code(), 2, "参数 {args:?} 应以退出码 2 被拒绝");
    }
}

#[test]
fn scan_error_text_maps_busy_errors_to_exact_message() {
    let busy = spacelume_core::scan::busy_error();
    assert!(is_scanning_error(&busy));
    assert_eq!(scan_error_text(&busy), "正在扫描中");
    assert_eq!(scan_error_text(&busy), BUSY_MESSAGE);

    // SQLite 写锁被占（is_busy_error 口径）同样映射为「正在扫描中」。
    let locked = SpacelumeError::Sqlite("database is locked".to_owned());
    assert_eq!(scan_error_text(&locked), "正在扫描中");

    // 其它错误保留 core 的中文 Display，不冒充 busy。
    let other = SpacelumeError::NotFound("尚未扫描：请先执行一次磁盘扫描。".to_owned());
    assert_eq!(scan_error_text(&other), other.to_string());
    assert!(!scan_error_text(&other).contains("正在扫描中"));
}

#[test]
fn pretty_json_serializes_dto_with_chinese_and_expected_fields() {
    let overview = Overview {
        scanned_at: Some("2025-11-29T08:00:00Z".to_owned()),
        drives_online: 2,
        used_bytes: 6000,
        total_bytes: 30_000,
        free_bytes: 11_000,
        apps_count: 4,
        locations_count: 7,
        categories: vec![spacelume_core::query::CategoryShare {
            name: "游戏".to_owned(),
            bytes: 3100,
            pct: 16.315_789_473_684_21,
            color: "#ffb86b".to_owned(),
        }],
    };
    let text = to_pretty_json(&overview).expect("序列化总览");
    assert!(text.starts_with('{'), "JSON 对象应以 {{ 开头：{text}");
    assert!(text.contains("游戏"), "中文不应被转义：{text}");
    assert!(text.contains("\n"), "应为 pretty 多行 JSON：{text}");
    let value: serde_json::Value = serde_json::from_str(&text).expect("输出必须是合法 JSON");
    assert_eq!(value["scanned_at"], "2025-11-29T08:00:00Z");
    assert_eq!(value["drives_online"], 2);
    assert_eq!(value["used_bytes"], 6000);
    assert_eq!(value["categories"][0]["name"], "游戏");
    assert_eq!(value["categories"][0]["bytes"], 3100);
    assert_eq!(value["categories"][0]["color"], "#ffb86b");
}

#[test]
fn read_store_open_reports_not_scanned_when_missing_or_unset() {
    let err = open_read_store(None).err().expect("未确定数据库位置应报错");
    assert!(err.contains("尚未扫描"), "{err}");

    // 缺库且父目录也不存在（模拟从未扫描过的机器）：统一「尚未扫描」，且不创建任何文件/目录。
    let root = std::env::temp_dir().join(format!("spacelume-cli-open-test-{}", std::process::id()));
    assert!(!root.exists(), "测试前置：临时目录不应已存在");
    let path = root.join("nested").join("spacelume.db");
    let err = open_existing_read_store(&path).err().expect("缺库应报错");
    assert!(err.contains("尚未扫描"), "{err}");
    assert!(!root.exists(), "只读打开缺库不应创建目录");
}
