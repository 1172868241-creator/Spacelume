//! `verified_companion` 的共享判定上下文：目录名、父目录名、已登记路径锚点 `code`，
//! 以及 `folder`/`file` 子项查询视图。

use crate::classify::ownership::{FolderFacts, IndexedChild};
use crate::model::ci::ci_eq;

/// `verified_companion` 一次判定的只读上下文（`f` 可变以便写回归属边界与保护标记）。
pub(super) struct VerifiedContext<'a> {
    pub(super) f: &'a mut FolderFacts,
    pub(super) parent: &'a FolderFacts,
    pub(super) children: &'a [IndexedChild],
    pub(super) name: String,
    pub(super) parent_name: String,
    pub(super) code: Option<String>,
    pub(super) parent_code: Option<String>,
}

impl VerifiedContext<'_> {
    /// 子项中是否存在同名子目录（大小写不敏感）。
    pub(super) fn folder(&self, leaf: &str) -> bool {
        self.children
            .iter()
            .any(|c| c.folder && ci_eq(&c.name, leaf))
    }

    /// 子项中是否存在同名子文件（大小写不敏感）。
    pub(super) fn file(&self, leaf: &str) -> bool {
        self.children
            .iter()
            .any(|c| !c.folder && ci_eq(&c.name, leaf))
    }
}
