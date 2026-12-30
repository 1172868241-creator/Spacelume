//! 证据与平台加载：游戏/包证据装载器、审核规则覆盖、附加关联与平台库加载器。

use crate::model::ci::{CiMap, ci_eq};
use crate::model::models::{Installed, Snapshot, Volume};

use super::super::kind::Kind;
use super::super::launcher_libraries::{PlatformLocation, PlatformMember};
use super::super::ownership::{FolderFacts, LocalClassifier, RailEvidenceRow};
use super::common::*;

// ---------------------------------------------------------------------------
// 证据装载器（SQL 数据形状）+ 偏好覆盖 + 已核实程序的附加测试
// ---------------------------------------------------------------------------

#[test]
fn game_evidence_requires_launcher_or_registered_wegame() {
    let rows = [
        RailEvidenceRow {
            app_id: 2,
            app_parent: 20,
            marker: "rail:711".into(),
            library_name: "WeGameApps".into(),
            has_launcher: false,
        },
        RailEvidenceRow {
            app_id: 3,
            app_parent: 21,
            marker: "rail:713".into(),
            library_name: "OtherLib".into(),
            has_launcher: false,
        },
        RailEvidenceRow {
            app_id: 4,
            app_parent: 22,
            marker: "rail:714".into(),
            library_name: "OtherLib".into(),
            has_launcher: true,
        },
        RailEvidenceRow {
            app_id: 5,
            app_parent: 23,
            marker: "rail:715".into(),
            library_name: "Games".into(),
            has_launcher: false,
        },
    ];
    // 未登记 WeGame：只有带 launcher 的行生效
    let snapshot = Snapshot::default();
    let volume = Volume {
        id: VOL.to_owned(),
        root: "C:\\".to_owned(),
        ..Volume::default()
    };
    let mut c = LocalClassifier::new(&snapshot, &volume, ROOT, &CiMap::new(), &[], None).unwrap();
    c.load_game_evidence(rows.to_vec());
    assert_eq!(c.games.get(&3), None);
    assert_eq!(c.games.get(&2), None);
    assert_eq!(c.games.get(&4).map(String::as_str), Some("714"));
    assert_eq!(c.games.get(&5), None);
    assert!(!c.libraries.contains(&22));

    // 已登记 WeGame：WeGameApps 库下无 launcher 的行也生效，并登记 library
    let apps = vec![app("wg", "WeGame", "Tencent", "", "桌面应用")];
    let snapshot = Snapshot {
        apps,
        ..Snapshot::default()
    };
    let mut c = LocalClassifier::new(&snapshot, &volume, ROOT, &CiMap::new(), &[], None).unwrap();
    c.load_game_evidence(rows.to_vec());
    assert_eq!(c.games.get(&2).map(String::as_str), Some("711"));
    assert_eq!(c.games.get(&4).map(String::as_str), Some("714"));
    assert!(c.libraries.contains(&20));
    // 非 WeGameApps 库即使有 launcher 也不算 WeGame 游戏库
    assert!(!c.libraries.contains(&22));
    // 无 launcher 且非 WeGameApps：跳过
    assert_eq!(c.games.get(&3), None);
    assert_eq!(c.games.get(&5), None);
}

#[test]
fn package_evidence_prefers_registered_title_and_framework_ownership() {
    use super::super::package_evidence::PackageEvidenceRow;
    let snapshot = Snapshot {
        apps: vec![Installed {
            id: "msix:Vendor.App_123".into(),
            name: "显示名".into(),
            ..Installed::default()
        }],
        ..Snapshot::default()
    };
    let volume = Volume {
        id: VOL.to_owned(),
        root: "C:\\".to_owned(),
        ..Volume::default()
    };
    let mut c = LocalClassifier::new(&snapshot, &volume, ROOT, &CiMap::new(), &[], None).unwrap();
    c.load_package_evidence(vec![
        PackageEvidenceRow {
            id: 77,
            family: "Vendor.App_123".into(),
            title: "系统标题".into(),
            role: "应用包".into(),
            dir: format!("{ROOT}\\App"),
        },
        PackageEvidenceRow {
            id: 78,
            family: "Vendor.Framework_9".into(),
            title: "框架标题".into(),
            role: "应用框架".into(),
            dir: format!("{ROOT}\\Fw"),
        },
    ]);
    // 直接调用 decide_folder：包根应覆盖为登记应用/框架（即使没有已知登记规则）
    let mut f = FolderFacts {
        id: 77,
        parent: 1,
        path: format!("{ROOT}\\App"),
        key: "dir:app".into(),
        ..FolderFacts::default()
    };
    let mut fw = FolderFacts {
        id: 78,
        parent: 1,
        path: format!("{ROOT}\\Fw"),
        key: "dir:fw".into(),
        ..FolderFacts::default()
    };
    // package_roots 命中时：不带 parent 也能决定边界（parent=None → 不进入 Detect）
    c.decide_folder(&mut f, None, &[]);
    assert!(f.protect);
    let b = f.boundary.as_ref().unwrap();
    assert_eq!(b.category, CAT_APP);
    assert_eq!(b.owner, "msix:Vendor.App_123");
    assert_eq!(b.title, "显示名");
    assert_eq!(b.role, "应用包");
    assert_eq!(b.origin, format!("{ROOT}\\App"));
    assert_eq!(
        b.reason,
        "Windows 当前账户的包族与实际安装位置一致，硬链接按实体去重"
    );

    c.decide_folder(&mut fw, None, &[]);
    let b = fw.boundary.as_ref().unwrap();
    assert_eq!(b.category, Kind::SHARED);
    assert_eq!(b.owner, "framework:Vendor.Framework_9");
    assert_eq!(b.title, "框架标题");
    assert!(fw.protect);
}

#[test]
fn review_rules_subtree_override_and_extra_linkage() {
    use super::super::ownership::ReviewRule;
    let tree = D::new()
        .dir(
            "QQMusicCache",
            D::new().files(&["未知.dat", "stream.cache"]),
        )
        .dir(
            "项目根",
            D::new().file("a.txt").dir("子目录", D::new().file("b.txt")),
        );
    let apps = vec![app(
        "qq",
        "QQ 音乐",
        "",
        "应用程序\\QQ 音乐\\QQMusic.exe",
        "桌面应用",
    )];
    let volume = Volume {
        id: VOL.to_owned(),
        root: "C:\\".to_owned(),
        ..Volume::default()
    };
    // 1) 规则：QQMusicCache\未知.dat → 文档/个人资料；另一个卷（大小写不同）的规则应被忽略
    let rules = vec![
        ReviewRule {
            volume: VOL.into(),
            key: format!("file:{ROOT}\\QQMusicCache\\未知.dat"),
            kind: CAT_DOCS.into(),
            owner: "my-doc".into(),
            title: "私人资料".into(),
            role: "私人资料".into(),
            association: "assoc-1".into(),
            origin: "人工".into(),
            ..ReviewRule::default()
        },
        ReviewRule {
            volume: "X:".into(),
            key: format!("file:{ROOT}\\QQMusicCache\\stream.cache"),
            kind: CAT_DOCS.into(),
            owner: "wrong-volume".into(),
            ..ReviewRule::default()
        },
    ];
    let ids = {
        let mut ids = Ids::new();
        for (name, child) in &tree.dirs {
            let full = format!("{ROOT}\\{name}");
            assign(&mut ids, child, &full, 1, Some("样本"));
        }
        ids
    };
    let snapshot = Snapshot {
        apps,
        ..Snapshot::default()
    };
    let mut classifier =
        LocalClassifier::new(&snapshot, &volume, ROOT, &CiMap::new(), &rules, None).unwrap();
    classifier.use_evidence(Box::new(MemoryEvidence {
        nodes: ids.nodes.clone(),
    }));
    let mut out = Output::default();
    let root_fact = FolderFacts {
        id: 1,
        parent: 0,
        path: ROOT.to_owned(),
        key: "dir:root".into(),
        ..FolderFacts::default()
    };
    walk(&mut classifier, &tree, ROOT, &root_fact, &ids, &mut out);
    let doc = out.own("QQMusicCache\\未知.dat");
    assert_eq!(doc.category, CAT_DOCS);
    assert_eq!(doc.owner, "my-doc");
    assert_eq!(doc.title, "私人资料");
    assert_eq!(doc.role, "私人资料");
    assert_eq!(doc.reason, "人工确认 · 仅此对象");
    assert_eq!(doc.origin, format!("{ROOT}\\QQMusicCache\\未知.dat"));
    // 归属合并：关联 = rule.association | prior.related | prior.owner（仅当与规则 owner 不同）
    assert_eq!(doc.related, "assoc-1|qq|qq-pending:qq");
    // 规则只按 key 精确匹配：同目录其它文件仍按 QQ 音乐缓存归类
    let stream = out.own("QQMusicCache\\stream.cache");
    assert_eq!(stream.owner, "qq");
    assert_eq!(stream.role, "音乐缓存（只读）");
    // 另一个卷的规则不生效
    assert_ne!(stream.owner, "wrong-volume");
}

#[test]
fn platform_loader_detects_hypergryph_clients_and_www_tree() {
    use super::super::launcher_libraries::is_game_web_tree;
    let tree = product_tree().dir(
        "WebGames",
        D::new().file("Game.exe").file("nw.dll").dir(
            "www",
            D::new()
                .dir("js", D::new())
                .dir("data", D::new())
                .dir("img", D::new())
                .dir("audio", D::new())
                .file("index.html")
                .file("package.json"),
        ),
    );
    let mut ids = Ids::new();
    let mut top = Vec::new();
    for (name, child) in &tree.dirs {
        let full = format!("{ROOT}\\{name}");
        let id = assign(&mut ids, child, &full, 1, Some("样本"));
        top.push((name.clone(), id));
    }
    ids.nodes.insert(
        1,
        NodeInfo {
            files: tree.files.clone(),
            subdirs: top.clone(),
        },
    );
    let snapshot = Snapshot {
        apps: product_apps(),
        ..Snapshot::default()
    };
    let volume = Volume {
        id: VOL.to_owned(),
        root: "C:\\".to_owned(),
        online: true,
        ..Volume::default()
    };
    let mut classifier =
        LocalClassifier::new(&snapshot, &volume, ROOT, &CiMap::new(), &[], None).unwrap();
    classifier.use_evidence(Box::new(MemoryEvidence {
        nodes: ids.nodes.clone(),
    }));
    // 平台位置行：名称命中的目录（games / www / ...）
    let mut locations = Vec::new();
    for (name, id) in &top {
        if ci_eq(name, "www") {
            locations.push(PlatformLocation {
                id: *id,
                parent: 1,
                name: name.clone(),
                path: format!("{ROOT}\\{name}"),
            });
        }
    }
    // 组装真实父子：games 在 Hypergryph Launcher 下，www 在 WebGames 下
    let mut locs = Vec::new();
    for (full, id) in &ids.dir_ids {
        let name = crate::model::paths::file_name(full);
        if ci_eq(name, "games") || ci_eq(name, "www") {
            let parent_path = crate::model::paths::directory_name(full).unwrap_or("");
            let parent_id = *ids.dir_ids.get(parent_path).unwrap_or(&1);
            locs.push(PlatformLocation {
                id: *id,
                parent: parent_id,
                name: name.to_owned(),
                path: full.clone(),
            });
        }
    }
    assert_eq!(locs.len(), 2, "locations={locs:?}");
    locations.clear();
    let nodes = ids.nodes.clone();
    classifier.load_platforms(&locs, move |dir_id: i64| {
        let Some(node) = nodes.get(&dir_id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (name, id) in &node.subdirs {
            out.push(PlatformMember {
                id: *id,
                name: name.clone(),
                is_dir: true,
            });
        }
        for f in &node.files {
            out.push(PlatformMember {
                id: 0,
                name: f.clone(),
                is_dir: false,
            });
        }
        out
    });
    // 鹰角启动器已登记：games 被认作游戏库，其中 Arknights Endfield 经结构核验 → 游戏本体（平台内独立作品）
    let mut out = Output::default();
    let root_fact = FolderFacts {
        id: 1,
        parent: 0,
        path: ROOT.to_owned(),
        key: "dir:root".into(),
        ..FolderFacts::default()
    };
    walk(&mut classifier, &tree, ROOT, &root_fact, &ids, &mut out);
    let games = out.folder("Hypergryph Launcher\\games");
    let gb = games.boundary.as_ref().unwrap();
    assert_eq!(gb.role, "平台公共组件");
    assert_eq!(gb.category, CAT_GAME);
    assert_eq!(gb.reason, "鹰角启动器 · 游戏库中的独立作品分别计量");
    assert_eq!(gb.owner, "app:hyper");
    let endfield = out.folder("Hypergryph Launcher\\games\\Arknights Endfield");
    let eb = endfield.boundary.as_ref().unwrap();
    assert_eq!(eb.category, CAT_GAME);
    assert_eq!(eb.title, "明日方舟：终末地");
    assert_eq!(eb.role, "游戏本体");
    assert_eq!(eb.reason, "鹰角启动器 · 游戏主程序、引擎与专用数据目录匹配");
    assert_eq!(eb.related, "app:hyper");
    assert!(endfield.protect);
    let pak = out.own("Hypergryph Launcher\\games\\Arknights Endfield\\Endfield_Data\\base.pak");
    assert_eq!(pak.title, "明日方舟：终末地");

    // NW.js 打包游戏（www 结构验证）→ WebGames 判为独立游戏
    let web = out.folder("WebGames");
    let wb = web.boundary.as_ref().unwrap();
    assert_eq!(wb.category, CAT_GAME);
    assert_eq!(wb.title, "WebGames");
    assert_eq!(wb.role, "独立游戏");
    assert_eq!(wb.reason, "打包的 NW.js 客户端、数据与音画资源结构");
    assert_eq!(out.own("WebGames\\Game.exe").category, CAT_GAME);
    let www_dir = ids.dir_ids[&format!("{ROOT}\\WebGames\\www")];
    let _ = www_dir;
    let tree_set: crate::model::ci::CiSet =
        ["index.html", "js", "data", "img", "audio", "package.json"]
            .iter()
            .map(|s| s.to_string())
            .collect();
    assert!(is_game_web_tree(&tree_set));
}
