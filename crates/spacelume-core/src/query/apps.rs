//! 应用/游戏实体查询实现（从 `query.rs` 拆出）：跨卷聚合应用实体、列表/筛选/排序与详情。

use crate::classify::Kind;
use crate::error::{Result, SpacelumeError};
use crate::model::ci::{ci_cmp, ci_eq, contains_ci};
use crate::model::models::Snapshot;
use crate::model::paths;
use crate::store::{ReadStore, RootRow};

use super::{
    AppDetail, AppKind, AppLocation, AppLocationBrief, AppSummary, drive_of_path, load_snapshot,
    non_negative,
};

/// 应用/游戏实体的聚合中间态（来自当前各卷 head 的 `roll n=1` + `decision` 根行）。
pub(super) struct AppAgg {
    pub(super) id: String,
    pub(super) title: String,
    pub(super) bytes: i64,
    game_bytes: i64,
    app_bytes: i64,
    saw_game: bool,
    saw_app: bool,
    locations: Vec<LocAgg>,
}

struct LocAgg {
    volume: String,
    path: String,
    bytes: i64,
}

fn is_app_kind(kind: &str) -> bool {
    Kind::is(kind, Kind::APP) || Kind::is(kind, Kind::GAME)
}

fn is_synthetic_owner(owner: &str) -> bool {
    ["location:", "candidate:", "share:", "more:", "internal:"]
        .iter()
        .any(|prefix| owner.starts_with(prefix))
        || owner == "windows"
}

fn fallback_title(owner: &str) -> String {
    for prefix in ["product:", "local-app:", "wegame:", "songs:", "music:"] {
        if let Some(rest) = owner.strip_prefix(prefix)
            && !rest.is_empty()
        {
            return rest.to_owned();
        }
    }
    owner.to_owned()
}

fn fallback_folder_name(owner: &str) -> String {
    for prefix in ["product:", "local-app:", "wegame:"] {
        if let Some(rest) = owner.strip_prefix(prefix)
            && !rest.is_empty()
        {
            return rest.to_owned();
        }
    }
    owner.to_owned()
}

fn sorted_locations(app: &AppAgg) -> Vec<&LocAgg> {
    let mut locs: Vec<&LocAgg> = app.locations.iter().collect();
    locs.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| ci_cmp(&a.path, &b.path))
            .then_with(|| ci_cmp(&a.volume, &b.volume))
    });
    locs
}

fn folder_name_of(app: &AppAgg) -> String {
    let mut leaves: Vec<&str> = Vec::new();
    for loc in sorted_locations(app) {
        let name = paths::file_name(&loc.path).trim();
        if !name.is_empty() && !leaves.iter().any(|x| ci_eq(x, name)) {
            leaves.push(name);
        }
    }
    if leaves.is_empty() {
        fallback_folder_name(&app.id)
    } else {
        leaves.join(" · ")
    }
}

/// 收集应用/游戏实体：`decision.kind` 为「应用」或「游戏」的 owner（排除 `location:` 等合成
/// owner），按 owner 跨卷聚合 `roll n=1` 的字节与 `origin` 位置（同一卷同一目录的多个角色合并）。
pub(super) fn collect_apps(store: &ReadStore, snapshot: &Snapshot) -> Result<Vec<AppAgg>> {
    let mut apps: Vec<AppAgg> = Vec::new();
    let mut index: crate::model::ci::CiMap<usize> = crate::model::ci::CiMap::new();
    let mut seen_volumes: crate::model::ci::CiSet = crate::model::ci::CiSet::new();
    for volume in &snapshot.volumes {
        // 应用/游戏统计只合计当前在线卷；同盘符的其他盘缓存（application roots historical）不算进来。
        if !volume.online {
            continue;
        }
        if !seen_volumes.insert(&volume.id) {
            continue;
        }
        let head = store.head(&volume.id)?;
        if head == 0 {
            continue;
        }
        let rows: Vec<RootRow> = store.root_rows(head)?;
        if rows.iter().all(|r| !is_app_kind(&r.kind)) {
            continue;
        }
        for row in rows {
            if !is_app_kind(&row.kind) || row.owner.is_empty() || is_synthetic_owner(&row.owner) {
                continue;
            }
            let idx = match index.get(&row.owner) {
                Some(&idx) => idx,
                None => {
                    let title = snapshot
                        .get(&row.owner)
                        .map(|a| a.name.trim().to_owned())
                        .filter(|name| !name.is_empty())
                        .or_else(|| {
                            let t = row.title.trim();
                            (!t.is_empty()).then(|| t.to_owned())
                        })
                        .unwrap_or_else(|| fallback_title(&row.owner));
                    apps.push(AppAgg {
                        id: row.owner.clone(),
                        title,
                        bytes: 0,
                        game_bytes: 0,
                        app_bytes: 0,
                        saw_game: false,
                        saw_app: false,
                        locations: Vec::new(),
                    });
                    let idx = apps.len() - 1;
                    index.insert(&row.owner, idx);
                    idx
                }
            };
            let app = &mut apps[idx];
            let bytes = row.bytes.max(0);
            app.bytes = app.bytes.saturating_add(bytes);
            if Kind::is(&row.kind, Kind::GAME) {
                app.saw_game = true;
                app.game_bytes = app.game_bytes.saturating_add(bytes);
            } else {
                app.saw_app = true;
                app.app_bytes = app.app_bytes.saturating_add(bytes);
            }
            let origin = row.origin.trim();
            if !origin.is_empty() {
                if let Some(existing) = app
                    .locations
                    .iter_mut()
                    .find(|l| ci_eq(&l.volume, &volume.id) && ci_eq(&l.path, origin))
                {
                    existing.bytes = existing.bytes.saturating_add(bytes);
                } else {
                    app.locations.push(LocAgg {
                        volume: volume.id.clone(),
                        path: origin.to_owned(),
                        bytes,
                    });
                }
            }
        }
    }
    Ok(apps)
}

pub(super) fn app_kind(app: &AppAgg) -> AppKind {
    let game = app.game_bytes > app.app_bytes || (app.game_bytes == app.app_bytes && app.saw_game);
    if game {
        AppKind::Game
    } else {
        AppKind::Application
    }
}

pub(super) fn app_location_count(app: &AppAgg) -> usize {
    app.locations.len()
}

fn app_locations(app: &AppAgg) -> Vec<(&LocAgg, String)> {
    // 优先用路径本身推导盘符；退化时用快照对应卷的根。
    sorted_locations(app)
        .into_iter()
        .map(|loc| {
            let mut drive = drive_of_path(&loc.path);
            if drive.is_empty() {
                drive = loc
                    .volume
                    .chars()
                    .take(2)
                    .collect::<String>()
                    .to_ascii_uppercase();
            }
            (loc, drive)
        })
        .collect()
}

/// 应用列表查询的全部参数（`list_apps` 是默认排序的简化版；MCP 的 `sort?`/`limit?` 用本结构）。
#[derive(Clone, Debug, Default)]
pub struct AppListQuery<'a> {
    /// 匹配中文名 / 英文文件夹名 / 位置路径（大小写不敏感子串）。
    pub query: Option<&'a str>,
    /// `Some("应用")` / `Some("游戏")`（空串视为不过滤）。
    pub kind: Option<&'a str>,
    /// `size`（默认，字节降序）/ `name`（名称不区分大小写升序）。
    pub sort: Option<&'a str>,
    /// 最多返回条数（`None` 不限）。
    pub limit: Option<usize>,
}

fn parse_kind_filter(kind: Option<&str>) -> Result<Option<AppKind>> {
    match kind.map(str::trim) {
        None | Some("") => Ok(None),
        Some("应用") => Ok(Some(AppKind::Application)),
        Some("游戏") => Ok(Some(AppKind::Game)),
        Some(other) => Err(SpacelumeError::InvalidData(format!(
            "不支持的 kind：{other}（应为「应用」或「游戏」）"
        ))),
    }
}

fn matches_app_query(app: &AppAgg, folder_name: &str, title: &str, query: &str) -> bool {
    if contains_ci(title, query) || contains_ci(&app.id, query) || contains_ci(folder_name, query) {
        return true;
    }
    app.locations
        .iter()
        .any(|loc| contains_ci(&loc.path, query))
}

/// 应用列表（带完整查询参数）：只有「应用」「游戏」两类归属实体；默认按字节降序。
pub fn list_apps_query(store: &ReadStore, options: &AppListQuery<'_>) -> Result<Vec<AppSummary>> {
    let snapshot = load_snapshot(store)?;
    let kind_filter = parse_kind_filter(options.kind)?;
    let sort = options.sort.map(str::trim).filter(|s| !s.is_empty());
    let sort_by_name = match sort {
        None | Some("size") => false,
        Some("name") => true,
        Some(other) => {
            return Err(SpacelumeError::InvalidData(format!(
                "不支持的排序方式：{other}（应为 size 或 name）"
            )));
        }
    };
    let query = options.query.map(str::trim).filter(|q| !q.is_empty());
    let mut result: Vec<AppSummary> = Vec::new();
    for app in collect_apps(store, &snapshot)? {
        let kind = app_kind(&app);
        if let Some(wanted) = kind_filter
            && kind != wanted
        {
            continue;
        }
        let folder_name = folder_name_of(&app);
        let title = app.title.clone();
        if let Some(q) = query
            && !matches_app_query(&app, &folder_name, &title, q)
        {
            continue;
        }
        let locations: Vec<AppLocationBrief> = app_locations(&app)
            .into_iter()
            .map(|(loc, drive)| AppLocationBrief {
                drive,
                path: Some(loc.path.clone()),
                bytes: non_negative(loc.bytes),
            })
            .collect();
        result.push(AppSummary {
            id: app.id.clone(),
            name: title,
            kind,
            folder_name,
            bytes: non_negative(app.bytes),
            locations,
        });
    }
    if sort_by_name {
        result.sort_by(|a, b| ci_cmp(&a.name, &b.name).then_with(|| ci_cmp(&a.id, &b.id)));
    } else {
        result.sort_by(|a, b| {
            b.bytes
                .cmp(&a.bytes)
                .then_with(|| ci_cmp(&a.name, &b.name))
                .then_with(|| ci_cmp(&a.id, &b.id))
        });
    }
    if let Some(limit) = options.limit {
        result.truncate(limit);
    }
    Ok(result)
}

/// 应用列表（前端/MCP 主入口）：`query` 匹配中文名/英文文件夹名/位置路径（大小写不敏感），
/// `kind` 为 `"应用"`/`"游戏"`（见 [`AppKind`] 的 serde 中文）；默认按总占用字节降序。
/// 每个位置的 `path` 在真实模式填充。
pub fn list_apps(
    store: &ReadStore,
    query: Option<&str>,
    kind: Option<&str>,
) -> Result<Vec<AppSummary>> {
    list_apps_query(
        store,
        &AppListQuery {
            query,
            kind,
            sort: None,
            limit: None,
        },
    )
}

/// 应用详情（`get_app`）：`id` 先按实体 id（owner 口径：`steam:<id>`、`msix:<family>`、
/// `product:<产品名>`、`local-app:<名>`、手动偏好 id 等）匹配，再按中文名匹配（MCP `get_app`
/// 入参可为 `id` 或 `name`）；找不到 → `NotFound("找不到应用：…")`。
pub fn get_app(store: &ReadStore, id: &str) -> Result<AppDetail> {
    let snapshot = load_snapshot(store)?;
    let wanted = id.trim();
    if wanted.is_empty() {
        return Err(SpacelumeError::NotFound(
            "找不到应用：未提供标识".to_owned(),
        ));
    }
    let apps = collect_apps(store, &snapshot)?;
    let found = apps
        .iter()
        .find(|app| ci_eq(&app.id, wanted))
        .or_else(|| apps.iter().find(|app| ci_eq(&app.title, wanted)))
        .ok_or_else(|| SpacelumeError::NotFound(format!("找不到应用：{wanted}")))?;
    let locations: Vec<AppLocation> = app_locations(found)
        .into_iter()
        .map(|(loc, drive)| AppLocation {
            drive,
            path: loc.path.clone(),
            bytes: non_negative(loc.bytes),
        })
        .collect();
    Ok(AppDetail {
        id: found.id.clone(),
        name: found.title.clone(),
        kind: app_kind(found),
        folder_name: folder_name_of(found),
        bytes: non_negative(found.bytes),
        locations,
    })
}
