//! `detect` 的早期阶段：自动化测试样本边界、平台判定与已登记数据源委派。
//! 任一规则命中即返回 true，调用方直接结束 `detect`。

use crate::classify::kind::Kind;
use crate::classify::markers::identify;
use crate::classify::ownership::LocalClassifier;
use crate::classify::util::is_guid_n;
use crate::model::ci::ci_eq;
use crate::model::models::Info;

use super::detect_context::DetectContext;

/// 自建的自动化样本（`internal:qa-fixtures`）：
/// - 位于已识别的 QA 测试样本父目录下时直接拦截（返回 true，不写边界）；
/// - 位于 `qa-samples` 下、以 `空间 测试 ` 开头且后缀为独立运行编号（GUID-N）时，
///   标为测试样本边界（返回 true）；
/// - 否则返回 false。
///
pub(super) fn detect_qa_fixture(ctx: &mut DetectContext<'_>) -> bool {
    if ctx.known.is_none()
        && ctx
            .upper
            .map(|u| u.role == "测试样本" && u.owner == "internal:qa-fixtures")
            .unwrap_or(false)
    {
        return true;
    }
    const RUN_PREFIX: &str = "空间 测试 ";
    if ctx.known.is_none()
        && ci_eq(&ctx.parent_name, "qa-samples")
        && ctx.name.starts_with(RUN_PREFIX)
        && is_guid_n(&ctx.name[RUN_PREFIX.len()..])
    {
        let b = identify(
            ctx.f,
            Kind::PROJECT,
            &format!("{} · 测试数据", Info::TITLE),
            "internal:qa-fixtures",
            "测试样本",
            "专用测试目录与运行编号，内部的模拟游戏、应用不列为真实安装",
            None,
        );
        ctx.f.boundary = Some(b);
        return true;
    }
    false
}

/// 平台判定 → `known` 类别早退 → 专用数据 → 伴随数据 → 产品目录 → 已核实伴随目录；
/// 任一规则命中即返回 true（调用方直接结束 `detect`）。
pub(super) fn detect_platform_stage(lc: &LocalClassifier, ctx: &mut DetectContext<'_>) -> bool {
    if lc.detect_platform(ctx.f, ctx.parent, ctx.children, ctx.known) {
        return true;
    }
    if let Some(k) = ctx.known
        && (k.category == Kind::SHARED || k.category == Kind::GAME || k.reason.starts_with("人工"))
    {
        return true;
    }
    if ctx.known.is_none()
        && ctx.upper.is_none()
        && lc.dedicated_data(ctx.f, ctx.parent, ctx.children)
    {
        return true;
    }
    if lc.companion(ctx.f, ctx.parent, ctx.children, ctx.known) {
        return true;
    }
    if lc.detect_product(ctx.f, ctx.parent, ctx.children, ctx.known) {
        return true;
    }
    if lc.verified_companion(ctx.f, Some(ctx.parent), ctx.children, ctx.known) {
        return true;
    }
    if lc.link_appdata(ctx.f, ctx.parent, ctx.children, ctx.known, ctx.upper) {
        return true;
    }
    false
}
