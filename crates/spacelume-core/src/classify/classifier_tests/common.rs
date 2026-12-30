//! 分类器测试共享 DSL 与跨主题共用的构造器。

use std::collections::{BTreeMap, HashMap};

use crate::model::ci::{CiMap, ci_eq};
use crate::model::models::{Installed, Preference, RootInfo, Snapshot, Volume};

use super::super::kind::Kind;
use super::super::ownership::{
    EvidenceSource, FolderFacts, IndexedChild, LocalClassifier, Ownership, RailEvidenceRow,
};
use super::super::verified_companions::ClassificationAreas;

pub(super) const VOL: &str = "C:";
pub(super) const ROOT: &str = "C:\\SpacelumeTest\\样本";

// ---------------------------------------------------------------------------
// 合成目录树 DSL
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub(super) struct D {
    pub(super) files: Vec<String>,
    pub(super) dirs: BTreeMap<String, D>,
    /// `rail_game_identify.json` 的 `game_id`（对应 `RailEvidenceRow.marker` 的来源）。
    pub(super) rail: Option<String>,
}

impl D {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn file(mut self, name: &str) -> Self {
        self.files.push(name.to_owned());
        self
    }

    pub(super) fn files(mut self, names: &[&str]) -> Self {
        for n in names {
            self.files.push((*n).to_owned());
        }
        self
    }

    pub(super) fn dir(mut self, name: &str, child: D) -> Self {
        self.dirs.insert(name.to_owned(), child);
        self
    }

    pub(super) fn rail(mut self, id: &str) -> Self {
        self.rail = Some(id.to_owned());
        self
    }
}

#[derive(Clone, Debug)]
pub(super) struct NodeInfo {
    pub(super) files: Vec<String>,
    pub(super) subdirs: Vec<(String, i64)>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Ids {
    pub(super) next: i64,
    pub(super) dir_ids: HashMap<String, i64>,
    pub(super) nodes: HashMap<i64, NodeInfo>,
    pub(super) rail_rows: Vec<RailEvidenceRow>,
}

impl Ids {
    pub(super) fn new() -> Self {
        Self {
            next: 2,
            ..Self::default()
        }
    }
}

pub(super) fn assign(
    ids: &mut Ids,
    node: &D,
    full: &str,
    parent_id: i64,
    parent_name: Option<&str>,
) -> i64 {
    let id = ids.next;
    ids.next += 1;
    ids.dir_ids.insert(full.to_owned(), id);
    let name = crate::model::paths::file_name(full).to_owned();
    let mut files = Vec::new();
    for f in &node.files {
        ids.next += 1;
        files.push(f.clone());
    }
    let mut subdirs = Vec::new();
    for (child_name, child) in &node.dirs {
        let child_full = format!("{full}\\{child_name}");
        let child_id = assign(ids, child, &child_full, id, Some(&name));
        subdirs.push((child_name.clone(), child_id));
    }
    if let (Some(game_id), Some(pn)) = (&node.rail, parent_name)
        && ci_eq(pn, "WeGameApps")
    {
        let has_launcher = node
            .dirs
            .get("WeGameLauncher")
            .map(|w| w.files.iter().any(|f| ci_eq(f, "launcher.exe")))
            .unwrap_or(false);
        ids.rail_rows.push(RailEvidenceRow {
            app_id: id,
            app_parent: parent_id,
            marker: format!("rail:{game_id}"),
            library_name: pn.to_owned(),
            has_launcher,
        });
    }
    ids.nodes.insert(id, NodeInfo { files, subdirs });
    id
}

#[derive(Clone)]
pub(super) struct MemoryEvidence {
    pub(super) nodes: HashMap<i64, NodeInfo>,
}

impl EvidenceSource for MemoryEvidence {
    /// `EvidenceSource::evidence_below` 的内存实现：
    /// 从 `folder` 起逐级按名（CI）下钻；非末项必须存在且为目录，末项必须是该目录下的文件。
    fn evidence_below(&self, folder_id: i64, members: &[&str]) -> bool {
        if members.is_empty() {
            return false;
        }
        let mut cur = folder_id;
        for (i, member) in members.iter().enumerate() {
            let Some(node) = self.nodes.get(&cur) else {
                return false;
            };
            if i + 1 == members.len() {
                return node.files.iter().any(|f| ci_eq(f, member));
            }
            let Some((_, id)) = node.subdirs.iter().find(|(n, _)| ci_eq(n, member)) else {
                return false;
            };
            cur = *id;
        }
        false
    }
}

#[derive(Debug, Default)]
pub(super) struct Output {
    pub(super) files: HashMap<String, Ownership>,
    pub(super) folders: HashMap<String, FolderFacts>,
}

impl Output {
    pub(super) fn own(&self, rel: &str) -> &Ownership {
        let p = format!("{ROOT}\\{rel}");
        self.files.get(&p).unwrap_or_else(|| {
            panic!(
                "缺少文件归属 {rel}; 已有：{:#?}",
                self.files.keys().collect::<Vec<_>>()
            )
        })
    }

    pub(super) fn folder(&self, rel: &str) -> &FolderFacts {
        let p = format!("{ROOT}\\{rel}");
        self.folders
            .get(&p)
            .unwrap_or_else(|| panic!("缺少目录事实 {rel}"))
    }
}

pub(super) struct Prepared {
    pub(super) ids: Ids,
    pub(super) classifier: LocalClassifier,
}

pub(super) fn prepare(
    tree: &D,
    apps: Vec<Installed>,
    prefs: &CiMap<Preference>,
    areas: Option<ClassificationAreas>,
) -> Prepared {
    let mut ids = Ids::new();
    let mut top = Vec::new();
    let root_name = "样本".to_owned();
    for (name, child) in &tree.dirs {
        let full = format!("{ROOT}\\{name}");
        let id = assign(&mut ids, child, &full, 1, Some(&root_name));
        top.push((name.clone(), id));
    }
    ids.nodes.insert(
        1,
        NodeInfo {
            files: tree.files.clone(),
            subdirs: top,
        },
    );
    let snapshot = Snapshot {
        apps,
        ..Snapshot::default()
    };
    let volume = Volume {
        id: VOL.to_owned(),
        root: "C:\\".to_owned(),
        online: true,
        generation: 1,
        whole: true,
        ..Volume::default()
    };
    let mut classifier = LocalClassifier::new(&snapshot, &volume, ROOT, prefs, &[], areas.as_ref())
        .expect("分类器构造成功");
    classifier.load_game_evidence(ids.rail_rows.clone());
    classifier.use_evidence(Box::new(MemoryEvidence {
        nodes: ids.nodes.clone(),
    }));
    Prepared { ids, classifier }
}

pub(super) fn walk(
    classifier: &mut LocalClassifier,
    node: &D,
    full: &str,
    parent_fact: &FolderFacts,
    ids: &Ids,
    out: &mut Output,
) {
    for (name, child) in &node.dirs {
        let child_full = format!("{full}\\{name}");
        let id = ids.dir_ids[&child_full];
        let mut children_index: Vec<IndexedChild> = Vec::new();
        for (sub_name, sub_id) in &ids.nodes[&id].subdirs {
            children_index.push(IndexedChild {
                id: *sub_id,
                tag: 0,
                bill: 0,
                key: format!("dir:{child_full}\\{sub_name}"),
                name: sub_name.clone(),
                marker: String::new(),
                folder: true,
            });
        }
        for f in &child.files {
            children_index.push(IndexedChild {
                id: 0,
                tag: 0,
                bill: 0,
                key: format!("file:{child_full}\\{f}"),
                name: f.clone(),
                marker: String::new(),
                folder: false,
            });
        }
        let mut fact = FolderFacts {
            id,
            parent: parent_fact.id,
            path: child_full.clone(),
            key: format!("dir:{child_full}"),
            ..FolderFacts::default()
        };
        classifier.decide_folder(&mut fact, Some(parent_fact), &children_index);
        out.folders.insert(child_full.clone(), fact.clone());
        for f in &child.files {
            let idx = IndexedChild {
                id: 0,
                tag: 0,
                bill: 0,
                key: format!("file:{child_full}\\{f}"),
                name: f.clone(),
                marker: String::new(),
                folder: false,
            };
            let o = classifier.decide_file(&mut fact, &idx);
            out.files.insert(format!("{child_full}\\{f}"), o);
        }
        out.folders.insert(child_full.clone(), fact.clone());
        walk(classifier, child, &child_full, &fact, ids, out);
    }
}

pub(super) fn run_prepared(mut prepared: Prepared, tree: &D) -> Output {
    let root_fact = FolderFacts {
        id: 1,
        parent: 0,
        path: ROOT.to_owned(),
        key: "dir:root".to_owned(),
        ..FolderFacts::default()
    };
    let mut out = Output::default();
    walk(
        &mut prepared.classifier,
        tree,
        ROOT,
        &root_fact,
        &prepared.ids,
        &mut out,
    );
    out
}

pub(super) fn run(
    tree: &D,
    apps: Vec<Installed>,
    prefs: &CiMap<Preference>,
    areas: Option<ClassificationAreas>,
) -> Output {
    let prepared = prepare(tree, apps, prefs, areas);
    run_prepared(prepared, tree)
}

pub(super) fn app(id: &str, name: &str, publisher: &str, exe: &str, kind: &str) -> Installed {
    Installed {
        id: id.to_owned(),
        name: name.to_owned(),
        publisher: publisher.to_owned(),
        exe: format!("{ROOT}\\{exe}"),
        kind: kind.to_owned(),
        source: "测试登记".to_owned(),
        ..Installed::default()
    }
}

pub(super) fn with_root(mut a: Installed, rel: &str, role: &str, source: &str) -> Installed {
    a.roots.push(RootInfo {
        path: format!("{ROOT}\\{rel}"),
        vol_id: VOL.to_owned(),
        role: role.to_owned(),
        source: source.to_owned(),
        ..RootInfo::default()
    });
    a
}

pub(super) fn test_areas(tree: &D, profile_rel: &str) -> ClassificationAreas {
    let _ = tree;
    let mut a = ClassificationAreas::new(
        Some(&format!("{ROOT}\\{profile_rel}")),
        Some(&format!("{ROOT}\\ProgramData")),
        Some(&format!("{ROOT}\\Program Files")),
    );
    a.windows = "C:\\Windows".to_owned();
    a.temp = "C:\\Temp".to_owned();
    a
}

pub(super) const CAT_GAME: &str = Kind::GAME;
pub(super) const CAT_APP: &str = Kind::APP;
pub(super) const CAT_PROJECT: &str = Kind::PROJECT;
pub(super) const CAT_PHOTO: &str = Kind::PHOTO;
pub(super) const CAT_VIDEO: &str = Kind::VIDEO;
pub(super) const CAT_MUSIC: &str = Kind::MUSIC;
pub(super) const CAT_AI: &str = Kind::AI_MODELS;
pub(super) const CAT_DATA: &str = Kind::DATA_FILES;
pub(super) const CAT_DOCS: &str = Kind::DOCS;
pub(super) const CAT_PENDING: &str = Kind::PENDING;
pub(super) const CAT_DOWNLOADS: &str = Kind::DOWNLOADS;
pub(super) const CAT_ARCHIVE: &str = Kind::ARCHIVE;

// 跨主题共用构造器：WeGame 游戏目录（wegame / matrix 共用）。
pub(super) fn wegame_game(id: &str) -> D {
    D::new()
        .rail(id)
        .dir("rail_files", D::new().file("rail_game_identify.json"))
        .dir("WeGameLauncher", D::new().file("launcher.exe"))
        .dir("Content", D::new().file("assets.pak"))
        .dir("Saves", D::new().file("player.sav"))
}

// 跨主题共用构造器：产品目录样本树与登记应用（product / evidence 共用）。
pub(super) fn product_tree() -> D {
    let hex_a = "a".repeat(32);
    let hex_b = "b".repeat(32);
    let hex_c = "c".repeat(32);
    D::new()
        .dir("BrownDust2Starter", D::new().file("BrownDust2Starter.exe"))
        .dir(
            "CloudMusic",
            D::new()
                .file("cloudmusic.exe")
                .file("cloudmusic.dll")
                .dir("package", D::new().file("ui.png")),
        )
        .dir(
            "Hypergryph Launcher",
            D::new().file("Launcher.exe").dir(
                "games",
                D::new().dir(
                    "Arknights Endfield",
                    D::new()
                        .file("Endfield.exe")
                        .file("UnityPlayer.dll")
                        .dir("Endfield_Data", D::new().file("base.pak")),
                ),
            ),
        )
        .dir(
            "Neverness To Everness",
            D::new().dir("hd", D::new().file("content.pak")),
        )
        .dir(
            "SilverPalaceLauncherCN",
            D::new().file("Launcher.exe").dir(
                "Silver Palace",
                D::new()
                    .file("SilverPalaceClient.exe")
                    .dir("Engine", D::new().file("core.dll")),
            ),
        )
        .dir(
            "Browndust2",
            D::new().dir(
                "BrownDust2_173",
                D::new()
                    .file("BrownDust II.exe")
                    .file("UnityPlayer.dll")
                    .dir(
                        "BrownDust II_Data",
                        D::new()
                            .file("画面.png")
                            .dir("Managed", D::new().file("Game.dll")),
                    ),
            ),
        )
        .dir(
            "Gamfs_BrownDust II",
            D::new()
                .dir(&hex_a, D::new().file("data"))
                .dir(&hex_b, D::new().file("data"))
                .dir(&hex_c, D::new().file("data")),
        )
        .dir(
            "其他位置",
            D::new().dir(
                "cloudmusic",
                D::new().dir(
                    "Cache",
                    D::new().files(&[
                        "模拟.uc",
                        "模拟.uc.idx",
                        "模拟.uc.info",
                        "我的歌.mp3",
                        "私人.ncm",
                        "保留.dat",
                    ]),
                ),
            ),
        )
        .dir(
            "文档",
            D::new()
                .dir("异环", D::new().file("备忘录.txt"))
                .dir(
                    "CloudMusic",
                    D::new()
                        .file("notes.md")
                        .dir("Cache", D::new().file("报告.pdf")),
                )
                .dir("BrownDust2", D::new().file("影片.mov"))
                .dir("Gamfs_BrownDust II", D::new().file("notes.txt"))
                .dir("Silver Palace", D::new().file("攻略.txt"))
                .dir("Hypergryph Launcher", D::new().file("Launcher.exe")),
        )
        .dir(
            "开发样本",
            D::new().dir(".git", D::new()).dir(
                "CloudMusic",
                D::new().file("cloudmusic.exe").file("cloudmusic.dll"),
            ),
        )
        .dir(
            "Browndsut2",
            D::new()
                .file("BrownDust2.exe")
                .file("UnityPlayer.dll")
                .dir("BrownDust2_Data", D::new()),
        )
        .dir(
            "独立设计工具",
            D::new()
                .file("UnityPlayer.dll")
                .dir("Editor_Data", D::new()),
        )
}

pub(super) fn product_apps() -> Vec<Installed> {
    vec![
        with_root(
            app(
                "app:brown",
                "BrownDust2",
                "Neowiz",
                "BrownDust2Starter\\BrownDust2Starter.exe",
                "桌面应用",
            ),
            "BrownDust2Starter",
            "应用本体",
            "本机安装登记",
        ),
        app(
            "app:music",
            "网易云音乐",
            "网易公司",
            "CloudMusic\\cloudmusic.exe",
            "桌面应用",
        ),
        with_root(
            app(
                "app:hyper",
                "鹰角启动器",
                "Hypergryph",
                "Hypergryph Launcher\\Launcher.exe",
                "桌面应用",
            ),
            "Hypergryph Launcher",
            "应用本体",
            "本机安装登记",
        ),
        with_root(
            app(
                "app:nte",
                "异环",
                "Perfect World",
                "Neverness To Everness\\NTELauncher.exe",
                "桌面应用",
            ),
            "Neverness To Everness",
            "应用本体",
            "本机安装登记",
        ),
        with_root(
            app(
                "app:silver",
                "白银之城",
                "HappyElements",
                "SilverPalaceLauncherCN\\Launcher.exe",
                "桌面应用",
            ),
            "SilverPalaceLauncherCN",
            "应用本体",
            "本机安装登记",
        ),
    ]
}
