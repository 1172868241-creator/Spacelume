//! `crates/spacelume-cli/src/render.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use spacelume_core::ipc::ScanFailure;
use spacelume_core::query::{
    AppKind, AppLocation, AppLocationBrief, CategoryShare, DiskCategory, FileItem,
};

fn share(name: &str, bytes: u64, pct: f64) -> CategoryShare {
    CategoryShare {
        name: name.to_owned(),
        bytes,
        pct,
        color: "#7cc4ff".to_owned(),
    }
}

#[test]
fn format_bytes_matches_frontend_rules() {
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(512), "512 B");
    assert_eq!(format_bytes(1024), "1 KiB");
    assert_eq!(format_bytes(1536), "1.5 KiB");
    assert_eq!(format_bytes(KIB), "1 KiB");
    assert_eq!(format_bytes(MIB), "1 MiB");
    assert_eq!(format_bytes(MIB + MIB / 4), "1.25 MiB");
    assert_eq!(format_bytes(GIB), "1 GiB");
    assert_eq!(format_bytes(377 * GIB + 430_000_000), "377.4 GiB");
    assert_eq!(format_bytes(TIB), "1.00 TiB");
    assert_eq!(format_bytes(2 * TIB + TIB / 2), "2.50 TiB");
    assert_eq!(
        format_bytes(u64::MAX),
        format!("{:.2} TiB", u64::MAX as f64 / TIB as f64)
    );
}

#[test]
fn format_percent_and_elapsed() {
    assert_eq!(format_percent(61.4), "61.4%");
    assert_eq!(format_percent(0.0), "0.0%");
    assert_eq!(format_percent(100.0), "100.0%");
    assert_eq!(format_percent(f64::NAN), "0.0%");
    assert_eq!(format_percent(f64::INFINITY), "0.0%");
    assert_eq!(format_elapsed_ms(0), "0 毫秒");
    assert_eq!(format_elapsed_ms(999), "999 毫秒");
    assert_eq!(format_elapsed_ms(1500), "1.50 秒");
}

#[test]
fn format_unix_seconds_handles_epoch_and_leap_day() {
    assert_eq!(format_unix_seconds(0), "1970-01-01 00:00:00 UTC");
    assert_eq!(format_unix_seconds(-5), "1970-01-01 00:00:00 UTC");
    assert_eq!(
        format_unix_seconds(1_700_000_000),
        "2023-11-14 22:13:20 UTC"
    );
    // 2024-02-29 00:00:00 UTC（闰日）
    assert_eq!(
        format_unix_seconds(1_709_164_800),
        "2024-02-29 00:00:00 UTC"
    );
}

fn sample_overview() -> Overview {
    Overview {
        scanned_at: Some("2025-11-29T08:00:00Z".to_owned()),
        drives_online: 2,
        used_bytes: 6 * GIB,
        total_bytes: 10 * GIB,
        free_bytes: 4 * GIB,
        apps_count: 4,
        locations_count: 7,
        categories: vec![share("游戏", 3 * GIB, 33.3), share("应用", 2 * GIB, 22.2)],
    }
}

#[test]
fn render_overview_contains_scan_time_sizes_and_categories() {
    let text = render_overview(&sample_overview());
    assert!(text.contains("扫描时间：2025-11-29T08:00:00Z"), "{text}");
    assert!(text.contains("在线磁盘：2 块"), "{text}");
    assert!(
        text.contains("总容量：10 GiB（10737418240 字节）"),
        "{text}"
    );
    assert!(text.contains("已用：6 GiB（6442450944 字节）"), "{text}");
    assert!(text.contains("剩余：4 GiB（4294967296 字节）"), "{text}");
    assert!(text.contains("应用与游戏：4 个（7 个位置）"), "{text}");
    assert!(text.contains("游戏：3 GiB（33.3%）"), "{text}");
    assert!(text.contains("应用：2 GiB（22.2%）"), "{text}");
    assert!(!text.contains("#7cc4ff"), "人类文本不输出色值：{text}");

    let mut no_time = sample_overview();
    no_time.scanned_at = None;
    no_time.categories.clear();
    let text = render_overview(&no_time);
    assert!(text.contains("扫描时间：未知"), "{text}");
    assert!(text.contains("分类占用：\n  （无）"), "{text}");
}

fn sample_disk() -> DiskInfo {
    DiskInfo {
        drive: "F:".to_owned(),
        name: "新加卷".to_owned(),
        fs: "NTFS".to_owned(),
        total_bytes: 10 * GIB,
        used_bytes: 6 * GIB,
        free_bytes: 4 * GIB,
        pct: 60.0,
        state: "online".to_owned(),
    }
}

#[test]
fn render_disks_and_disk_detail() {
    let disks = vec![sample_disk()];
    let text = render_disks(&disks);
    assert!(text.contains("磁盘（共 1 块）："), "{text}");
    assert!(
        text.contains("F: 新加卷 [NTFS] 在线：已用 6 GiB / 总计 10 GiB，剩余 4 GiB（60.0%）"),
        "{text}"
    );
    assert_eq!(render_disks(&[]), "未找到磁盘记录。");

    let detail = DiskDetail {
        disk: sample_disk(),
        categories: vec![DiskCategory {
            name: "游戏".to_owned(),
            bytes: 3 * GIB,
            color: "#ffb86b".to_owned(),
        }],
    };
    let text = render_disk(&detail);
    assert!(text.contains("F: 新加卷 [NTFS] 在线"), "{text}");
    assert!(text.contains("分类拆分：\n  游戏：3 GiB"), "{text}");

    let offline = DiskDetail {
        disk: DiskInfo {
            state: "offline".to_owned(),
            ..sample_disk()
        },
        categories: Vec::new(),
    };
    let text = render_disk(&offline);
    assert!(text.contains("离线"), "{text}");
    assert!(text.contains("分类拆分：\n  （无）"), "{text}");
}

#[test]
fn render_categories_lists_every_row() {
    let text = render_categories(&[share("游戏", 3 * GIB, 50.0), share("文档", 0, 0.0)]);
    assert!(text.starts_with("分类占用（共 2 类）："), "{text}");
    assert!(text.contains("游戏：3 GiB（50.0%）"), "{text}");
    assert!(text.contains("文档：0 B（0.0%）"), "{text}");
}

fn sample_app_summary() -> AppSummary {
    AppSummary {
        id: "steam:2358720".to_owned(),
        name: "黑神话：悟空".to_owned(),
        kind: AppKind::Game,
        folder_name: "BlackMythWukong".to_owned(),
        bytes: 118 * GIB + GIB / 2,
        locations: vec![
            AppLocationBrief {
                drive: "F:".to_owned(),
                path: Some("F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong".to_owned()),
                bytes: 118 * GIB,
            },
            AppLocationBrief {
                drive: "G:".to_owned(),
                path: None,
                bytes: GIB / 2,
            },
        ],
    }
}

#[test]
fn render_apps_and_app_detail() {
    let apps = vec![sample_app_summary()];
    let text = render_apps(&apps);
    assert!(text.contains("应用与游戏（共 1 个）："), "{text}");
    assert!(
        text.contains(
            "1. 黑神话：悟空 [游戏] 118.5 GiB（文件夹：BlackMythWukong，id：steam:2358720）"
        ),
        "{text}"
    );
    assert!(
        text.contains("       - F: 118 GiB  F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong"),
        "{text}"
    );
    assert!(text.contains("       - G: 512 MiB"), "{text}");
    assert_eq!(render_apps(&[]), "没有匹配的应用或游戏。");

    let detail = AppDetail {
        id: "steam:2358720".to_owned(),
        name: "黑神话：悟空".to_owned(),
        kind: AppKind::Game,
        folder_name: "BlackMythWukong".to_owned(),
        bytes: 118 * GIB,
        locations: vec![AppLocation {
            drive: "F:".to_owned(),
            path: "F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong".to_owned(),
            bytes: 118 * GIB,
        }],
    };
    let text = render_app(&detail);
    assert!(text.contains("名称：黑神话：悟空"), "{text}");
    assert!(text.contains("类型：游戏"), "{text}");
    assert!(text.contains("id：steam:2358720"), "{text}");
    assert!(text.contains("文件夹：BlackMythWukong"), "{text}");
    assert!(
        text.contains("总占用：118 GiB（126701535232 字节）"),
        "{text}"
    );
    assert!(
        text.contains("  - F: 118 GiB  F:\\SteamLibrary\\steamapps\\common\\BlackMythWukong"),
        "{text}"
    );

    let empty = AppDetail {
        locations: Vec::new(),
        ..detail
    };
    assert!(render_app(&empty).contains("  （无）"));
}

#[test]
fn render_files_page_and_empty_states() {
    let page = FilePage {
        total: 3,
        items: vec![
            FileItem {
                path: "F:\\Media\\b.mp4".to_owned(),
                bytes: 1200,
                mtime: 1_700_000_000,
            },
            FileItem {
                path: "F:\\Media\\a.txt".to_owned(),
                bytes: 0,
                mtime: 0,
            },
        ],
    };
    let text = render_files(&page);
    assert!(text.contains("共 3 个文件，本页 2 条："), "{text}");
    assert!(
        text.contains("  1.2 KiB  2023-11-14 22:13:20 UTC  F:\\Media\\b.mp4"),
        "{text}"
    );
    assert!(
        text.contains("  0 B  1970-01-01 00:00:00 UTC  F:\\Media\\a.txt"),
        "{text}"
    );

    let no_rows = FilePage {
        total: 0,
        items: Vec::new(),
    };
    assert_eq!(render_files(&no_rows), "共 0 个文件。");
    let past_end = FilePage {
        total: 3,
        items: Vec::new(),
    };
    assert_eq!(render_files(&past_end), "共 3 个文件，本页无条目。");
}

#[test]
fn render_clean_lists_candidates_and_never_implies_deletion() {
    let candidates = vec![CleanCandidate {
        path: "F:\\Temp\\old.iso".to_owned(),
        bytes: 2 * GIB,
        note: "旧安装包".to_owned(),
    }];
    let text = render_clean(&candidates);
    assert!(
        text.contains("清理名单候选（共 1 个；只读列出，不会删除任何文件）："),
        "{text}"
    );
    assert!(
        text.contains("  2 GiB  [旧安装包]  F:\\Temp\\old.iso"),
        "{text}"
    );
    let empty = render_clean(&[]);
    assert!(
        empty.contains("无") && empty.contains("不会删除"),
        "{empty}"
    );
}

#[test]
fn render_scan_done_and_progress() {
    let done = ScanDoneEvent {
        elapsed_ms: 1500,
        scanned: 42,
        failed: vec![ScanFailure {
            drive: "G:".to_owned(),
            error: "读取失败".to_owned(),
        }],
    };
    assert_eq!(
        render_scan_done(&done, false),
        "扫描结束（部分磁盘失败）：耗时 1.50 秒，扫描 42 个条目，失败 1 块磁盘。"
    );
    let ok = ScanDoneEvent {
        elapsed_ms: 250,
        scanned: 7,
        failed: Vec::new(),
    };
    assert_eq!(
        render_scan_done(&ok, false),
        "扫描完成：耗时 250 毫秒，扫描 7 个条目，失败 0 块磁盘。"
    );
    assert!(render_scan_done(&ok, true).starts_with("扫描已取消："));

    let progress = ScanProgressEvent {
        drive: "F:".to_owned(),
        state: ScanState::Scanning,
        files_seen: 100,
        bytes_seen: 2 * GIB,
        error: None,
    };
    assert_eq!(
        render_progress(&progress),
        "[扫描] F: 扫描中：已见 100 个文件，2 GiB"
    );
    let failed = ScanProgressEvent {
        drive: "G:".to_owned(),
        state: ScanState::Failed,
        files_seen: 0,
        bytes_seen: 0,
        error: Some("没有访问权限".to_owned()),
    };
    assert_eq!(
        render_progress(&failed),
        "[扫描] G: 失败：没有访问权限（已见 0 个文件，0 B）"
    );
    let no_error = ScanProgressEvent {
        error: None,
        ..failed
    };
    assert_eq!(
        render_progress(&no_error),
        "[扫描] G: 失败：未知错误（已见 0 个文件，0 B）"
    );
}
