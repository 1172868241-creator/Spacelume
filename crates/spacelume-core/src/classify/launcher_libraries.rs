//! 游戏平台启动器与游戏库的识别
//! （鹰角/米哈游/WeGame 的 `games` 库、`www` 的 NW.js 打包游戏、外置 Mod 整合包、独立客户端）。
//!
//! 约定：
//! - SQL 查询拆为数据装载入口 [`LocalClassifier::load_platforms`]：
//!   [`PLATFORM_QUERY`] 取位置行（[`PlatformLocation`]），
//!   `SELECT n,name,folder FROM entry INDEXED BY by_parent WHERE g=$0 AND p=$1 AND skip IS NULL`
//!   按需取直接子项（[`PlatformMember`]；带缓存以减少重复查询）。
//! - 建索引常量 [`CREATE_PLATFORM_INDEX`] 供建表/迁移时执行。

mod detect_platform;

use crate::model::ci::{CiSet, ci_eq, ends_with_ci};
use crate::model::models::{Installed, RootInfo};
use crate::model::paths;

use super::ownership::{ClientInfo, FolderFacts, IndexedChild, LocalClassifier, Ownership};
use super::product_artwork;
use super::product_catalog::ProductCatalog;

/// 平台目录的过滤条件（`lower(name)` 命中平台/游戏库/`www` 目录）。
pub const PLATFORM_FILTER: &str = "folder=1 AND skip IS NULL AND (lower(name) IN ('games','game library','www','hypergryph launcher','hypergryphlauncher','mihoyo launcher','hoyoplay','鹰角启动器','米哈游启动器'))";

/// 平台目录索引：供建表/迁移时执行。
pub const CREATE_PLATFORM_INDEX: &str = "CREATE INDEX IF NOT EXISTS by_platform ON entry(g,n) WHERE folder=1 AND skip IS NULL AND (lower(name) IN ('games','game library','www','hypergryph launcher','hypergryphlauncher','mihoyo launcher','hoyoplay','鹰角启动器','米哈游启动器'))";

/// 结果列 `(n: i64, p: i64, name: String, dir: String)` → [`PlatformLocation`]。
pub const PLATFORM_QUERY: &str = "SELECT n,p,name,dir FROM entry INDEXED BY by_platform WHERE g=$0 AND folder=1 AND skip IS NULL AND (lower(name) IN ('games','game library','www','hypergryph launcher','hypergryphlauncher','mihoyo launcher','hoyoplay','鹰角启动器','米哈游启动器'))";

/// 位置行：`entry` 中名称为平台/游戏库/`www` 的目录。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformLocation {
    pub id: i64,
    pub parent: i64,
    pub name: String,
    pub path: String,
}

/// `entry` 的直接子项（SQL 语义：`g=$0 AND p=$1 AND skip IS NULL`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformMember {
    pub id: i64,
    pub name: String,
    pub is_dir: bool,
}

/// 是否为 `games` / `game library` 目录名。
pub fn game_library_name(name: &str) -> bool {
    ci_eq(name, "games") || ci_eq(name, "game library")
}

/// 在游戏库的子目录里找**引擎与专用数据吻合**的游戏主程序：
/// - 已知客户端 exe 名（`ProductCatalog::client_code`）且平台匹配；
/// - 同名 `<exe>_Data` 目录 + `UnityPlayer.dll`，或目录名命中产品别名且带
///   `verify_files.json` + `UnityPlayer.dll`。
///
/// 返回游戏标准名。
pub(super) fn verified_client(
    files: &[String],
    dirs: &[String],
    folder: &str,
    platform: Option<&str>,
) -> Option<&'static str> {
    let names: CiSet = files.iter().cloned().collect();
    let tree: CiSet = dirs.iter().cloned().collect();
    for exe in names.iter() {
        if !ends_with_ci(exe, ".exe") {
            continue;
        }
        let Some(title) = ProductCatalog::client_code(exe) else {
            continue;
        };
        if let Some(required) = platform
            && ProductCatalog::platform(title) != Some(required)
        {
            continue;
        }
        let stem = paths::file_name_without_extension(exe);
        let unity = tree.contains(&format!("{stem}_Data")) && names.contains("UnityPlayer.dll");
        if unity
            || (ProductCatalog::hint(folder) == Some(title)
                && names.contains("verify_files.json")
                && names.contains("UnityPlayer.dll"))
        {
            return Some(title);
        }
    }
    None
}

/// NW.js 打包游戏的典型目录：index.html/js/data/img/audio/package.json 齐备，且无 `.git`/RPG Maker 工程。
pub(super) fn is_game_web_tree(all: &CiSet) -> bool {
    all.contains("index.html")
        && all.contains("js")
        && all.contains("data")
        && all.contains("img")
        && all.contains("audio")
        && all.contains("package.json")
        && !all.contains(".git")
        && !all.contains("Game.rpgproject")
        && !all.contains("game.rmmzproject")
}

impl LocalClassifier {
    /// 产品名已登记为应用 → 应用 Id；否则 `product:<title>`。
    pub(super) fn canonical_owner(&self, title: &str) -> String {
        match self.products.get(title) {
            Some(app) => app.id.clone(),
            None => format!("product:{title}"),
        }
    }

    /// 装载平台/游戏库判定数据。
    ///
    /// `locations`：`PLATFORM_QUERY` 结果；`members(id)`：按目录 id 取直接子项（已过滤
    /// `skip IS NULL`）。
    pub fn load_platforms<F>(&mut self, locations: &[PlatformLocation], members: F)
    where
        F: Fn(i64) -> Vec<PlatformMember>,
    {
        for lib in locations
            .iter()
            .filter(|item| game_library_name(&item.name))
        {
            let Some(parent) = paths::directory_name(&lib.path).map(str::to_owned) else {
                continue;
            };
            if parent.is_empty() {
                continue;
            }
            let mut platform = ProductCatalog::hint(paths::file_name(&parent));
            let claims: Vec<(Installed, RootInfo)> =
                self.roots.get(&parent).cloned().unwrap_or_default();
            // 只取已登记为 Hyper 或 MiHoYo 的非人工根声明，按应用 Id 去重。
            let registered: Vec<Installed> = {
                let mut seen = CiSet::new();
                claims
                    .iter()
                    .filter(|(a, r)| {
                        !r.manual
                            && matches!(
                                ProductCatalog::registered(Some(a)),
                                Some(ProductCatalog::HYPER) | Some(ProductCatalog::MIHOYO)
                            )
                    })
                    .filter(|(a, _)| seen.insert(&a.id))
                    .map(|(a, _)| a.clone())
                    .collect()
            };
            if registered.len() == 1 {
                platform = ProductCatalog::registered(Some(&registered[0]));
            }
            if !matches!(
                platform,
                Some(ProductCatalog::HYPER) | Some(ProductCatalog::MIHOYO)
            ) {
                continue;
            }
            // 平台目录的父目录必须含 `launcher.exe`，否则跳过。
            if !members(lib.parent)
                .iter()
                .any(|a| !a.is_dir && ci_eq(&a.name, "launcher.exe"))
            {
                continue;
            }
            let Some(platform_name) = platform else {
                continue;
            };
            let platform = platform_name.to_owned();
            self.library_groups.insert(lib.id, platform.clone());
            self.launcher_roots.insert(lib.parent, platform.clone());
            let mut identified = CiSet::new();
            for child in members(lib.id).iter().filter(|x| x.is_dir) {
                let child_members = members(child.id);
                let files: Vec<String> = child_members
                    .iter()
                    .filter(|m| !m.is_dir)
                    .map(|m| m.name.clone())
                    .collect();
                let dirs: Vec<String> = child_members
                    .iter()
                    .filter(|m| m.is_dir)
                    .map(|m| m.name.clone())
                    .collect();
                if let Some(title) = verified_client(&files, &dirs, &child.name, Some(&platform)) {
                    self.clients.insert(
                        child.id,
                        ClientInfo {
                            title: Some(title.to_owned()),
                            platform: platform.clone(),
                            reason: "游戏主程序、引擎与专用数据目录匹配".to_owned(),
                        },
                    );
                    identified.insert(title);
                    continue;
                }
                // 未建词条的游戏也可根据独立客户端与配套数据识别，身份按实体保存，不按公司名称聚合。
                let unity: Vec<&PlatformMember> = child_members
                    .iter()
                    .filter(|m| {
                        !m.is_dir
                            && ends_with_ci(&m.name, ".exe")
                            && !product_artwork::ignore(&m.name)
                            && child_members.iter().any(|d| {
                                d.is_dir
                                    && ci_eq(
                                        &d.name,
                                        &format!(
                                            "{}_Data",
                                            paths::file_name_without_extension(&m.name)
                                        ),
                                    )
                            })
                    })
                    .collect();
                if unity.len() == 1
                    && child_members
                        .iter()
                        .any(|m| !m.is_dir && ci_eq(&m.name, "UnityPlayer.dll"))
                    && !child_members
                        .iter()
                        .any(|m| m.is_dir && ci_eq(&m.name, ".git"))
                    && ProductCatalog::hint(&child.name).is_none()
                {
                    self.clients.insert(
                        child.id,
                        ClientInfo {
                            title: None,
                            platform: platform.clone(),
                            reason:
                                "已核验游戏平台内的独立程序与 Unity 数据目录，名称来自安装文件夹"
                                    .to_owned(),
                        },
                    );
                }
            }
            if registered.len() != 1 || claims.iter().any(|(_, r)| r.manual) {
                continue;
            }
            let platform_app = &registered[0];
            let all_identified =
                claims
                    .iter()
                    .filter(|(a, _)| a.id != platform_app.id)
                    .all(|(a, _)| {
                        ProductCatalog::registered(Some(a))
                            .map(|p| identified.contains(p))
                            .unwrap_or(false)
                    });
            if all_identified {
                self.split_launchers.insert(&parent, platform_app.clone());
            }
        }
        // 已打包的 NW.js 游戏含 index.html 和 js，须优先于普通网页工程识别。
        for www in locations.iter().filter(|x| ci_eq(&x.name, "www")) {
            let base_files = members(www.parent);
            if !base_files.iter().any(|x| ci_eq(&x.name, "Game.exe"))
                || !base_files.iter().any(|x| ci_eq(&x.name, "nw.dll"))
                || base_files.iter().any(|x| ci_eq(&x.name, ".git"))
            {
                continue;
            }
            let content: CiSet = members(www.id).iter().map(|x| x.name.clone()).collect();
            if is_game_web_tree(&content) {
                self.verified_web_games.insert(www.parent);
            }
        }
    }

    /// 平台启动器与游戏库规则的总编排：
    /// 阻断 → 启动器根 → 游戏库自身 → 独立客户端 → 父库成员/父边界闸门 →
    /// Steam `steamapps\common` 游戏目录兜底 → 外置 Mod → Mod 整合包 → NW.js 打包游戏；
    /// 各条规则见私有子模块 `detect_platform`。
    pub(super) fn detect_platform(
        &self,
        f: &mut FolderFacts,
        parent: &FolderFacts,
        members: &[IndexedChild],
        known: Option<&Ownership>,
    ) -> bool {
        if detect_platform::blocked(known, parent) {
            return false;
        }
        let name = f.name().to_owned();
        if detect_platform::launcher_root(self, f, known) {
            return true;
        }
        if detect_platform::library_group_self(self, f, parent) {
            return true;
        }
        if let Some(result) = detect_platform::verified_client_match(self, f, members, known, &name)
        {
            return result;
        }
        if known.is_some() {
            return false;
        }
        if detect_platform::library_member(self, f, parent, &name) {
            return true;
        }
        if detect_platform::parent_blocks_children(parent) {
            return false;
        }
        if detect_platform::steam_common_game(f, parent, &name) {
            return true;
        }
        if self.external_mod(f, members) {
            return true;
        }
        if detect_platform::endfield_mod_pack(self, f, members, &name) {
            return true;
        }
        detect_platform::bundled_web_game(self, f, members, &name)
    }
}

#[cfg(test)]
mod tests;
