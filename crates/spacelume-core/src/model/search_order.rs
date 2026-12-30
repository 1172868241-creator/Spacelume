//! 搜索排序：应用与分类分组在前，第二组（卷/文件）可从最近的边界向内读。
//!
//! 不涉及 `PrivateSpace` 隐私空间，不做相应的 owner/hidden 过滤。

use crate::classify::kind::Kind;
use crate::error::SpacelumeError;

use super::cancel::OperationCancelled;
use super::ci::{CiMap, CiSet, ci_cmp};
use super::index_pages::{AnalysisRow, NavFrame};
use super::models::{Preference, Snapshot};
use super::search_text::SearchText;

/// 分页切片结果（逆读标志、实际跳过量、本页条数）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slice {
    /// 是否从末尾向内读（展示方向不变）。
    pub reverse: bool,
    /// 实际跳过量（正读为 `skip`；逆读为 `total - skip - take`）。
    pub skip: i64,
    /// 本页条数。
    pub take: i32,
}

/// 搜索排序的静态工具。
pub struct SearchOrder;

impl SearchOrder {
    /// 计算分页切片：负参数返回 `SpacelumeError::InvalidData`；
    /// `skip >= total || size == 0` → `(false, 0, 0)`；否则从较近的一端向目标页读取。
    pub fn slice(total: i64, skip: i64, size: i32) -> Result<Slice, SpacelumeError> {
        if total < 0 || skip < 0 || size < 0 {
            return Err(SpacelumeError::InvalidData("分页参数不能为负。".to_owned()));
        }
        if skip >= total || size == 0 {
            return Ok(Slice {
                reverse: false,
                skip: 0,
                take: 0,
            });
        }
        let take = (i64::from(size)).min(total - skip) as i32;
        let from_end = total - skip - i64::from(take);
        if from_end < skip {
            Ok(Slice {
                reverse: true,
                skip: from_end,
                take,
            })
        } else {
            Ok(Slice {
                reverse: false,
                skip,
                take,
            })
        }
    }

    /// 生成对象搜索的排序结果：查询词按 [`SearchText::contains`] 匹配应用名/发布者/标签
    /// 与卷分类分组标题；`prefs` 为大小写不敏感的 [`CiMap`]。
    ///
    /// 取消通过 `cancelled` 回调检查，已取消时返回 `Err(OperationCancelled)`。
    ///
    /// 分组顺序：
    /// 1. 每个应用 → 行 `{mode:"app", category:"应用", role: kind + " · 应用", bytes: size_on(), reason: publisher}`；
    /// 2. 每个在线（`generation > 0 && index_error.is_none()`）卷的分组 →
    ///    `{mode:"places", category: kind, role: 卷名 + " · " + kind, directory: true}`；
    /// 3. 凡 owner 属于已有应用的组跳过（应用行已代表它）；
    /// 4. 排序：`by_name` 时名称（大小写不敏感）升序，否则字节降序；再按 `volume`、`owner`
    ///    （均大小写不敏感）稳定排序。
    pub fn objects(
        f: &NavFrame,
        snapshot: &Snapshot,
        prefs: &CiMap<Preference>,
        query: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<AnalysisRow>, OperationCancelled> {
        let matches = |text: &str| SearchText::contains(text, query);
        let mut hits: Vec<AnalysisRow> = Vec::new();
        let mut apps: CiSet = CiSet::new();
        for a in &snapshot.apps {
            if cancelled() {
                return Err(OperationCancelled);
            }
            apps.insert(&a.id);
            if !matches(&a.name)
                && !matches(&a.publisher)
                && !prefs
                    .get(&a.id)
                    .map(|pref| matches(&pref.tags))
                    .unwrap_or(false)
            {
                continue;
            }
            hits.push(AnalysisRow {
                volume: f.volume.clone(),
                name: a.name.clone(),
                category: Kind::APP.to_owned(),
                role: format!("{} · 应用", a.kind),
                owner: a.id.clone(),
                mode: "app".to_owned(),
                bytes: a.size_on(None, false),
                reason: a.publisher.clone(),
                ..AnalysisRow::default()
            });
        }
        for disk in snapshot
            .volumes
            .iter()
            .filter(|v| v.generation > 0 && v.index_error.is_none())
        {
            for group in &disk.breakdown {
                if cancelled() {
                    return Err(OperationCancelled);
                }
                if apps.contains(&group.owner) || !matches(&group.title) {
                    continue;
                }
                hits.push(AnalysisRow {
                    volume: disk.id.clone(),
                    name: group.title.clone(),
                    mode: "places".to_owned(),
                    directory: true,
                    owner: group.owner.clone(),
                    category: group.kind.clone(),
                    role: format!("{} · {}", disk.name(), group.kind),
                    path: group.path.clone(),
                    bytes: Some(group.bytes),
                    reason: group.reason.clone(),
                    ..AnalysisRow::default()
                });
            }
        }
        hits.sort_by(|a, b| {
            let primary = if f.by_name {
                ci_cmp(&a.name, &b.name)
            } else {
                // 字节降序：`None` 小于 `Some`，降序时无字节的行排最后
                b.bytes.cmp(&a.bytes)
            };
            primary
                .then_with(|| ci_cmp(&a.volume, &b.volume))
                .then_with(|| ci_cmp(&a.owner, &b.owner))
        });
        Ok(hits)
    }
}

#[cfg(test)]
mod tests;
