//! 逐产品规则：棕色尘埃2（Gamfs 附属数据 /
//! 资源库 / 本体 / 启动器）→ 网易云音乐主程序 → 网易云音乐缓存 → 异环 → 鹰角启动器 → 白银之城 →
//! 异环游戏目录下的 `NTELauncher` 角色细化。`LocalClassifier::detect_product` 负责编排；
//! 各 helper 返回「规则命中并给出结论」，`false` 表示没有证据、交给后续规则继续判定。

use crate::classify::kind::Kind;
use crate::classify::ownership::{FolderFacts, IndexedChild, LocalClassifier, Ownership};
use crate::model::ci::ci_eq;
use crate::model::paths;

use super::{ProductCatalog, music_cache_file, resource_key};

/// 当前归属已存在，或父边界是 QA 样本/项目/共享/系统/人工：直接排除产品识别。
/// 入参：`known` 当前对象已有的归属；`parent` 父目录事实。
pub(super) fn blocked(known: Option<&Ownership>, parent: &FolderFacts) -> bool {
    let parent_boundary = parent.boundary.as_ref();
    known.is_some()
        || parent_boundary
            .map(|b| b.owner == "internal:qa-fixtures")
            .unwrap_or(false)
        || parent_boundary
            .map(|b| {
                matches!(
                    b.category.as_str(),
                    Kind::PROJECT | Kind::SHARED | Kind::SYSTEM
                ) || b.reason.starts_with("人工")
            })
            .unwrap_or(false)
}

/// 子项中是否存在同名（大小写不敏感）且类型匹配（`folder` 为目录/文件）的条目。
/// 入参：`children` 直接子项；`n` 期望名字；`folder` 期望是目录（`true`）还是文件（`false`）。
fn has(children: &[IndexedChild], n: &str, folder: bool) -> bool {
    children
        .iter()
        .any(|c| c.folder == folder && ci_eq(&c.name, n))
}

/// 该产品标准名是否已有唯一登记的已安装应用（`products` 在歧义时会被移出）。
/// 入参：`lc` 分类器状态；`product` 产品标准名。
fn registered(lc: &LocalClassifier, product: &str) -> bool {
    lc.products.contains_key(product)
}

/// BrownDust2 线索（含 `Gamfs_BrownDust II`/`Gamfs_BrownDust2` 变体）：Gamfs 附属数据、资源库结构、
/// 本体文件或启动器，按固定顺序匹配；`assign_product` 负责登记/歧义/父边界检查。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`parent` 父目录事实；`children` 直接子项；
/// `name` 目录名；`hint` 目录名线索（调用方已算好，避免重复查别名表）。
pub(super) fn brown(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    parent: &FolderFacts,
    children: &[IndexedChild],
    name: &str,
    hint: Option<&'static str>,
) -> bool {
    if hint != Some(ProductCatalog::BROWN) {
        return false;
    }
    if ci_eq(parent.name(), "Gamfs")
        && has(children, "SoundData", true)
        && (has(children, "com.unity.addressables", true) || has(children, "VideoData", true))
        && registered(lc, ProductCatalog::BROWN)
    {
        return lc.assign_product(
            f,
            parent,
            ProductCatalog::BROWN,
            "游戏附属数据",
            "Gamfs 目录、BrownDust2 登记与专用音画资源",
            true,
        );
    }
    if ci_eq(name, "Gamfs_BrownDust II") || ci_eq(name, "Gamfs_BrownDust2") {
        // 资源目录使用内容标识作为子目录名，不能用一个普通的同名文件夹推断整棵树。
        if registered(lc, ProductCatalog::BROWN)
            && children
                .iter()
                .filter(|c| c.folder && resource_key(&c.name))
                .count()
                >= 2
        {
            return lc.assign_product(
                f,
                parent,
                ProductCatalog::BROWN,
                "游戏资源",
                "BrownDust2 登记与 Gamfs 资源库结构一致",
                true,
            );
        }
    } else if (has(children, "BrownDust II.exe", false) || has(children, "BrownDust2.exe", false))
        && has(children, "UnityPlayer.dll", false)
        && (has(children, "BrownDust II_Data", true) || has(children, "BrownDust2_Data", true))
    {
        return lc.assign_product(
            f,
            parent,
            ProductCatalog::BROWN,
            "游戏本体",
            "BrownDust2 客户端、Unity 运行库和配套数据目录",
            true,
        );
    } else if has(children, "BrownDust2Starter.exe", false) && registered(lc, ProductCatalog::BROWN)
    {
        return lc.assign_product(
            f,
            parent,
            ProductCatalog::BROWN,
            "游戏启动器",
            "BrownDust2 启动程序和登记匹配",
            true,
        );
    }
    false
}

/// 网易云音乐主程序：目录名线索为 `MUSIC`、有 `cloudmusic.exe`，且（有 `cloudmusic.dll`
/// 或登记应用的 exe 与 `<目录>/cloudmusic.exe` 指向同一路径）。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`parent` 父目录事实；`children` 直接子项；
/// `hint` 目录名线索。
pub(super) fn music(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    parent: &FolderFacts,
    children: &[IndexedChild],
    hint: Option<&'static str>,
) -> bool {
    if hint == Some(ProductCatalog::MUSIC)
        && has(children, "cloudmusic.exe", false)
        && (has(children, "cloudmusic.dll", false)
            || lc
                .products
                .get(ProductCatalog::MUSIC)
                .map(|client| paths::same(&client.exe, &paths::combine(&f.path, "cloudmusic.exe")))
                .unwrap_or(false))
    {
        return lc.assign_product(
            f,
            parent,
            ProductCatalog::MUSIC,
            "音乐播放器",
            "网易云音乐主程序与安装组件或登记位置匹配",
            true,
        );
    }
    false
}

/// 网易云音乐缓存目录：目录名为 `Cache`、父目录线索为 `MUSIC`、`MUSIC` 已登记，且至少有一个
/// 非目录的专用缓存文件（`.uc`/`.uc!`/`.uc.idx`/`.uc.info`）。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`parent` 父目录事实；`children` 直接子项；`name` 目录名。
pub(super) fn music_cache(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    parent: &FolderFacts,
    children: &[IndexedChild],
    name: &str,
) -> bool {
    if ci_eq(name, "Cache")
        && ProductCatalog::hint(parent.name()) == Some(ProductCatalog::MUSIC)
        && registered(lc, ProductCatalog::MUSIC)
        && children
            .iter()
            .any(|c| !c.folder && music_cache_file(&c.name))
    {
        return lc.assign_product(
            f,
            parent,
            ProductCatalog::MUSIC,
            "音乐缓存（只读）",
            "网易云音乐登记、专用缓存位置与音频缓存格式吻合",
            true,
        );
    }
    false
}

/// 异环：目录名线索为 `NTE`，有 `NTELauncher.exe`，且有 `hd` 或 `NTELauncher` 目录。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`parent` 父目录事实；`children` 直接子项；`hint` 目录名线索。
pub(super) fn nte(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    parent: &FolderFacts,
    children: &[IndexedChild],
    hint: Option<&'static str>,
) -> bool {
    if hint == Some(ProductCatalog::NTE)
        && has(children, "NTELauncher.exe", false)
        && (has(children, "hd", true) || has(children, "NTELauncher", true))
    {
        return lc.assign_product(
            f,
            parent,
            ProductCatalog::NTE,
            "游戏本体",
            "异环专用启动器与客户端目录",
            true,
        );
    }
    false
}

/// 鹰角启动器：目录名线索为 `HYPER`，有 `Launcher.exe`，且有 `games` 目录。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`parent` 父目录事实；`children` 直接子项；`hint` 目录名线索。
pub(super) fn hyper(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    parent: &FolderFacts,
    children: &[IndexedChild],
    hint: Option<&'static str>,
) -> bool {
    if hint == Some(ProductCatalog::HYPER)
        && has(children, "Launcher.exe", false)
        && has(children, "games", true)
    {
        return lc.assign_product(
            f,
            parent,
            ProductCatalog::HYPER,
            "游戏启动器",
            "鹰角启动器与内置游戏库",
            true,
        );
    }
    false
}

/// 白银之城：目录名线索为 `SILVER`，且（`SilverPalaceClient.exe`+`Engine` 目录）或
/// （`Launcher.exe`+`Silver Palace` 目录）。
/// 入参：`lc` 分类器状态；`f` 待判定目录；`parent` 父目录事实；`children` 直接子项；`hint` 目录名线索。
pub(super) fn silver(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    parent: &FolderFacts,
    children: &[IndexedChild],
    hint: Option<&'static str>,
) -> bool {
    if hint == Some(ProductCatalog::SILVER)
        && ((has(children, "SilverPalaceClient.exe", false) && has(children, "Engine", true))
            || (has(children, "Launcher.exe", false) && has(children, "Silver Palace", true)))
    {
        return lc.assign_product(
            f,
            parent,
            ProductCatalog::SILVER,
            "游戏本体",
            "白银之城专用客户端和引擎结构",
            true,
        );
    }
    false
}

/// 游戏目录下的 `NTELauncher` 子目录：父边界为 `GAME` 且父目录名线索为 `NTE` 时沿用父边界
/// 并改为「游戏启动器」（不走 `assign_product` 的登记/歧义检查）。
/// 入参：`f` 待判定目录；`parent` 父目录事实；`name` 目录名。
pub(super) fn nte_launcher_role(f: &mut FolderFacts, parent: &FolderFacts, name: &str) -> bool {
    if let Some(game) = parent
        .boundary
        .as_ref()
        .filter(|b| b.category == Kind::GAME)
        && ci_eq(name, "NTELauncher")
        && ProductCatalog::hint(parent.name()) == Some(ProductCatalog::NTE)
    {
        let b = game.as_role("游戏启动器", None, None);
        f.boundary = Some(b);
        return true;
    }
    false
}
