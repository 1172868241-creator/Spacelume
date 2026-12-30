//! 按父目录已登记锚点 `parent_code` 匹配的规则。
//! 规则顺序：高光编辑资料 → Cumora → Filee 旧版 → JetBrains → Direct3D → Python。
//!
//! 返回值约定：`Some(v)` 表示规则条件命中并直接作为识别结果（包括 `app_boundary`
//! 返回 `false` 的情形，此时不再尝试后续规则）；`None` 表示未命中。

use crate::classify::ownership::LocalClassifier;
use crate::classify::util::{is_pycharm_version_dir, version_try_parse};
use crate::model::ci::{ci_eq, contains_ci, ends_with_ci, starts_with_ci};
use crate::model::paths;

use super::context::VerifiedContext;
use super::{app_boundary, system_data};

/// 依次尝试 6 条按 `parent_code` 匹配的规则；命中任一规则即返回 `Some(结果)`，否则 `None`。
pub(super) fn check_parent_anchor_rules(
    lc: &LocalClassifier,
    ctx: &mut VerifiedContext<'_>,
) -> Option<bool> {
    if let Some(result) = verified_highlight(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_cumora(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_filee_old(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_jetbrains(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_direct3d(ctx) {
        return Some(result);
    }
    verified_python(lc, ctx)
}

/// 高光录制工具登记位置（`highlight`）下的编辑资料目录（不要求产品登记，`installed=false`）。
fn verified_highlight(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.parent_code.as_deref() == Some("highlight")
        && ctx.name.chars().count() >= 5
        && ctx.folder("cover")
        && ctx.folder("record")
        && ctx.folder("edit")
        && (ctx.folder("snapshot") || ctx.folder("videoExportTmp"))
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "ACLOS",
            "高光编辑资料",
            "录制工具专用位置、录像、封面、快照与剪辑记录",
            false,
        ));
    }
    None
}

/// Cumora 登记位置（`cumora`）下的版本化应用组件目录。
fn verified_cumora(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.parent_code.as_deref() == Some("cumora")
        && version_try_parse(&ctx.name)
        && ctx.file("Cumora AI聊天群.exe")
        && ctx.file("electron_wer.dll")
        && ctx.folder("resources")
        && ctx.folder("locales")
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "Cumora",
            "本地应用组件",
            "独立版本目录、Cumora 主程序和配套语言与运行库。未据此推定卸载状态",
            false,
        ));
    }
    None
}

/// `Programs` 登记位置（`programs`）下的 Filee 旧版程序线索目录。
fn verified_filee_old(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.parent_code.as_deref() == Some("programs")
        && starts_with_ci(&ctx.name, "Filee.old-")
        && ctx
            .name
            .get("Filee.old-".len()..)
            .is_some_and(version_try_parse)
        && ctx.file("Filee.exe")
        && ctx.file("Filee.Core.dll")
        && ctx.file("Filee.runtimeconfig.json")
        && ctx.folder("engines")
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "Filee",
            "旧版程序线索",
            "Filee 登记和旧版主程序、版本、核心库及引擎。未判断能否清理",
            true,
        ));
    }
    None
}

/// JetBrains 登记位置（`jetbrains`）下的 PyCharm 版本目录与共享 Daemon 服务目录。
fn verified_jetbrains(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.parent_code.as_deref() == Some("jetbrains") {
        if is_pycharm_version_dir(&ctx.name)
            && ctx.folder("LocalHistory")
            && ctx.folder("index")
            && (ctx.folder("python_stubs") || ctx.folder("caches"))
        {
            return Some(app_boundary(
                ctx.f,
                &lc.companion_apps,
                "PyCharm",
                "开发工具索引与本地历史",
                "PyCharm 登记、版本化位置、历史与 Python 索引。保留恢复资料",
                true,
            ));
        }
        if ci_eq(&ctx.name, "Daemon")
            && ctx.folder("bundles")
            && ctx.folder("data")
            && ctx.folder("logs")
            && ctx.folder("cache")
            && lc
                .apps
                .values()
                .any(|x| !x.offline && contains_ci(&x.publisher, "JetBrains"))
        {
            return Some(app_boundary(
                ctx.f,
                &lc.companion_apps,
                "JetBrains",
                "共享开发工具服务",
                "JetBrains 登记与独立后台组件结构，不分摊给单一 IDE",
                false,
            ));
        }
    }
    None
}

/// Direct3D 着色器缓存登记位置（`direct3d`）下的索引与数据配对目录。
fn verified_direct3d(ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.parent_code.as_deref() == Some("direct3d")
        && ctx.name.chars().count() >= 8
        && ctx.children.iter().any(|x| {
            !x.folder
                && ends_with_ci(&x.name, ".idx")
                && ctx.file(&paths::change_extension(&x.name, ".val"))
        })
    {
        return Some(system_data(
            ctx.f,
            "Direct3D",
            "d3d-shaders",
            "着色器缓存（只读）",
            "本机 D3DSCache 专用位置和配对索引。保留",
        ));
    }
    None
}

/// Python 登记位置（`python`）下的标准版本化安装目录。
fn verified_python(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.parent_code.as_deref() == Some("python")
        && starts_with_ci(&ctx.name, "Python")
        && ctx.file("python.exe")
        && ctx.file("pythonw.exe")
        && ctx.folder("Lib")
        && ctx.folder("DLLs")
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "Python",
            "开发运行环境",
            "标准版本化安装位置、解释器和模块树",
            false,
        ));
    }
    None
}
