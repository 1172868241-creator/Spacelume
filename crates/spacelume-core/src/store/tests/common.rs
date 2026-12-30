//! 共享夹具：合成卷/临时根、`FakeTree`（M4 `TreeReader` 的最小替身）、
//! 合成目录树布局 DSL 与基线期望值常量；各主题测试通过 `use super::common::*;` 复用这一份定义。

use crate::error::Result;
use crate::model::models::{ProgressInfo, Volume};
use crate::model::paths;
use crate::test_support::TempDir;
use crate::win::CancelToken;
use crate::win::ntfs;

use crate::store::db::Store;
use crate::store::index_reconciler::TreeSource;
use crate::store::index_writes::EntryRow;

pub(super) const MIB: i64 = 1024 * 1024;
pub(super) const BIG: i64 = 120 * MIB;
pub(super) const GIB: i64 = 1024 * MIB;

pub(super) fn root_of(dir: &TempDir) -> String {
    let raw = dir.path().to_string_lossy().into_owned();
    let normalized = paths::normalize(&raw);
    assert!(
        paths::is_drive_path(&normalized),
        "temp dir should be drive path: {raw}"
    );
    normalized
}

pub(super) fn base_volume(root: &str) -> Volume {
    Volume {
        id: "C:".into(),
        root: paths::root_of(root),
        label: "SYNTH".into(),
        format: "NTFS".into(),
        online: true,
        removable: false,
        total: 10 * GIB,
        free: 6 * GIB,
        available: 6 * GIB,
        cluster: 4096,
        last_seen: 1,
        index_root: root.to_owned(),
        ..Volume::default()
    }
}

// ---------------------------------------------------------------------------
// 合成目录树（FakeTree = M4 TreeReader 的最小替身）与布局
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(super) struct FakeChild {
    id: i64,
    pub(super) name: String,
    key: String,
    bytes: i64,
    pub(super) changed: i64,
    links: i64,
    folder: bool,
    skip: Option<String>,
}

impl FakeChild {
    pub(super) fn file(
        id: i64,
        name: &str,
        key: &str,
        bytes: i64,
        changed: i64,
        links: i64,
    ) -> Self {
        Self {
            id,
            name: name.to_owned(),
            key: key.to_owned(),
            bytes,
            changed,
            links,
            folder: false,
            skip: None,
        }
    }
    pub(super) fn dir(id: i64, name: &str, key: &str) -> Self {
        Self {
            id,
            name: name.to_owned(),
            key: key.to_owned(),
            bytes: 0,
            changed: 1,
            links: 1,
            folder: true,
            skip: None,
        }
    }
}

pub(super) struct FakeNode {
    pub(super) id: i64,
    parent: i64,
    depth: i64,
    path: String,
    key: String,
    skip: Option<String>,
    pub(super) children: Vec<FakeChild>,
}

pub(super) struct FakeTree {
    disk: Volume,
    root: String,
    data: String,
    token: CancelToken,
    next: i64,
    sequential: bool,
    pub(super) nodes: Vec<FakeNode>,
}

impl FakeTree {
    fn add_node(
        &mut self,
        id: i64,
        parent: i64,
        depth: i64,
        path: &str,
        key: &str,
        children: Vec<FakeChild>,
    ) {
        self.nodes.push(FakeNode {
            id,
            parent,
            depth,
            path: path.to_owned(),
            key: key.to_owned(),
            skip: None,
            children,
        });
    }

    pub(super) fn set_children(&mut self, id: i64, children: Vec<FakeChild>) {
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == id) {
            node.children = children;
        }
    }

    fn build_rows(&self) -> Vec<EntryRow> {
        let mut rows: Vec<EntryRow> = Vec::new();
        let Some(root) = self.nodes.iter().find(|n| n.id == 1) else {
            return rows;
        };
        let mut stack: Vec<i64> = vec![root.id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.iter().find(|n| n.id == id) else {
                continue;
            };
            if id == root.id {
                rows.push(EntryRow {
                    id: node.id,
                    parent: node.parent,
                    depth: node.depth,
                    name: paths::file_name(&node.path).to_owned(),
                    key: node.key.clone(),
                    directory: Some(node.path.clone()),
                    changed: 1,
                    links: 1,
                    flags: i64::from(ntfs::DIRECTORY_FLAG),
                    skip: node.skip.clone(),
                    ..EntryRow::default()
                });
            }
            for child in &node.children {
                let path = paths::combine(&node.path, &child.name);
                rows.push(EntryRow {
                    id: child.id,
                    parent: node.id,
                    depth: node.depth + 1,
                    name: child.name.clone(),
                    key: child.key.clone(),
                    directory: child.folder.then(|| path.clone()),
                    bytes: (!child.folder).then_some(child.bytes),
                    logical: (!child.folder).then_some(child.bytes),
                    changed: child.changed,
                    links: child.links,
                    flags: if child.folder {
                        i64::from(ntfs::DIRECTORY_FLAG)
                    } else {
                        0
                    },
                    skip: child.skip.clone(),
                    ..EntryRow::default()
                });
                if child.folder
                    && child.skip.is_none()
                    && self.nodes.iter().any(|n| n.id == child.id)
                {
                    stack.push(child.id);
                }
            }
        }
        rows.sort_by_key(|r| r.id);
        rows
    }
}

impl TreeSource for FakeTree {
    fn disk(&self) -> &Volume {
        &self.disk
    }
    fn root(&self) -> &str {
        &self.root
    }
    fn data(&self) -> &str {
        &self.data
    }
    fn token(&self) -> &CancelToken {
        &self.token
    }
    fn next(&self) -> i64 {
        self.next
    }
    fn set_next(&mut self, value: i64) {
        self.next = value;
    }
    fn set_sequential(&mut self, value: bool) {
        self.sequential = value;
    }
    fn sequential(&self) -> bool {
        self.sequential
    }
    fn children(&mut self, folder: &EntryRow, _previous_count: usize) -> Result<Vec<EntryRow>> {
        let Some(node) = self.nodes.iter().find(|n| n.id == folder.id) else {
            return Ok(Vec::new());
        };
        let node_path = node.path.clone();
        let node_depth = node.depth;
        let node_id = node.id;
        let specs = node.children.clone();
        let mut out = Vec::new();
        for c in specs {
            let id = self.alloc_id();
            let path = paths::combine(&node_path, &c.name);
            out.push(EntryRow {
                id,
                parent: node_id,
                depth: node_depth + 1,
                name: c.name,
                key: c.key,
                directory: c.folder.then(|| path.clone()),
                bytes: (!c.folder).then_some(c.bytes),
                logical: (!c.folder).then_some(c.bytes),
                changed: c.changed,
                links: c.links,
                flags: if c.folder {
                    i64::from(ntfs::DIRECTORY_FLAG)
                } else {
                    0
                },
                skip: c.skip,
                ..EntryRow::default()
            });
        }
        Ok(out)
    }
    fn check_volume(&mut self) -> Result<Volume> {
        Ok(self.disk.clone())
    }
    fn populate(
        &mut self,
        store: &Store,
        generation: i64,
        progress: Option<&dyn Fn(ProgressInfo)>,
    ) -> Result<()> {
        let rows = self.build_rows();
        self.next = rows.iter().map(|r| r.id).max().unwrap_or(0);
        store.insert_entry_batch(generation, &rows)?;
        if let Some(report) = progress {
            report(ProgressInfo {
                stage: "建立文件索引".to_owned(),
                ..ProgressInfo::default()
            });
        }
        Ok(())
    }
}

fn docs_children_v1() -> Vec<FakeChild> {
    vec![
        FakeChild::file(6, "report.pdf", "k-report", 500, 12, 1),
        FakeChild::file(7, "link1.txt", "k-link", 800, 13, 2),
        FakeChild::file(8, "link2.txt", "k-link", 800, 14, 2),
        FakeChild::file(11, "écran.txt", "k-ecran", 100, 16, 1),
    ]
}

pub(super) fn build_tree(root: &str, disk: &Volume, data: &str) -> FakeTree {
    let docs = paths::combine(root, "Docs");
    let apps = paths::combine(root, "Apps");
    let temp = paths::combine(root, "Temp");
    for d in [&docs, &apps, &temp] {
        std::fs::create_dir_all(d).expect("创建合成子目录");
    }
    let key = |p: &str| ntfs::fact(p).expect("真实目录身份").tag_key();
    let mut tree = FakeTree {
        disk: disk.clone(),
        root: root.to_owned(),
        data: data.to_owned(),
        token: CancelToken::new(),
        next: 0,
        sequential: false,
        nodes: Vec::new(),
    };
    tree.add_node(
        1,
        0,
        0,
        root,
        &key(root),
        vec![
            FakeChild::dir(2, "Apps", &key(&apps)),
            FakeChild::dir(5, "Docs", &key(&docs)),
            FakeChild::dir(9, "Temp", &key(&temp)),
        ],
    );
    tree.add_node(
        2,
        1,
        1,
        &apps,
        &key(&apps),
        vec![
            FakeChild::file(3, "Demo.exe", "k-demo-exe", 1000, 10, 1),
            FakeChild::file(4, "data.bin", "k-data", 3000, 11, 1),
        ],
    );
    tree.add_node(5, 1, 1, &docs, &key(&docs), docs_children_v1());
    tree.add_node(
        9,
        1,
        1,
        &temp,
        &key(&temp),
        vec![FakeChild::file(10, "big.zip", "k-big", BIG, 15, 1)],
    );
    tree
}

pub(super) const EXPECTED_V1_MEASURED: i64 = 1000 + 3000 + 500 + 800 + 100 + BIG; // 6 个实体（硬链接只计一次）
pub(super) const EXPECTED_V1_FILES: i64 = 6;
