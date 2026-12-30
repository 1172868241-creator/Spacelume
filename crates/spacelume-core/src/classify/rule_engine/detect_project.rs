//! 已知归属/SYSTEM 早退、工程父级细化、公共素材库、
//! Resolve 工程数据库、工程结构推断与 APP 父级角色规则。

use crate::classify::kind::Kind;
use crate::classify::markers::{
    BACKUPS, CACHE_NAMES, DELIVERIES, DEPENDENCIES, DERIVED, MEDIA_BINS, MEDIA_EXTS, PROXIES,
    RENDERS, identify, in_path, project_type,
};
use crate::classify::ownership::LocalClassifier;
use crate::model::ci::ci_eq;
use crate::model::paths;

use super::detect_context::DetectContext;
use super::{is_public_assets, rel_after_root};

/// 工程/媒体/应用父级阶段入口：依次尝试，任一规则命中即返回 true（调用方结束 `detect`）。
pub(super) fn detect_project_media_stage(
    lc: &LocalClassifier,
    ctx: &mut DetectContext<'_>,
) -> bool {
    if detect_known_or_system_shortcut(ctx) {
        return true;
    }
    if detect_under_project_parent(ctx) {
        return true;
    }
    if detect_public_assets(ctx) {
        return true;
    }
    if ctx.upper.map(|u| u.role == "公共素材库").unwrap_or(false) {
        return true;
    }
    if detect_resolve_project_db(lc, ctx) {
        return true;
    }
    if ctx.upper.map(|u| u.role == "工程数据库").unwrap_or(false) {
        return true;
    }
    if detect_inferred_project(lc, ctx) {
        return true;
    }
    if detect_under_project_parent_role(ctx) {
        return true;
    }
    detect_under_app_parent(ctx)
}

/// 已有 `known`，或父级为 `SYSTEM`/`SHARED` 时提前结束后续规则。
fn detect_known_or_system_shortcut(ctx: &DetectContext<'_>) -> bool {
    ctx.known.is_some()
        || ctx
            .upper
            .map(|u| u.category == Kind::SYSTEM || u.category == Kind::SHARED)
            .unwrap_or(false)
}

/// 父级为 `PROJECT` 时的依赖/派生目录角色（项目依赖/版本历史/构建产物）与后续早退。
///
/// 返回 true 表示结束 `detect`；若落入 PROJECT 父级但未命中前三项，返回 false 继续后续规则。
fn detect_under_project_parent(ctx: &mut DetectContext<'_>) -> bool {
    if ctx
        .upper
        .map(|u| u.category == Kind::PROJECT)
        .unwrap_or(false)
    {
        if DEPENDENCIES.contains(&ctx.name) {
            if let Some(u) = ctx.upper {
                let b = u.as_role("项目依赖", None, None);
                ctx.f.boundary = Some(b);
            }
            return true;
        }
        if DERIVED.contains(&ctx.name) {
            if let Some(u) = ctx.upper {
                let role = if ci_eq(&ctx.name, ".git") {
                    "版本历史"
                } else {
                    "构建产物"
                };
                let b = u.as_role(role, None, None);
                ctx.f.boundary = Some(b);
            }
            return true;
        }
        if let Some(u) = ctx.upper
            && matches!(u.role.as_str(), "项目依赖" | "构建产物" | "版本历史")
        {
            return true;
        }
    }
    false
}

/// 公共素材库目录（`公共素材`/`Shared Media` 等）且含媒体文件或媒体程序子目录：
/// 标为 `MEDIA`/公共素材库，引用关系不重复计量。
fn detect_public_assets(ctx: &mut DetectContext<'_>) -> bool {
    if is_public_assets(&ctx.name)
        && (ctx.any_ext(&MEDIA_EXTS)
            || ctx
                .children
                .iter()
                .any(|x| x.folder && MEDIA_BINS.contains(&x.name)))
    {
        // 公共素材库混合多种媒体格式：目录边界先用「照片」占位，逐文件由 file_role 按扩展名细分为照片/视频/音乐。
        let b = identify(
            ctx.f,
            Kind::PHOTO,
            &ctx.name,
            &format!("library:{}", ctx.f.key),
            "公共素材库",
            "公共素材目录及媒体结构。引用关系不重复计量。",
            None,
        );
        ctx.f.boundary = Some(b);
        return true;
    }
    false
}

/// 非工程父级下的 Resolve 工程数据库目录（`Resolve Disk Database` 等 + 库结构证据）：
/// 置保护并标为 `PROJECT`/工程数据库。
fn detect_resolve_project_db(lc: &LocalClassifier, ctx: &mut DetectContext<'_>) -> bool {
    let project = ctx
        .upper
        .map(|u| u.category == Kind::PROJECT)
        .unwrap_or(false);
    if !project
        && (ci_eq(&ctx.name, "Resolve Disk Database")
            || ci_eq(&ctx.name, "Resolve Projects")
            || ci_eq(&ctx.name, "Project Library"))
        && (ctx.has("Users")
            || ctx.has("Projects")
            || ctx.has("project.db")
            || ctx.has("Resolve Projects"))
    {
        ctx.f.protect = true;
        let b = identify(
            ctx.f,
            Kind::PROJECT,
            &ctx.name,
            &format!("project:{}", ctx.f.key),
            "工程数据库",
            "剪辑工程库结构 · 受保护",
            lc.resolve.as_ref(),
        );
        ctx.f.boundary = Some(b);
        return true;
    }
    false
}

/// 工程结构推断（`project_type(f, children)` 非空）：排除 APP 父级、依赖/派生目录名与路径；
/// 依据 `.git` 或工程文件结构标为 `PROJECT`，剪辑工程带相对路径场景可关联 Resolve。
fn detect_inferred_project(lc: &LocalClassifier, ctx: &mut DetectContext<'_>) -> bool {
    let project = ctx
        .upper
        .map(|u| u.category == Kind::PROJECT)
        .unwrap_or(false);
    let rel = rel_after_root(&ctx.f.path, &lc.root);
    if ctx.upper.is_none_or(|u| u.category != Kind::APP)
        && (!project || ctx.has(".git"))
        && !DERIVED.contains(&ctx.name)
        && !in_path(rel, &DEPENDENCIES)
        && !in_path(rel, &DERIVED)
    {
        let type_ = project_type(ctx.f, ctx.children);
        if !type_.is_empty() {
            let evidence = format!(
                "{type_} · {}",
                if ctx.has(".git") {
                    "独立仓库边界"
                } else {
                    "工程文件与配套目录结构"
                }
            );
            let related = if type_.starts_with("剪辑")
                && (ctx.has("CacheClip")
                    || ctx
                        .children
                        .iter()
                        .any(|x| ci_eq(paths::extension(&x.name), ".drp")))
            {
                lc.resolve.as_ref()
            } else {
                None
            };
            let b = identify(
                ctx.f,
                Kind::PROJECT,
                &ctx.name,
                &format!("project:{}", ctx.f.key),
                type_,
                &evidence,
                related,
            );
            ctx.f.boundary = Some(b);
            return true;
        }
    }
    false
}

/// 父级为 `PROJECT` 时的项目角色细化：
/// 代理媒体 → 渲染缓存 → 原始素材 → 导出成品 → 工程备份；只要父级为 PROJECT 就结束 `detect`。
fn detect_under_project_parent_role(ctx: &mut DetectContext<'_>) -> bool {
    if ctx
        .upper
        .map(|u| u.category == Kind::PROJECT)
        .unwrap_or(false)
    {
        let role = if PROXIES.contains(&ctx.name) {
            Some("代理媒体")
        } else if RENDERS.contains(&ctx.name) {
            Some("渲染缓存")
        } else if MEDIA_BINS.contains(&ctx.name) {
            Some("原始素材")
        } else if DELIVERIES.contains(&ctx.name) {
            Some("导出成品")
        } else if BACKUPS.contains(&ctx.name) {
            Some("工程备份")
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

/// 父级为 `APP` 时的应用缓存（只读）与用户资料角色；
/// 只要父级为 APP 就结束 `detect`（即使两个 if 都未命中）。
fn detect_under_app_parent(ctx: &mut DetectContext<'_>) -> bool {
    if ctx.upper.map(|u| u.category == Kind::APP).unwrap_or(false) {
        if CACHE_NAMES.contains(&ctx.name)
            && let Some(u) = ctx.upper
        {
            let b = u.as_role("应用缓存（只读）", None, None);
            ctx.f.boundary = Some(b);
        }
        if (ci_eq(&ctx.name, "User Data") || ci_eq(&ctx.name, "Profiles"))
            && let Some(u) = ctx.upper
        {
            let b = u.as_role("用户资料", None, None);
            ctx.f.boundary = Some(b);
        }
        return true;
    }
    false
}
