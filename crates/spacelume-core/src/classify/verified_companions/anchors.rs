//! 按已登记位置锚点 `code` 匹配的伴随目录规则。
//! 规则顺序：微信 → QQEX → QQ → Figma → Defender → Antigravity →
//! NVIDIA 安装器 → 资源管理器 → DaVinci Resolve → Endfield → 微信输入法 → 微信输入法维护组件。
//!
//! 返回值约定：`Some(v)` 表示规则条件命中并直接作为识别结果（包括 `app_boundary`
//! 因未登记/离线/仅手动而返回 `false` 的情形，此时不再尝试后续规则）；`None` 表示未命中。

use crate::classify::kind::Kind;
use crate::classify::markers::identify;
use crate::classify::ownership::LocalClassifier;
use crate::classify::product_catalog::ProductCatalog;
use crate::classify::util::{
    is_iconcache_db, is_nvidia_driver_dir, is_thumbcache_db, version_try_parse,
};
use crate::model::ci::starts_with_ci;

use super::context::VerifiedContext;
use super::{app_boundary, system_data};

/// 依次尝试 12 条按 `code` 匹配的规则；命中任一规则即返回 `Some(结果)`，否则 `None`。
pub(super) fn check_anchor_rules(
    lc: &LocalClassifier,
    ctx: &mut VerifiedContext<'_>,
) -> Option<bool> {
    if let Some(result) = verified_wechat(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_qqex(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_qq(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_figma(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_defender(ctx) {
        return Some(result);
    }
    if let Some(result) = verified_antigravity(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_nvidia_installer(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_explorer(ctx) {
        return Some(result);
    }
    if let Some(result) = verified_resolve_support(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_endfield(lc, ctx) {
        return Some(result);
    }
    if let Some(result) = verified_wetype(lc, ctx) {
        return Some(result);
    }
    verified_wetype_maintenance(lc, ctx)
}

/// 微信登记位置（`wechat`）下的组件与账户资料目录。
fn verified_wechat(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.code.as_deref() == Some("wechat")
        && ctx.folder("XPlugin")
        && ctx.folder("xplayer")
        && ctx.folder("ilink")
        && (ctx.folder("config") || ctx.folder("All Users"))
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "微信",
            "微信组件与账户资料",
            "微信登记、腾讯漫游位置、XPlugin 与播放器。登录和消息资料保留",
            true,
        ));
    }
    None
}

/// QQEX 登记位置（`qqex`）下的账户组件目录。
fn verified_qqex(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.code.as_deref() == Some("qqex")
        && ctx.folder("users")
        && ctx.folder("Features")
        && ctx.folder("Network")
        && (ctx.folder("IndexedDB") || ctx.folder("Session Storage"))
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "QQ",
            "QQEX 账户组件",
            "QQ 登记与专用用户、功能和站点存储结构。会话只读",
            true,
        ));
    }
    None
}

/// QQ 登记位置（`qq`）下的配置与会话目录。
fn verified_qq(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.code.as_deref() == Some("qq")
        && ctx.folder("qqex")
        && ctx.folder("auth")
        && ctx.folder("Partitions")
        && (ctx.folder("dynamic_module") || ctx.folder("security"))
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "QQ",
            "QQ 配置与会话",
            "QQ 登记、登录模块、数据分区和 QQEX 配套目录",
            true,
        ));
    }
    None
}

/// Figma 登记位置（`figma`）下的版本与安装组件。
fn verified_figma(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.code.as_deref() == Some("figma")
        && ctx.file("Figma.exe")
        && ctx.file("Update.exe")
        && ctx.folder("packages")
        && ctx.children.iter().any(|x| {
            x.folder
                && starts_with_ci(&x.name, "app-")
                && x.name.get(4..).is_some_and(version_try_parse)
        })
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "Figma",
            "版本与安装组件",
            "Figma 登记、账户安装位置、主程序及版本化安装包",
            true,
        ));
    }
    None
}

/// Microsoft Defender 登记位置（`defender`）下的系统安全组件。
fn verified_defender(ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.code.as_deref() == Some("defender")
        && ctx.folder("Definition Updates")
        && ctx.folder("Platform")
        && (ctx.folder("Quarantine")
            || ctx.folder("Scans")
            || (ctx.folder("Payloads") && ctx.folder("Snapshots")))
    {
        return Some(system_data(
            ctx.f,
            "Microsoft Defender",
            "defender",
            "系统安全组件",
            "系统安全位置、定义更新、平台和配套维护目录。由 Windows 维护",
        ));
    }
    None
}

/// Antigravity 登记位置（`antigravity`）下的更新与回滚组件（需要子级证据文件）。
fn verified_antigravity(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.code.as_deref() == Some("antigravity")
        && ctx.file("installer.exe")
        && ctx.folder("pending")
        && lc.evidence_below(ctx.f.id, &["pending", "update-info.json"])
        && (lc.evidence_below(ctx.f.id, &["pending", "Antigravity-x64.exe"])
            || lc.evidence_below(ctx.f.id, &["pending", "Antigravity-arm64.exe"]))
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "Antigravity",
            "更新与回滚组件",
            "产品登记、安装器和专用更新包并存，未判断更新任务结束",
            true,
        ));
    }
    None
}

/// NVIDIA 驱动安装器登记位置（`nvidia`）下的驱动安装维护目录。
fn verified_nvidia_installer(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.code.as_deref() == Some("nvidia")
        && ctx.folder("InstallerCore")
        && ctx
            .children
            .iter()
            .any(|x| x.folder && is_nvidia_driver_dir(&x.name))
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "NVIDIA 图形驱动程序",
            "驱动安装维护",
            "已登记显卡驱动、安装核心及设备安装组件。仅计量",
            true,
        ));
    }
    None
}

/// Windows 资源管理器登记位置（`explorer`）下的图标与缩略图索引。
fn verified_explorer(ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.code.as_deref() == Some("explorer")
        && ctx
            .children
            .iter()
            .any(|x| !x.folder && is_iconcache_db(&x.name))
        && ctx
            .children
            .iter()
            .any(|x| !x.folder && is_thumbcache_db(&x.name))
    {
        return Some(system_data(
            ctx.f,
            "文件资源管理器",
            "explorer",
            "图标与缩略图索引",
            "当前用户 Windows 目录下的两组资源管理器数据库",
        ));
    }
    None
}

/// DaVinci Resolve 登记位置（`resolve`）下的剪辑软件支持组件。
fn verified_resolve_support(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.code.as_deref() == Some("resolve")
        && ctx.folder("Support")
        && ctx.folder("Fusion")
        && ctx.folder("Preferences")
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "DaVinci Resolve",
            "剪辑软件支持组件",
            "对应产品登记、Fusion、偏好与支持目录。保留剪辑工程与素材",
            true,
        ));
    }
    None
}

/// Endfield 登记位置（`endfield`）下的客户端与账户资料（产品/平台已验证，非歧义）。
fn verified_endfield(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.code.as_deref() == Some("endfield")
        && ctx.folder("ClientData")
        && ctx.folder("sdkdata")
        && ctx.folder("sdklogs")
        && !lc.ambiguous.contains(ProductCatalog::ENDFIELD)
        && (lc.products.contains_key(ProductCatalog::ENDFIELD)
            || lc.products.contains_key(ProductCatalog::HYPER)
            || lc.verified_games.contains(ProductCatalog::ENDFIELD))
    {
        let mut b = identify(
            ctx.f,
            Kind::GAME,
            ProductCatalog::ENDFIELD,
            &lc.canonical_owner(ProductCatalog::ENDFIELD),
            "客户端与账户资料",
            "核实依据 · 对应平台或客户端、LocalLow 的专用产品位置和三组客户端数据。保留存档",
            None,
        );
        b.related = lc.canonical_owner(ProductCatalog::HYPER);
        ctx.f.boundary = Some(b);
        ctx.f.protect = true;
        return Some(true);
    }
    None
}

/// 微信输入法 LocalLow 登记位置（`wetype`）下的词典与本机资料。
fn verified_wetype(lc: &LocalClassifier, ctx: &mut VerifiedContext<'_>) -> Option<bool> {
    if ctx.code.as_deref() == Some("wetype")
        && ctx.folder("Dict")
        && ctx.folder("ImeDir")
        && ctx.folder("MMKV")
        && ctx.folder("Business_Server")
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "微信输入法",
            "输入法词典与本机资料",
            "独立输入法登记、词典、输入法模块和本地存储",
            true,
        ));
    }
    None
}

/// 微信输入法 ProgramData 登记位置（`wetype-maintenance`）下的维护组件。
fn verified_wetype_maintenance(
    lc: &LocalClassifier,
    ctx: &mut VerifiedContext<'_>,
) -> Option<bool> {
    if ctx.code.as_deref() == Some("wetype-maintenance")
        && ctx.folder("patch")
        && ctx.folder("patch_reports")
        && (ctx.folder("patch_exec")
            || (ctx.file("server_config.ini") && ctx.file("system_core_deploy.log")))
    {
        return Some(app_boundary(
            ctx.f,
            &lc.companion_apps,
            "微信输入法",
            "输入法维护组件",
            "输入法服务登记和专用补丁、执行与报告目录",
            true,
        ));
    }
    None
}
