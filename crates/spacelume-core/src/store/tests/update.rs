//! 全量 update 落库与只读查询门面契约：快照/发布副本、硬链接计费、
//! 分类汇总、文件分页、搜索、browse_page 与 large_items 参数校验。

use rusqlite::{OptionalExtension, params};

use crate::classify::Kind;
use crate::error::SpacelumeError;
use crate::model::index_pages::NavFrame;
use crate::model::models::{ProgressInfo, Snapshot, Volume};
use crate::model::paths;
use crate::model::search_text::SearchText;
use crate::test_support::TempDir;
use crate::win::CancelToken;
use crate::win::ntfs;

use super::common::*;
use crate::store::db::{ReadStore, Store};
use crate::store::index_queries::{FileQuery, FileSort};
use crate::store::{LARGE_MINIMUM, UpdateRequest, decode_snapshot, large_items};

/// 硬链接核对查询结果行：`(n, name, bill, bytes, changed, links, folder, tag)`。
type HardlinkRow = (i64, String, i64, i64, i64, i64, i64, i64);

// ---------------------------------------------------------------------------
// 全量 Update（合成树落库）→ 分类/应用/文件/搜索/大文件查询
// ---------------------------------------------------------------------------

#[test]
fn full_update_writes_snapshot_and_query_facade_data() {
    let dir = TempDir::new("full");
    let root = root_of(&dir);
    let data = dir.path().to_string_lossy().into_owned();
    let store = Store::open(dir.db_path()).expect("open");
    // 用真实卷 Id，使 MeasureSelf 的卷一致性核对能通过并统计本库占用
    let vol_id = ntfs::volume_at(&root).expect("合成目录所在真实卷").id;
    let disk = Volume {
        id: vol_id.clone(),
        ..base_volume(&root)
    };
    let mut tree = build_tree(&root, &disk, &data);
    let prefs = crate::model::ci::CiMap::new();
    let source = Snapshot {
        volumes: vec![disk.clone()],
        ..Snapshot::default()
    };
    let token = CancelToken::new();
    let mut request = UpdateRequest::new(&vol_id, &prefs, &token);
    // 合成目录挂在临时目录下（非卷根），用 test_root 参数指定本次扫描根。
    request.test_root = Some(&root);
    let reported = std::cell::RefCell::new(Vec::<String>::new());
    let progress = |p: ProgressInfo| reported.borrow_mut().push(p.stage);
    request.progress = Some(&progress);
    // 首次（head=0）自动转全量。
    let result = store
        .update(&source, &mut tree, &request)
        .expect("全量更新");
    assert!(reported.borrow().iter().any(|s| s == "准备归属分析"));
    assert_eq!(result.volumes.len(), 1);
    let v = &result.volumes[0];
    assert_eq!(v.generation, 1);
    assert_eq!(v.revision, 1);
    assert_eq!(v.measured, EXPECTED_V1_MEASURED);
    assert_eq!(v.files, EXPECTED_V1_FILES);
    assert_eq!(v.shared, 0);
    assert_eq!(v.shared_count, 0);
    // 合成根在 %TEMP% 下（路径含 \AppData\），按分类规则「AppData 内文件降级为待确认」，
    // 因此全部文件归「待确认」；分类/归属规则本身由 classify 单测覆盖，这里验证落库与账目。
    assert_eq!(v.pending_bytes, EXPECTED_V1_MEASURED);
    assert_eq!(v.skipped, 0);
    assert!(v.whole);
    assert!(v.index_error.is_none());
    assert!(v.sweep_time > 0);
    assert!(v.last_full > 0);
    assert_eq!(v.last_incremental, 0);
    assert_eq!(v.index_root, root);
    assert!(v.rules_version.starts_with("local-8.3.0-0-"));
    let fp = v.footprint.as_ref().expect("数据目录在卷内应统计自身占用");
    assert!(fp.at > 0);
    assert!(fp.main > 0, "spacelume.db 应记入 main, got {fp:?}");
    assert_eq!(fp.skipped, 0);
    let changes = v.changes.as_ref().expect("首次更新也有对比记录");
    assert!(!changes.comparable, "首代 (before.Generation=0) 不可比较");
    assert_eq!(changes.mode, "完整核对");
    // 分类拆解：按字节降序；文件都在 AppData 下 → 分类全是「待确认」，每个一级目录一个位置桶
    let kinds: Vec<(&str, i64, i64)> = v
        .breakdown
        .iter()
        .map(|p| (p.kind.as_str(), p.bytes, p.files))
        .collect();
    assert_eq!(
        kinds,
        vec![("待确认", BIG, 1), ("待确认", 4000, 2), ("待确认", 1400, 3),],
        "breakdown={:?}",
        v.breakdown
    );
    assert!(v.breakdown[0].owner.starts_with("location:"));
    assert!(paths::same(
        &v.breakdown[0].path,
        &paths::combine(&root, "Temp")
    ));
    assert_eq!(v.breakdown[1].title, "Apps");
    assert_eq!(v.breakdown[2].title, "Docs");
    assert_eq!(v.breakdown.iter().map(|p| p.bytes).sum::<i64>(), v.measured);
    assert_eq!(v.breakdown.iter().map(|p| p.files).sum::<i64>(), v.files);
    assert_eq!(v.other, EXPECTED_V1_MEASURED);
    assert!(result.whole);
    assert!(result.saved > 0);
    assert!(result.duration_ms >= 0);
    assert!(!result.discovery_only);
    assert!(result.warnings.is_empty());
    // 主库快照与返回值一致；scan/head/publication 已落库
    assert_eq!(store.read_snapshot().expect("读主快照"), result);
    store
        .with_conn(|conn| {
            let (checked, stamp, rev, doc): (i64, String, i64, String) = conn.query_row(
                "SELECT checked,stamp,rev,doc FROM scan WHERE g=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            assert_eq!(checked, v.sweep_time);
            assert_eq!(stamp, v.rules_version);
            assert_eq!(rev, 1);
            let scan_doc: Volume = crate::model::models::Info::read(&doc)?;
            assert_eq!(scan_doc.measured, v.measured);
            let h: i64 =
                conn.query_row("SELECT g FROM head WHERE vol=?1", params![vol_id], |r| {
                    r.get(0)
                })?;
            assert_eq!(h, 1);
            let (pvol, pg, prev, pdoc): (String, i64, i64, String) = conn.query_row(
                "SELECT vol,g,rev,doc FROM publication WHERE singleton=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            assert_eq!((pvol.as_str(), pg, prev), (vol_id.as_str(), 1, 1));
            let pub_snap = decode_snapshot(&pdoc)?;
            assert_eq!(pub_snap.saved, result.saved);
            Ok(())
        })
        .expect("核对 scan/head/publication");

    // 硬链接：两条路径同身份，只有 n 较小者计费；属性同步为最新一条（changed=14）
    store
        .with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT n,name,bill,bytes,changed,links,folder,tag FROM entry WHERE g=1 AND k='k-link' ORDER BY n",
            )?;
            let rows: Vec<HardlinkRow> = stmt
                .query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            assert_eq!(rows.len(), 2, "应有两条硬链接路径");
            assert_eq!(rows[0].1, "link1.txt");
            assert!(rows[0].2 > 0, "首个路径承担计费");
            assert_eq!(rows[1].2, 0, "别名路径不计费");
            assert_eq!(rows[0].3, 800);
            assert_eq!(rows[1].3, 800);
            assert_eq!(rows[0].4, 14, "属性同步为最新 changed");
            assert_eq!(rows[1].4, 14);
            assert_eq!(rows[0].5, 2);
            assert_eq!(rows[0].6, 0, "硬链接行是文件");
            assert_eq!(rows[0].7, rows[1].7, "同归属同 tag");
            // search_alias：非基本名写入折叠键，基本名为空串
            let alias_ecran: String = conn.query_row(
                "SELECT search_alias FROM entry WHERE g=1 AND k='k-ecran'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(alias_ecran, SearchText::key("écran.txt"));
            let alias_txt: String = conn.query_row(
                "SELECT search_alias FROM entry WHERE g=1 AND k='k-data'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(alias_txt, "");
            Ok(())
        })
        .expect("核对硬链接行");

    // ---------- 只读连接上的查询 ----------
    let reader = ReadStore::open(dir.db_path()).expect("只读打开");
    let ro_snap = reader.read_snapshot().expect("只读快照");
    assert_eq!(ro_snap.saved, result.saved);
    assert_eq!(reader.head(&vol_id).expect("head"), 1);
    // 分类汇总（单卷 + 跨卷）
    let totals = reader.category_totals(None).expect("分类汇总");
    let got: Vec<(String, i64, i64)> = totals
        .iter()
        .map(|t| (t.kind.clone(), t.bytes, t.files))
        .collect();
    assert_eq!(
        got,
        vec![("待确认".to_owned(), EXPECTED_V1_MEASURED, EXPECTED_V1_FILES)]
    );
    assert_eq!(reader.category_totals(Some(&vol_id)).unwrap().len(), 1);
    assert!(reader.category_totals(Some("Z:")).unwrap().is_empty());
    // 固定分类映射口径：数据库中的 kind 原值 → 展示类别
    assert_eq!(Kind::category("备份与归档"), "备份与归档");
    assert_eq!(Kind::category("待确认"), "其他已用");
    assert_eq!(Kind::category("媒体"), "其他已用");
    // 根目录明细（相当于总览/应用里的每卷归属行）
    let roots = reader.root_rows(1).expect("根明细");
    assert_eq!(
        roots.len(),
        3,
        "每个一级目录各自成为一个待确认作用域: {roots:?}"
    );
    assert_eq!(
        roots.iter().map(|r| r.bytes).sum::<i64>(),
        EXPECTED_V1_MEASURED
    );
    assert_eq!(roots[0].kind, "待确认");
    assert_eq!(
        roots[0].origin,
        paths::combine(&root, "Temp"),
        "最大者排首位"
    );
    assert_eq!(roots[0].bytes, BIG);
    // 按位置 owner 或 related 命中（应用/分类对象位置明细）
    let docs_dir = paths::combine(&root, "Docs");
    let doc_row = roots
        .iter()
        .find(|r| paths::same(&r.origin, &docs_dir))
        .expect("Docs 根行");
    assert_eq!(doc_row.bytes, 1400);
    assert_eq!(doc_row.files, 3);
    let conn_rows = reader.connections(&doc_row.owner).expect("connections");
    assert_eq!(conn_rows.len(), 1);
    assert_eq!(conn_rows[0].bytes, 1400);
    assert_eq!(conn_rows[0].files, 3);
    assert_eq!(conn_rows[0].path, doc_row.origin);
    assert_eq!(conn_rows[0].volume, vol_id);
    // 文件身份明细：硬链接两处位置
    let link_path1 = paths::combine(&paths::combine(&root, "Docs"), "link1.txt");
    let link_path2 = paths::combine(&paths::combine(&root, "Docs"), "link2.txt");
    let link_detail = reader.detail(v, "k-link", &link_path1).expect("硬链接明细");
    assert_eq!(link_detail.bytes, 800);
    assert_eq!(link_detail.files, 1);
    assert!(!link_detail.directory);
    assert_eq!(link_detail.names.len(), 2);
    assert!(
        link_detail
            .names
            .iter()
            .any(|p| paths::same(p, &link_path1))
    );
    assert!(
        link_detail
            .names
            .iter()
            .any(|p| paths::same(p, &link_path2))
    );
    assert_eq!(link_detail.category, "待确认");
    // 目录身份明细：汇总分类/文件数/跳过数，能按路径校验
    let dir_key: String = store
        .with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT k FROM entry WHERE g=1 AND folder=1 AND dir=?1",
                params![docs_dir],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    let folder_detail = reader.detail(v, &dir_key, &docs_dir).expect("目录明细");
    assert!(folder_detail.directory);
    assert_eq!(folder_detail.names, vec![docs_dir.clone()]);
    assert_eq!(folder_detail.bytes, 1400);
    assert_eq!(folder_detail.files, 3);
    // 普通目录自身没有归属边界（tag=0），detail 查询的 LEFT JOIN decision 得到空分类；
    // 它的容量/文件数来自 roll 汇总（子项各自的归属见各文件行）。
    assert_eq!(folder_detail.category, "");
    assert_eq!(folder_detail.owner, "");
    assert!(dir_key.starts_with("C:") || !dir_key.is_empty());
    // 路径不符 → 报错 "原对象已变化，无法继续。"
    assert!(reader.detail(v, "k-link", "C:\\wrong\\path.txt").is_err());

    // 文件列表：跨盘计费文件分页（size / mtime / path 排序 + root 过滤）
    let q_all = FileQuery {
        root: Some(&root),
        min_bytes: 0,
        sort: FileSort::Size,
        limit: 3,
        offset: 0,
        volumes: None,
    };
    let page1 = reader.charged_files(&q_all).expect("文件列表");
    assert_eq!(page1.total, 6);
    assert_eq!(page1.items.len(), 3);
    assert_eq!(page1.items[0].name, "big.zip");
    assert_eq!(page1.items[1].name, "data.bin");
    assert_eq!(page1.items[2].name, "Demo.exe");
    assert!(page1.items.iter().all(|f| paths::is_drive_path(&f.path)));
    assert!(page1.items[0].path.ends_with("big.zip"));
    let page2 = reader
        .charged_files(&FileQuery {
            offset: 3,
            ..q_all.clone()
        })
        .expect("第二页");
    assert_eq!(page2.items.len(), 3);
    assert_eq!(page2.items[0].name, "link1.txt");
    let names: Vec<&str> = page2.items.iter().map(|f| f.name.as_str()).collect();
    assert!(names.contains(&"écran.txt"));
    assert_eq!(
        page1
            .items
            .iter()
            .chain(page2.items.iter())
            .map(|f| f.bytes)
            .sum::<i64>(),
        EXPECTED_V1_MEASURED
    );
    let q_min = FileQuery {
        root: Some(&root),
        min_bytes: 100 * MIB,
        sort: FileSort::Mtime,
        limit: 10,
        offset: 0,
        volumes: None,
    };
    let big_only = reader.charged_files(&q_min).expect("大文件过滤");
    assert_eq!(big_only.total, 1);
    assert_eq!(big_only.items[0].name, "big.zip");
    let by_path = reader
        .charged_files(&FileQuery {
            root: None,
            min_bytes: 0,
            sort: FileSort::Path,
            limit: 10,
            offset: 0,
            volumes: None,
        })
        .expect("按路径排序");
    assert_eq!(by_path.total, 6);
    // 仅 Docs 子目录前缀过滤
    let docs_only = reader
        .charged_files(&FileQuery {
            root: Some(&docs_dir),
            min_bytes: 0,
            sort: FileSort::Size,
            limit: 10,
            offset: 0,
            volumes: None,
        })
        .expect("Docs 过滤");
    assert_eq!(docs_only.total, 3);
    assert_eq!(docs_only.items.iter().map(|f| f.bytes).sum::<i64>(), 1400);
    // 非匹配 root 返回空
    let none_root = reader
        .charged_files(&FileQuery {
            root: Some(&paths::combine(&root, "NoSuchDir")),
            min_bytes: 0,
            sort: FileSort::Size,
            limit: 10,
            offset: 0,
            volumes: None,
        })
        .unwrap();
    assert_eq!(none_root.total, 0);

    // 大文件候选（DB 层，SQL 过滤 + 排序；不访问真实盘）
    store
        .with_conn(|conn| {
            let list = large_items::large_candidates(conn, 1, LARGE_MINIMUM)?;
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].name, "big.zip");
            assert_eq!(list[0].bytes, BIG);
            assert_eq!(list[0].kind, "待确认");
            assert_eq!(
                list[0].path,
                paths::combine(&paths::combine(&root, "Temp"), "big.zip")
            );
            // 下限高于文件大小 → 空；参数校验由 ReadStore::large_items 负责
            assert!(large_items::large_candidates(conn, 1, BIG + 1)?.is_empty());
            Ok(())
        })
        .unwrap();

    // 搜索：应用/对象命中 + 文件/目录名子串命中
    let mut frame = NavFrame {
        size: 20,
        page: 0,
        mode: "search".into(),
        ..NavFrame::default()
    };
    frame.query = "report".into();
    let page = reader
        .search(&frame, &result, &prefs, &token)
        .expect("搜索 report");
    assert!(
        page.items
            .iter()
            .any(|r| r.name == "report.pdf" && r.path == paths::combine(&docs_dir, "report.pdf")),
        "items={:?} total={}",
        page.items,
        page.total
    );
    assert!(page.note.contains("跨盘搜索"));
    assert!(!page.can_accelerate);
    // 非基本名（含重音 É）走 search_alias 折叠匹配：查询小写也能命中
    let mut frame2 = NavFrame {
        size: 20,
        page: 0,
        mode: "search".into(),
        query: "écran".into(),
        ..NavFrame::default()
    };
    let page2 = reader
        .search(&frame2, &result, &prefs, &token)
        .expect("搜索 écran");
    assert!(
        page2.items.iter().any(|r| r.name == "écran.txt"),
        "items={:?}",
        page2.items
    );
    frame2.query = "big".into();
    let page3 = reader
        .search(&frame2, &result, &prefs, &token)
        .expect("搜索 big");
    assert!(
        page3
            .items
            .iter()
            .any(|r| r.name == "big.zip" && !r.directory)
    );
    // 空查询返回空页；带 NUL 的文件名搜索不允许截断（返回对象命中或无文件命中）
    let empty = NavFrame {
        size: 10,
        page: 0,
        mode: "search".into(),
        ..NavFrame::default()
    };
    let none = reader.search(&empty, &result, &prefs, &token).unwrap();
    assert!(none.items.is_empty() && none.total == 0);
    let nul = NavFrame {
        size: 10,
        page: 0,
        mode: "search".into(),
        query: "report\u{0}xyz".into(),
        ..NavFrame::default()
    };
    let nul_page = reader.search(&nul, &result, &prefs, &token).unwrap();
    assert!(!nul_page.items.iter().any(|r| r.name == "report.pdf"));
    // 非法分页参数
    let bad_frame = NavFrame {
        size: 0,
        page: 0,
        mode: "search".into(),
        query: "report".into(),
        ..NavFrame::default()
    };
    assert!(reader.search(&bad_frame, &result, &prefs, &token).is_err());

    // browse_page：按根目录浏览（无隐私过滤）
    let mut browse = NavFrame {
        volume: "C:".into(),
        path: root.clone(),
        key: dir_key_of(&store, &root),
        mode: "folder".into(),
        size: 50,
        page: 0,
        ..NavFrame::default()
    };
    let page = reader
        .browse_page(&mut browse, v, &token)
        .expect("browse root");
    assert_eq!(page.total, 3);
    let names: Vec<&str> = page.items.iter().map(|i| i.name.as_str()).collect();
    for expected in ["Apps", "Docs", "Temp"] {
        assert!(names.contains(&expected), "browse={names:?}");
    }
    assert_eq!(
        page.items.iter().filter_map(|i| i.bytes).sum::<i64>(),
        EXPECTED_V1_MEASURED
    );
    assert!(page.note.contains("全部已计量内容"));
    // 进入 Docs 目录：文件 + 按分类/大小排序
    let mut browse_docs = NavFrame {
        volume: "C:".into(),
        path: docs_dir.clone(),
        key: dir_key_of(&store, &docs_dir),
        mode: "folder".into(),
        size: 50,
        page: 0,
        ..NavFrame::default()
    };
    let docs_page = reader
        .browse_page(&mut browse_docs, v, &token)
        .expect("browse docs");
    assert_eq!(docs_page.total, 3);
    let doc_names: Vec<&str> = docs_page.items.iter().map(|i| i.name.as_str()).collect();
    assert!(doc_names.contains(&"link1.txt"));
    assert!(
        !doc_names.contains(&"link2.txt"),
        "硬链接别名不计费：{doc_names:?}"
    );
    assert!(doc_names.contains(&"report.pdf"));
    assert!(doc_names.contains(&"écran.txt"));
    assert_eq!(
        docs_page.items.iter().filter_map(|i| i.bytes).sum::<i64>(),
        1400
    );

    // ReadStore::large_items 参数校验（真实文件核对不在合成 DB 行上做）
    let bad_large = reader.large_items(v, &(), 1, 0, 10, &token);
    assert!(matches!(bad_large, Err(SpacelumeError::InvalidData(_))));
    let no_online = reader.large_items(
        &Volume {
            generation: 0,
            ..v.clone()
        },
        &(),
        LARGE_MINIMUM,
        0,
        10,
        &token,
    );
    assert!(no_online.is_err());
}

fn dir_key_of(store: &Store, dir: &str) -> String {
    store
        .with_conn(|conn| {
            Ok(conn.query_row(
                "SELECT k FROM entry WHERE g=1 AND folder=1 AND dir=?1 COLLATE NOCASE LIMIT 1",
                params![dir],
                |r| r.get::<_, String>(0),
            )?)
        })
        .expect("目录身份")
}

#[test]
fn cleanup_removes_obsolete_generations_and_preserves_head() {
    let store = Store::open_in_memory().expect("打开内存库");
    store
        .with_conn(|conn| {
            for g in [1, 2, 3] {
                conn.execute(
                    "INSERT INTO scan(g,vol,root,full) VALUES(?1,?2,'C:\\',1)",
                    params![g, if g == 3 { "D:" } else { "C:" }],
                )?;
                conn.execute(
                    "INSERT INTO entry(g,n,p,depth,name,k,folder,dir,bytes,logical,changed,links,flags,search_alias) \
                     VALUES(?1,1,0,0,'C:\\','root',1,'C:\\',NULL,NULL,0,1,0,'')",
                    params![g],
                )?;
                conn.execute(
                    "INSERT INTO roll(g,n,t,bytes,logical,files) VALUES(?1,1,0,10,10,1)",
                    params![g],
                )?;
            }
            conn.execute("INSERT INTO head(vol,g) VALUES('C:',2)", [])?;
            Ok(())
        })
        .expect("写入两代索引");

    store
        .drop_obsolete_generations(&CancelToken::new())
        .expect("清理过期代");

    let (scans, entries, rolls, head): (Vec<i64>, Vec<i64>, Vec<i64>, Option<i64>) = store
        .with_conn(|conn| {
            let scans = conn
                .prepare("SELECT g FROM scan ORDER BY g")?
                .query_map([], |r| r.get::<_, i64>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let entries = conn
                .prepare("SELECT DISTINCT g FROM entry ORDER BY g")?
                .query_map([], |r| r.get::<_, i64>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let rolls = conn
                .prepare("SELECT DISTINCT g FROM roll ORDER BY g")?
                .query_map([], |r| r.get::<_, i64>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            let head = conn
                .query_row("SELECT g FROM head WHERE vol='C:'", [], |r| r.get(0))
                .optional()?;
            Ok((scans, entries, rolls, head))
        })
        .expect("核对清理结果");

    assert_eq!(scans, vec![2]);
    assert_eq!(entries, vec![2]);
    assert_eq!(rolls, vec![2]);
    assert_eq!(head, Some(2));
}
