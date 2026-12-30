//! Spacelume 桌面壳（Tauri 2）：单实例 + 对话框插件 + 主窗口 + 命令注册 + 扫描引擎接线。
//!
//! 命令与事件见 `docs/architecture.md` §7：
//! - 查询 / 导出命令走 `spacelume_core::query` / `scan::clean`（每次新开只读连接，读到最新快照）；
//! - `rescan` 与启动后的自动刷新走常驻 `ScanEngine`（后台执行，立即返回；进度 / 完成通过
//!   `scan://progress` / `scan://done` 事件送达前端）；
//! - 设置与壁纸沿用 M6 骨架的真实实现（`settings.rs` / `spacelume_core::wallpapers`）。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
mod commands;
mod events;
mod logging;
mod settings;

use backend::BackendState;
use settings::SettingsState;
use spacelume_core::ipc::Theme;
use tauri::Manager;
use tauri::window::Color;

/// 首屏显示兜底等待时长：前端主题就绪并完成两帧绘制后调用 `show_main_window`；超过该时长仍未请求
/// （如页面加载失败）则由后台线程强制显示主窗口，保证窗口不会永远隐藏。
const WINDOW_SHOW_FALLBACK: std::time::Duration = std::time::Duration::from_secs(3);

/// 按主题返回窗口/WebView 底色（与前端 `--bg` 一致）：浅色 `#e8ecf3`、深色 `#080c13`。
fn theme_background_color(theme: Theme) -> Color {
    match theme {
        Theme::Light => Color(232, 236, 243, 255),
        Theme::Dark => Color(8, 12, 19, 255),
    }
}

fn main() {
    logging::init();
    configure_webview_data_folder();
    // 在创建 WebView2 / Tauri 窗口之前就开始后台打开本地数据库（含 quick_check），
    // 与窗口构建并行；init 线程在 setup 时接管结果并尽早进入可查询状态。
    let database_preload = backend::DatabasePreload::spawn();
    tracing::info!(
        kind = "startup",
        version = env!("CARGO_PKG_VERSION"),
        "Spacelume 启动"
    );
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // 二次启动：把已有主窗口唤到前台。各步独立处理失败，前者失败不阻止后续步骤。
            if let Some(window) = app.get_webview_window("main") {
                if let Err(error) = window.unminimize() {
                    tracing::warn!(
                        kind = "single-instance-focus",
                        action = "unminimize",
                        error = %error,
                        "恢复已有主窗口失败"
                    );
                }
                if let Err(error) = window.show() {
                    tracing::warn!(
                        kind = "single-instance-focus",
                        action = "show",
                        error = %error,
                        "显示已有主窗口失败"
                    );
                }
                if let Err(error) = window.set_focus() {
                    tracing::warn!(
                        kind = "single-instance-focus",
                        action = "focus",
                        error = %error,
                        "聚焦已有主窗口失败"
                    );
                }
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // 用户壁纸目录改为项目内 `date\wallpapers`：配置文件不再写静态 `$LOCALDATA` scope，
            // 启动时只放行这个目录给 asset protocol（其它路径一律不允许）。
            allow_user_wallpaper_assets(app.handle());
            // 启动读一次设置（容错：缺失/损坏/非法都回退或纠正，不阻塞启动）并缓存。
            let state = SettingsState::load(settings::default_settings_path());
            let snapshot = state.snapshot();
            let window = snapshot.window;
            // 主窗口以 `visible: false` 创建：先按用户主题设置窗口/WebView 底色（浅色主题不再露出深色底），
            // 等前端应用主题并绘制首屏后再显示。
            if let Some(main_window) = app.get_webview_window("main")
                && let Err(error) =
                    main_window.set_background_color(Some(theme_background_color(snapshot.theme)))
            {
                tracing::warn!(
                    kind = "window",
                    action = "background-color",
                    error = %error,
                    "设置窗口主题底色失败"
                );
            }
            if window != settings::default_window() {
                // 只有保存过非默认窗口尺寸才应用，避免默认启动时多余的 set_size 影响居中；
                // 失败只记日志，不阻塞启动。
                commands::apply_window_size(app.handle(), &window);
            }
            app.manage(state);

            // 数据层与常驻扫描引擎：打开本地 DB 失败只记日志并保存错误（不 panic、不用假数据），
            // 之后查询 / `rescan` 命令返回该中文错误。
            let backend = BackendState::initialize(app.handle(), database_preload);
            // 不在 Rust setup 里直接开扫：Tauri 的 emit 不排队，首轮 scan://done 可能在 WebView
            // 完成监听注册之前发出而丢失。前端 App 订阅成功后调用 rescan(false) 触发首轮刷新
            //（首启无索引由引擎内部全量发现，已有索引走增量）；命令只入队、立即返回。
            app.manage(backend);

            // 首屏显示兜底：正常路径由前端在主题应用并完成两帧绘制后调用 `show_main_window`；
            // 页面加载失败时 3 秒后强制显示主窗口（两者共用已显示标志，空闲线程随进程退出回收）。
            let fallback_app = app.handle().clone();
            if let Err(error) = std::thread::Builder::new()
                .name("spacelume-window-show-fallback".to_owned())
                .spawn(move || {
                    std::thread::sleep(WINDOW_SHOW_FALLBACK);
                    commands::reveal_main_window_if_hidden(&fallback_app);
                })
            {
                tracing::warn!(
                    kind = "window",
                    action = "show-fallback",
                    error = %error,
                    "启动窗口显示兜底线程失败"
                );
            }

            // Win11 可选外观：请求 DWM 给无边框主窗口加系统圆角（Win10 不支持，只记 warn 后继续）。
            #[cfg(windows)]
            {
                match app.get_webview_window("main") {
                    Some(window) => match window.hwnd() {
                        Ok(hwnd) => {
                            if let Err(error) =
                                spacelume_core::win::dwm::set_rounded_corners(hwnd.0.addr())
                            {
                                tracing::warn!(
                                    kind = "window",
                                    action = "rounded-corners",
                                    error = %error,
                                    "窗口圆角不可用（旧版 Windows 忽略）"
                                );
                            }
                        }
                        Err(error) => {
                            tracing::warn!(
                                kind = "window",
                                action = "rounded-corners",
                                error = %error,
                                "获取主窗口句柄失败，跳过窗口圆角"
                            );
                        }
                    },
                    None => {
                        tracing::warn!(
                            kind = "window",
                            action = "rounded-corners",
                            "未找到主窗口，跳过窗口圆角"
                        );
                    }
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::set_settings,
            commands::list_wallpapers,
            commands::import_wallpaper,
            commands::get_overview,
            commands::list_disks,
            commands::list_apps,
            commands::get_app,
            commands::list_app_icons,
            commands::get_file_thumbnail,
            commands::open_in_file_manager,
            commands::list_collections,
            commands::get_collection,
            commands::search_collection_candidates,
            commands::create_collection,
            commands::rename_collection,
            commands::dissolve_collection,
            commands::add_collection_members,
            commands::remove_collection_member,
            commands::get_file_references,
            commands::get_relations,
            commands::set_relation_link,
            commands::list_categories,
            commands::get_history,
            commands::get_disk_categories,
            commands::list_clean_candidates,
            commands::list_cache_folders,
            commands::export_clean_list,
            commands::list_manual_category_targets,
            commands::list_manual_category_children,
            commands::set_manual_category,
            commands::rescan,
            commands::show_main_window,
        ]);

    let app = match builder.build(tauri::generate_context!()) {
        Ok(app) => app,
        Err(error) => {
            eprintln!("{} 启动失败：{error}", spacelume_core::APP_NAME);
            std::process::exit(1);
        }
    };
    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            // 退出：取消正在执行的扫描批次、清空待处理队列并拒绝新请求（协作式取消，不等待线程；
            // 扫描线程是进程内后台线程，随进程退出回收）。
            if let Some(backend) = app_handle.try_state::<BackendState>() {
                backend.shutdown();
            }
        }
    });
}

/// 把 WebView2 运行时缓存固定到 `<数据目录>\WebView2`（默认项目根下 `date\WebView2`，而不是默认的
/// `%LOCALAPPDATA%\com.spacelume.desktop\EBWebView`），保证产品只写自己的数据目录。
/// 必须在创建 WebView2 窗口前调用；失败只记日志、继续启动（只涉及缓存位置，不影响功能）。
fn configure_webview_data_folder() {
    let Some(data_dir) = spacelume_core::store::default_data_directory() else {
        return;
    };
    let folder = spacelume_core::win::webview::user_data_folder(&data_dir);
    match spacelume_core::win::webview::set_default_user_data_folder(&folder) {
        Ok(true) => tracing::debug!(kind = "webview-data-dir", action = "configured"),
        Ok(false) => tracing::debug!(kind = "webview-data-dir", action = "external-override"),
        Err(error) => tracing::warn!(
            kind = "webview-data-dir",
            action = "configure",
            error = %error,
            "设置 WebView2 用户数据目录失败，沿用运行时默认目录"
        ),
    }
}

/// 仅放行用户壁纸目录（默认项目数据目录 `date\wallpapers`）给 asset protocol：
/// `tauri.conf.json` 的静态 `assetProtocol.scope` 为空，启动时按当前数据目录动态添加；
/// 其它路径一律不放行。
fn allow_user_wallpaper_assets(app: &tauri::AppHandle) {
    let dir = match spacelume_core::wallpapers::user_wallpaper_dir() {
        Ok(dir) => dir,
        Err(error) => {
            tracing::warn!(
                kind = "wallpaper-scope",
                action = "resolve",
                error = %error,
                "无法确定用户壁纸目录，未放行壁纸资源"
            );
            return;
        }
    };
    if let Err(error) = app.asset_protocol_scope().allow_directory(&dir, true) {
        tracing::warn!(
            kind = "wallpaper-scope",
            action = "allow-directory",
            error = %error,
            "放行用户壁纸目录失败"
        );
    }
}

#[cfg(test)]
mod tests;
