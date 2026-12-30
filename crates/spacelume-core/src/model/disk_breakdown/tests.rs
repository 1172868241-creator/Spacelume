//! `crates/spacelume-core/src/model/disk_breakdown.rs` 的单元测试。

use super::*;

#[test]
fn top_level_buckets_follow_old_rules() {
    // 合成路径的顶层桶分类
    let mut ledger = DiskBreakdown::with_windows_dir("C:\\Windows");
    let root = "C:\\SyntheticRoot";
    let media = ledger.add(&format!("{root}\\场景.MOV"), 400).clone();
    let doc = ledger.add(&format!("{root}\\内容.docx"), 200).clone();
    let sys = ledger.add("C:\\Windows\\system32\\示例.jpg", 120).clone();
    let extra = ledger.add(&format!("{root}\\测试.bin"), 1024).clone();
    assert_eq!(media.kind, "媒体");
    assert_eq!(doc.kind, "文档");
    assert_eq!(sys.kind, "系统");
    assert_eq!(extra.kind, "其他已用");
    assert_eq!(media.path, root);
    assert_eq!(extra.path, root);
    // 顶层目录按第一个分隔符切：C:\Windows\system32\... → "C:\Windows"
    assert_eq!(sys.path, "C:\\Windows");
    let sum: i64 = ledger.results().iter().map(|t| t.bytes).sum();
    assert_eq!(sum, 1744);
    assert_eq!(ledger.results().len(), 4);
    // 结果按字节降序（稳定）：1024, 400, 200, 120
    let bytes: Vec<i64> = ledger.results().iter().map(|t| t.bytes).collect();
    assert_eq!(bytes, vec![1024, 400, 200, 120]);

    // media 桶把 files 减到 0（bytes 也减去 400）→ 该桶 files==0，被 results() 过滤
    let mut ledger2 = DiskBreakdown::with_windows_dir("C:\\Windows");
    {
        let media_ref = ledger2.add(&format!("{root}\\场景.MOV"), 400);
        media_ref.files -= 1;
        media_ref.bytes -= 400;
    }
    ledger2.add(&format!("{root}\\内容.docx"), 200);
    ledger2.add("C:\\Windows\\system32\\示例.jpg", 120);
    ledger2.add(&format!("{root}\\测试.bin"), 1024);
    assert_eq!(ledger2.results().len(), 3);
    assert_eq!(ledger2.results().iter().map(|t| t.bytes).sum::<i64>(), 1344);
}

#[test]
fn software_profile_and_appdata_are_not_personal_media() {
    let mut ledger = DiskBreakdown::with_windows_dir("D:\\WinNT");
    // 按「第一个顶层目录」归桶：软件目录下的文件不细分到子目录，也不当个人媒体
    let pf = ledger.add("C:\\Program Files\\App\\logo.png", 10).clone();
    assert_eq!(pf.kind, "其他已用");
    assert_eq!(pf.path, "C:\\Program Files");
    let pf86 = ledger
        .add("C:\\Program Files (x86)\\App\\movie.mp4", 10)
        .clone();
    assert_eq!(pf86.kind, "其他已用");
    assert_eq!(pf86.path, "C:\\Program Files (x86)");
    let pd = ledger.add("C:\\ProgramData\\Vendor\\photo.jpg", 10).clone();
    assert_eq!(pd.kind, "其他已用");
    assert_eq!(pd.path, "C:\\ProgramData");
    // AppData 内：跳过媒体/文档判定与 Users 二级目录收窄
    let appdata = ledger
        .add("C:\\Users\\bob\\AppData\\Roaming\\App\\x.mp3", 10)
        .clone();
    assert_eq!(appdata.kind, "其他已用");
    assert_eq!(appdata.path, "C:\\Users");
    let win_other = ledger.add("D:\\WinNT\\temp.png", 10).clone();
    assert_eq!(win_other.kind, "系统");
    // 不在配置的 Windows 目录 → 不算系统
    let not_win = ledger.add("C:\\Windows\\temp.png", 10).clone();
    assert_eq!(not_win.kind, "媒体");
}

#[test]
fn users_profile_trimming_and_root_system_files() {
    let mut ledger = DiskBreakdown::with_windows_dir("C:\\Windows");
    // Users 下：有二级目录时收到 `Users\<用户>\<一级目录>`；直接放用户根目录的文件收到 `Users\<用户>`
    let p = ledger
        .add("C:\\Users\\alice\\Pictures\\2026\\trip.jpg", 50)
        .clone();
    assert_eq!(p.kind, "媒体");
    assert_eq!(p.path, "C:\\Users\\alice\\Pictures");
    let p2 = ledger.add("C:\\Users\\alice\\notes.txt", 20).clone();
    assert_eq!(p2.kind, "文档");
    assert_eq!(p2.path, "C:\\Users\\alice");
    // 同一一级目录的其它文件归同一桶
    let p3 = ledger
        .add("C:\\Users\\alice\\Pictures\\other.png", 5)
        .clone();
    assert_eq!(p3.kind, "媒体");
    assert_eq!(p3.path, "C:\\Users\\alice\\Pictures");
    // 根目录下的系统文件
    let sys = ledger.add("C:\\pagefile.sys", 4096).clone();
    assert_eq!(sys.kind, "系统");
    assert_eq!(sys.path, "C:\\");
    // 根目录下嵌套的 pagefile.sys 不算系统文件
    let nested = ledger.add("C:\\Data\\pagefile.sys", 10).clone();
    assert_eq!(nested.kind, "其他已用");
    // 根目录下的未知文件
    let other = ledger.add("C:\\misc.dat", 1).clone();
    assert_eq!(other.kind, "其他已用");
    assert_eq!(other.path, "C:\\");
}

#[test]
fn bucket_cap_merges_by_kind() {
    let mut ledger = DiskBreakdown::with_windows_dir("C:\\Windows");
    for i in 0..1802 {
        // 每个 C:\dir{i} 是一个独立顶层桶
        ledger.add(&format!("C:\\dir{i}\\file.bin"), 1);
    }
    let results = ledger.results();
    // 1800 个独立桶 + 合并桶 "其他已用|"（dir1800、dir1801 进同一个桶）
    assert_eq!(results.len(), 1801);
    let merged: Vec<&StoragePart> = results.iter().filter(|p| p.path.is_empty()).collect();
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].kind, "其他已用");
    assert_eq!(merged[0].files, 2);
}

#[test]
fn short_path_does_not_panic() {
    let mut ledger = DiskBreakdown::with_windows_dir("C:\\Windows");
    let p = ledger.add("ab", 1).clone();
    assert_eq!(p.kind, "其他已用");
    assert_eq!(p.path, "ab");
    let p = ledger.add("", 1).clone();
    assert_eq!(p.kind, "其他已用");
    assert_eq!(p.path, "");
    let p = ledger.add("C:\\", 1).clone();
    assert_eq!(p.kind, "其他已用");
    assert_eq!(p.path, "C:\\");
}
