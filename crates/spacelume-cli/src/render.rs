//! CLI 输出渲染：人类可读中文文本 + 字节 / 百分比 / 时间格式化。
//!
//! 字节格式化口径对齐 `frontend/src/lib/format.ts` 的 `formatBytes`（`splitBytes`）：
//! 0 → `0 B`；TiB 保留 2 位小数；GiB/MiB 保留 2 位并去掉尾零；KiB 保留 1 位并去掉尾零。
//! `--json` 输出不走本模块，直接序列化 `spacelume-core` 的 DTO（数值单位一律 bytes）。

use spacelume_core::history::{HistoryChange, HistoryReport};
use spacelume_core::ipc::{ScanDoneEvent, ScanProgressEvent, ScanState};
use spacelume_core::query::{
    AppDetail, AppSummary, CacheFolder, CategoryShare, CleanCandidate, DiskDetail, DiskInfo,
    FilePage, Overview,
};

const KIB: u64 = 1024;
const MIB: u64 = KIB * 1024;
const GIB: u64 = MIB * 1024;
const TIB: u64 = GIB * 1024;

/// 去掉小数尾零与孤立的小数点（只对带小数点的文本生效，`100` 这类整数不受影响）。
fn trim_zeros(text: &str) -> String {
    if !text.contains('.') {
        return text.to_owned();
    }
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// 字节数 → 人类可读大小（GiB / TiB 等）。
pub(crate) fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_owned();
    }
    if bytes >= TIB {
        return format!("{:.2} TiB", bytes as f64 / TIB as f64);
    }
    if bytes >= GIB {
        let text = trim_zeros(&format!("{:.2}", bytes as f64 / GIB as f64));
        return format!("{text} GiB");
    }
    if bytes >= MIB {
        let text = trim_zeros(&format!("{:.2}", bytes as f64 / MIB as f64));
        return format!("{text} MiB");
    }
    if bytes >= KIB {
        let text = trim_zeros(&format!("{:.1}", bytes as f64 / KIB as f64));
        return format!("{text} KiB");
    }
    format!("{bytes} B")
}

/// 百分比 → 1 位小数文本（非有限数按 `0.0%` 处理）。
pub(crate) fn format_percent(pct: f64) -> String {
    if !pct.is_finite() {
        return "0.0%".to_owned();
    }
    format!("{pct:.1}%")
}

/// 公历日期（Howard Hinnant `civil_from_days` 算法），`days` 为自 1970-01-01 起的天数。
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Unix 秒 → `YYYY-MM-DD HH:MM:SS UTC`（负值与 0 按 1970-01-01 处理）。
pub(crate) fn format_unix_seconds(secs: i64) -> String {
    let secs = secs.max(0);
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let (hour, minute, second) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

/// 扫描耗时（毫秒）→ `N 毫秒` 或 `X.XX 秒`。
pub(crate) fn format_elapsed_ms(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} 毫秒")
    } else {
        format!("{:.2} 秒", ms as f64 / 1000.0)
    }
}

fn render_category_lines(out: &mut String, categories: &[CategoryShare]) {
    if categories.is_empty() {
        out.push_str("  （无）\n");
        return;
    }
    for category in categories {
        out.push_str(&format!(
            "  {}：{}（{}）\n",
            category.name,
            format_bytes(category.bytes),
            format_percent(category.pct)
        ));
    }
}

/// 总览 → 中文文本。
pub(crate) fn render_overview(overview: &Overview) -> String {
    let mut out = String::new();
    out.push_str("Spacelume 空间总览\n");
    out.push_str(&format!(
        "扫描时间：{}\n",
        overview.scanned_at.as_deref().unwrap_or("未知")
    ));
    out.push_str(&format!("在线磁盘：{} 块\n", overview.drives_online));
    out.push_str(&format!(
        "总容量：{}（{} 字节）\n",
        format_bytes(overview.total_bytes),
        overview.total_bytes
    ));
    out.push_str(&format!(
        "已用：{}（{} 字节）\n",
        format_bytes(overview.used_bytes),
        overview.used_bytes
    ));
    out.push_str(&format!(
        "剩余：{}（{} 字节）\n",
        format_bytes(overview.free_bytes),
        overview.free_bytes
    ));
    out.push_str(&format!(
        "应用与游戏：{} 个（{} 个位置）\n",
        overview.apps_count, overview.locations_count
    ));
    out.push_str("分类占用：\n");
    render_category_lines(&mut out, &overview.categories);
    out.trim_end().to_owned()
}

fn state_label(state: &str) -> &str {
    match state {
        "online" => "在线",
        "offline" => "离线",
        other => other,
    }
}

fn disk_line(disk: &DiskInfo) -> String {
    format!(
        "{} {} [{}] {}：已用 {} / 总计 {}，剩余 {}（{}）",
        disk.drive,
        disk.name,
        disk.fs,
        state_label(&disk.state),
        format_bytes(disk.used_bytes),
        format_bytes(disk.total_bytes),
        format_bytes(disk.free_bytes),
        format_percent(disk.pct)
    )
}

/// 磁盘列表 → 中文文本。
pub(crate) fn render_disks(disks: &[DiskInfo]) -> String {
    if disks.is_empty() {
        return "未找到磁盘记录。".to_owned();
    }
    let mut out = format!("磁盘（共 {} 块）：\n", disks.len());
    for disk in disks {
        out.push_str(&format!("  {}\n", disk_line(disk)));
    }
    out.trim_end().to_owned()
}

/// 单盘详情 → 中文文本。
pub(crate) fn render_disk(detail: &DiskDetail) -> String {
    let mut out = String::new();
    out.push_str(&disk_line(&detail.disk));
    out.push_str("\n分类拆分：\n");
    if detail.categories.is_empty() {
        out.push_str("  （无）\n");
    }
    for category in &detail.categories {
        out.push_str(&format!(
            "  {}：{}\n",
            category.name,
            format_bytes(category.bytes)
        ));
    }
    out.trim_end().to_owned()
}

/// 分类汇总 → 中文文本。
pub(crate) fn render_categories(categories: &[CategoryShare]) -> String {
    let mut out = format!("分类占用（共 {} 类）：\n", categories.len());
    render_category_lines(&mut out, categories);
    out.trim_end().to_owned()
}

/// 应用/游戏列表 → 中文文本。
pub(crate) fn render_apps(apps: &[AppSummary]) -> String {
    if apps.is_empty() {
        return "没有匹配的应用或游戏。".to_owned();
    }
    let mut out = format!("应用与游戏（共 {} 个）：\n", apps.len());
    for (index, app) in apps.iter().enumerate() {
        out.push_str(&format!(
            "  {}. {} [{}] {}（文件夹：{}，id：{}）\n",
            index + 1,
            app.name,
            app.kind.as_str(),
            format_bytes(app.bytes),
            app.folder_name,
            app.id
        ));
        for location in &app.locations {
            match location.path.as_deref() {
                Some(path) => out.push_str(&format!(
                    "       - {} {}  {}\n",
                    location.drive,
                    format_bytes(location.bytes),
                    path
                )),
                None => out.push_str(&format!(
                    "       - {} {}\n",
                    location.drive,
                    format_bytes(location.bytes)
                )),
            }
        }
    }
    out.trim_end().to_owned()
}

/// 应用/游戏详情 → 中文文本。
pub(crate) fn render_app(app: &AppDetail) -> String {
    let mut out = String::new();
    out.push_str(&format!("名称：{}\n", app.name));
    out.push_str(&format!("类型：{}\n", app.kind.as_str()));
    out.push_str(&format!("id：{}\n", app.id));
    out.push_str(&format!("文件夹：{}\n", app.folder_name));
    out.push_str(&format!(
        "总占用：{}（{} 字节）\n",
        format_bytes(app.bytes),
        app.bytes
    ));
    out.push_str(&format!("位置（{} 个）：\n", app.locations.len()));
    if app.locations.is_empty() {
        out.push_str("  （无）\n");
    }
    for location in &app.locations {
        out.push_str(&format!(
            "  - {} {}  {}\n",
            location.drive,
            format_bytes(location.bytes),
            location.path
        ));
    }
    out.trim_end().to_owned()
}

/// 文件分页 → 中文文本。
pub(crate) fn render_files(page: &FilePage) -> String {
    if page.total == 0 {
        return "共 0 个文件。".to_owned();
    }
    if page.items.is_empty() {
        return format!("共 {} 个文件，本页无条目。", page.total);
    }
    let mut out = format!("共 {} 个文件，本页 {} 条：\n", page.total, page.items.len());
    for item in &page.items {
        out.push_str(&format!(
            "  {}  {}  {}\n",
            format_bytes(item.bytes),
            format_unix_seconds(item.mtime),
            item.path
        ));
    }
    out.trim_end().to_owned()
}

/// 清理名单候选 → 中文文本（只读列出，明确提示不会删除任何文件）。
pub(crate) fn render_clean(candidates: &[CleanCandidate]) -> String {
    if candidates.is_empty() {
        return "清理名单候选：无（只读列出，不会删除任何文件）。".to_owned();
    }
    let mut out = format!(
        "清理名单候选（共 {} 个；只读列出，不会删除任何文件）：\n",
        candidates.len()
    );
    for candidate in candidates {
        out.push_str(&format!(
            "  {}  [{}]  {}\n",
            format_bytes(candidate.bytes),
            candidate.note,
            candidate.path
        ));
    }
    out.trim_end().to_owned()
}

/// 纯缓存文件夹候选（只读列表）。
pub(crate) fn render_cache_folders(folders: &[CacheFolder]) -> String {
    if folders.is_empty() {
        return "纯缓存文件夹：无（只读列出，不会删除任何文件）。".to_owned();
    }
    let mut out = format!(
        "纯缓存文件夹（共 {} 个；只读列出，不会删除任何文件）：\n",
        folders.len()
    );
    for folder in folders {
        out.push_str(&format!(
            "  {}  [{}]  {} 个文件  {}\n",
            format_bytes(folder.bytes),
            folder.kind,
            folder.files,
            folder.path
        ));
    }
    out.trim_end().to_owned()
}

/// 带正负号的变化字节（`+` 增长、`-` 减少、`0 B` 无变化）。
fn format_delta(delta: i64) -> String {
    if delta > 0 {
        format!(
            "+{}",
            format_bytes(u64::try_from(delta).unwrap_or(u64::MAX))
        )
    } else if delta < 0 {
        format!("-{}", format_bytes(delta.unsigned_abs()))
    } else {
        "0 B".to_owned()
    }
}

fn render_history_changes(out: &mut String, title: &str, changes: &[HistoryChange]) {
    out.push_str(&format!("{title}：\n"));
    if changes.is_empty() {
        out.push_str("  （无）\n");
        return;
    }
    for change in changes {
        out.push_str(&format!(
            "  {}  {}（最新 {}，基线 {}）\n",
            format_delta(change.delta_bytes),
            change.name,
            format_bytes(change.latest_bytes),
            format_bytes(change.baseline_bytes)
        ));
    }
}

/// 空间变化报告 → 中文文本。
pub(crate) fn render_history(report: &HistoryReport) -> String {
    let (Some(latest), Some(baseline)) = (&report.latest, &report.baseline) else {
        return "还没有历史快照：完成一次扫描后会自动记下第一份基线。".to_owned();
    };
    let delta = i128::from(latest.total_bytes) - i128::from(baseline.total_bytes);
    let total_delta = i64::try_from(delta).unwrap_or(if delta < 0 { i64::MIN } else { i64::MAX });
    let mut out = format!(
        "空间变化（近 {} 天，共 {} 份快照）\n",
        report.days,
        report.points.len()
    );
    out.push_str(&format!(
        "基线：{}（{}）\n",
        format_unix_seconds(baseline.captured_at),
        format_bytes(baseline.total_bytes)
    ));
    out.push_str(&format!(
        "最新：{}（{}）\n",
        format_unix_seconds(latest.captured_at),
        format_bytes(latest.total_bytes)
    ));
    out.push_str(&format!("合计变化：{}\n", format_delta(total_delta)));
    render_history_changes(&mut out, "分类变化", &report.categories);
    render_history_changes(&mut out, "一级目录变化", &report.directories);
    render_history_changes(&mut out, "应用变化", &report.apps);
    out.trim_end().to_owned()
}

/// 扫描结束摘要（stdout）；失败明细由调用方写到 stderr。
pub(crate) fn render_scan_done(done: &ScanDoneEvent, cancelled: bool) -> String {
    let state = if cancelled {
        "扫描已取消"
    } else if done.failed.is_empty() {
        "扫描完成"
    } else {
        "扫描结束（部分磁盘失败）"
    };
    format!(
        "{state}：耗时 {}，扫描 {} 个条目，失败 {} 块磁盘。",
        format_elapsed_ms(done.elapsed_ms),
        done.scanned,
        done.failed.len()
    )
}

/// 扫描进度事件 → 单行中文（由调用方写到 stderr；节流由 core 的 `ProgressThrottle` 负责）。
pub(crate) fn render_progress(progress: &ScanProgressEvent) -> String {
    let state = match progress.state {
        ScanState::Pending => "等待",
        ScanState::Scanning => "扫描中",
        ScanState::Done => "已完成",
        ScanState::Failed => "失败",
    };
    match progress.state {
        ScanState::Failed => format!(
            "[扫描] {} {}：{}（已见 {} 个文件，{}）",
            progress.drive,
            state,
            progress.error.as_deref().unwrap_or("未知错误"),
            progress.files_seen,
            format_bytes(progress.bytes_seen)
        ),
        _ => format!(
            "[扫描] {} {}：已见 {} 个文件，{}",
            progress.drive,
            state,
            progress.files_seen,
            format_bytes(progress.bytes_seen)
        ),
    }
}

#[cfg(test)]
mod tests;
