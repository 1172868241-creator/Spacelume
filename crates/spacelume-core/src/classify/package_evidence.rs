//! `package_root` 证据装载：把 SQL 查询得到的 [`PackageEvidenceRow`] 写入分类器的包根表。
//! SQL 查询由 `store/` 完成，本模块只保留分类器需要的包根归属判定逻辑。
//!
//! 查询语义：
//! `SELECT b.n,b.family,b.title,b.role,e.dir FROM package_root b CROSS JOIN entry e
//!  ON b.g=e.g AND b.n=e.n WHERE b.g=$0 AND e.skip IS NULL`
//! 且表 `package_root` 不存在时直接返回（不装载）。

use super::kind::Kind;
use super::ownership::{LocalClassifier, Ownership};

/// 一行 `package_root JOIN entry` 证据：
/// `id`（`entry.n`，目录节点 id）、`family`（包族名）、`title`（系统登记标题）、
/// `role`（包角色：`应用包`/`应用框架`/`应用资源包`）、`dir`（规范目录路径）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageEvidenceRow {
    pub id: i64,
    pub family: String,
    pub title: String,
    pub role: String,
    pub dir: String,
}

impl LocalClassifier {
    /// 共享框架（`role == "应用框架"`）→ 类别「共享占用」、Owner `framework:<family>`；
    /// 其它 → 类别「应用」、Owner `msix:<family>`；标题优先取已登记应用（`apps[owner]`）的显示名。
    /// 原因固定：「Windows 当前账户的包族与实际安装位置一致，硬链接按实体去重」。
    pub fn load_package_evidence(&mut self, rows: impl IntoIterator<Item = PackageEvidenceRow>) {
        for r in rows {
            let shared = r.role == "应用框架";
            let owner = format!(
                "{}{}",
                if shared { "framework:" } else { "msix:" },
                r.family
            );
            let title = self
                .apps
                .get(&owner)
                .map(|app| app.name.clone())
                .unwrap_or(r.title);
            self.package_roots.insert(
                r.id,
                Ownership {
                    category: if shared {
                        Kind::SHARED.to_owned()
                    } else {
                        Kind::APP.to_owned()
                    },
                    owner,
                    title,
                    role: r.role,
                    reason: "Windows 当前账户的包族与实际安装位置一致，硬链接按实体去重".to_owned(),
                    origin: r.dir,
                    ..Ownership::default()
                },
            );
        }
    }
}
