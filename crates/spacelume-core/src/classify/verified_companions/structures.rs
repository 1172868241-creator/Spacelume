//! 结构匹配规则（不依赖当前/父目录锚点，或依赖更深层证据）：JDK → OpenGL 着色器缓存 →
//! Puppeteer 浏览器 → 独立 Unity 应用。规则顺序固定。
//!
//! 返回值约定：`Some(v)` 表示规则条件命中并直接作为识别结果（包括 `app_boundary`
//! 或证据校验返回 `false` 的情形，此时不再尝试后续规则）；`None` 表示未命中、继续下一条。

use crate::classify::kind::Kind;
use crate::classify::markers::{SOLUTIONS, identify};
use crate::classify::ownership::{IndexedChild, LocalClassifier};
use crate::classify::product_artwork;
use crate::classify::product_catalog::ProductCatalog;
use crate::classify::util::{is_chrome_win_dir, is_puppeteer_platform_dir, version_has_revision};
use crate::model::ci::{ci_eq, ends_with_ci, starts_with_ci};
use crate::model::models::Info;
use crate::model::paths;

use super::app_boundary;
use super::context::VerifiedContext;

/// 依次尝试 4 条结构匹配规则；命中任一规则即返回 `Some(结果)`，全部未命中返回 `None`。
pub(super) fn check_structure_rules(
    lc: &LocalClassifier,
    ctx: &mut VerifiedContext<'_>,
) -> Option<bool> {
    if let Some(result) = verified_jdk(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_opengl_cache(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_puppeteer(lc, ctx) {
        return Some(result);
    }
    verified_unity_app(lc, ctx)
}

/// JDK 运行与编译环境目录。
///
/// 只按 `jdk-` 前缀与目录结构匹配，不校验父目录锚点或 `parent_code`。
fn verified_jdk(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if starts_with_ci(&ctx.name, "jdk-")
        && ctx.file("release")
        && ctx.folder("jmods")
        && ctx.folder("bin")
        && ctx.folder("lib")
        && ctx.folder("include")
        && lc.evidence_below(ctx.f.id, &["bin", "java.exe"])
        && lc.evidence_below(ctx.f.id, &["bin", "javac.exe"])
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "Java 开发工具包",
            "JDK 运行与编译环境",
            "版本目录、模块库、发布标记、Java 启动器和编译器",
            false,
        ));
    }
    None
}

/// 已知 OpenGL 缓存根（`opengl`）下 32 位 hex 父目录中的 16 位 hex 子目录（`.toc`/`.bin` 配对）。
fn verified_opengl_cache(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.name.chars().count() == 16
        && ctx.parent_name.chars().count() == 32
        && ctx.name.chars().all(paths::is_hex_digit)
        && ctx.parent_name.chars().all(paths::is_hex_digit)
    {
        let grand = paths::directory_name(&ctx.parent.path).unwrap_or("");
        if lc
            .verified_paths
            .get(grand)
            .map(|code| code == "opengl")
            .unwrap_or(false)
            && ctx.children.iter().any(|x| {
                !x.folder
                    && ci_eq(paths::extension(&x.name), ".toc")
                    && ctx.file(&paths::change_extension(&x.name, ".bin"))
            })
        {
            return Some(app_boundary(
                ctx.f,
                &lc.companion_apps,
                "NVIDIA 图形驱动程序",
                "着色器缓存（只读）",
                "显卡驱动登记与已知 OpenGL 缓存的索引和数据配对",
                true,
            ));
        }
    }
    None
}

/// Puppeteer 专用缓存根（`puppeteer`）下的浏览器运行环境目录。
fn verified_puppeteer(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.file("chrome-headless-shell.exe") || ctx.file("chrome.exe") {
        let product = paths::directory_name(&ctx.parent.path).map(str::to_owned);
        let home = product.as_deref().and_then(paths::directory_name);
        if let (Some(product_dir), Some(home_dir)) = (product.as_deref(), home)
            && lc
                .verified_paths
                .get(home_dir)
                .map(|code| code == "puppeteer")
                .unwrap_or(false)
        {
            let platform_ok = is_puppeteer_platform_dir(&ctx.parent_name)
                || (version_has_revision(&ctx.parent_name) && is_chrome_win_dir(&ctx.name));
            let family_ok = (ci_eq(paths::file_name(product_dir), "chrome-headless-shell")
                && ctx.file("chrome-headless-shell.exe"))
                || (ci_eq(paths::file_name(product_dir), "chrome") && ctx.file("chrome.exe"));
            if platform_ok && family_ok && ctx.file("icudtl.dat") && ctx.folder("locales") {
                return Some(app_boundary(
                    ctx.f,
                    &lc.companion_apps,
                    "Puppeteer",
                    "自动化浏览器运行环境",
                    "Puppeteer 专用位置、平台版本、浏览器程序和语言资源",
                    false,
                ));
            }
        }
    }
    None
}

/// 独立 Unity 应用：非产品目录、含 `UnityPlayer.dll`、单个 `.exe` 且有同名 `_Data`
/// 及 `boot.config`/`globalgamemanagers` 证据。
///
/// 内层任一证据缺失时返回 `Some(false)` 结束整个 `verified_companion`，
/// 调用方不会再尝试任何后续规则。
fn verified_unity_app(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ProductCatalog::hint(&ctx.name).is_none()
        && ctx.file("UnityPlayer.dll")
        && (ctx.folder("MonoBleedingEdge") || ctx.file("GameAssembly.dll"))
        && !ctx.folder(".git")
        && !ctx.folder("ProjectSettings")
        && !ctx.folder("Assets")
        && !ctx
            .children
            .iter()
            .any(|x| !x.folder && SOLUTIONS.contains(paths::extension(&x.name)))
    {
        let mut executables: Vec<&IndexedChild> = Vec::new();
        for x in ctx.children {
            if !x.folder && ends_with_ci(&x.name, ".exe") && !product_artwork::ignore(&x.name) {
                let assets = format!("{}_Data", paths::file_name_without_extension(&x.name));
                if ctx.folder(&assets) {
                    executables.push(x);
                    if executables.len() >= 2 {
                        break;
                    }
                }
            }
        }
        if executables.len() == 1 {
            let product_name = paths::file_name_without_extension(&executables[0].name).to_owned();
            let assets = format!("{product_name}_Data");
            if !lc.evidence_below(ctx.f.id, &[assets.as_str(), "boot.config"])
                || !lc.evidence_below(ctx.f.id, &[assets.as_str(), "globalgamemanagers"])
            {
                return Some(false);
            }
            let b = identify(
                ctx.f,
                Kind::APP,
                &Info::clean(&product_name, 90),
                &format!("unity:{}", ctx.f.key),
                "独立 Unity 应用",
                "核实依据 · 独立主程序、同名资源树、运行库、引擎配置与发布结构。未推断作品类型",
                None,
            );
            ctx.f.boundary = Some(b);
            ctx.f.protect = true;
            return Some(true);
        }
    }
    None
}
