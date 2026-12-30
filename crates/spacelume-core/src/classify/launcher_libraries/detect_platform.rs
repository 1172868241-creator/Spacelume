//! 平台启动器与游戏库的逐条规则：平台启动器根 → 游戏库自身 →
//! 已登记/已核验的独立客户端 → 游戏库内的公共组件或待核对目录 → 外置 Mod（`dedicated_data` 的
//! `external_mod`，仍由主函数调用）→ 终末地 Mod 整合包 → NW.js 打包游戏。
//! `LocalClassifier::detect_platform` 负责编排；各 helper 返回「规则命中并给出结论」
//! （或 `None`/`false` 表示没有证据、交给后续规则）。

use crate::classify::kind::Kind;
use crate::classify::markers::{PATCHES, PUBLIC_LIB, identify};
use crate::classify::ownership::{
    ClientInfo, FolderFacts, IndexedChild, LocalClassifier, Ownership,
};
use crate::classify::product_catalog::ProductCatalog;
use crate::model::app_purpose::AppPurpose;
use crate::model::ci::{CiSet, ci_eq, contains_ci, ends_with_ci, starts_with_ci};
use crate::model::models::Info;

use super::{is_game_web_tree, verified_client};

/// 当前归属或父边界是否直接排除平台判定：已知为共享/人工，或父边界是项目/系统/共享/人工。
/// 入参：`known` 当前对象已有的归属；`parent` 父目录事实。
pub(super) fn blocked(known: Option<&Ownership>, parent: &FolderFacts) -> bool {
    let parent_blocked = parent
        .boundary
        .as_ref()
        .map(|b| {
            matches!(
                b.category.as_str(),
                Kind::PROJECT | Kind::SYSTEM | Kind::SHARED
            ) || b.reason.starts_with("人工")
        })
        .unwrap_or(false);
    known
        .map(|k| k.category == Kind::SHARED || k.reason.starts_with("人工"))
        .unwrap_or(false)
        || parent_blocked
}

/// 平台启动器根（`launcher_roots` 含 `f.id`）：无已知归属时登记为「游戏启动器」，并置保护位。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`known` 当前已有归属（仅 `None` 才写入边界）。
pub(super) fn launcher_root(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    known: Option<&Ownership>,
) -> bool {
    let Some(platform) = lc.launcher_roots.get(&f.id) else {
        return false;
    };
    if known.is_none() {
        let owner = lc.canonical_owner(platform);
        let b = identify(
            f,
            Kind::GAME,
            platform,
            &owner,
            "游戏启动器",
            "平台程序与 games 游戏库边界",
            None,
        );
        f.boundary = Some(b);
    }
    f.protect = true;
    true
}

/// 游戏库自身（`library_groups` 含 `f.id`）：有父边界时按父边界派生角色「平台公共组件」。
/// 入参：`lc` 分类器状态；`f` 游戏库目录；`parent` 父目录事实（提供边界模板与归属）。
pub(super) fn library_group_self(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    parent: &FolderFacts,
) -> bool {
    let Some(platform) = lc.library_groups.get(&f.id) else {
        return false;
    };
    if let Some(pb) = parent.boundary.as_ref() {
        let evidence = format!("{platform} · 游戏库中的独立作品分别计量");
        let b = pb.as_role("平台公共组件", Some(&evidence), None);
        f.boundary = Some(b);
    }
    true
}

/// 取已缓存的平台客户端（`clients[f.id]`）；没有缓存时，若目录名线索指向平台产品，则用直接子项
/// 现场核验客户端 exe、同名 `_Data` 目录与 `UnityPlayer.dll`。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`members` 直接子项；`name` 目录名。
fn match_client(
    lc: &LocalClassifier,
    f: &FolderFacts,
    members: &[IndexedChild],
    name: &str,
) -> Option<ClientInfo> {
    let mut matched: Option<ClientInfo> = lc.clients.get(&f.id).cloned();
    if matched.is_none()
        && let Some(hint) = ProductCatalog::hint(name)
        && ProductCatalog::platform(hint).is_some()
    {
        let files: Vec<String> = members
            .iter()
            .filter(|c| !c.folder)
            .map(|c| c.name.clone())
            .collect();
        let dirs: Vec<String> = members
            .iter()
            .filter(|c| c.folder)
            .map(|c| c.name.clone())
            .collect();
        if let Some(title) = verified_client(&files, &dirs, name, None) {
            matched = Some(ClientInfo {
                title: Some(title.to_owned()),
                platform: ProductCatalog::platform(title).unwrap_or("").to_owned(),
                reason: "独立游戏程序和专用数据结构".to_owned(),
            });
        }
    }
    matched
}

/// 已登记/现场核验的独立客户端：`known` 存在且 owner 不同则拒绝；否则按已登记产品解析类别，
/// 登记为「游戏本体」（无标题时用清理后的目录名），关联指向平台。`None` 表示没有客户端证据。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`members` 直接子项；`known` 已有归属；`name` 目录名。
pub(super) fn verified_client_match(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    members: &[IndexedChild],
    known: Option<&Ownership>,
    name: &str,
) -> Option<bool> {
    let game = match_client(lc, f, members, name)?;
    let display = game.title.clone().unwrap_or_else(|| Info::clean(name, 256));
    let owner = match &game.title {
        None => format!("local-game:{}", f.key),
        Some(title) => lc.canonical_owner(title),
    };
    if let Some(k) = known
        && k.owner != owner
    {
        return Some(false);
    }
    let mut category = known
        .map(|k| k.category.clone())
        .unwrap_or_else(|| Kind::GAME.to_owned());
    if game.title.is_some()
        && let Some(registered) = lc.products.get(&display)
    {
        category = AppPurpose::resolve(registered, lc.preferences.get(&registered.id)).name;
    }
    let mut o = identify(
        f,
        &category,
        &display,
        &owner,
        "游戏本体",
        &format!("{} · {}", game.platform, game.reason),
        None,
    );
    o.related = lc.canonical_owner(&game.platform);
    f.boundary = Some(o);
    f.protect = true;
    Some(true)
}

/// 父目录是游戏库（`library_groups` 含 `parent.id`）：`PUBLIC_LIB`/`PATCHES` 中的名字沿用父边界
/// 角色（补丁与下载 / 平台公共组件），其余登记为「游戏库待核对」并关联平台。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`parent` 父目录事实；`name` 目录名。
pub(super) fn library_member(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    parent: &FolderFacts,
    name: &str,
) -> bool {
    let Some(platform) = lc.library_groups.get(&parent.id) else {
        return false;
    };
    let public_data = PUBLIC_LIB.contains(name) || PATCHES.contains(name);
    if public_data {
        if let Some(pb) = parent.boundary.as_ref() {
            let role = if PATCHES.contains(name) {
                "补丁与下载"
            } else {
                "平台公共组件"
            };
            let b = pb.as_role(role, None, None);
            f.boundary = Some(b);
        }
    } else {
        let mut b = identify(
            f,
            Kind::PENDING,
            &Info::clean(name, 256),
            &format!("library-unknown:{}", f.key),
            "游戏库待核对",
            &format!("{platform} · 缺少独立客户端证据"),
            None,
        );
        b.related = lc.canonical_owner(platform);
        f.boundary = Some(b);
    }
    true
}

/// 父边界已是游戏/应用/共享：子目录不再按独立游戏或 Mod 继续判定。
/// 入参：`parent` 父目录事实。
pub(super) fn parent_blocks_children(parent: &FolderFacts) -> bool {
    parent
        .boundary
        .as_ref()
        .map(|b| matches!(b.category.as_str(), Kind::GAME | Kind::APP | Kind::SHARED))
        .unwrap_or(false)
}

/// 终末地 Mod 整合包：目录名含 `mod`，且有 `XXMI-Endfield` 子目录与同名前缀的 `.exe`；
/// 命中后登记为独立 Mod 并关联终末地。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`members` 直接子项；`name` 目录名。
pub(super) fn endfield_mod_pack(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    members: &[IndexedChild],
    name: &str,
) -> bool {
    let pack = contains_ci(name, "mod")
        && members
            .iter()
            .any(|x| x.folder && ci_eq(&x.name, "XXMI-Endfield"))
        && members.iter().any(|x| {
            !x.folder && starts_with_ci(&x.name, "XXMI-Endfield") && ends_with_ci(&x.name, ".exe")
        });
    if !pack {
        return false;
    }
    let mut b = identify(
        f,
        Kind::GAME,
        "终末地 Mod 整合包",
        &format!("game-mod:{}", f.key),
        "外置 Mod",
        "独立 Mod 目录与对应组件匹配，和游戏本体分开计量",
        None,
    );
    b.related = lc.canonical_owner(ProductCatalog::ENDFIELD);
    f.boundary = Some(b);
    f.protect = true;
    true
}

/// NW.js 打包游戏：`verified_web_games` 已登记，或目录内 `Game.exe`+`nw.dll` 且构成网页游戏树
/// （`index.html`/`js`/`data`/`img`/`audio`/`package.json` 齐备）；命中工程或仓库标记
/// （`.rpgproject`/`.rmmzproject`/`.git`）则拒绝，否则登记为独立游戏并保护。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`members` 直接子项；`name` 目录名。
pub(super) fn bundled_web_game(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    members: &[IndexedChild],
    name: &str,
) -> bool {
    let all_names: CiSet = members.iter().map(|x| x.name.clone()).collect();
    let nwjs_web = members
        .iter()
        .any(|x| !x.folder && ci_eq(&x.name, "Game.exe"))
        && members
            .iter()
            .any(|x| !x.folder && ci_eq(&x.name, "nw.dll"))
        && is_game_web_tree(&all_names);
    if !(lc.verified_web_games.contains(&f.id) || nwjs_web) {
        return false;
    }
    if members.iter().any(|x| {
        ends_with_ci(&x.name, ".rpgproject")
            || ends_with_ci(&x.name, ".rmmzproject")
            || ci_eq(&x.name, ".git")
    }) {
        return false;
    }
    let b = identify(
        f,
        Kind::GAME,
        &Info::clean(name, 256),
        &format!("local-game:{}", f.key),
        "独立游戏",
        "打包的 NW.js 客户端、数据与音画资源结构",
        None,
    );
    f.boundary = Some(b);
    f.protect = true;
    true
}

/// Steam 游戏库 `steamapps\common` 下的游戏文件夹兜底：直接父路径以 `\steamapps\common`
/// 结尾（调用方保证没有已登记根，且父级未被应用/游戏/共享边界挡住）→ 整树登记为独立
/// 游戏（`local-game:<目录 key>`），不依赖 `appmanifest_*.acf` 或库声明。
/// 入参：`f` 待判定目录；`parent` 父目录事实；`name` 目录名。
pub(super) fn steam_common_game(f: &mut FolderFacts, parent: &FolderFacts, name: &str) -> bool {
    if !ends_with_ci(&parent.path, "\\steamapps\\common") {
        return false;
    }
    let b = identify(
        f,
        Kind::GAME,
        &Info::clean(name, 256),
        &format!("local-game:{}", f.key),
        "游戏本体",
        "Steam 游戏库 common 目录下的游戏文件夹，本地清单缺失时仍按游戏保留",
        None,
    );
    f.boundary = Some(b);
    f.protect = true;
    true
}
