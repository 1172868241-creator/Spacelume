//! `detect` 的末段规则：QQ 音乐缓存、DaVinci Resolve 代理/渲染缓存、
//! AppData 生成名应用数据与 `.dra`/EXCHANGE 扩展名兜底。

use crate::classify::kind::Kind;
use crate::classify::markers::{EXCHANGE, MEDIA_EXTS, PROXIES, RENDERS, identify, product};
use crate::classify::ownership::LocalClassifier;
use crate::model::ci::{ci_eq, contains_ci, ends_with_ci};
use crate::model::paths;

use super::detect_context::DetectContext;
use super::looks_like_app_data;

/// 末段阶段入口：前三组规则命中即结束；最后的扩展名兜底只写边界不提前返回。
pub(super) fn detect_appdata_fallback_stage(lc: &LocalClassifier, ctx: &mut DetectContext<'_>) {
    if detect_qqmusic_cache(lc, ctx) {
        return;
    }
    if detect_resolve_cache(lc, ctx) {
        return;
    }
    if detect_generated_app_data(lc, ctx) {
        return;
    }
    detect_exchange_candidate(ctx);
}

/// QQ 音乐登记且为 `QQMusicCache` 缓存结构：标为 `APP`/音乐缓存候选并置保护。
fn detect_qqmusic_cache(lc: &LocalClassifier, ctx: &mut DetectContext<'_>) -> bool {
    if ci_eq(&ctx.name, "QQMusicCache")
        && lc.qq.is_some()
        && (ctx.has("Cache")
            || ctx.has("Lyric")
            || ctx.has("Cover")
            || ctx
                .children
                .iter()
                .any(|x| !x.folder && ci_eq(paths::extension(&x.name), ".cache")))
        && let Some(qq) = lc.qq.as_ref()
    {
        let b = product(
            ctx.f,
            qq,
            "音乐缓存候选",
            "QQ 音乐登记与缓存结构匹配，离线歌曲另行保留。",
        );
        ctx.f.boundary = Some(b);
        ctx.f.protect = true;
        return true;
    }
    false
}

/// DaVinci Resolve 已登记下的代理媒体/渲染缓存目录（父目录或归属边界需匹配 Resolve）。
fn detect_resolve_cache(lc: &LocalClassifier, ctx: &mut DetectContext<'_>) -> bool {
    if let Some(resolve) = lc.resolve.as_ref()
        && (PROXIES.contains(&ctx.name) || RENDERS.contains(&ctx.name))
        && (contains_ci(&ctx.parent_name, "DaVinci")
            || ci_eq(&ctx.parent_name, "Resolve")
            || ctx.upper.map(|u| u.owner == resolve.id).unwrap_or(false))
        && (ctx.any_ext(&MEDIA_EXTS)
            || ctx.has("Audio")
            || ctx.has("Video")
            || ctx.children.iter().any(|x| x.folder))
    {
        ctx.f.protect = true;
        let role = if PROXIES.contains(&ctx.name) {
            "代理媒体"
        } else {
            "渲染缓存"
        };
        let b = product(
            ctx.f,
            resolve,
            role,
            "软件登记及剪辑目录结构吻合，可能包含仅存副本。",
        );
        ctx.f.boundary = Some(b);
        return true;
    }
    false
}

/// AppData 下的生成名应用数据目录：标为 `APP`/应用数据（所有权来自生成名登记）。
fn detect_generated_app_data(lc: &LocalClassifier, ctx: &mut DetectContext<'_>) -> bool {
    if looks_like_app_data(ctx.f, &lc.areas)
        && lc.generated_names.get(&ctx.name).is_some()
        && (ctx.has("User Data")
            || ctx.has("Cache")
            || ctx.has("Code Cache")
            || ctx.has("Preferences")
            || ctx.has("GPUCache")
            || ctx.has("Profiles"))
        && let Some(owner) = lc.generated_names.get(&ctx.name)
    {
        let b = product(
            ctx.f,
            owner,
            "应用数据",
            "软件全名与应用数据位置及目录结构匹配。",
        );
        ctx.f.boundary = Some(b);
        return true;
    }
    false
}

/// 无父级边界且目录扩展名属于 `EXCHANGE` 或 `.dra`：仅凭扩展名标为 `PENDING`/疑似项目，
/// 不提前返回。
fn detect_exchange_candidate(ctx: &mut DetectContext<'_>) {
    if ctx.upper.is_none()
        && (EXCHANGE.contains(paths::extension(&ctx.name)) || ends_with_ci(&ctx.name, ".dra"))
    {
        let b = identify(
            ctx.f,
            Kind::PENDING,
            &ctx.name,
            &format!("candidate:{}", ctx.f.key),
            "疑似项目",
            "仅凭扩展名无法确认工程边界。",
            None,
        );
        ctx.f.boundary = Some(b);
    }
}
