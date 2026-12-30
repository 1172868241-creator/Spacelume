//! `LocalClassifier::detect` 的共享判定上下文：目录名、父目录名、父级归属边界与
//! `has`/`any_ext` 子项查询辅助。

use crate::classify::ownership::{FolderFacts, IndexedChild, Ownership};
use crate::model::ci::{CiSet, ci_eq};
use crate::model::paths;

/// `detect` 一次判定的只读上下文（`f` 可变以便写回归属边界与保护标记）。
pub(super) struct DetectContext<'a> {
    pub(super) f: &'a mut FolderFacts,
    pub(super) parent: &'a FolderFacts,
    pub(super) children: &'a [IndexedChild],
    pub(super) known: Option<&'a Ownership>,
    pub(super) upper: Option<&'a Ownership>,
    pub(super) name: String,
    pub(super) parent_name: String,
}

impl DetectContext<'_> {
    /// 子项中是否存在大小写不敏感的同名项（文件或目录均可）。
    pub(super) fn has(&self, n: &str) -> bool {
        self.children.iter().any(|c| ci_eq(&c.name, n))
    }

    /// 是否存在非目录且扩展名命中 `exts` 的子项。
    pub(super) fn any_ext(&self, exts: &CiSet) -> bool {
        self.children
            .iter()
            .any(|x| !x.folder && exts.contains(paths::extension(&x.name)))
    }
}
