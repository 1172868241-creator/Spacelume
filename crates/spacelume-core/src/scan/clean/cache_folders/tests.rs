//! `cache_folders.rs` 的纯规则与 SQL 汇总测试（全部合成数据，不触碰真实磁盘）。

use super::*;
use crate::store::Store;
use rusqlite::params;

fn row(path: &str, bytes: u64, files: u64) -> FolderRow {
    FolderRow {
        path: path.to_owned(),
        bytes,
        files,
    }
}

fn classify(path: &str) -> Option<(&'static str, &'static str)> {
    classify_cache_folder(path)
}

#[test]
fn temp_names_match_whole_word_but_not_templates_or_attempt() {
    for path in [
        "C:\\Users\\me\\AppData\\Local\\Temp",
        "D:\\Temp1",
        "D:\\Temp_clean",
        "D:\\Temporary",
        "D:\\work\\my_temp",
    ] {
        let result = classify(path).expect(path);
        assert_eq!(result.0, KIND_TEMP, "path={path}");
        assert_eq!(result.1, NOTE_TEMP);
    }
    // 盘根 Windows 目录下的 Temp/组件临时目录不列为“纯缓存文件夹”。
    assert_eq!(classify("C:\\Windows\\Temp"), None);
    for path in [
        "C:\\Users\\me\\Documents\\Templates",
        "C:\\Users\\me\\Documents\\Templates\\Cache",
        "D:\\Projects\\attempt",
        "D:\\Projects\\tempfile",
        "D:\\Projects\\temporary_notes_archive",
    ] {
        assert!(!is_temp_folder_name(paths::file_name(path)), "path={path}");
    }
    // 缓存目录名本身仍可命中；文档模板目录不会被误判为临时目录。
    assert_eq!(
        classify("C:\\Users\\me\\Documents\\Templates"),
        None,
        "Templates 不是 Temp 也不含 cache token"
    );
}

#[test]
fn cache_names_cover_known_and_generic_cache_directories() {
    for (path, kind) in [
        (
            "C:\\Users\\me\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Cache",
            KIND_BROWSER,
        ),
        (
            "C:\\Users\\me\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Code Cache",
            KIND_BROWSER,
        ),
        (
            "C:\\Users\\me\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Service Worker\\CacheStorage",
            KIND_BROWSER,
        ),
        (
            "C:\\Users\\me\\AppData\\Roaming\\Trae CN\\CachedData",
            KIND_BROWSER,
        ),
        ("C:\\Users\\me\\AppData\\Local\\NVIDIA\\DXCache", KIND_APP),
        ("D:\\Projects\\app\\ml_cache", KIND_APP),
        ("D:\\数据\\缓存", KIND_APP),
        ("D:\\Projects\\cache_utils", KIND_APP),
        ("D:\\Projects\\Cache_Data", KIND_APP),
        ("C:\\Users\\me\\AppData\\Local\\npm-cache", KIND_PACKAGE),
        ("C:\\Users\\me\\AppData\\Local\\pip\\Cache", KIND_PACKAGE),
        ("C:\\Users\\me\\AppData\\Local\\uv\\cache", KIND_PACKAGE),
        (
            "C:\\Users\\me\\AppData\\Local\\node-gyp\\Cache",
            KIND_PACKAGE,
        ),
        ("D:\\tools\\go\\modcache", KIND_PACKAGE),
        ("D:\\tools\\go-cache", KIND_PACKAGE),
        ("D:\\tools\\sccache-cache", KIND_PACKAGE),
        ("D:\\tools\\sccache", KIND_PACKAGE),
        (
            "D:\\DeepSeek Harness\\.pnpm-store-clean\\cache",
            KIND_PACKAGE,
        ),
        (
            "C:\\Users\\me\\AppData\\Roaming\\WeMeet\\WebkitCacheData\\3_cache_1",
            KIND_BROWSER,
        ),
        (
            "C:\\Users\\me\\AppData\\Roaming\\Netease\\UU\\webview2cache",
            KIND_BROWSER,
        ),
    ] {
        let result = classify(path).unwrap_or_else(|| panic!("应命中：{path}"));
        assert_eq!(result.0, kind, "path={path}");
    }
    for path in [
        "C:\\Users\\me\\Documents\\project",
        "C:\\Users\\me\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Bookmarks",
        "C:\\Users\\me\\__pycache__",
        "D:\\work\\showcase",
    ] {
        assert_eq!(classify(path), None, "不应命中：{path}");
    }
}

#[test]
fn programdata_package_cache_is_excluded_but_other_app_caches_remain() {
    assert_eq!(classify("C:\\ProgramData\\Package Cache"), None);
    assert_eq!(classify("D:\\ProgramData\\Package Cache"), None);
    assert_eq!(
        classify("C:\\Users\\me\\AppData\\Local\\Package Cache"),
        None
    );
    // 不是安装器缓存位置（ProgramData / AppData\Local）的同名目录仍按应用缓存显示。
    assert_eq!(
        classify("D:\\Apps\\Package Cache").map(|result| result.0),
        Some(KIND_APP)
    );
}

#[test]
fn excludes_system_windows_game_maps_and_webcache_database() {
    for path in [
        "C:\\Windows\\WinSxS\\Temp",
        "C:\\Windows\\assembly\\temp",
        "D:\\Windows\\Temp",
        "C:\\Users\\me\\AppData\\Local\\Microsoft\\Windows\\WebCache",
        "E:\\SteamLibrary\\steamapps\\common\\Counter-Strike Global Offensive\\game\\csgo\\maps\\prefabs\\de_cache",
    ] {
        assert_eq!(classify(path), None, "path={path}");
    }
    // 游戏内嵌浏览器缓存仍保留（属于可重建缓存，路径不含 maps）。
    assert_eq!(
        classify("E:\\SteamLibrary\\steamapps\\common\\World of Warships\\profile\\cef_cache")
            .map(|result| result.0),
        Some(KIND_BROWSER)
    );
    // 非 Windows 根的普通 Temp 仍命中。
    assert_eq!(
        classify("C:\\Users\\me\\AppData\\Local\\Temp").map(|result| result.0),
        Some(KIND_TEMP)
    );
}

#[test]
fn selection_filters_threshold_dedups_nested_and_sorts_by_size() {
    let min = CACHE_FOLDER_MIN_BYTES;
    assert_eq!(min, 20 * 1024 * 1024);
    let rows = vec![
        row("C:\\Users\\me\\AppData\\Local\\Temp", min * 4, 20),
        row("C:\\Users\\me\\AppData\\Local\\Temp\\sscache", min * 2, 4),
        row(
            "C:\\Users\\me\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Cache",
            min * 3,
            9,
        ),
        row(
            "C:\\Users\\me\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Cache\\Cache_Data",
            min * 3,
            8,
        ),
        row("D:\\Apps\\small_cache", min - 1, 1),
        row("C:\\Windows\\Temp", min * 20, 99),
        row("E:\\Games\\maps\\de_cache", min * 20, 99),
        row("D:\\Apps\\templates", min * 10, 99),
        row("C:\\ProgramData\\Package Cache", min * 10, 10),
        row("D:\\Apps\\b_cache", min, 2),
        row("D:\\Apps\\a_cache", min, 1),
    ];
    let selected = select_cache_folders(&rows);
    let paths: Vec<&str> = selected.iter().map(|folder| folder.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "C:\\Users\\me\\AppData\\Local\\Temp",
            "C:\\Users\\me\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Cache",
            "D:\\Apps\\a_cache",
            "D:\\Apps\\b_cache",
        ]
    );
    assert_eq!(selected[0].files, 20);
    assert_eq!(selected[0].bytes, min * 4);
    assert_eq!(selected[0].kind, KIND_TEMP);
    assert_eq!(selected[1].kind, KIND_BROWSER);
    assert_eq!(selected[2].kind, KIND_APP);
}

#[test]
fn load_folder_rows_reads_only_online_head_directories() {
    let store = Store::open_in_memory().expect("内存库");
    store
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO scan(g,vol,root,full) VALUES(1,'C:','C:\\',1), (2,'D:','D:\\',1), (3,'E:','E:\\',1)",
                [],
            )?;
            conn.execute(
                "INSERT INTO head(vol,g) VALUES('C:',1),('D:',2)",
                [],
            )?;
            // C: 目录行（Temp），大小由 roll 汇总；D: 另一卷同名 Temp；E: 无 head 不应读取。
            for (g, n, name, dir) in [
                (1_i64, 2_i64, "Temp", "C:\\Users\\me\\AppData\\Local\\Temp"),
                (2, 2, "Temp", "D:\\Temp"),
                (3, 2, "Temp", "E:\\Temp"),
            ] {
                conn.execute(
                    "INSERT INTO entry(g,n,p,depth,name,k,folder,dir,bytes,logical,changed,links,flags,search_alias) \
                     VALUES(?1,?2,1,2,?3,?4,1,?5,NULL,NULL,0,1,0,'')",
                    params![g, n, name, format!("k-{g}"), dir],
                )?;
                conn.execute(
                    "INSERT INTO roll(g,n,t,bytes,logical,files) VALUES(?1,2,1,?2,?2,3)",
                    params![g, 40_i64 * 1024 * 1024],
                )?;
            }
            Ok(())
        })
        .expect("写入合成数据");
    let loaded = store
        .with_conn(|conn| load_folder_rows(conn, &["C:".to_owned(), "D:".to_owned()]))
        .expect("读取目录汇总");
    let mut paths: Vec<&str> = loaded.iter().map(|row| row.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(
        paths,
        vec!["C:\\Users\\me\\AppData\\Local\\Temp", "D:\\Temp"]
    );
    for row in &loaded {
        assert_eq!(row.bytes, 40 * 1024 * 1024);
        assert_eq!(row.files, 3);
    }
}
