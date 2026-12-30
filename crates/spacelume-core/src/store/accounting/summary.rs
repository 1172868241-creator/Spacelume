//! 目录汇总与位置归并辅助：对应 `accounting.rs` 的「目录汇总/位置压缩」职责。
//! 包含 `BRANCH_TOTALS` 与 `apply_root_delta`（根目录按一级子目录汇总的净变化增量更新，
//! 由父模块 `summarize` 调用）与 `compact`（`location:`/`candidate:` 归属按位置限量，
//! 尾部合并为 `more:<kind>`，由账目校验收尾调用）。

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::model::disk_breakdown::StoragePart;

use super::POSITION_LIMIT;

pub(super) const BRANCH_TOTALS: &str = "SELECT r.t,sum(r.bytes),sum(r.logical),sum(r.files)
 FROM work w CROSS JOIN entry e ON e.g=?1 AND e.n=w.n
 CROSS JOIN roll r ON r.g=e.g AND r.n=e.n WHERE e.p=1 AND e.folder=1 GROUP BY r.t";

/// 根目录按一级子目录汇总的净变化增量更新；增量后出现非法负值则返回 `false`。
pub(super) fn apply_root_delta(conn: &Connection, generation: i64) -> Result<bool> {
    conn.execute(
        "UPDATE root_delta SET bytes=-bytes,logical=-logical,files=-files",
        [],
    )?;
    conn.execute(
        &format!(
            "INSERT INTO root_delta {BRANCH_TOTALS}
 ON CONFLICT(t) DO UPDATE SET bytes=excluded.bytes+root_delta.bytes,
 logical=excluded.logical+root_delta.logical,files=excluded.files+root_delta.files"
        ),
        params![generation],
    )?;
    conn.execute(
        "
INSERT INTO roll(g,n,t,bytes,logical,files)
 SELECT ?1,1,t,bytes,logical,files FROM root_delta WHERE bytes<>0 OR logical<>0 OR files<>0
 ON CONFLICT(g,n,t) DO UPDATE SET bytes=roll.bytes+excluded.bytes,
 logical=roll.logical+excluded.logical,files=roll.files+excluded.files",
        params![generation],
    )?;
    let bad: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM root_delta x CROSS JOIN roll r ON r.g=?1 AND r.n=1 AND r.t=x.t
 WHERE r.bytes<0 OR r.logical<0 OR r.files<0 OR (r.files=0 AND (r.bytes<>0 OR r.logical<>0))
 OR typeof(r.bytes)<>'integer' OR typeof(r.logical)<>'integer' OR typeof(r.files)<>'integer' LIMIT 1",
            params![generation],
            |r| r.get(0),
        )
        .optional()?;
    if bad.is_some() {
        return Ok(false);
    }
    conn.execute(
        "DELETE FROM roll WHERE g=?1 AND n=1 AND t IN (SELECT t FROM root_delta) AND files=0",
        params![generation],
    )?;
    Ok(true)
}

/// `location:`/`candidate:` 归属按位置限量，尾部合并为一条 `more:<kind>`（标题「其余 N 个位置」）。
pub(super) fn compact(original: Vec<StoragePart>) -> Vec<StoragePart> {
    let mut buckets: Vec<(String, Vec<StoragePart>)> = Vec::new();
    for part in original {
        if let Some((_, bucket)) = buckets.iter_mut().find(|(kind, _)| *kind == part.kind) {
            bucket.push(part);
        } else {
            buckets.push((part.kind.clone(), vec![part]));
        }
    }
    let limit = POSITION_LIMIT as usize;
    let mut out: Vec<StoragePart> = Vec::new();
    for (kind, bucket) in buckets {
        let mut loose: Vec<StoragePart> = Vec::new();
        for part in bucket {
            if part.owner.starts_with("location:") || part.owner.starts_with("candidate:") {
                loose.push(part);
            } else {
                out.push(part);
            }
        }
        loose.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.owner.cmp(&b.owner)));
        if loose.len() <= limit {
            out.extend(loose);
            continue;
        }
        let tail = loose.split_off(limit);
        out.extend(loose);
        let files: i64 = tail.iter().map(|x| x.files).sum();
        let bytes: i64 = tail.iter().map(|x| x.bytes).sum();
        out.push(StoragePart {
            owner: format!("more:{kind}"),
            title: format!(
                "其余 {} 个位置",
                super::super::index_sql::group_thousands(tail.len() as i64)
            ),
            kind,
            files,
            bytes,
            reason: "按位置汇总，展开查看所有目录".to_owned(),
            ..StoragePart::default()
        });
    }
    out
}
