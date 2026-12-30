//! `src-tauri/src/main.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use serde_json::Value;

use crate::settings;

fn config() -> Value {
    serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json 是合法 JSON")
}

#[test]
fn window_config_matches_settings_defaults() {
    let config = config();
    let window = &config["app"]["windows"][0];
    assert_eq!(window["label"], "main");
    // 无边框自绘顶栏：不保留系统标题栏，但保留系统窗口阴影；初始深色底，创建时隐藏，
    // 前端主题就绪并完成首屏绘制后再显示（避免 WebView 首帧前露出纯色底）。
    assert_eq!(window["decorations"], false);
    assert_eq!(window["shadow"], true);
    assert_eq!(window["backgroundColor"], "#080c13");
    assert_eq!(window["visible"], false);
    assert_eq!(window["resizable"], true);
    assert_eq!(
        window["width"].as_u64(),
        Some(u64::from(settings::DEFAULT_WINDOW_WIDTH))
    );
    assert_eq!(
        window["height"].as_u64(),
        Some(u64::from(settings::DEFAULT_WINDOW_HEIGHT))
    );
    assert_eq!(
        window["minWidth"].as_u64(),
        Some(u64::from(settings::MIN_WINDOW_WIDTH))
    );
    assert_eq!(
        window["minHeight"].as_u64(),
        Some(u64::from(settings::MIN_WINDOW_HEIGHT))
    );
}

#[test]
fn theme_background_color_matches_tokens_bg() {
    // 与 frontend tokens.ts 的 `bg` 一致：深色 #080c13、浅色 #e8ecf3；窗口显示前按设置写入底色。
    assert_eq!(
        crate::theme_background_color(spacelume_core::ipc::Theme::Dark),
        tauri::window::Color(8, 12, 19, 255)
    );
    assert_eq!(
        crate::theme_background_color(spacelume_core::ipc::Theme::Light),
        tauri::window::Color(232, 236, 243, 255)
    );
}

#[test]
fn asset_scope_config_is_empty_and_runtime_allows_wallpaper_dir() {
    // 用户壁纸目录改为项目内 `date\wallpapers` 后，配置文件不再写静态 `$LOCALDATA` scope；
    // 运行时由 `main.rs::allow_user_wallpaper_assets` 对用户壁纸目录调用 `allow_directory`，
    // 只放行这一个目录，其它路径一律不允许。
    let config = config();
    let asset = &config["app"]["security"]["assetProtocol"];
    assert_eq!(asset["enable"], true);
    let scope = asset["scope"]
        .as_array()
        .expect("assetProtocol.scope 是数组");
    assert!(
        scope.is_empty(),
        "静态 scope 为空；只由运行时放行用户壁纸目录"
    );
}

#[test]
fn user_wallpaper_dir_lives_under_date_data_dir() {
    if let (Some(data_dir), Ok(wallpaper_dir)) = (
        spacelume_core::store::default_data_directory(),
        spacelume_core::wallpapers::user_wallpaper_dir(),
    ) {
        assert_eq!(wallpaper_dir, data_dir.join("wallpapers"));
    }
}

#[test]
fn build_hooks_run_in_the_frontend_directory() {
    // tauri-cli 2.13.1 实测源码：dev/build 在调用 before*Command 前先 `set_current_dir(tauri_dir)`；
    // 对象形式的 `cwd` 直接作为子进程 current_dir（相对 `src-tauri/` 解析），不写 `cwd` 时
    // 默认用解析出的前端目录（含 package.json 的 `frontend/`）。之前写
    // `pnpm --dir frontend start:dev` 会在 `frontend/` 里再找 `frontend/` 而失败；
    // 显式 `cwd: "../frontend"` 从 `src-tauri/` 指向 `frontend/`（与官方文档示例一致）。
    let config = config();
    let build = &config["build"];
    for (hook, script) in [
        ("beforeDevCommand", "pnpm start:dev"),
        ("beforeBuildCommand", "pnpm build"),
    ] {
        assert_eq!(build[hook]["script"], script, "{hook}.script");
        assert_eq!(build[hook]["cwd"], "../frontend", "{hook}.cwd");
    }
    assert_eq!(build["devUrl"], "http://localhost:5173");
    assert_eq!(build["frontendDist"], "../frontend/dist");
    assert_eq!(config["bundle"]["icon"][0], "icons/icon.ico");
}

#[test]
fn window_capabilities_allow_borderless_controls_and_keep_existing_grants() {
    // 权限清单来自 Tauri 2.13.1 的生成物 acl-manifests.json：
    // - 自绘窗口按钮需要 start_dragging / minimize / toggle_maximize / close / is_maximized；
    // - onResized 走 plugin:event|listen（core:default 内 core:event:default 已覆盖）；
    // - 双击最大化用 plugin:window|internal_toggle_maximize（core:window:default 已包含）。
    let capabilities: Value = serde_json::from_str(include_str!("../capabilities/default.json"))
        .expect("capabilities/default.json 是合法 JSON");
    assert_eq!(capabilities["identifier"], "default");
    assert_eq!(capabilities["windows"], serde_json::json!(["main"]));
    let permissions = capabilities["permissions"]
        .as_array()
        .expect("permissions 是数组");
    let grants: Vec<&str> = permissions
        .iter()
        .filter_map(|permission| permission.as_str())
        .collect();
    for required in [
        "core:default",
        "dialog:default",
        "core:window:allow-start-dragging",
        "core:window:allow-minimize",
        "core:window:allow-toggle-maximize",
        "core:window:allow-close",
        "core:window:allow-is-maximized",
    ] {
        assert!(
            grants.contains(&required),
            "capabilities 缺少权限：{required}"
        );
    }
    assert_eq!(
        grants.len(),
        permissions.len(),
        "permissions 只应包含字符串权限标识"
    );
}

#[test]
fn thumbnail_and_file_manager_commands_reject_invalid_paths_without_side_effects() {
    assert_eq!(
        crate::commands::get_file_thumbnail("relative\\missing.png".to_owned()),
        None,
        "相对路径不应产生缩略图"
    );
    let error = crate::commands::open_in_file_manager("..\\relative".to_owned())
        .expect_err("相对路径必须被文件管理器命令拒绝");
    assert_eq!(error, "仅支持打开本机磁盘上的位置");
}

#[test]
fn reference_command_rejects_relative_or_unsupported_paths_without_side_effects() {
    assert_eq!(
        crate::commands::get_file_references("relative\\missing.csproj".to_owned()),
        None,
        "相对路径不应被引用解析读取"
    );
    assert_eq!(
        crate::commands::get_file_references("relative\\notes.txt".to_owned()),
        None,
        "非支持类型不应产生引用报告"
    );
}
