//! `crates/spacelume-core/src/scan/clean.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use crate::classify::Ownership;
use crate::store::Store;
use crate::store::index_writes::{EntryRow, insert_decision, insert_entry};
use crate::test_support::TempDir;

/// 测试注入的固定“当前时间”（Unix 秒）；规则只依赖它与条目 mtime 的差值。
const NOW: i64 = 1_800_000_000;
/// 纯规则测试注入的默认“当前系统盘”（C:）；非 C 系统盘场景由专门用例显式注入 `b'd'`。
const TEST_SYSTEM_DRIVE: u8 = b'c';
/// 每天秒数（测试）。
const DAY: i64 = 24 * 60 * 60;
/// 供 `EntryRow`（`i64` 字节）使用的 1 MiB。
const MIB_I64: i64 = 1024 * 1024;

// -----------------------------------------------------------------------
// 规则层纯函数测试（不依赖 DB、时钟、文件系统）
// -----------------------------------------------------------------------

fn entry(path: &str, bytes: u64, category: &str, modified_unix_secs: i64) -> EntryFacts {
    EntryFacts {
        path: path.to_owned(),
        bytes,
        category: category.to_owned(),
        modified_unix_secs,
    }
}

fn classify_one(path: &str, bytes: u64, category: &str, modified_unix_secs: i64) -> Option<String> {
    classify_entries(
        &[entry(path, bytes, category, modified_unix_secs)],
        NOW,
        TEST_SYSTEM_DRIVE,
    )
    .into_iter()
    .next()
    .map(|candidate| candidate.note)
}

fn assert_note(path: &str, bytes: u64, category: &str, modified_unix_secs: i64, expected: &str) {
    assert_eq!(
        classify_one(path, bytes, category, modified_unix_secs).as_deref(),
        Some(expected),
        "path={path} bytes={bytes} category={category}"
    );
}

fn assert_no_candidate(path: &str, bytes: u64, category: &str, modified_unix_secs: i64) {
    assert_eq!(
        classify_one(path, bytes, category, modified_unix_secs),
        None,
        "path={path} bytes={bytes} category={category}"
    );
}

#[test]
fn split_path_separates_ancestor_directories_from_file_name() {
    let parts = split_path("C:\\Users\\me\\AppData\\Local\\Temp\\a.bin");
    assert_eq!(parts.drive, Some(b'c'));
    assert_eq!(parts.dirs, vec!["Users", "me", "AppData", "Local", "Temp"]);

    let mixed = split_path("d:/Work/缓存/big.BIN");
    assert_eq!(mixed.drive, Some(b'd'));
    assert_eq!(mixed.dirs, vec!["Work", "缓存"]);

    let root_file = split_path("C:\\root.bin");
    assert_eq!(root_file.drive, Some(b'c'));
    assert!(root_file.dirs.is_empty());

    let unc_like = split_path("\\\\server\\share\\Temp\\a.bin");
    assert_eq!(unc_like.drive, None);
    assert_eq!(unc_like.dirs, vec!["server", "share", "Temp"]);
}

#[test]
fn c2_temp_and_cache_directories_hit_from_exactly_20_mib_regardless_of_category() {
    let hit = CACHE_MIN_BYTES;
    assert_eq!(hit, 20 * 1024 * 1024);

    // 恰好 20 MiB 命中；20 MiB − 1 不命中。
    assert_note(
        "C:\\Users\\me\\AppData\\Local\\Temp\\setup.log",
        hit,
        "文档",
        NOW,
        NOTE_TEMP_CACHE,
    );
    assert_no_candidate(
        "C:\\Users\\me\\AppData\\Local\\Temp\\setup.log",
        hit - 1,
        "文档",
        NOW,
    );

    // 祖先目录任一层含 Temp / Cache / 缓存；大小写不敏感；正反斜杠均可。
    for path in [
        "C:\\Temp\\a\\b\\big.bin",
        "D:\\Work\\tEmP\\nested\\big.bin",
        "D:/work/CACHE/deep/big.bin",
        "E:\\proj\\.cache\\vendor\\big.bin",
        "F:\\数据\\缓存\\导出\\big.bin",
    ] {
        assert_note(path, hit, "文档", NOW, NOTE_TEMP_CACHE);
    }

    // 不看分类：应用/游戏/系统/其他已用/空分类同样命中 C2。
    for category in [
        "应用",
        "游戏",
        "系统",
        "Windows 系统",
        "其他已用",
        "",
        "未知类别",
    ] {
        assert_note("C:\\Temp\\app.bin", hit, category, NOW, NOTE_TEMP_CACHE);
    }

    // 只看祖先目录名，不看文件名本身。
    assert_no_candidate("C:\\Data\\Temp", 30 * MIB, "文档", NOW);
    assert_no_candidate("C:\\Data\\Cache.bin", 30 * MIB, "文档", NOW);
    assert_no_candidate("C:\\Data\\缓存", 30 * MIB, "文档", NOW);

    // 低于 20 MiB 的临时/缓存文件不命中 C2（也不足以触发 C1）。
    assert_no_candidate("D:\\Work\\Cache\\small.bin", hit - 1, "文档", NOW);
    // 未达到 C1 门槛的普通文件不命中。
    assert_no_candidate("D:\\Docs\\small.bin", 30 * MIB, "文档", NOW);
}

#[test]
fn c2_package_manager_cache_directories_are_matched_by_path_segment() {
    let hit = CACHE_MIN_BYTES;
    for path in [
        "C:\\Users\\me\\AppData\\Local\\pip\\Cache\\http-v2\\blob.bin",
        "C:\\Users\\me\\AppData\\Local\\pip\\big.bin",
        "C:\\PIP\\big.bin",
        "D:\\pip-cache\\wheels\\pkg.bin",
        "D:\\PIP-CACHE\\wheels\\pkg.bin",
        "D:\\pip_cache\\pkg.bin",
        "D:\\pipcache\\pkg.bin",
        "C:\\Users\\me\\AppData\\Local\\npm-cache\\_cacache\\content-v2\\blob.bin",
        "C:\\NPM-CACHE\\big.bin",
        "D:\\npm_cache\\pkg.bin",
        "D:\\npmcache\\pkg.bin",
        "D:\\store\\_cacache\\content-v2\\blob.bin",
        "D:\\_CACACHE\\blob.bin",
        "D:\\tools\\pip\\cache\\big.bin",
        "D:\\tools\\npm\\cache\\big.bin",
        "D:\\tools\\npm\\_cacache\\big.bin",
    ] {
        assert_note(path, hit, "文档", NOW, NOTE_TEMP_CACHE);
    }

    // helper 直接断言：按整段名/明确组合，不做整条路径的 pip/npm 子串搜索。
    assert!(is_package_cache_dir(&["Users", "me", "pip"]));
    assert!(is_package_cache_dir(&["Users", "me", "npm", "_cacache"]));
    assert!(is_package_cache_dir(&["Users", "me", "pip", "cache"]));
    assert!(!is_package_cache_dir(&["Users", "me", "pipeline"]));
    assert!(!is_package_cache_dir(&["Users", "me", "pip-docs"]));
    assert!(!is_package_cache_dir(&["Users", "me", "npmlogs"]));
    assert!(!is_package_cache_dir(&["Users", "me", "npm"]));

    // 反例：仅含 pip/npm 子串（段名不是名单里的缓存目录名），且不含 Temp/Cache/缓存。
    for path in [
        "C:\\Users\\me\\Documents\\pipeline\\big.bin",
        "C:\\Users\\me\\Documents\\pip-docs\\big.bin",
        "C:\\Users\\me\\Documents\\pipx\\big.bin",
        "C:\\Users\\me\\Documents\\npmlogs\\big.bin",
        "C:\\Users\\me\\Documents\\npm\\big.bin",
        "C:\\Users\\me\\Documents\\pipwheel\\big.bin",
    ] {
        assert_no_candidate(path, 30 * MIB, "文档", NOW);
    }
}

#[test]
fn c1_large_user_files_threshold_and_category_exclusions() {
    let hit = LARGE_MIN_BYTES;
    assert_eq!(hit, 100 * 1024 * 1024);

    // 恰好 100 MiB 命中；100 MiB − 1 不命中。
    assert_note("D:\\Docs\\video.mkv", hit, "文档", NOW, NOTE_LARGE);
    assert_no_candidate("D:\\Docs\\video.mkv", hit - 1, "文档", NOW);

    // 允许的非排除分类（经 category）：照片/视频/音乐、AI 模型、数据文件、项目、文档、备份与归档。
    for category in [
        "照片",
        "视频",
        "音乐",
        "AI 模型",
        "数据文件",
        "项目",
        "文档",
        "备份与归档",
    ] {
        assert_note("D:\\Docs\\big.bin", hit, category, NOW, NOTE_LARGE);
    }

    // 排除分类：Windows 系统（原始值「系统」/展示名）、应用、游戏、其他已用
    //（待确认/共享占用/占用差额/其他已用/其他/空/未知均映射为其他已用）。
    for category in [
        "系统",
        "Windows 系统",
        "应用",
        "游戏",
        "其他已用",
        "待确认",
        "共享占用",
        "占用差额",
        "其他",
        "",
        "未知类别",
    ] {
        assert_no_candidate("D:\\Docs\\big.bin", 500 * MIB, category, NOW);
    }

    // 下载分类（非 Downloads 目录）：≥100 MiB 由 C4 命中「下载大文件」，不会落到 C1。
    for category in ["下载与安装包", "下载"] {
        assert_note("D:\\Docs\\big.bin", hit, category, NOW, NOTE_DOWNLOAD_LARGE);
    }
}

#[test]
fn c1_excludes_only_system_drive_directories_by_segment_boundary() {
    let hit = LARGE_MIN_BYTES;
    for path in [
        "C:\\Windows\\big.bin",
        "c:\\WINDOWS\\System32\\drivers\\big.sys",
        "C:/Windows/Assembly/big.bin",
        "C:\\Program Files\\Vendor\\big.bin",
        "c:\\program files (x86)\\Vendor\\big.bin",
        "C:\\Program Files (Arm)\\Vendor\\big.bin",
        "C:\\ProgramData\\Vendor\\big.bin",
        "c:\\programdata\\big.bin",
    ] {
        assert_no_candidate(path, hit, "文档", NOW);
    }

    // 默认测试系统盘为 C: 时，其它盘符不按目录名排除。
    // 目录边界外的前缀（Windows.old/ProgramData2）与嵌套同名目录（Users\me\Windows）不排除。
    for path in [
        "D:\\Windows\\big.bin",
        "D:\\Program Files\\Vendor\\big.bin",
        "D:\\ProgramData\\big.bin",
        "E:\\Windows\\System32\\big.bin",
        "C:\\Windows.old\\big.bin",
        "C:\\Windows10Upgrade\\big.bin",
        "C:\\ProgramData2\\big.bin",
        "C:\\Users\\me\\Windows\\big.bin",
        "C:\\Users\\me\\ProgramData\\big.bin",
        // 系统盘根下名为 "Program Files" 的文件：不在 Program Files 目录之下。
        "C:\\Program Files",
    ] {
        assert_note(path, hit, "文档", NOW, NOTE_LARGE);
    }

    // C2 先手：C 盘系统目录里的临时/缓存目录 ≥20 MiB 仍按「临时 / 缓存」列出，
    // 不受 C1 系统路径排除影响。
    assert_note(
        "C:\\Windows\\Temp\\big.bin",
        30 * MIB,
        "文档",
        NOW,
        NOTE_TEMP_CACHE,
    );
    assert_note(
        "C:\\Program Files\\Vendor\\Temp\\big.bin",
        30 * MIB,
        "文档",
        NOW,
        NOTE_TEMP_CACHE,
    );
    assert_note(
        "C:\\ProgramData\\Vendor\\Cache\\big.bin",
        30 * MIB,
        "文档",
        NOW,
        NOTE_TEMP_CACHE,
    );
}

#[test]
fn c1_system_directory_exclusion_follows_resolved_system_drive() {
    let hit = LARGE_MIN_BYTES;
    // 系统盘为 D: 时，D 盘根下同名系统目录被排除（正反斜杠、大小写不敏感）。
    for path in [
        "D:\\Windows\\big.bin",
        "d:\\WINDOWS\\System32\\drivers\\big.sys",
        "D:/Windows/Assembly/big.bin",
        "D:\\Program Files\\Vendor\\big.bin",
        "d:\\program files (x86)\\Vendor\\big.bin",
        "D:\\Program Files (Arm)\\Vendor\\big.bin",
        "D:\\ProgramData\\Vendor\\big.bin",
    ] {
        assert!(
            classify_entries(&[entry(path, hit, "文档", NOW)], NOW, b'd').is_empty(),
            "系统盘 D: 上的系统目录应排除：path={path}"
        );
    }

    // 此时 C 盘只是普通数据盘：C:\Windows 等同名目录不再被系统路径规则排除。
    for path in [
        "C:\\Windows\\big.bin",
        "C:\\Program Files\\Vendor\\big.bin",
        "C:\\ProgramData\\Vendor\\big.bin",
    ] {
        let got = classify_entries(&[entry(path, hit, "文档", NOW)], NOW, b'd');
        assert_eq!(got.len(), 1, "path={path}");
        assert_eq!(got[0].note, NOTE_LARGE, "path={path}");
    }

    // 目录边界与类别规则不随系统盘变化：D: 上的 Windows.old、ProgramData2 与嵌套同名目录仍命中。
    for path in [
        "D:\\Windows.old\\big.bin",
        "D:\\ProgramData2\\big.bin",
        "D:\\Users\\me\\Windows\\big.bin",
    ] {
        let got = classify_entries(&[entry(path, hit, "文档", NOW)], NOW, b'd');
        assert_eq!(got.len(), 1, "path={path}");
        assert_eq!(got[0].note, NOTE_LARGE, "path={path}");
    }

    // C2/C3/C4 不受系统路径排除影响：系统盘为 D: 时 D:\Windows\Temp 的缓存文件仍按 C2 命中。
    let got = classify_entries(
        &[entry(
            "D:\\Windows\\Temp\\cache.bin",
            CACHE_MIN_BYTES,
            "系统",
            NOW,
        )],
        NOW,
        b'd',
    );
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].note, NOTE_TEMP_CACHE);
}

#[test]
fn system_drive_resolution_prefers_env_and_falls_back_to_c() {
    use std::ffi::OsStr;

    assert_eq!(
        system_drive_from_values(Some(OsStr::new("D:")), None, None),
        b'd'
    );
    assert_eq!(
        system_drive_from_values(Some(OsStr::new(" e ")), None, None),
        b'e'
    );
    // SystemDrive 缺失/非法时退回 SystemRoot，再退回 WINDIR。
    assert_eq!(
        system_drive_from_values(None, Some(OsStr::new("F:\\Windows")), None),
        b'f'
    );
    assert_eq!(
        system_drive_from_values(
            Some(OsStr::new("invalid")),
            Some(OsStr::new("")),
            Some(OsStr::new("G:\\WinNT"))
        ),
        b'g'
    );
    // 全部缺失或非法：安全回退 C。
    assert_eq!(system_drive_from_values(None, None, None), b'c');
    assert_eq!(
        system_drive_from_values(
            Some(OsStr::new("1:")),
            Some(OsStr::new("no-drive")),
            Some(OsStr::new(""))
        ),
        b'c'
    );
}

#[test]
fn c3_old_installers_need_extension_and_strictly_older_than_180_days() {
    let cutoff_instant = NOW - OLD_INSTALLER_AGE_SECS;
    assert_eq!(OLD_INSTALLER_AGE_SECS, 180 * 24 * 60 * 60);
    let old = NOW - 200 * DAY;
    let fresh = NOW - 10 * DAY;

    // 六个扩展名：早 1 秒命中；恰好 180 天前不命中（严格早于）；新 1 秒不命中。
    for ext in OLD_INSTALLER_EXTENSIONS {
        let path = format!("C:\\Users\\me\\Downloads\\old{ext}");
        assert_note(&path, MIB, "文档", cutoff_instant - 1, NOTE_OLD_INSTALLER);
        assert_no_candidate(&path, MIB, "文档", cutoff_instant);
        assert_no_candidate(&path, MIB, "文档", cutoff_instant + 1);
        assert_no_candidate(&path, MIB, "文档", NOW + DAY);
    }

    // 扩展名大小写不敏感；目录名 Downloads/下载 大小写不敏感、正反斜杠均可、可在目录链任意层。
    for path in [
        "C:\\Users\\me\\Downloads\\OLD.EXE",
        "c:/users/me/downloads/Old.Zip",
        "C:\\Users\\me\\DOWNLOADS\\nested\\deeper\\update.MSI",
        "D:\\下载\\安装包.7Z",
        "D:/下载/setup.RAR",
        "E:\\Backup\\Downloads\\disc.iso",
        "E:\\Backup\\下载\\disc.ISO",
    ] {
        assert_note(path, MIB, "文档", old, NOTE_OLD_INSTALLER);
    }

    // 分类为下载（原始索引值或展示名）也可触发，即使目录名不是 Downloads/下载。
    for category in ["下载与安装包", "下载"] {
        assert_note("D:\\Stuff\\old.exe", MIB, category, old, NOTE_OLD_INSTALLER);
        assert_note(
            "D:\\Stuff\\old.msi",
            MIB,
            category,
            cutoff_instant - 1,
            NOTE_OLD_INSTALLER,
        );
        // 新的同名安装包不命中 C3（且 <100 MiB 不命中 C4）。
        assert_no_candidate("D:\\Stuff\\fresh.exe", MIB, category, fresh);
    }

    // 非安装包扩展名 / 未严格早于阈值：不命中。
    for name in [
        "old.txt",
        "old.bin",
        "old.gz",
        "old.zipx",
        "old.zip.tmp",
        "old",
        "old.ex_",
    ] {
        assert_no_candidate(
            &format!("C:\\Users\\me\\Downloads\\{name}"),
            MIB,
            "文档",
            old,
        );
    }
    assert_no_candidate("C:\\Users\\me\\Downloads\\fresh.exe", MIB, "文档", fresh);

    // 目录段必须整段等于 Downloads / 下载。
    for path in [
        "D:\\MyDownloads\\old.exe",
        "D:\\下载记录\\old.exe",
        "D:\\Download\\old.exe",
        "D:\\Downloads-old\\old.exe",
    ] {
        assert_no_candidate(path, MIB, "文档", old);
    }

    // 优先级 C3 > C4：分类为下载、位于非下载目录的 200 MiB 早期 .zip → 旧安装包
    //（同时满足 C3 与 C4，先命中 C3）。
    assert_note(
        "D:\\Stuff\\old-archive.zip",
        200 * MIB,
        "下载与安装包",
        old,
        NOTE_OLD_INSTALLER,
    );
    // 目录名 Downloads 但分类为文档：C4 只认分类（不认目录名）；新的大 .txt 不满足 C3
    // → 按分类落到 C1「大文件」。
    assert_note(
        "C:\\Users\\me\\Downloads\\fresh-notes.txt",
        200 * MIB,
        "文档",
        fresh,
        NOTE_LARGE,
    );
    // 新的 100 MiB .zip 不满足 C3（修改时间未早于阈值）；分类文档不触发 C4 → C1「大文件」（恰好 100 MiB）。
    assert_note(
        "C:\\Users\\me\\Downloads\\fresh-large.zip",
        LARGE_MIN_BYTES,
        "文档",
        fresh,
        NOTE_LARGE,
    );

    // C2 > C3：下载目录里的 Temp 子目录，30 MiB 早期 .exe → 临时 / 缓存。
    assert_note(
        "D:\\Downloads\\Temp\\old.exe",
        30 * MIB,
        "下载与安装包",
        old,
        NOTE_TEMP_CACHE,
    );
    // 10 MiB 早期 .exe 在 Downloads\Temp：不到 C2 的 20 MiB → 不命中 C2，但命中 C3。
    assert_note(
        "D:\\Downloads\\Temp\\small-old.exe",
        10 * MIB,
        "下载与安装包",
        old,
        NOTE_OLD_INSTALLER,
    );
    // 10 MiB 早期 .exe 仅在 Temp（不在下载目录、分类文档）：C2 不到门槛、C3 不成立 → 不列出。
    assert_no_candidate("C:\\Temp\\small-old.exe", 10 * MIB, "文档", old);
    // 30 MiB 早期 .exe 仅在 Temp（分类文档）→ C2。
    assert_note(
        "C:\\Temp\\big-old.exe",
        30 * MIB,
        "文档",
        old,
        NOTE_TEMP_CACHE,
    );
}

#[test]
fn c4_downloads_large_files_require_download_category_at_exactly_100_mib() {
    let hit = LARGE_MIN_BYTES;

    // 仅分类为下载（原始索引值与展示名均可）：恰好 100 MiB 命中；100 MiB − 1 不命中。
    for category in ["下载与安装包", "下载"] {
        assert_note(
            "D:\\Videos\\big.bin",
            hit,
            category,
            NOW,
            NOTE_DOWNLOAD_LARGE,
        );
        assert_no_candidate("D:\\Videos\\big.bin", hit - 1, category, NOW);
        assert_note(
            "C:\\Users\\me\\Documents\\nested\\big.bin",
            200 * MIB,
            category,
            NOW,
            NOTE_DOWNLOAD_LARGE,
        );
    }

    // C4 不认目录名：目录段为 Downloads / downloads / 下载（含嵌套、混合斜杠）但分类不是下载时，
    // 不命中 C4；分类为文档且 ≥100 MiB、不在系统路径 → 按 C1 落到「大文件」。
    for path in [
        "D:\\Downloads\\movie.mkv",
        "D:\\downloads\\movie.mkv",
        "D:/Downloads/nested/deep/movie.mkv",
        "D:\\下载\\电影.mkv",
    ] {
        assert_note(path, hit, "文档", NOW, NOTE_LARGE);
        assert_no_candidate(path, hit - 1, "文档", NOW);
    }
    // 目录名 Downloads/下载 但分类被 C1 排除（游戏/应用/Windows 系统/其他已用）→ 不命中任何规则。
    for category in ["游戏", "应用", "Windows 系统", "系统", "其他已用", "待确认"] {
        assert_no_candidate("D:\\Downloads\\movie.mkv", 200 * MIB, category, NOW);
        assert_no_candidate("D:\\下载\\电影.mkv", 200 * MIB, category, NOW);
    }

    // C4 优先于 C1：分类为下载、位于 C 盘系统路径（非 Temp/Cache）且 ≥100 MiB，
    // 仍按 C4 命中（C4 只认分类，不套用 C1 的系统路径排除）。
    assert_note(
        "C:\\Windows\\System32\\big.bin",
        hit,
        "下载与安装包",
        NOW,
        NOTE_DOWNLOAD_LARGE,
    );

    // C3 仍保留目录名回退：目录 Downloads/下载 里的旧安装包，即使分类为文档也命中 C3。
    let old = NOW - 200 * DAY;
    assert_note(
        "D:\\Downloads\\legacy-setup.exe",
        MIB,
        "文档",
        old,
        NOTE_OLD_INSTALLER,
    );
    assert_note(
        "D:\\下载\\legacy-setup.exe",
        MIB,
        "文档",
        old,
        NOTE_OLD_INSTALLER,
    );

    // 下载目录里大小不足 100 MiB 的普通新文件（分类文档）不是候选。
    assert_no_candidate("D:\\Downloads\\normal.txt", hit - 1, "文档", NOW);
}

#[test]
fn priority_is_c2_then_c3_then_c4_then_c1_and_output_sorted_by_size_then_path() {
    let old = NOW - 200 * DAY;
    let entries = vec![
        // 输入顺序故意打乱；输出由排序规则决定。
        entry("D:\\Docs\\small-doc.bin", 150 * MIB, "文档", NOW),
        entry(
            "D:\\Downloads\\Temp\\old.exe",
            30 * MIB,
            "下载与安装包",
            old,
        ),
        entry("D:\\Downloads\\old.exe", 4 * MIB, "下载与安装包", old),
        entry("D:\\Downloads\\new-large.zip", 100 * MIB, "文档", NOW),
        entry(
            "D:\\Videos\\download-clip.mkv",
            120 * MIB,
            "下载与安装包",
            NOW,
        ),
        entry("D:\\Docs\\Beta.bin", 150 * MIB, "备份与归档", NOW),
        entry("D:\\Docs\\alpha.bin", 150 * MIB, "项目", NOW),
        entry("D:\\Downloads\\big-note.txt", 200 * MIB, "文档", NOW),
        entry("D:\\Downloads\\tiny-old.txt", MIB, "文档", old),
        entry("D:\\Docs\\tiny.bin", MIB, "文档", NOW),
    ];
    let got = classify_entries(&entries, NOW, TEST_SYSTEM_DRIVE);
    let pairs: Vec<(&str, &str)> = got
        .iter()
        .map(|candidate| (candidate.path.as_str(), candidate.note.as_str()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("D:\\Downloads\\big-note.txt", NOTE_LARGE),
            ("D:\\Docs\\alpha.bin", NOTE_LARGE),
            ("D:\\Docs\\Beta.bin", NOTE_LARGE),
            ("D:\\Docs\\small-doc.bin", NOTE_LARGE),
            ("D:\\Videos\\download-clip.mkv", NOTE_DOWNLOAD_LARGE),
            ("D:\\Downloads\\new-large.zip", NOTE_LARGE),
            ("D:\\Downloads\\Temp\\old.exe", NOTE_TEMP_CACHE),
            ("D:\\Downloads\\old.exe", NOTE_OLD_INSTALLER),
        ]
    );
    let sizes: Vec<u64> = got.iter().map(|candidate| candidate.bytes).collect();
    assert_eq!(
        sizes,
        vec![
            200 * MIB,
            150 * MIB,
            150 * MIB,
            150 * MIB,
            120 * MIB,
            100 * MIB,
            30 * MIB,
            4 * MIB
        ]
    );
}

#[test]
fn duplicate_paths_are_emitted_once_first_occurrence_wins_and_ci_dedup() {
    let entries = vec![
        entry("C:\\Temp\\dup.bin", 30 * MIB, "文档", NOW),
        entry("C:\\Temp\\dup.bin", 40 * MIB, "文档", NOW),
        entry("c:/temp/DUP.bin", 50 * MIB, "文档", NOW),
        entry("C:\\Temp\\other.bin", 30 * MIB, "文档", NOW),
        // 同一路径第一次不命中、第二次本来会命中：去重以先出现者为准（只判定一次）。
        entry("C:\\Temp\\bad.bin", MIB, "文档", NOW),
        entry("C:\\Temp\\bad.bin", 30 * MIB, "文档", NOW),
        // 非盘符绝对路径不参与候选（DB 里不会出现；防御性忽略）。
        entry("relative\\Temp\\big.bin", 30 * MIB, "文档", NOW),
    ];
    let got = classify_entries(&entries, NOW, TEST_SYSTEM_DRIVE);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].path, "C:\\Temp\\dup.bin");
    assert_eq!(got[0].bytes, 30 * MIB);
    assert_eq!(got[0].note, NOTE_TEMP_CACHE);
    assert_eq!(got[1].path, "C:\\Temp\\other.bin");
    assert_eq!(got[1].bytes, 30 * MIB);
}

// -----------------------------------------------------------------------
// CSV 纯函数测试
// -----------------------------------------------------------------------

#[test]
fn csv_field_quotes_and_escapes_and_gib_formatting_follows_contract() {
    assert_eq!(csv_field("C:\\Temp\\a.bin"), "\"C:\\Temp\\a.bin\"");
    assert_eq!(csv_field("a,b"), "\"a,b\"");
    assert_eq!(csv_field("a\"b"), "\"a\"\"b\"");
    assert_eq!(csv_field("a\r\nb"), "\"a\r\nb\"");
    assert_eq!(csv_field("a\nb"), "\"a\nb\"");
    assert_eq!(csv_field(""), "\"\"");

    // GiB = bytes / 1024^3，保留 2 位小数；恰好 tie 时 Rust {:.2} 为 ties-to-even。
    assert_eq!(format_gib(0), "0.00");
    assert_eq!(format_gib(GIB), "1.00");
    assert_eq!(format_gib(1536 * MIB), "1.50");
    assert_eq!(format_gib(20 * MIB), "0.02");
    assert_eq!(format_gib(134_217_728), "0.12"); // 0.125 GiB → 0.12（ties-to-even）
    assert_eq!(format_gib(402_653_184), "0.38"); // 0.375 GiB → 0.38
}

#[test]
fn render_csv_writes_bom_header_crlf_and_quoted_records() {
    let rows = vec![
        CleanCandidate {
            path: "C:\\A,B\\file.bin".to_owned(),
            bytes: 2 * GIB + 107_374_182,
            note: "说明\"引号\"".to_owned(),
        },
        CleanCandidate {
            path: "D:\\cache".to_owned(),
            bytes: 858_993_459,
            note: "缓存".to_owned(),
        },
    ];
    let csv = render_csv(&rows);
    let expected = "\u{feff}路径,大小(GiB),说明\r\n\"C:\\A,B\\file.bin\",2.10,\"说明\"\"引号\"\"\"\r\n\"D:\\cache\",0.80,\"缓存\"";
    assert_eq!(csv, expected);

    // UTF-8 BOM 只写一次、位于开头；记录间统一 CRLF，最后一条后不追加行尾。
    assert_eq!(csv.as_bytes().get(..3), Some(&[0xEFu8, 0xBB, 0xBF][..]));
    assert_eq!(csv.matches('\u{feff}').count(), 1);
    let body = csv.strip_prefix('\u{feff}').expect("BOM 前缀");
    assert!(!body.contains('\u{feff}'));
    assert_eq!(body.matches("\r\n").count(), rows.len());
    assert_eq!(body.matches('\r').count(), rows.len());
    assert_eq!(body.matches('\n').count(), rows.len());
    assert!(!csv.ends_with("\r\n"));
    assert!(csv.starts_with("\u{feff}路径,大小(GiB),说明\r\n"));

    // 空切片仅返回 BOM + 表头（`export_csv` 拒绝空选择，不会写这种文件）。
    assert_eq!(render_csv(&[]), "\u{feff}路径,大小(GiB),说明");

    // 字段内的换行与逗号保留在引号内（不额外转义、不拆记录）。
    let embedded = vec![CleanCandidate {
        path: "C:\\Temp\\a.bin".to_owned(),
        bytes: GIB,
        note: "第一行\r\n第二行,含逗号".to_owned(),
    }];
    assert_eq!(
        render_csv(&embedded),
        "\u{feff}路径,大小(GiB),说明\r\n\"C:\\Temp\\a.bin\",1.00,\"第一行\r\n第二行,含逗号\""
    );
}

// -----------------------------------------------------------------------
// DB 集成测试：临时目录里的合成 SQLite（不触碰真实数据库/用户盘）
// -----------------------------------------------------------------------

struct FileSpec<'a> {
    id: i64,
    parent: i64,
    name: &'a str,
    bytes: i64,
    changed_unix: i64,
    category: &'a str,
    links: i64,
    skip: Option<&'a str>,
    alias_only: bool,
    key: Option<&'a str>,
}

fn file<'a>(
    id: i64,
    parent: i64,
    name: &'a str,
    bytes: i64,
    changed_unix: i64,
    category: &'a str,
) -> FileSpec<'a> {
    FileSpec {
        id,
        parent,
        name,
        bytes,
        changed_unix,
        category,
        links: 1,
        skip: None,
        alias_only: false,
        key: None,
    }
}

fn add_folder(conn: &Connection, generation: i64, id: i64, parent: i64, path: &str) -> Result<()> {
    let name = if path.len() <= 3 {
        path.to_owned()
    } else {
        paths::file_name(path).to_owned()
    };
    let row = EntryRow {
        id,
        parent,
        depth: if parent == 0 { 0 } else { 1 },
        name,
        key: format!("dir-{generation}-{id}"),
        directory: Some(path.to_owned()),
        changed: 0,
        links: 1,
        ..EntryRow::default()
    };
    insert_entry(conn, generation, &row)
}

fn add_decision(conn: &Connection, generation: i64, category: &str) -> Result<i64> {
    let item = Ownership {
        category: category.to_owned(),
        owner: format!("synthetic:{category}"),
        title: format!("合成 · {category}"),
        role: "合成".to_owned(),
        reason: "合成测试数据".to_owned(),
        related: String::new(),
        origin: "合成测试数据".to_owned(),
    };
    insert_decision(conn, generation, &item)
}

fn add_file(conn: &Connection, generation: i64, spec: &FileSpec<'_>) -> Result<()> {
    let key = spec
        .key
        .map(str::to_owned)
        .unwrap_or_else(|| format!("file-{generation}-{}", spec.id));
    let row = EntryRow {
        id: spec.id,
        parent: spec.parent,
        depth: 2,
        name: spec.name.to_owned(),
        key,
        directory: None,
        bytes: Some(spec.bytes),
        logical: Some(spec.bytes),
        changed: unix_secs_to_filetime(spec.changed_unix),
        links: spec.links,
        flags: 0,
        skip: spec.skip.map(str::to_owned),
        marker: None,
        tag: 0,
        bill: 0,
    };
    insert_entry(conn, generation, &row)?;
    let decision = add_decision(conn, generation, spec.category)?;
    if spec.alias_only {
        // 硬链接重复别名：只写 tag，bill 保持 0（不计费）。
        conn.execute(
            "UPDATE entry SET tag=?1 WHERE g=?2 AND n=?3",
            rusqlite::params![decision, generation, spec.id],
        )?;
    } else {
        conn.execute(
            "UPDATE entry SET tag=?1,bill=?1 WHERE g=?2 AND n=?3",
            rusqlite::params![decision, generation, spec.id],
        )?;
    }
    Ok(())
}

/// 合成索引：当前 head 为 g=1；另有不在 head 的较早一代 g=2 行。
fn seed(conn: &Connection, now: i64) -> Result<()> {
    let old = now - 200 * DAY;
    let fresh = now - 10 * DAY;
    // 系统路径排除跟随宿主当前系统盘，测试夹具不写死 C:（在非 C 盘系统上同样确定性）。
    let system_drive = char::from(current_system_drive().to_ascii_uppercase());
    let windows_system32 = format!("{system_drive}:\\Windows\\System32");
    let programdata_dir = format!("{system_drive}:\\ProgramData\\Data");
    conn.execute(
        "INSERT INTO scan(g,vol,root,full,rev) VALUES(1,'C:','C:\\',1,0)",
        [],
    )?;
    conn.execute("INSERT INTO head(vol,g) VALUES('C:',1)", [])?;
    conn.execute(
        "INSERT INTO scan(g,vol,root,full,rev) VALUES(2,'C:','C:\\',1,0)",
        [],
    )?;

    add_folder(conn, 1, 1, 0, "C:\\")?;
    add_folder(conn, 1, 2, 1, "C:\\Users\\me\\AppData\\Local\\Temp")?;
    add_folder(conn, 1, 3, 1, "C:\\Users\\me\\Downloads")?;
    add_folder(conn, 1, 4, 1, "D:\\Downloads")?;
    add_folder(conn, 1, 5, 1, "D:\\Docs")?;
    add_folder(conn, 1, 6, 1, &windows_system32)?;
    add_folder(conn, 1, 7, 1, "D:\\下载")?;
    add_folder(conn, 1, 8, 1, "C:\\Temp")?;
    add_folder(conn, 1, 9, 1, "C:\\Windows\\Temp")?;
    add_folder(conn, 1, 10, 1, "E:\\App")?;
    add_folder(conn, 1, 11, 1, "D:\\视频")?;
    add_folder(conn, 1, 12, 1, &programdata_dir)?;
    add_folder(conn, 1, 13, 1, "C:\\Users\\me\\Documents")?;

    // C2：恰好 20 MiB、分类为「应用」也命中；20 MiB − 1 不命中。
    add_file(conn, 1, &file(20, 2, "big.tmp", 20 * MIB_I64, now, "应用"))?;
    add_file(
        conn,
        1,
        &file(21, 2, "small.tmp", 20 * MIB_I64 - 1, now, "文档"),
    )?;
    add_file(conn, 1, &file(37, 2, "big2.tmp", 20 * MIB_I64, now, "文档"))?;

    // C3：小于 20 MiB 的旧安装包在 Downloads 目录（分类文档）里被选出。
    add_file(conn, 1, &file(22, 3, "vintage.exe", MIB_I64, old, "文档"))?;
    // 下载目录里新的小安装包不是候选。
    add_file(
        conn,
        1,
        &file(23, 3, "brand-new.zip", MIB_I64, fresh, "文档"),
    )?;
    // 目录名 Downloads 不触发 C4：Downloads 目录里 100 MiB 新文件、分类文档 → C1 大文件。
    add_file(
        conn,
        1,
        &file(24, 3, "movie.mkv", 100 * MIB_I64, fresh, "文档"),
    )?;
    // C4：仅分类为「下载」（位于 D:\Docs，不是 Downloads/下载 目录，也不是 Temp/Cache）。
    // 新 .iso 不满足 C3（修改时间未早于阈值）→ 命中 C4「下载大文件」。
    add_file(
        conn,
        1,
        &file(42, 5, "download-big.iso", 120 * MIB_I64, fresh, "下载"),
    )?;
    // C3：分类为「下载与安装包」（且目录 Downloads）。
    add_file(
        conn,
        1,
        &file(25, 4, "installer.msi", 2 * MIB_I64, old, "下载与安装包"),
    )?;
    // C1：150 MiB「视频」→ 大文件。
    add_file(
        conn,
        1,
        &file(26, 5, "big-doc.bin", 150 * MIB_I64, fresh, "视频"),
    )?;
    // 排除：当前系统盘 Windows\System32 下 300 MiB（C1 系统路径）。
    add_file(
        conn,
        1,
        &file(27, 6, "driver.sys", 300 * MIB_I64, now, "文档"),
    )?;
    // C1：120 MiB 照片。
    add_file(
        conn,
        1,
        &file(28, 13, "photo.jpg", 120 * MIB_I64, now, "照片"),
    )?;

    // 硬链接：主记账行（links=2, bill>0）列出；别名（bill=0，位于 Temp 且 110 MiB）不列出。
    let mut main_link = file(29, 13, "linked-main.bin", 110 * MIB_I64, now, "文档");
    main_link.links = 2;
    main_link.key = Some("hardlink-linked");
    add_file(conn, 1, &main_link)?;
    let mut alias_link = file(30, 8, "linked-alias.bin", 110 * MIB_I64, now, "文档");
    alias_link.links = 2;
    alias_link.key = Some("hardlink-linked");
    alias_link.alias_only = true;
    add_file(conn, 1, &alias_link)?;

    // C3：目录名「下载」（中文）。
    add_file(conn, 1, &file(31, 7, "old.msi", MIB_I64, old, "文档"))?;

    // 排除：skip 非空的已计费条目（即使在 Temp 且 50 MiB）。
    let mut skipped = file(32, 8, "skipped.bin", 50 * MIB_I64, now, "文档");
    skipped.skip = Some("无权限");
    add_file(conn, 1, &skipped)?;

    // 排除：C1 不看「应用」「系统」分类。
    add_file(
        conn,
        1,
        &file(33, 10, "app-big.exe", 400 * MIB_I64, now, "应用"),
    )?;
    add_file(
        conn,
        1,
        &file(34, 11, "clip.mkv", 200 * MIB_I64, now, "系统"),
    )?;
    // 排除：C1 系统路径 ProgramData。
    add_file(
        conn,
        1,
        &file(35, 12, "programdata.bin", 130 * MIB_I64, now, "文档"),
    )?;

    // 目录名 Downloads 不触发 C4：早期 .txt（扩展名不在 C3 列表）200 MiB、分类文档 → C1 大文件。
    add_file(conn, 1, &file(36, 4, "old.txt", 200 * MIB_I64, old, "文档"))?;
    // 下载目录里新的 .zip（1 MiB）不是候选。
    add_file(conn, 1, &file(38, 4, "archive.zip", MIB_I64, fresh, "文档"))?;
    // 普通小文件不是候选。
    add_file(conn, 1, &file(39, 13, "normal.bin", MIB_I64, now, "文档"))?;
    // C2 先于 C1 的系统路径排除：C:\Windows\Temp 下 30 MiB。
    add_file(
        conn,
        1,
        &file(40, 9, "system-temp.bin", 30 * MIB_I64, now, "文档"),
    )?;

    // 较早一代 g=2（不在 head）的 300 MiB 临时文件：不能被选出。
    add_folder(conn, 2, 1, 0, "C:\\")?;
    add_folder(conn, 2, 2, 1, "C:\\Temp")?;
    add_file(
        conn,
        2,
        &file(20, 2, "stale.bin", 300 * MIB_I64, now, "文档"),
    )?;
    Ok(())
}

fn seeded_store_with_online(tag: &str, online: bool) -> (TempDir, ReadStore) {
    let dir = TempDir::new(tag);
    let db_path = dir.db_path();
    let now = current_unix_secs();
    {
        let store = Store::open(&db_path).expect("创建合成数据库");
        store
            .with_conn(|conn| seed(conn, now))
            .expect("写入合成索引");
        let snapshot = crate::model::models::Snapshot {
            saved: 1,
            volumes: vec![crate::model::models::Volume {
                id: "C:".to_owned(),
                root: "C:\\".to_owned(),
                label: "合成卷".to_owned(),
                format: "NTFS".to_owned(),
                online,
                generation: 1,
                index_root: "C:\\".to_owned(),
                ..Default::default()
            }],
            ..Default::default()
        };
        store
            .save_snapshot(&snapshot, &crate::win::CancelToken::new())
            .expect("保存合成卷快照");
    }
    let reader = ReadStore::open(&db_path).expect("只读打开合成数据库");
    (dir, reader)
}

fn seeded_store(tag: &str) -> (TempDir, ReadStore) {
    seeded_store_with_online(tag, true)
}

#[test]
fn list_candidates_excludes_offline_volume_cache() {
    let (_dir, reader) = seeded_store_with_online("list-offline", false);
    let got = list_candidates(&reader).expect("读取离线清理候选");
    assert!(
        got.is_empty(),
        "离线卷缓存不应产生清理候选（同盘符另一块盘在线时也不混入）：{got:?}"
    );
}

fn read_text(path: &Path) -> String {
    String::from_utf8(fs::read(path).expect("读取导出文件")).expect("导出文件为 UTF-8")
}

fn temp_artifacts(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .expect("列出合成目录")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".spacelume-export-"))
        .collect()
}

#[test]
fn list_candidates_reads_only_current_head_charged_files_from_store() {
    let (_dir, reader) = seeded_store("list");
    let got = list_candidates(&reader).expect("读取清理候选");
    let actual: Vec<(&str, u64, &str)> = got
        .iter()
        .map(|candidate| {
            (
                candidate.path.as_str(),
                candidate.bytes,
                candidate.note.as_str(),
            )
        })
        .collect();
    let expected: Vec<(&str, u64, &str)> = vec![
        ("D:\\Downloads\\old.txt", 200 * MIB, NOTE_LARGE),
        ("D:\\Docs\\big-doc.bin", 150 * MIB, NOTE_LARGE),
        ("C:\\Users\\me\\Documents\\photo.jpg", 120 * MIB, NOTE_LARGE),
        ("D:\\Docs\\download-big.iso", 120 * MIB, NOTE_DOWNLOAD_LARGE),
        (
            "C:\\Users\\me\\Documents\\linked-main.bin",
            110 * MIB,
            NOTE_LARGE,
        ),
        ("C:\\Users\\me\\Downloads\\movie.mkv", 100 * MIB, NOTE_LARGE),
        (
            "C:\\Windows\\Temp\\system-temp.bin",
            30 * MIB,
            NOTE_TEMP_CACHE,
        ),
        (
            "C:\\Users\\me\\AppData\\Local\\Temp\\big.tmp",
            20 * MIB,
            NOTE_TEMP_CACHE,
        ),
        (
            "C:\\Users\\me\\AppData\\Local\\Temp\\big2.tmp",
            20 * MIB,
            NOTE_TEMP_CACHE,
        ),
        ("D:\\Downloads\\installer.msi", 2 * MIB, NOTE_OLD_INSTALLER),
        (
            "C:\\Users\\me\\Downloads\\vintage.exe",
            MIB,
            NOTE_OLD_INSTALLER,
        ),
        ("D:\\下载\\old.msi", MIB, NOTE_OLD_INSTALLER),
    ];
    assert_eq!(actual, expected);
}

#[test]
fn empty_store_lists_no_candidates_and_rejects_any_selection() {
    let dir = TempDir::new("empty");
    let db_path = dir.db_path();
    {
        let _store = Store::open(&db_path).expect("创建空合成库");
    }
    let reader = ReadStore::open(&db_path).expect("打开空合成库");
    assert_eq!(
        list_candidates(&reader).expect("空库候选"),
        Vec::<CleanCandidate>::new()
    );
    let target = dir.path().join("empty.csv");
    let err = export_csv(&reader, &["C:\\Temp\\a.bin".to_owned()], &target)
        .expect_err("空库没有任何候选，选中项必须报错");
    assert!(matches!(err, SpacelumeError::InvalidData(_)), "err={err}");
    assert!(err.to_string().contains("不在当前清理名单"), "err={err}");
    assert!(!target.exists());
}

#[test]
fn export_csv_writes_utf8_bom_header_two_decimals_and_selected_rows_in_candidate_order() {
    let (dir, reader) = seeded_store("export-format");
    let save_path = dir.path().join("clean-export.csv");
    let selected = vec![
        // 勾选顺序倒序、混用大小写与正斜杠；重复项归一后只导出一行。
        "d:/下载/OLD.MSI".to_owned(),
        "C:/Users/me/AppData/Local/Temp/BIG.TMP".to_owned(),
        "D:\\Docs\\big-doc.bin".to_owned(),
        "d:/下载/old.msi".to_owned(),
    ];
    export_csv(&reader, &selected, &save_path).expect("导出 CSV");
    let bytes = fs::read(&save_path).expect("读取导出文件");
    // UTF-8 BOM 字节 EF BB BF，且只出现一次。
    assert_eq!(bytes.get(..3), Some(&[0xEFu8, 0xBB, 0xBF][..]));
    let text = String::from_utf8(bytes).expect("导出文件为 UTF-8");
    assert_eq!(text.matches('\u{feff}').count(), 1);
    assert_eq!(
        text,
        "\u{feff}路径,大小(GiB),说明\r\n\"D:\\Docs\\big-doc.bin\",0.15,\"大文件\"\r\n\"C:\\Users\\me\\AppData\\Local\\Temp\\big.tmp\",0.02,\"临时 / 缓存\"\r\n\"D:\\下载\\old.msi\",0.00,\"旧安装包\""
    );
    assert!(
        temp_artifacts(dir.path()).is_empty(),
        "原子写不应残留临时文件"
    );
}

#[test]
fn export_csv_overwrites_existing_file_and_keeps_candidate_order_for_all_selection() {
    let (dir, reader) = seeded_store("export-all");
    let candidates = list_candidates(&reader).expect("读取清理候选");
    assert_eq!(candidates.len(), 12);
    let save_path = dir.path().join("all.csv");
    fs::write(&save_path, "旧内容不会保留").expect("写旧目标文件");

    // 勾选顺序打乱并重复（含大小写变体）；输出仍按候选列表顺序、每项一行。
    let mut selected: Vec<String> = candidates
        .iter()
        .map(|candidate| candidate.path.clone())
        .collect();
    selected.reverse();
    selected.push(candidates[0].path.to_uppercase());
    export_csv(&reader, &selected, &save_path).expect("覆盖导出");

    let text = read_text(&save_path);
    let body = text
        .strip_prefix("\u{feff}路径,大小(GiB),说明\r\n")
        .expect("BOM 与表头");
    let lines: Vec<&str> = body.split("\r\n").collect();
    assert_eq!(lines.len(), candidates.len());
    for (line, candidate) in lines.iter().zip(candidates.iter()) {
        assert!(
            line.starts_with(&format!("\"{}\",", candidate.path)),
            "line={line}"
        );
        assert!(
            line.ends_with(&format!(",\"{}\"", candidate.note)),
            "line={line}"
        );
    }
    assert!(!text.contains("旧内容不会保留"));
    assert!(temp_artifacts(dir.path()).is_empty());
}

#[test]
fn export_csv_rejects_empty_selection_relative_empty_directory_and_missing_parent_without_writing()
{
    let (dir, reader) = seeded_store("export-errors");
    let good_path = dir.path().join("should-not-exist.csv");
    let selected = vec!["D:\\Docs\\big-doc.bin".to_owned()];

    // 空选择 → InvalidData；即使保存路径合法也不写文件。
    let err = export_csv(&reader, &[], &good_path).expect_err("空选择必须报错");
    assert!(matches!(err, SpacelumeError::InvalidData(_)), "err={err}");
    assert!(
        err.to_string().contains("请先选择要导出的清理项"),
        "err={err}"
    );
    assert!(!good_path.exists());

    // 空保存路径。
    let err = export_csv(&reader, &selected, Path::new("")).expect_err("空保存路径必须报错");
    assert!(matches!(err, SpacelumeError::InvalidData(_)), "err={err}");
    assert!(err.to_string().contains("保存路径不能为空"), "err={err}");

    // 相对路径。
    let err = export_csv(&reader, &selected, Path::new("relative-clean.csv"))
        .expect_err("相对路径必须报错");
    assert!(matches!(err, SpacelumeError::InvalidData(_)), "err={err}");
    assert!(err.to_string().contains("绝对路径"), "err={err}");
    assert!(!dir.path().join("relative-clean.csv").exists());

    // 已存在的目录。
    let existing_dir = dir.path().join("existing-dir");
    fs::create_dir(&existing_dir).expect("创建合成子目录");
    let err = export_csv(&reader, &selected, &existing_dir).expect_err("目录必须报错");
    assert!(matches!(err, SpacelumeError::InvalidData(_)), "err={err}");
    assert!(err.to_string().contains("文件夹"), "err={err}");
    assert!(existing_dir.is_dir());
    assert_eq!(fs::read_dir(&existing_dir).expect("列出子目录").count(), 0);

    // 父目录不存在：不创建目录、不写文件。
    let missing_parent = dir.path().join("missing-parent");
    let missing_target = missing_parent.join("clean.csv");
    let err = export_csv(&reader, &selected, &missing_target).expect_err("父目录缺失必须报错");
    assert!(matches!(err, SpacelumeError::InvalidData(_)), "err={err}");
    assert!(err.to_string().contains("父目录"), "err={err}");
    assert!(!missing_parent.exists());
    assert!(!missing_target.exists());
    assert!(!good_path.exists());
    assert!(temp_artifacts(dir.path()).is_empty());
}

#[test]
fn export_csv_rejects_paths_outside_current_candidates_and_keeps_existing_target() {
    let (dir, reader) = seeded_store("export-noncandidate");
    let save_path = dir.path().join("keep-existing.csv");
    fs::write(&save_path, "原内容不能被改坏").expect("写原目标文件");
    let system_windows_file = format!(
        "{}:\\Windows\\System32\\driver.sys",
        char::from(current_system_drive().to_ascii_uppercase())
    );

    for bad in [
        "C:\\Temp\\not-a-candidate.bin".to_owned(), // 不存在/不在候选
        "C:\\Temp\\linked-alias.bin".to_owned(),    // 硬链接别名（bill=0）不在候选
        system_windows_file,                        // 当前系统盘的系统路径被排除
        "C:\\Users\\me\\Documents".to_owned(),      // 目录不在候选
        "D:\\Docs\\big-doc.bin.txt".to_owned(),     // 前缀相近但不相等
        "relative\\path.bin".to_owned(),            // 非盘符绝对路径
        String::new(),                              // 空路径
    ] {
        let err = export_csv(&reader, std::slice::from_ref(&bad), &save_path)
            .expect_err("非候选路径必须报错");
        assert!(
            matches!(err, SpacelumeError::InvalidData(_)),
            "bad={bad} err={err}"
        );
        assert!(
            err.to_string().contains("不在当前清理名单"),
            "bad={bad} err={err}"
        );
        assert_eq!(
            fs::read_to_string(&save_path).expect("读取原文件"),
            "原内容不能被改坏",
            "bad={bad}"
        );
    }
    assert!(temp_artifacts(dir.path()).is_empty());

    // 混合：一个合法 + 一个非法 → 整批拒绝，目标文件保持不变，不写任何行。
    let mixed = vec![
        "D:\\Docs\\big-doc.bin".to_owned(),
        "C:\\Temp\\not-a-candidate.bin".to_owned(),
    ];
    let err = export_csv(&reader, &mixed, &save_path).expect_err("混合非法项必须报错");
    assert!(matches!(err, SpacelumeError::InvalidData(_)), "err={err}");
    assert!(err.to_string().contains("不在当前清理名单"), "err={err}");
    assert_eq!(
        fs::read_to_string(&save_path).expect("读取原文件"),
        "原内容不能被改坏"
    );
    assert!(temp_artifacts(dir.path()).is_empty());

    // 非候选路径也不会创建新目标文件。
    let never_created = dir.path().join("never-created.csv");
    let err = export_csv(
        &reader,
        &["C:\\Temp\\not-a-candidate.bin".to_owned()],
        &never_created,
    )
    .expect_err("非候选路径必须报错");
    assert!(matches!(err, SpacelumeError::InvalidData(_)), "err={err}");
    assert!(!never_created.exists());
}
