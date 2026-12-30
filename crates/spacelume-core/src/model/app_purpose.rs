//! 应用/游戏的用途归类（应用 vs 游戏）。
//!
//! 规则：用户标签优先；已安装游戏还可由平台清单或精确产品证据确认。
//! `name` 是分类索引值（"应用"/"游戏"）；展示成固定分类中文名时再经
//! `classify::kind::Kind::category`。`subtitle` 与 `name` 相同。

use serde::{Deserialize, Serialize};

use super::ci::ci_eq;
use super::disk_breakdown::DiskBreakdown;
use super::models::{Installed, Preference};
use crate::classify::product_catalog::ProductCatalog;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppPurpose {
    pub name: String,
    pub subtitle: String,
    pub reason: String,
}

impl AppPurpose {
    pub const GAMES: &'static str = DiskBreakdown::GAMES;
    pub const APPS: &str = DiskBreakdown::APPS;
    /// 用途标签里的其他。
    pub const OTHER: &'static str = "其他";
    pub const DESIGN: &'static str = "创作设计";
    pub const DEV: &'static str = "开发工具";
    pub const OFFICE: &'static str = "办公学习";
    pub const NET: &'static str = "网络通讯";
    pub const MEDIA: &'static str = "影音娱乐";
    pub const TOOLS: &'static str = "系统工具";
    pub const SUPPORT: &'static str = "驱动组件";

    /// 规则：手动标签「应用」强制应用（优先于游戏证据）；否则手动标签「游戏」、已登记游戏产品、
    /// 非空 `steam_id`、`kind` 为「Steam 游戏」/「游戏」、或存在非索引来源的「游戏本体」根 → 游戏。
    pub fn resolve(a: &Installed, pref: Option<&Preference>) -> AppPurpose {
        let tags = pref.map(Preference::tag_list).unwrap_or_default();
        let explicit_app = tags.iter().any(|t| ci_eq(t, Self::APPS));
        let explicit_game = tags.iter().any(|t| ci_eq(t, Self::GAMES));
        let product = ProductCatalog::registered(Some(a));
        let known = product.is_some_and(ProductCatalog::is_game);
        let game = !explicit_app
            && (explicit_game
                || known
                || !a.steam_id.is_empty()
                || matches!(a.kind.as_str(), "Steam 游戏" | "游戏")
                || a.roots
                    .iter()
                    .any(|r| !r.from_index && r.role == "游戏本体"));
        let name = if game { Self::GAMES } else { Self::APPS };
        let reason = if explicit_app || explicit_game {
            "来自手动标签".to_owned()
        } else if known {
            format!("已登记游戏产品 · {}", product.unwrap_or(""))
        } else if game {
            "游戏平台登记".to_owned()
        } else {
            "应用登记".to_owned()
        };
        AppPurpose {
            name: name.to_owned(),
            subtitle: name.to_owned(),
            reason,
        }
    }
}

#[cfg(test)]
mod tests;
