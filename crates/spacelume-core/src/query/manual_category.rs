//! 手动改分类的查询实现（`docs/scope.md` §4.11）：目录规则差量覆盖、目录树初始目标与
//! 按需展开的直接子目录。目录深度上限与路径校验见 `category_labels::MAX_DIR_DEPTH`。

use std::collections::BTreeMap;

use crate::category_labels::{
    CategoryAppRow, CategoryDirRow, MAX_DIR_DEPTH, ManualCategoryTargets, ManualRules,
    dir_key_depth, normalize_dir_rule_path, normalized_dir_key, parent_dir_key,
};
use crate::classify::Kind;
use crate::error::{Result, SpacelumeError};
use crate::model::ci::ci_cmp;
use crate::store::ReadStore;
use crate::store::index_queries::CategoryDirBucket;

use super::apps::{app_kind, collect_apps};
use super::{CATEGORY_COLORS, load_snapshot, non_negative};

fn clamp_u64(value: i128) -> u64 {
    u64::try_from(value.max(0)).unwrap_or(u64::MAX)
}

fn top_natural_category(natural: &BTreeMap<String, i128>) -> String {
    let mut best: Option<(&str, i128)> = None;
    for (name, _) in CATEGORY_COLORS {
        let Some(&amount) = natural.get(name) else {
            continue;
        };
        if best.is_none_or(|(_, top)| amount > top) {
            best = Some((name, amount));
        }
    }
    best.map(|(name, _)| name.to_owned())
        .unwrap_or_else(|| Kind::CATEGORY_OTHER_USED.to_owned())
}

/// 单卷分类统计：卷根归属桶按自然分类（或应用手动规则）累加，再用目录规则做差量覆盖。
///
/// 生效优先级：更深的目录规则 > 更浅的目录规则 > 应用规则 > 自动分类。
/// 每个命中规则的目录桶按「最近祖先目录规则（没有则回到卷根桶的应用/自然分类）」作为来源，
/// 把该桶字节挪到自己的规则分类；更深目录规则再从其最近祖先规则分类挪出，因此嵌套规则
/// 只移动对应子树，不会重复计数。只查询命中规则的目录桶（不加载全盘各层级目录）。
pub(super) fn volume_category_totals(
    store: &ReadStore,
    volume_id: &str,
    rules: &ManualRules,
) -> Result<Vec<(String, u64)>> {
    let mut totals: BTreeMap<String, i128> = CATEGORY_COLORS
        .iter()
        .map(|(name, _)| ((*name).to_owned(), 0i128))
        .collect();
    {
        let mut shift = |name: &str, delta: i128| {
            if let Some(slot) = totals.get_mut(name) {
                *slot += delta;
            }
        };
        for bucket in store.category_root_buckets(Some(volume_id))? {
            let natural = Kind::category(&bucket.kind);
            let applied = rules.app_category(&bucket.owner).unwrap_or(natural);
            shift(applied, i128::from(non_negative(bucket.bytes)));
        }
        let rule_keys: Vec<String> = rules.dirs.keys().cloned().collect();
        for bucket in store.category_rule_dir_buckets(volume_id, &rule_keys)? {
            let key = normalized_dir_key(&bucket.path);
            let Some(rule) = rules.dirs.get(&key) else {
                continue;
            };
            let bytes = i128::from(non_negative(bucket.bytes));
            if bytes == 0 {
                continue;
            }
            let base = rules
                .app_category(&bucket.owner)
                .unwrap_or_else(|| Kind::category(&bucket.kind))
                .to_owned();
            let from = ancestor_rule(rules, &key).unwrap_or(base);
            if from != *rule {
                shift(&from, -bytes);
                shift(rule, bytes);
            }
        }
    }
    Ok(CATEGORY_COLORS
        .iter()
        .map(|(name, _)| {
            let amount = totals.get(*name).copied().unwrap_or(0).max(0);
            (
                (*name).to_owned(),
                u64::try_from(amount).unwrap_or(u64::MAX),
            )
        })
        .collect())
}

/// 目录键的最近祖先目录规则（从直接父目录逐级向上；没有则返回 `None`）。
fn ancestor_rule(rules: &ManualRules, key: &str) -> Option<String> {
    let mut current = parent_dir_key(key);
    while let Some(parent) = current {
        if let Some(rule) = rules.dirs.get(&parent) {
            return Some(rule.clone());
        }
        current = parent_dir_key(&parent);
    }
    None
}

#[derive(Default)]
struct DirTargetAccum {
    path: String,
    name: String,
    bytes: i128,
    files: i128,
    natural: BTreeMap<String, i128>,
}

fn add_bucket(map: &mut BTreeMap<String, DirTargetAccum>, bucket: &CategoryDirBucket) {
    let display = bucket.path.trim().trim_end_matches('\\').to_owned();
    let key = normalized_dir_key(&display);
    if key.is_empty() {
        return;
    }
    let name = display.rsplit('\\').next().unwrap_or_default().to_owned();
    let entry = map.entry(key).or_insert_with(|| DirTargetAccum {
        path: display,
        name,
        ..DirTargetAccum::default()
    });
    let bytes = i128::from(non_negative(bucket.bytes));
    let files = i128::from(non_negative(bucket.files));
    entry.bytes += bytes;
    entry.files += files;
    *entry
        .natural
        .entry(Kind::category(&bucket.kind).to_owned())
        .or_insert(0) += bytes;
}

fn dir_target_row(
    key: &str,
    acc: DirTargetAccum,
    rules: &ManualRules,
    children: Vec<CategoryDirRow>,
) -> CategoryDirRow {
    CategoryDirRow {
        path: acc.path,
        name: acc.name,
        bytes: clamp_u64(acc.bytes),
        files: clamp_u64(acc.files),
        auto_category: top_natural_category(&acc.natural),
        manual: rules.dirs.get(key).cloned(),
        children,
    }
}

/// 手动改分类面板的初始数据源：在线且已索引卷的一级/二级目录（含字节、自然自动分类、
/// 自有手动规则）与应用列表；更深目录由 [`list_manual_category_children`] 按需展开。
///
/// 目录行来自 `entry` 的 `folder=1 AND depth IN (1,2)` 节点在 `roll` 中的汇总（`roll.n=目录节点`），
/// 与卷根 `roll.n=1` 同源，确保目录合计与总览口径一致；没有字节且没有手动规则的目录不返回。
pub fn list_manual_category_targets(store: &ReadStore) -> Result<ManualCategoryTargets> {
    let snapshot = load_snapshot(store)?;
    let rules = crate::category_labels::rules(store)?;
    let mut directories: Vec<CategoryDirRow> = Vec::new();
    for volume in snapshot
        .volumes
        .iter()
        .filter(|v| v.online && v.generation > 0)
    {
        let mut level1: BTreeMap<String, DirTargetAccum> = BTreeMap::new();
        let mut level2: BTreeMap<String, DirTargetAccum> = BTreeMap::new();
        for bucket in store.category_dir_buckets(&volume.id)? {
            if bucket.depth != 1 && bucket.depth != 2 {
                continue;
            }
            let map = if bucket.depth == 1 {
                &mut level1
            } else {
                &mut level2
            };
            add_bucket(map, &bucket);
        }
        let mut children_by_parent: BTreeMap<String, Vec<CategoryDirRow>> = BTreeMap::new();
        let mut synthetic_parents: std::collections::BTreeSet<String> =
            std::collections::BTreeSet::new();
        for (key, acc) in level2 {
            let Some(parent_key) = parent_dir_key(&key) else {
                continue;
            };
            if !level1.contains_key(&parent_key) {
                let rest = acc.path.get(3..).unwrap_or_default();
                let first_seg = rest.split('\\').next().unwrap_or_default().to_owned();
                let parent_path = format!("{}\\{first_seg}", acc.path.get(..2).unwrap_or_default());
                let parent_name = first_seg.clone();
                level1.insert(
                    parent_key.clone(),
                    DirTargetAccum {
                        path: parent_path,
                        name: parent_name,
                        ..DirTargetAccum::default()
                    },
                );
                synthetic_parents.insert(parent_key.clone());
            }
            if synthetic_parents.contains(&parent_key)
                && let Some(parent_acc) = level1.get_mut(&parent_key)
            {
                parent_acc.bytes += acc.bytes;
                parent_acc.files += acc.files;
                for (category, amount) in &acc.natural {
                    *parent_acc.natural.entry(category.clone()).or_insert(0) += amount;
                }
            }
            let child = dir_target_row(&key, acc, &rules, Vec::new());
            children_by_parent
                .entry(parent_key)
                .or_default()
                .push(child);
        }
        for (key, acc) in level1 {
            let has_rule = rules.dirs.contains_key(&key);
            if acc.bytes <= 0 && !has_rule {
                continue;
            }
            let mut children = children_by_parent.remove(&key).unwrap_or_default();
            children.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| ci_cmp(&a.path, &b.path)));
            directories.push(dir_target_row(&key, acc, &rules, children));
        }
    }
    directories.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| ci_cmp(&a.path, &b.path)));

    let mut apps: Vec<CategoryAppRow> = collect_apps(store, &snapshot)?
        .into_iter()
        .map(|app| {
            let auto_category = match app_kind(&app) {
                super::AppKind::Game => Kind::CATEGORY_GAMES,
                super::AppKind::Application => Kind::CATEGORY_APPS,
            };
            CategoryAppRow {
                id: app.id.clone(),
                name: app.title.clone(),
                bytes: non_negative(app.bytes),
                auto_category: auto_category.to_owned(),
                manual: rules.app_category(&app.id).map(str::to_owned),
            }
        })
        .collect();
    apps.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| ci_cmp(&a.name, &b.name))
            .then_with(|| ci_cmp(&a.id, &b.id))
    });
    Ok(ManualCategoryTargets {
        directories,
        apps,
        manual_dir_count: u64::try_from(rules.dirs.len()).unwrap_or(u64::MAX),
    })
}

/// 按需展开目录树：返回指定目录（盘符根下第 1–4 级）在当前在线已索引卷中的直接子目录行
/// （第 2–5 级），按字节降序；第 5 级目录不可继续展开。只返回有字节或有手动规则的子目录。
pub fn list_manual_category_children(store: &ReadStore, path: &str) -> Result<Vec<CategoryDirRow>> {
    let (key, _display) = normalize_dir_rule_path(path)?;
    let depth = dir_key_depth(&key);
    if depth >= MAX_DIR_DEPTH {
        return Err(SpacelumeError::InvalidData(format!(
            "已是第 {MAX_DIR_DEPTH} 级目录，不能继续展开更深目录。"
        )));
    }
    let snapshot = load_snapshot(store)?;
    let rules = crate::category_labels::rules(store)?;
    let mut by_key: BTreeMap<String, DirTargetAccum> = BTreeMap::new();
    for volume in snapshot
        .volumes
        .iter()
        .filter(|v| v.online && v.generation > 0)
    {
        for bucket in store.category_dir_children_buckets(&volume.id, &key)? {
            if bucket.depth != i64::try_from(depth + 1).unwrap_or(i64::MAX) {
                continue;
            }
            add_bucket(&mut by_key, &bucket);
        }
    }
    let mut rows: Vec<CategoryDirRow> = by_key
        .into_iter()
        .filter_map(|(key, acc)| {
            if acc.bytes <= 0 && !rules.dirs.contains_key(&key) {
                return None;
            }
            Some(dir_target_row(&key, acc, &rules, Vec::new()))
        })
        .collect();
    rows.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| ci_cmp(&a.path, &b.path)));
    Ok(rows)
}
