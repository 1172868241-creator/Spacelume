//! 产品目录与中文名映射。
//! `LocalClassifier` 的产品登记、识别与音乐缓存细分见本文件末尾的 `impl LocalClassifier`。
//!
//! 登记项匹配采用完整产品别名。目录名只是线索，文件树分类
//! 还须通过独立的结构检查。这里的产品名就是界面要显示的「中文软件名」来源。

mod detect_product;

use crate::model::app_purpose::AppPurpose;
use crate::model::ci::{CiMap, CiSet, ci_eq, contains_ci, ends_with_ci, starts_with_ci};
use crate::model::models::Installed;
use crate::model::paths;

use super::kind::Kind;
use super::markers::{MEDIA_EXTS, identify};
use super::ownership::{FolderFacts, IndexedChild, LocalClassifier, Ownership};

/// 产品标准名、别名与角色映射。
pub struct ProductCatalog;

impl ProductCatalog {
    /// 产品：BrownDust2（棕色尘埃2）。
    pub const BROWN: &'static str = "BrownDust2";
    /// 产品：网易云音乐。
    pub const MUSIC: &'static str = "网易云音乐";
    /// 产品：鹰角启动器。
    pub const HYPER: &'static str = "鹰角启动器";
    /// 产品：异环。
    pub const NTE: &'static str = "异环";
    /// 产品：白银之城。
    pub const SILVER: &'static str = "白银之城";
    /// 产品：明日方舟：终末地。
    pub const ENDFIELD: &'static str = "明日方舟：终末地";
    /// 产品：明日方舟。
    pub const ARKNIGHTS: &'static str = "明日方舟";
    /// 产品：米哈游启动器。
    pub const MIHOYO: &'static str = "米哈游启动器";
    /// 产品：绝区零。
    pub const ZENLESS: &'static str = "绝区零";
    /// 产品：原神。
    pub const GENSHIN: &'static str = "原神";
    /// 产品：崩坏：星穹铁道。
    pub const STARRAIL: &'static str = "崩坏：星穹铁道";

    /// 别名 → 产品标准名（大小写不敏感匹配）。
    /// 注意若干拼写变体（`Browndsut2`、繁简/全半角冒号）都刻意保留。
    const ALIASES: &'static [(&'static str, &'static str)] = &[
        ("明日方舟：终末地", Self::ENDFIELD),
        ("明日方舟:终末地", Self::ENDFIELD),
        ("终末地", Self::ENDFIELD),
        ("Arknights Endfield", Self::ENDFIELD),
        ("Arknights: Endfield", Self::ENDFIELD),
        ("Endfield", Self::ENDFIELD),
        ("Endfield Game", Self::ENDFIELD),
        ("明日方舟", Self::ARKNIGHTS),
        ("Arknights", Self::ARKNIGHTS),
        ("Arknights Game", Self::ARKNIGHTS),
        ("miHoYo Launcher", Self::MIHOYO),
        ("米哈游启动器", Self::MIHOYO),
        ("HoYoPlay", Self::MIHOYO),
        ("绝区零", Self::ZENLESS),
        ("Zenless Zone Zero", Self::ZENLESS),
        ("ZenlessZoneZero Game", Self::ZENLESS),
        ("ZenlessZoneZero", Self::ZENLESS),
        ("原神", Self::GENSHIN),
        ("Genshin Impact", Self::GENSHIN),
        ("Genshin Impact Game", Self::GENSHIN),
        ("YuanShen", Self::GENSHIN),
        ("崩坏：星穹铁道", Self::STARRAIL),
        ("崩坏:星穹铁道", Self::STARRAIL),
        ("Honkai: Star Rail", Self::STARRAIL),
        ("Star Rail Games", Self::STARRAIL),
        ("BrownDust2", Self::BROWN),
        ("Browndsut2", Self::BROWN),
        ("BrownDust II", Self::BROWN),
        ("BrownDustII", Self::BROWN),
        ("Brown Dust II", Self::BROWN),
        ("Brown Dust 2", Self::BROWN),
        ("BrownDust 2", Self::BROWN),
        ("棕色尘埃2", Self::BROWN),
        ("棕色塵埃2", Self::BROWN),
        ("BrownDust2Starter", Self::BROWN),
        ("网易云音乐", Self::MUSIC),
        ("CloudMusic", Self::MUSIC),
        ("NetEase Cloud Music", Self::MUSIC),
        ("鹰角启动器", Self::HYPER),
        ("鹰角网络启动器", Self::HYPER),
        ("Hypergryph Launcher", Self::HYPER),
        ("HypergryphLauncher", Self::HYPER),
        ("异环", Self::NTE),
        ("異環", Self::NTE),
        ("Neverness To Everness", Self::NTE),
        ("NevernessToEverness", Self::NTE),
        ("NTELauncher", Self::NTE),
        ("白银之城", Self::SILVER),
        ("白銀之城", Self::SILVER),
        ("Silver Palace", Self::SILVER),
        ("SilverPalace", Self::SILVER),
        ("SilverPalaceLauncherCN", Self::SILVER),
        ("SilverPalaceLauncher", Self::SILVER),
    ];

    /// 按大小写不敏感匹配查找别名对应的产品标准名。
    pub fn alias(name: &str) -> Option<&'static str> {
        Self::ALIASES
            .iter()
            .find(|(alias, _)| ci_eq(alias, name))
            .map(|&(_, product)| product)
    }

    /// **区分大小写**的精确常量匹配：是否为已登记的游戏产品。
    pub fn is_game(name: &str) -> bool {
        [
            Self::BROWN,
            Self::HYPER,
            Self::NTE,
            Self::SILVER,
            Self::ENDFIELD,
            Self::ARKNIGHTS,
            Self::MIHOYO,
            Self::ZENLESS,
            Self::GENSHIN,
            Self::STARRAIL,
        ]
        .contains(&name)
    }

    /// 是否为客户端名：别名指向 BrownDust2，或 `BrownDust2_<1..=14 位数字>`。
    pub fn is_client_name(name: &str) -> bool {
        if name.is_empty() {
            return false;
        }
        if Self::alias(name) == Some(Self::BROWN) {
            return true;
        }
        const PREFIX: &str = "BrownDust2_";
        if !starts_with_ci(name, PREFIX) {
            return false;
        }
        let tail = &name[PREFIX.len()..];
        let len = tail.chars().count();
        (1..=14).contains(&len) && tail.chars().all(|c| c.is_ascii_digit())
    }

    /// 目录名线索 → 产品标准名（别名、客户端名或 Gamfs 资源库名）。
    pub fn hint(name: &str) -> Option<&'static str> {
        if name.is_empty() {
            return None;
        }
        if let Some(value) = Self::alias(name) {
            return Some(value);
        }
        if Self::is_client_name(name)
            || ci_eq(name, "Gamfs_BrownDust II")
            || ci_eq(name, "Gamfs_BrownDust2")
        {
            return Some(Self::BROWN);
        }
        None
    }

    /// 已安装应用 → 登记的游戏/音乐产品。
    /// 带 SteamId 的不按本表登记（Steam 清单优先）。
    pub fn registered(app: Option<&Installed>) -> Option<&'static str> {
        let app = app?;
        if !app.steam_id.is_empty() {
            return None;
        }
        let name = app.name.trim();
        let issuer = app.publisher.as_str();
        let exe = paths::file_name(app.exe.as_str());
        if let Some(wanted) = Self::alias(name)
            && (!app.only_manual || Self::matches_program(wanted, exe, issuer))
        {
            return Some(wanted);
        }
        [
            Self::BROWN,
            Self::MUSIC,
            Self::HYPER,
            Self::NTE,
            Self::SILVER,
        ]
        .into_iter()
        .find(|&id| Self::matches_program(id, exe, issuer))
        .map(|v| v as _)
    }

    /// 程序名与发布者是否匹配指定产品。
    fn matches_program(id: &str, exe: &str, publisher: &str) -> bool {
        let from = |part: &str| contains_ci(publisher, part);
        match id {
            Self::BROWN => {
                (ci_eq(exe, "BrownDust2Starter.exe") || ci_eq(exe, "BrownDust II.exe"))
                    && from("Neowiz")
            }
            Self::MUSIC => ci_eq(exe, "cloudmusic.exe") && (from("网易") || from("NetEase")),
            Self::NTE => {
                ci_eq(exe, "NTELauncher.exe") && (from("Perfect World") || from("完美世界"))
            }
            Self::SILVER => {
                ci_eq(exe, "SilverPalaceClient.exe") && (from("HappyElements") || from("Elementa"))
            }
            Self::HYPER => ci_eq(exe, "Launcher.exe") && (from("Hypergryph") || from("鹰角")),
            _ => false,
        }
    }

    /// 该文件/目录名是否影响归属边界。
    pub fn affects(name: &str) -> bool {
        Self::client_code(name).is_some()
            || Self::hint(name).is_some()
            || ci_eq(name, "cloudmusic.exe")
            || ci_eq(name, "cloudmusic.dll")
            || ci_eq(name, "NTELauncher.exe")
            || ci_eq(name, "UnityPlayer.dll")
            || ci_eq(name, "SilverPalaceClient.exe")
            || ci_eq(name, "BrownDust II.exe")
            || ci_eq(name, "BrownDust2.exe")
            || ci_eq(name, "Launcher.exe")
            || crate::model::ci::ends_with_ci(name, ".uc")
            || crate::model::ci::ends_with_ci(name, ".uc!")
    }

    /// 可执行文件名 → 游戏标准名。
    pub fn client_code(file: &str) -> Option<&'static str> {
        match file.to_lowercase().as_str() {
            "endfield.exe" => Some(Self::ENDFIELD),
            "arknights.exe" => Some(Self::ARKNIGHTS),
            "zenlesszonezero.exe" => Some(Self::ZENLESS),
            "yuanshen.exe" | "genshinimpact.exe" => Some(Self::GENSHIN),
            "starrail.exe" => Some(Self::STARRAIL),
            _ => None,
        }
    }

    /// 游戏 → 平台产品名。区分大小写精确匹配。
    pub fn platform(game: &str) -> Option<&'static str> {
        match game {
            Self::ENDFIELD | Self::ARKNIGHTS => Some(Self::HYPER),
            Self::ZENLESS | Self::GENSHIN | Self::STARRAIL => Some(Self::MIHOYO),
            _ => None,
        }
    }

    /// 产品 → 默认角色；未登记 → 「应用本体」。
    pub fn role(product: &str) -> &'static str {
        match product {
            Self::HYPER | Self::MIHOYO | Self::BROWN => "游戏启动器",
            Self::NTE
            | Self::SILVER
            | Self::ARKNIGHTS
            | Self::ENDFIELD
            | Self::ZENLESS
            | Self::GENSHIN
            | Self::STARRAIL => "游戏本体",
            Self::MUSIC => "音乐播放器",
            _ => "应用本体",
        }
    }
}

/// 32 位十六进制的内容标识目录名。
fn resource_key(name: &str) -> bool {
    name.chars().count() == 32 && name.chars().all(|c: char| c.is_ascii_hexdigit())
}

/// 网易云音乐缓存文件后缀。
fn music_cache_file(name: &str) -> bool {
    ends_with_ci(name, ".uc")
        || ends_with_ci(name, ".uc!")
        || ends_with_ci(name, ".uc.idx")
        || ends_with_ci(name, ".uc.info")
}

impl LocalClassifier {
    /// 把已登记（非离线）应用按产品标准名
    /// 去重；同一产品出现多个不同应用 → 记为歧义并移出 `products`（之后不再据此认领目录）。
    pub(super) fn index_products(&mut self) {
        let mut products: CiMap<Installed> = CiMap::new();
        let mut ambiguous: CiSet = CiSet::new();
        for a in self.apps.values().filter(|a| !a.offline) {
            let Some(product) = ProductCatalog::registered(Some(a)) else {
                continue;
            };
            if ambiguous.contains(product) {
                continue;
            }
            if products.contains_key(product) {
                ambiguous.insert(product);
                products.remove(product);
            } else {
                products.insert(product, a.clone());
            }
        }
        self.products = products;
        self.ambiguous = ambiguous;
    }

    /// 按产品登记写入目录归属；歧义、父边界冲突时拒绝。
    fn assign_product(
        &self,
        f: &mut FolderFacts,
        parent: &FolderFacts,
        product: &'static str,
        role: &str,
        why: &str,
        protect: bool,
    ) -> bool {
        if self.ambiguous.contains(product) {
            return false;
        }
        let app = self.products.get(product);
        if let Some(prior) = parent.boundary.as_ref()
            && matches!(prior.category.as_str(), Kind::APP | Kind::GAME)
        {
            let matches_app = app.map(|a| prior.owner == a.id).unwrap_or(false);
            let product_owner = format!("product:{product}");
            if !matches_app && prior.owner != product_owner {
                return false;
            }
        }
        let mut kind = if ProductCatalog::is_game(product) {
            Kind::GAME.to_owned()
        } else {
            Kind::APP.to_owned()
        };
        if let Some(a) = app {
            kind = AppPurpose::resolve(a, self.preferences.get(&a.id)).name;
        }
        f.protect = protect;
        let title = app
            .map(|a| a.name.clone())
            .unwrap_or_else(|| product.to_owned());
        let owner = app
            .map(|a| a.id.clone())
            .unwrap_or_else(|| format!("product:{product}"));
        let b = identify(f, &kind, &title, &owner, role, why, None);
        f.boundary = Some(b);
        true
    }

    /// 按登记产品与目录结构识别游戏/音乐产品及其资源/缓存目录。
    /// 目录名只是线索；结构必须吻合（登记项、专用文件/子目录、内容标识子目录等）。
    /// 判定顺序：阻断 → 棕色尘埃2 → 网易云音乐 → 音乐缓存 → 异环 → 鹰角启动器 →
    /// 白银之城 → 异环下的 `NTELauncher` 角色细化；各条规则见私有子模块 `detect_product`。
    pub(super) fn detect_product(
        &self,
        f: &mut FolderFacts,
        parent: &FolderFacts,
        children: &[IndexedChild],
        known: Option<&Ownership>,
    ) -> bool {
        if detect_product::blocked(known, parent) {
            return false;
        }
        let name = f.name().to_owned();
        let hint = ProductCatalog::hint(&name);
        if detect_product::brown(self, f, parent, children, &name, hint) {
            return true;
        }
        if detect_product::music(self, f, parent, children, hint) {
            return true;
        }
        if detect_product::music_cache(self, f, parent, children, &name) {
            return true;
        }
        if detect_product::nte(self, f, parent, children, hint) {
            return true;
        }
        if detect_product::hyper(self, f, parent, children, hint) {
            return true;
        }
        if detect_product::silver(self, f, parent, children, hint) {
            return true;
        }
        detect_product::nte_launcher_role(f, parent, &name)
    }

    /// 网易云音乐缓存目录内文件的细分（缓存/歌曲/待核对）。
    pub(super) fn music_role(
        &self,
        dir: &FolderFacts,
        file: &IndexedChild,
        current: Option<&Ownership>,
    ) -> Option<Ownership> {
        let current = current?;
        if current.role != "音乐缓存（只读）" || !current.reason.starts_with("网易云音乐")
        {
            return None;
        }
        let suffix = paths::extension(&file.name);
        if music_cache_file(&file.name) || ci_eq(suffix, ".idx") || ci_eq(suffix, ".info") {
            return Some(current.clone());
        }
        if MEDIA_EXTS.contains(suffix) || ci_eq(suffix, ".ncm") || ci_eq(suffix, ".ncm2") {
            return Some(Ownership {
                category: Kind::MUSIC.to_owned(),
                title: "网易云音乐 · 歌曲与离线资料".to_owned(),
                role: "歌曲与离线资料".to_owned(),
                owner: format!("songs:{}", current.owner),
                origin: current.origin.clone(),
                reason: "音乐文件与缓存分别展示，不能自动回收。".to_owned(),
                related: current.owner.clone(),
            });
        }
        Some(Ownership {
            category: Kind::PENDING.to_owned(),
            title: "网易云音乐 · 待核对".to_owned(),
            role: "归属不明".to_owned(),
            owner: format!("music-unknown:{}", dir.key),
            origin: dir.path.clone(),
            reason: "缓存目录中存在非标准文件，保留待核对。".to_owned(),
            related: current.owner.clone(),
        })
    }
}

#[cfg(test)]
mod tests;
