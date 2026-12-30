//! WeGame 与游戏父级规则：WeGame 游戏标识 → 库根自身 →
//! 库父目录下的平台组件/待识别游戏/存档 → 父级为 GAME 时的角色细化。

use crate::classify::kind::Kind;
use crate::classify::markers::{PATCHES, PUBLIC_LIB, SAVES, identify};
use crate::classify::ownership::LocalClassifier;
use crate::model::ci::ci_eq;

use super::detect_context::DetectContext;

/// WeGame 阶段入口：四组规则依次尝试，任一命中即返回 true（调用方结束 `detect`）。
pub(super) fn detect_wegame_stage(lc: &LocalClassifier, ctx: &mut DetectContext<'_>) -> bool {
    if detect_wegame_game(lc, ctx) {
        return true;
    }
    if detect_wegame_library_self(lc, ctx) {
        return true;
    }
    if detect_wegame_library_parent(lc, ctx) {
        return true;
    }
    detect_under_game_parent(ctx)
}

/// WeGame 游戏标识（`games` 表命中）判定：从安装目录名推导标题（去掉 `(标识)` 后缀），
/// 空名或纯数字回退为 `WeGame 游戏 <标识>`；置保护并标为 `GAME`。
fn detect_wegame_game(lc: &LocalClassifier, ctx: &mut DetectContext<'_>) -> bool {
    if let Some(game) = lc.games.get(&ctx.f.id) {
        let suffix = format!("({game})");
        let mut title = ctx.name.clone();
        if ctx.name.ends_with(&suffix) {
            title = ctx.name[..ctx.name.len() - suffix.len()]
                .trim_end()
                .to_owned();
        }
        if title.is_empty() || title.trim().parse::<u64>().is_ok() {
            title = format!("WeGame 游戏 {game}");
        }
        ctx.f.protect = true;
        let b = identify(
            ctx.f,
            Kind::GAME,
            &title,
            &format!("wegame:{game}"),
            "游戏本体",
            &format!("WeGame · 游戏标识 {game} 与启动器或已登记平台匹配，名称取自安装目录"),
            lc.wegame.as_ref(),
        );
        ctx.f.boundary = Some(b);
        return true;
    }
    false
}

/// 当前目录本身位于 WeGame 游戏库（`libraries` 含 `f.id`）：待核实平台目录，置保护。
fn detect_wegame_library_self(lc: &LocalClassifier, ctx: &mut DetectContext<'_>) -> bool {
    if lc.libraries.contains(&ctx.f.id) {
        ctx.f.protect = true;
        let b = identify(
            ctx.f,
            Kind::PENDING,
            "WeGame · 库内待核实",
            &format!("wegame-lib:{}", ctx.f.key),
            "平台目录",
            "已找到独立游戏，其他内容按目录另行核对。",
            lc.wegame.as_ref(),
        );
        ctx.f.boundary = Some(b);
        return true;
    }
    false
}

/// 父目录位于 WeGame 游戏库（`libraries` 含 `parent.id`）：
/// 公共运行库/补丁与下载组件 → 带启动器结构的待识别游戏 → 存档待确认；
/// 只要父目录在库内就返回 true。
fn detect_wegame_library_parent(lc: &LocalClassifier, ctx: &mut DetectContext<'_>) -> bool {
    if lc.libraries.contains(&ctx.parent.id) {
        if PUBLIC_LIB.contains(&ctx.name) || PATCHES.contains(&ctx.name) {
            let role = if PUBLIC_LIB.contains(&ctx.name) {
                "公共运行库"
            } else {
                "补丁与下载"
            };
            let title = lc
                .wegame
                .as_ref()
                .map(|w| w.name.clone())
                .unwrap_or_else(|| "WeGame 平台".to_owned());
            let owner = lc
                .wegame
                .as_ref()
                .map(|w| w.id.clone())
                .unwrap_or_else(|| "platform:wegame".to_owned());
            let b = identify(
                ctx.f,
                Kind::APP,
                &title,
                &owner,
                role,
                "已确认游戏库内的平台组件，不能推断可清理。",
                lc.wegame.as_ref(),
            );
            ctx.f.boundary = Some(b);
        } else if ctx.has("WeGameLauncher")
            && (ctx.has("rail_files") || ctx.has("Content"))
            && ctx.children.len() >= 2
        {
            ctx.f.protect = true;
            let b = identify(
                ctx.f,
                Kind::GAME,
                "WeGame · 待识别游戏",
                &format!("wegame-candidate:{}", ctx.f.key),
                "待识别游戏",
                "已知游戏库和启动器结构，缺少可信的游戏编号。",
                lc.wegame.as_ref(),
            );
            ctx.f.boundary = Some(b);
        } else if SAVES.contains(&ctx.name) {
            let b = identify(
                ctx.f,
                Kind::PENDING,
                "WeGame · 存档待确认",
                &format!("saves:{}", ctx.f.key),
                "游戏存档",
                "仅确认库位置，具体作品未确认。",
                lc.wegame.as_ref(),
            );
            ctx.f.boundary = Some(b);
        }
        return true;
    }
    false
}

/// 父级为 `GAME` 且当前目录未定（`known` 为空）时的角色细化：
/// 游戏存档 → 补丁与下载 → 公共运行库 → 着色器缓存 → 启动器；
/// 无论是否命中角色，只要该条件成立就返回 true。
fn detect_under_game_parent(ctx: &mut DetectContext<'_>) -> bool {
    if ctx.upper.map(|u| u.category == Kind::GAME).unwrap_or(false) && ctx.known.is_none() {
        let role = if SAVES.contains(&ctx.name) {
            Some("游戏存档")
        } else if PATCHES.contains(&ctx.name) {
            Some("补丁与下载")
        } else if PUBLIC_LIB.contains(&ctx.name) {
            Some("公共运行库")
        } else if ci_eq(&ctx.name, "shadercache") {
            Some("着色器缓存")
        } else if ci_eq(&ctx.name, "WeGameLauncher") {
            Some("启动器")
        } else {
            None
        };
        if let (Some(role), Some(u)) = (role, ctx.upper) {
            let b = u.as_role(role, None, None);
            ctx.f.boundary = Some(b);
        }
        return true;
    }
    false
}
