//! Tauri 命令层（`docs/architecture.md` §7）。
//!
//! 这里只做参数转发、状态读取与错误文案映射；业务逻辑在 `spacelume-core`。
//! - 查询命令：从 [`BackendState`] 取数据库路径，经 `backend::with_read_store` 每次新开只读
//!   `ReadStore` 调 `spacelume_core::query` 门面（读到最新快照，读完即释放）；查询与导出命令
//!   用 `#[tauri::command(async)]` 交给 Tauri 异步线程池执行（默认同步命令在主线程跑，
//!   读库 / 写 CSV 会阻塞窗口事件循环）；
//! - `list_app_icons`：从快照中发现应用的本机图标（只读文件/Win32 资源），以 PNG data URL 批量返回；
//!   找不到的应用不出现在返回 map 中，由前端回退字形徽章；
//! - `get_file_thumbnail`：按单个清理候选路径只读生成缩略图/音频封面（PNG data URL，失败/不支持返回
//!   `null`），不写缓存、不联网；`open_in_file_manager`：用户点击后才校验路径并经系统文件管理器入口
//!   打开所在位置（不执行目标文件、不写用户文件，失败返回中文错误且不记路径）；
//! - `export_clean_list`：只读打开数据库后委托 `spacelume_core::scan::clean::export_csv`；
//! - 合集：`list_collections` / `get_collection` / `search_collection_candidates` 用只读连接；创建/重命名/
//!   解散/加成员/移成员复用常驻引擎的写连接（`Store`），只写自有 DB 的合集/成员表，不碰用户文件；
//!   `get_file_references` 只读解析本机引用文档，不写缓存、不联网；
//! - 关联画板：`get_relations` 用只读连接在当前索引/快照上构建一层关联；`set_relation_link`
//!   复用常驻引擎的写连接，只写自有 DB 的 `link_choices` 人工规则，不碰用户文件；
//! - `rescan`：在异步线程池等待后台初始化完成，再把请求交给常驻 `ScanEngine` 刷新并立即返回；
//!   进度 / 完成走 `scan://progress` / `scan://done` 事件（见 `events.rs`）；
//! - `show_main_window`：前端主题应用并完成首屏绘制后请求显示/聚焦主窗口（窗口以 `visible: false`
//!   创建，避免 WebView 首帧前露出窗口底色）；启动兜底见 [`reveal_main_window_if_hidden`]；
//! - 设置与壁纸：`get_settings` / `set_settings` / `list_wallpapers` / `import_wallpaper`
//!   （保存 / 选图对话框由前端弹，后端只校验与保存）。
//!
//! 错误统一经 `backend::command_error` 映射为前端可直接 toast 的中文文案。

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use spacelume_core::collections::{CollectionCandidate, CollectionDetail, CollectionSummary};
use spacelume_core::history::HistoryReport;
use spacelume_core::ipc::{Settings, WindowSettings};
use spacelume_core::query::{
    AppDetail, AppSummary, CacheFolder, CategoryShare, CleanCandidate, DiskCategory, DiskInfo,
    Overview,
};
use spacelume_core::references::ReferenceReport;
use spacelume_core::relations::{RelationGraph, RelationRef};
use spacelume_core::scan::ScanRequest;
use spacelume_core::wallpapers::{ImportedWallpaper, WallpaperList};
use tauri::{AppHandle, Manager, State};

use crate::backend::{self, BackendState};
use crate::settings::{self, SettingsState};

// ---------------------------------------------------------------------------- 设置（真实实现）

/// 返回当前持久化设置（启动时读入的内存缓存；写盘成功后同步更新）。
#[tauri::command]
pub fn get_settings(state: State<'_, SettingsState>) -> Settings {
    state.snapshot()
}

/// 整体覆盖写入 `settings.json`（项目数据目录下的 `date\settings.json`）。
///
/// 顺序：规整窗口尺寸 → 原子写盘 → 更新内存缓存 → 若 `window` 与上一次保存值不同，应用到主窗口。
/// - 写盘失败返回中文错误，不更新缓存；
/// - 窗口尺寸应用失败只记日志，不影响设置保存成功；
/// - 只有 `window` 变化才 `set_size`：前端切主题/壁纸时会原样带回旧 `window`，
///   若每次都应用，会把用户手动拖拽过的窗口弹回旧尺寸。
#[tauri::command]
pub fn set_settings(
    app: AppHandle,
    state: State<'_, SettingsState>,
    settings: Settings,
) -> Result<(), String> {
    let next = settings::prepare_for_save(&settings);
    let Some(path) = state.path() else {
        return Err("无法确定应用数据目录，设置未保存".to_owned());
    };
    settings::save(path, &next).map_err(|error| format!("保存设置失败：{error}"))?;
    let previous = state.replace(next.clone());
    if next.window != previous.window {
        apply_window_size(&app, &next.window);
    }
    Ok(())
}

/// 把窗口逻辑尺寸应用到主窗口；失败只记日志，不阻塞设置保存（也不影响启动）。
///
/// 注意：Tauri 窗口对象无法在单元测试里构造，`set_size` 调用本身不在单测覆盖范围内；
/// 单测只覆盖 `settings.rs` 的纯逻辑（读取/纠正/原子写/缓存状态）。
pub(crate) fn apply_window_size(app: &AppHandle, window: &WindowSettings) {
    let Some(main) = app.get_webview_window("main") else {
        tracing::warn!(kind = "window-missing", "未找到主窗口，跳过窗口尺寸应用");
        return;
    };
    let size = tauri::LogicalSize::new(f64::from(window.width), f64::from(window.height));
    if let Err(error) = main.set_size(size) {
        tracing::warn!(kind = "window-resize", error = %error, "应用窗口尺寸失败");
    }
}

// ---------------------------------------------------------------------------- 壁纸（真实实现）

/// 现扫用户壁纸目录并合并内置列表；`preferred` 取当前设置里的 `wallpaper`，
/// `current` 找不到时由 core 静默回退默认壁纸（不改写设置里的 `wallpaper`）。
#[tauri::command]
pub fn list_wallpapers(state: State<'_, SettingsState>) -> Result<WallpaperList, String> {
    let preferred = state.snapshot().wallpaper;
    spacelume_core::wallpapers::list_wallpapers(Some(&preferred)).map_err(backend::command_error)
}

/// 校验并复制用户选中的本地图片到用户壁纸目录（规则见 `spacelume_core::wallpapers`）。
/// 前端弹选图对话框，传入选中的绝对路径 `source_path`（JS 侧 `sourcePath`）。
#[tauri::command]
pub fn import_wallpaper(source_path: String) -> Result<ImportedWallpaper, String> {
    spacelume_core::wallpapers::import_wallpaper(Path::new(&source_path))
        .map_err(backend::command_error)
}

// ---------------------------------------------------------------------------- 查询（真实实现）
//
// 命令名 / 参数名与前端 `lib/data.ts::createTauriApi` 一一对应（camelCase 默认映射）：
// `get_overview`、`list_disks`、`list_apps{query, kind}`、`get_app{id}`、`list_categories`、
// `get_disk_categories{drive}`、`list_clean_candidates`、`export_clean_list{paths, savePath}`、
// `rescan{full}`。返回值类型直接使用 `spacelume_core::query` / `ipc` 的契约 DTO。

/// 总览（同 MCP `get_overview`）：每次调用新开只读连接读最新快照。
#[tauri::command(async)]
pub fn get_overview(state: State<'_, BackendState>) -> Result<Overview, String> {
    backend::with_read_store(state.database_path()?, spacelume_core::query::get_overview)
}

/// 所有已知磁盘（含离线卷）。
#[tauri::command(async)]
pub fn list_disks(state: State<'_, BackendState>) -> Result<Vec<DiskInfo>, String> {
    backend::with_read_store(state.database_path()?, spacelume_core::query::list_disks)
}

/// 应用 / 游戏列表：`query` 匹配中文名 / 英文文件夹名 / 位置路径（可为空），
/// `kind` 为「应用」/「游戏」（可为空）；已按大小排序。
#[tauri::command(async)]
pub fn list_apps(
    state: State<'_, BackendState>,
    query: Option<String>,
    kind: Option<String>,
) -> Result<Vec<AppSummary>, String> {
    backend::with_read_store(state.database_path()?, |store| {
        spacelume_core::query::list_apps(store, query.as_deref(), kind.as_deref())
    })
}

/// 应用详情：`id` 可为内部 id 或中文名；找不到返回 core 的 `NotFound` 中文提示。
#[tauri::command(async)]
pub fn get_app(state: State<'_, BackendState>, id: String) -> Result<AppDetail, String> {
    backend::with_read_store(state.database_path()?, |store| {
        spacelume_core::query::get_app(store, &id)
    })
}

/// 应用图标：按当前活动应用 id 列表批量解析本机图标（PNG data URL）。
/// 没有找到可用图标的应用不进入返回 map，整体失败时前端降级为字形徽章。
#[tauri::command(async)]
pub fn list_app_icons(
    state: State<'_, BackendState>,
    ids: Vec<String>,
) -> Result<std::collections::HashMap<String, String>, String> {
    backend::with_read_store(state.database_path()?, |store| {
        spacelume_core::artwork::list_app_icons(store, &ids)
    })
}

/// 单个清理候选的文件缩略图/音频封面：成功返回 PNG data URL，不支持/失败/超限返回 `None`。
/// 只读、不写缓存、不联网、不记录路径；前端按视口懒加载并保留占位图标。
#[tauri::command(async)]
pub fn get_file_thumbnail(path: String) -> Option<String> {
    spacelume_core::thumbnails::file_thumbnail_data_url(&path)
}

/// 用户点击「打开位置/打开所在位置」后：校验本机路径并经系统文件管理器入口打开目录或
/// `/select,` 定位文件（Arke 接管时由系统转交）；不执行目标文件、不删不移、不写用户文件。
#[tauri::command(async)]
pub fn open_in_file_manager(path: String) -> Result<(), String> {
    spacelume_core::win::file_manager::open_in_file_manager(&path).map_err(backend::command_error)
}

// ---------------------------------------------------------------------------- 合集 / 引用文档

/// 合集列表（按修改时间倒序）；只读连接。
#[tauri::command(async)]
pub fn list_collections(state: State<'_, BackendState>) -> Result<Vec<CollectionSummary>, String> {
    backend::with_read_store(
        state.database_path()?,
        spacelume_core::collections::list_collections,
    )
}

/// 合集详情与成员核对结果；只读连接。
#[tauri::command(async)]
pub fn get_collection(
    state: State<'_, BackendState>,
    id: String,
) -> Result<CollectionDetail, String> {
    backend::with_read_store(state.database_path()?, |store| {
        spacelume_core::collections::get_collection(store, &id)
    })
}

/// 合集添加成员用的在线索引搜索（文件/目录）；只读连接。
#[tauri::command(async)]
pub fn search_collection_candidates(
    state: State<'_, BackendState>,
    query: String,
    limit: Option<u32>,
) -> Result<Vec<CollectionCandidate>, String> {
    backend::with_read_store(state.database_path()?, |store| {
        spacelume_core::collections::search_collection_candidates(store, &query, limit)
    })
}

/// 新建合集（只写自有 DB 的合集表）；返回新建后的摘要。
#[tauri::command(async)]
pub fn create_collection(
    state: State<'_, BackendState>,
    name: String,
) -> Result<CollectionSummary, String> {
    spacelume_core::collections::create_collection(state.engine()?.store(), &name)
        .map_err(backend::command_error)
}

/// 重命名合集（只改自有 DB；成员不变）。
#[tauri::command(async)]
pub fn rename_collection(
    state: State<'_, BackendState>,
    id: String,
    name: String,
) -> Result<CollectionSummary, String> {
    spacelume_core::collections::rename_collection(state.engine()?.store(), &id, &name)
        .map_err(backend::command_error)
}

/// 解散合集（只删自有 DB 的合集与成员记录，不碰用户文件）。
#[tauri::command(async)]
pub fn dissolve_collection(state: State<'_, BackendState>, id: String) -> Result<(), String> {
    spacelume_core::collections::dissolve_collection(state.engine()?.store(), &id)
        .map_err(backend::command_error)
}

/// 向合集添加成员（按当前索引核对身份/路径/目录位；重复跳过，返回新增数量）。
#[tauri::command(async)]
pub fn add_collection_members(
    state: State<'_, BackendState>,
    id: String,
    items: Vec<CollectionCandidate>,
) -> Result<u32, String> {
    spacelume_core::collections::add_collection_members(state.engine()?.store(), &id, &items)
        .map_err(backend::command_error)
}

/// 从合集移出单个成员（只删成员记录；返回是否删除）。
#[tauri::command(async)]
pub fn remove_collection_member(
    state: State<'_, BackendState>,
    id: String,
    volume: String,
    key: String,
) -> Result<bool, String> {
    spacelume_core::collections::remove_collection_member(
        state.engine()?.store(),
        &id,
        &volume,
        &key,
    )
    .map_err(backend::command_error)
}

/// 只读解析单个本地文件的结构化引用；不支持/失败返回 `None`，不写缓存、不联网。
#[tauri::command(async)]
pub fn get_file_references(path: String) -> Option<ReferenceReport> {
    spacelume_core::references::file_references(&path)
}

// ---------------------------------------------------------------------------- 关联画板

/// 只读构建中心对象的一层关联图（当前在线索引、引用文档、人工规则）；不写库、不联网。
#[tauri::command(async)]
pub fn get_relations(
    state: State<'_, BackendState>,
    volume: String,
    key: String,
    path: String,
) -> Result<RelationGraph, String> {
    backend::with_read_store(state.database_path()?, |store| {
        spacelume_core::relations::get_relations(store, &volume, &key, &path)
    })
}

/// 写入/撤销一条人工关联规则（只写自有 DB 的 `link_choices`，不改用户文件）。
#[tauri::command(async)]
pub fn set_relation_link(
    state: State<'_, BackendState>,
    center: RelationRef,
    other: RelationRef,
    action: String,
    reason: String,
) -> Result<(), String> {
    spacelume_core::relations::set_relation_link(
        state.engine()?.store(),
        &center,
        &other,
        &action,
        &reason,
    )
    .map_err(backend::command_error)
}

/// 分类汇总（固定 13 类，按字节降序）。
#[tauri::command(async)]
pub fn list_categories(state: State<'_, BackendState>) -> Result<Vec<CategoryShare>, String> {
    backend::with_read_store(
        state.database_path()?,
        spacelume_core::query::list_categories,
    )
}

/// 空间占用历史变化（分类/一级目录/应用）；`days` 只接受 7、30、90。
#[tauri::command(async)]
pub fn get_history(state: State<'_, BackendState>, days: u32) -> Result<HistoryReport, String> {
    backend::with_read_store(state.database_path()?, |store| {
        spacelume_core::history::get_history(store, days)
    })
}

/// 某块磁盘的分类拆分。`drive` 原样透传（如 `F:`；core 兼容 `F` / `F:\` / 卷根等格式）。
#[tauri::command(async)]
pub fn get_disk_categories(
    state: State<'_, BackendState>,
    drive: String,
) -> Result<Vec<DiskCategory>, String> {
    backend::with_read_store(state.database_path()?, |store| {
        spacelume_core::query::get_disk_categories(store, &drive)
    })
}

/// 清理名单候选（`docs/scope.md` §4.5.1；只读）。
#[tauri::command(async)]
pub fn list_clean_candidates(
    state: State<'_, BackendState>,
) -> Result<Vec<CleanCandidate>, String> {
    backend::with_read_store(
        state.database_path()?,
        spacelume_core::query::list_clean_candidates,
    )
}

/// 纯缓存文件夹候选（只读索引快照；不读取/删除用户文件，仅说明可手动打开的位置）。
#[tauri::command(async)]
pub fn list_cache_folders(state: State<'_, BackendState>) -> Result<Vec<CacheFolder>, String> {
    backend::with_read_store(
        state.database_path()?,
        spacelume_core::query::list_cache_folders,
    )
}

// ---------------------------------------------------------------------------- 导出 / 扫描（真实实现）

// ---------------------------------------------------------------------------- 手动改分类

/// 列出手动改分类的目标：在线已索引卷的一级/二级目录（含字节、自动分类、二级子目录）、
/// 全部目录规则条数与应用。
#[tauri::command(async)]
pub fn list_manual_category_targets(
    state: State<'_, BackendState>,
) -> Result<spacelume_core::category_labels::ManualCategoryTargets, String> {
    backend::with_read_store(
        state.database_path()?,
        spacelume_core::query::list_manual_category_targets,
    )
}

/// 按需展开目录树：返回指定目录（盘符根下第 1–4 级）的直接子目录行（第 2–5 级）；
/// 第 5 级目录不可继续展开。
#[tauri::command(async)]
pub fn list_manual_category_children(
    state: State<'_, BackendState>,
    path: String,
) -> Result<Vec<spacelume_core::category_labels::CategoryDirRow>, String> {
    backend::with_read_store(state.database_path()?, |store| {
        spacelume_core::query::list_manual_category_children(store, &path)
    })
}

/// 设置或清除一条手动改分类规则：`scope` 为 `"dir"`（第 1–5 级目录路径）或 `"app"`（应用标识）；
/// `category` 为空/空白 = 删除规则、恢复自动分类；只写自有 DB `category_rules`。
#[tauri::command(async)]
pub fn set_manual_category(
    state: State<'_, BackendState>,
    scope: String,
    key: String,
    category: String,
) -> Result<(), String> {
    spacelume_core::category_labels::set_manual_category(
        state.engine()?.store(),
        &scope,
        &key,
        &category,
    )
    .map_err(backend::command_error)
}

/// 导出勾选的清理候选为 CSV（前端已弹保存对话框，传入绝对路径 `save_path` / JS `savePath`）。
///
/// 只读打开数据库后委托 `scan::clean::export_csv`：校验绝对路径 / 非空 / 非目录 / 父目录存在 /
/// 所选必须在当前候选内，只写用户指定的这一个文件。校验失败的中文 `InvalidData` 原文返回
///（不带「数据无效：」前缀）；后端不弹对话框。
#[tauri::command(async)]
pub fn export_clean_list(
    state: State<'_, BackendState>,
    paths: Vec<String>,
    save_path: String,
) -> Result<(), String> {
    backend::export_clean_list(state.database_path()?, &paths, Path::new(&save_path))
}

/// 主窗口是否已被显示（`show_main_window` 命令或启动兜底先到者置位，避免重复显示）。
static MAIN_WINDOW_SHOWN: AtomicBool = AtomicBool::new(false);

/// 首屏就绪后显示并聚焦主窗口（主窗口以 `visible: false` 创建，避免 WebView 首帧前露出纯色底）。
///
/// 由前端在应用主题并等待两帧绘制后调用；重复调用幂等。找不到主窗口或显示失败返回中文错误。
#[tauri::command]
pub fn show_main_window(app: AppHandle) -> Result<(), String> {
    MAIN_WINDOW_SHOWN.store(true, Ordering::SeqCst);
    let Some(window) = app.get_webview_window("main") else {
        return Err("未找到主窗口".to_owned());
    };
    window
        .show()
        .map_err(|error| format!("显示主窗口失败：{error}"))?;
    let _ = window.set_focus();
    tracing::info!(kind = "window", action = "shown", "主窗口已显示");
    Ok(())
}

/// 启动兜底：前端未在限定时间内请求显示（如页面加载失败）时由后台线程调用，保证窗口不会永远隐藏。
pub(crate) fn reveal_main_window_if_hidden(app: &AppHandle) {
    if MAIN_WINDOW_SHOWN.swap(true, Ordering::SeqCst) {
        return;
    }
    match app.get_webview_window("main") {
        Some(window) => {
            if let Err(error) = window.show() {
                tracing::warn!(
                    kind = "window",
                    action = "show",
                    error = %error,
                    "兜底显示主窗口失败"
                );
            } else {
                tracing::info!(kind = "window", action = "shown-fallback", "兜底显示主窗口");
            }
        }
        None => tracing::warn!(kind = "window", action = "show", "未找到主窗口，无法显示"),
    }
}

/// 触发后台刷新（立即返回，不等待 `scan://done`）。
///
/// `full=true` 强制全量；`full=false` 为全部在线卷的手动增量（首启无索引时由引擎走全量发现）。
/// 引擎会合并入队并取消正在执行的旧任务；进度 / 完成（失败也必发）通过 `scan://progress` /
/// `scan://done` 事件送达前端。初始化失败返回中文错误；扫描写锁被占等错误经统一映射为
/// 「正在扫描中」。在异步线程池等待后台初始化完成（不阻塞窗口主线程）。
#[tauri::command(async)]
pub fn rescan(state: State<'_, BackendState>, full: bool) -> Result<(), String> {
    let engine = state.engine()?;
    engine
        .rescan(ScanRequest::rescan(full))
        .map_err(backend::command_error)
}
