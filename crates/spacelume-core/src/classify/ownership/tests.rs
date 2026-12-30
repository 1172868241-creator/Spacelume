//! `crates/spacelume-core/src/classify/ownership.rs` 的单元测试。

use super::*;

#[test]
fn merge_links_splits_dedupes_sorts_ci() {
    assert_eq!(Ownership::merge_links(&[]), "");
    assert_eq!(Ownership::merge_links(&["", "|"]), "");
    // 去重（CI）保留首个写法：b 与 B 只留 "b"，a 与 A 只留 "a" → 排序后 "a|b|c"
    assert_eq!(Ownership::merge_links(&["b|a", "A|c", "a|", "B"]), "a|b|c");
    // 去重保留首个写法，再按 CI 排序
    assert_eq!(Ownership::merge_links(&["X|y", "x"]), "X|y");
    assert_eq!(Ownership::merge_links(&["Id2", "id1"]), "id1|Id2");
}

#[test]
fn as_role_replaces_reason_and_appends_relations() {
    let base = Ownership {
        category: "项目".into(),
        owner: "o".into(),
        title: "工程".into(),
        role: "工程文件".into(),
        reason: "原因".into(),
        related: "r1".into(),
        origin: "C:\\p".into(),
    };
    let same = base.as_role("新角色", None, None);
    assert_eq!(same.role, "新角色");
    assert_eq!(same.reason, "原因");
    assert_eq!(same.related, "r1");
    let with_ev = base.as_role("新角色", Some("新原因"), Some(""));
    assert_eq!(with_ev.reason, "新原因");
    assert_eq!(with_ev.related, "r1");
    let with_link = base.as_role("新角色", None, Some("r1|r0"));
    assert_eq!(with_link.related, "r0|r1");
}

#[test]
fn shared_owner_id_is_stable_and_case_sensitive_like_old() {
    let a = Ownership::shared("角色", "依据", "b|a", "orig");
    let b = Ownership::shared("角色", "依据", "b|a", "orig");
    assert_eq!(a, b);
    assert_eq!(a.category, Kind::SHARED);
    assert_eq!(a.title, "角色");
    assert_eq!(a.role, "角色");
    assert_eq!(a.reason, "依据");
    assert_eq!(a.related, "b|a");
    assert_eq!(a.origin, "orig");
    assert_eq!(a.owner, format!("share:{}", Info::id("角色|b|a|orig")));
    let c = Ownership::shared("角色", "依据", "b|a", "");
    assert_ne!(a.owner, c.owner);
}

#[test]
fn from_rule_handles_empty_kind_and_merges_prior() {
    let prior = Ownership {
        category: "待确认".into(),
        owner: "loc1".into(),
        title: "作用域".into(),
        role: "归属不明".into(),
        reason: "缺少依据".into(),
        related: "r-old|r2".into(),
        origin: "C:\\dir".into(),
    };
    // kind 为空 + prior → 只改角色/原因/关联
    let rule = ReviewRule {
        kind: String::new(),
        association: "r-new|r2".into(),
        ..ReviewRule::default()
    };
    assert_eq!(rule.origin, "人工");
    let out = Ownership::from_rule(&rule, Some(&prior), "C:\\p").unwrap();
    assert_eq!(out.owner, "loc1");
    assert_eq!(out.role, "归属不明");
    assert_eq!(out.reason, "缺少依据 · 人工关联");
    assert_eq!(out.related, "r-new|r-old|r2");
    assert_eq!(out.origin, "C:\\dir");
    // kind 为空 + 无 prior → None
    assert_eq!(Ownership::from_rule(&rule, None, "C:\\p"), None);

    // 有 kind → 新归属
    let rule = ReviewRule {
        kind: "文档".into(),
        owner: "my-doc".into(),
        title: "私人资料".into(),
        role: "私人资料".into(),
        association: "assoc".into(),
        origin: "人工".into(),
        subtree: true,
        key: "k".into(),
        ..ReviewRule::default()
    };
    let out = Ownership::from_rule(&rule, Some(&prior), "C:\\dir\\file").unwrap();
    assert_eq!(out.category, "文档");
    assert_eq!(out.owner, "my-doc");
    assert_eq!(out.title, "私人资料");
    assert_eq!(out.role, "私人资料");
    assert_eq!(out.reason, "人工确认 · 目录及其内容");
    assert_eq!(out.origin, "C:\\dir\\file");
    // related: assoc + prior.related + prior.owner（≠ rule.owner）
    assert_eq!(out.related, "assoc|loc1|r-old|r2");

    // 仅对象 + 空 role → "已确认"；既有 owner 与新 owner 相同则不再并入 prior.owner
    let rule = ReviewRule {
        kind: "应用".into(),
        owner: "loc1".into(),
        title: "T".into(),
        role: String::new(),
        origin: "人工".into(),
        subtree: false,
        ..ReviewRule::default()
    };
    let prior_same_owner = Ownership {
        owner: "loc1".into(),
        related: "r".into(),
        ..prior.clone()
    };
    let out = Ownership::from_rule(&rule, Some(&prior_same_owner), "p").unwrap();
    assert_eq!(out.role, "已确认");
    assert_eq!(out.reason, "人工确认 · 仅此对象");
    assert_eq!(out.related, "r");
    // 无 prior 也有结果
    let out = Ownership::from_rule(&rule, None, "p").unwrap();
    assert_eq!(out.related, "");
}

/// 内存版 `DecisionRepository`（不触碰真实库）。
#[derive(Default)]
struct MemoryRepo {
    next: i64,
    rows: Vec<(i64, Ownership)>,
    inserted: usize,
}

impl DecisionRepository for MemoryRepo {
    fn has_decisions_beyond(&mut self, _g: i64, offset: i64) -> Result<bool, SpacelumeError> {
        Ok(self.rows.len() as i64 > offset)
    }
    fn load_all_decisions(&mut self, _g: i64) -> Result<Vec<(i64, Ownership)>, SpacelumeError> {
        Ok(self.rows.clone())
    }
    fn load_decision(
        &mut self,
        _g: i64,
        id: i64,
    ) -> Result<Option<(i64, Ownership)>, SpacelumeError> {
        Ok(self.rows.iter().find(|(t, _)| *t == id).cloned())
    }
    fn load_decisions_by_owner(
        &mut self,
        _g: i64,
        owner: &str,
    ) -> Result<Vec<(i64, Ownership)>, SpacelumeError> {
        Ok(self
            .rows
            .iter()
            .filter(|(_, o)| o.owner == owner)
            .cloned()
            .collect())
    }
    fn insert_decision(&mut self, _g: i64, ownership: &Ownership) -> Result<i64, SpacelumeError> {
        self.next += 1;
        let id = self.next + 1000;
        self.rows.push((id, ownership.clone()));
        self.inserted += 1;
        Ok(id)
    }
}

#[test]
fn definitions_full_mode_dedupes_and_assigns_ids() {
    let mut repo = MemoryRepo::default();
    let o = Ownership {
        category: "应用".into(),
        owner: "owner:a".into(),
        title: "A".into(),
        role: "应用本体".into(),
        reason: "r".into(),
        origin: "C:\\a".into(),
        ..Ownership::default()
    };
    let mut defs = Definitions::new(&mut repo, 1, false).unwrap();
    assert!(!defs.is_lazy());
    assert_eq!(defs.get(&mut repo, 0).unwrap(), None);
    let id1 = defs.index(&mut repo, Some(&o)).unwrap();
    assert_eq!(id1, 1001);
    assert_eq!(repo.inserted, 1);
    // 同内容的不同实例命中缓存（不重复插入）
    let id2 = defs.index(&mut repo, Some(&o.clone())).unwrap();
    assert_eq!(id2, id1);
    assert_eq!(repo.inserted, 1);
    // index(None) == 0
    assert_eq!(defs.index(&mut repo, None).unwrap(), 0);
    // 读回：get 返回缓存
    assert_eq!(defs.get(&mut repo, id1).unwrap(), Some(o.clone()));
    // 缺失 id（非惰性模式）→ InvalidData
    let err = defs.get(&mut repo, 9999).unwrap_err();
    assert_eq!(err.to_string(), "数据无效：缺少已计量对象的归属依据。");
    // 不同内容 → 新 id
    let mut o2 = o.clone();
    o2.role = "其他".into();
    assert_eq!(defs.index(&mut repo, Some(&o2)).unwrap(), 1002);
    assert_eq!(defs.cached_len(), 2);

    // 重建：读取已有记录后，相同内容命中已有 id
    let mut defs2 = Definitions::new(&mut repo, 1, true).unwrap(); // 行数 2 ≤ 2048 → 全量
    assert!(!defs2.is_lazy());
    assert_eq!(defs2.index(&mut repo, Some(&o)).unwrap(), 1001);
    assert_eq!(repo.inserted, 2);
}

#[test]
fn definitions_lazy_mode_loads_by_id_and_by_owner_once() {
    let mut repo = MemoryRepo::default();
    // 制造 2049 条记录使增量进入惰性模式
    for i in 0..2049 {
        let o = Ownership {
            category: "应用".into(),
            owner: format!("owner:{i}"),
            title: format!("T{i}"),
            origin: format!("C:\\{i}"),
            ..Ownership::default()
        };
        let id = repo.insert_decision(7, &o).unwrap();
        assert_eq!(id, 1001 + i);
    }
    let target = Ownership {
        category: "应用".into(),
        owner: "owner:42".into(),
        title: "T42".into(),
        origin: "C:\\42".into(),
        ..Ownership::default()
    };
    let mut defs = Definitions::new(&mut repo, 7, true).unwrap();
    assert!(defs.is_lazy());
    assert_eq!(defs.cached_len(), 0);
    // 已知的 id 按需读取
    let got = defs.get(&mut repo, 1043).unwrap().unwrap();
    assert_eq!(got.title, "T42");
    assert_eq!(defs.cached_len(), 1);
    // 惰性下缺失的记录 → 回查无果 → InvalidData
    assert!(defs.get(&mut repo, 999_999).is_err());
    // 相同内容现在命中缓存（1043），不再插库
    let before = repo.inserted;
    assert_eq!(defs.index(&mut repo, Some(&target)).unwrap(), 1043);
    assert_eq!(repo.inserted, before);
    // 新 owner：回查 owner 无果后插入新行
    let fresh = Ownership {
        category: "文档".into(),
        owner: "owner:new".into(),
        title: "New".into(),
        origin: "C:\\new".into(),
        ..Ownership::default()
    };
    let id = defs.index(&mut repo, Some(&fresh)).unwrap();
    assert_eq!(id, 1001 + 2049);
    assert_eq!(repo.inserted, before + 1);
    // 全量模式不惰性：一次装载全部
    let mut repo2 = MemoryRepo {
        next: 3000,
        rows: repo.rows.clone(),
        ..MemoryRepo::default()
    };
    let defs_full = Definitions::new(&mut repo2, 7, false).unwrap();
    assert!(!defs_full.is_lazy());
    assert_eq!(defs_full.cached_len(), 2050);
    // incremental=false 时即便行数多也不惰性
    let defs_full2 = Definitions::new(&mut repo2, 7, false).unwrap();
    assert_eq!(defs_full2.cached_len(), 2050);
}

#[test]
fn folder_leaf_and_name_helpers() {
    assert_eq!(leaf("C:\\"), "C: 根目录");
    assert_eq!(leaf("C:\\dir\\proj"), "proj");
    assert_eq!(leaf("D:"), "D: 根目录");
    let f = FolderFacts {
        path: "C:\\Games\\App".into(),
        ..FolderFacts::default()
    };
    assert_eq!(f.name(), "App");
    let short = FolderFacts {
        path: "C:\\".into(),
        ..FolderFacts::default()
    };
    assert_eq!(short.name(), "C:\\");
}
