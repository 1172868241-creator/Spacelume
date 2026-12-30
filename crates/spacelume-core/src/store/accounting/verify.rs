//! 账目校验与写回：对应 `accounting.rs` 的「账目校验/卷账目收尾」职责。
//! 包含 `volume_ledger_consistent`（主分类 + 其它分类字节之和 == `measured` 且非负）、
//! `verify_volume_ledger`（卷账目守恒校验）、`verify_entry_totals`（`verify_all` 时独立
//! 复核 `entry` 与卷汇总）与 `finalize_volume_account`（写回卷级最终账目并执行守恒校验）。

use rusqlite::{Connection, params};

use crate::classify::Kind;
use crate::error::Result;
use crate::model::disk_breakdown::StoragePart;
use crate::model::models::Volume;

use super::super::db::invalid_data;
use super::super::package_index::package_totals;
use super::rows::AccountTotals;
use super::summary::compact;

/// 主分类（`Kind::OnHome`）+ 其它分类字节之和 == `measured`，各项非负且 `generation > 0`。
pub(crate) fn volume_ledger_consistent(v: &Volume) -> bool {
    let mut visible: i64 = 0;
    let mut other: i64 = 0;
    let mut non_negative = true;
    for p in &v.breakdown {
        if p.bytes < 0 || p.files < 0 {
            non_negative = false;
        }
        if Kind::on_home(&p.kind) {
            visible = visible.saturating_add(p.bytes);
        } else {
            other = other.saturating_add(p.bytes);
        }
    }
    v.generation > 0 && non_negative && visible.saturating_add(other) == v.measured
}

/// 校验主账一致且 `Breakdown.Sum(Files) == Files`。
pub fn verify_volume_ledger(v: &Volume) -> Result<()> {
    let files: i64 = v.breakdown.iter().map(|p| p.files).sum();
    if !volume_ledger_consistent(v) || files != v.files {
        return Err(invalid_data(
            "分类合计、其他占用与主账不一致，已保留上次结果。",
        ));
    }
    Ok(())
}

/// `verify_all` 独立复核：顺序读一次主表取原始字节与路径数，身份索引只对重复键扣别名，
/// 核对 `entry` 与卷汇总（`measured`/`files`）一致。
pub(super) fn verify_entry_totals(
    conn: &Connection,
    generation: i64,
    measured: i64,
    files: i64,
) -> Result<()> {
    // 独立复核。顺序读一次主表，身份索引只对重复键取回路径，既有索引包含被跳过目录时同样适用。
    let (raw, paths_count): (i64, i64) = conn.query_row(
        "SELECT coalesce(sum(bytes) FILTER(WHERE bill>0),0),
 count(*) FILTER(WHERE k<>'' AND folder=0 AND skip IS NULL) FROM entry WHERE g=?1",
        params![generation],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let aliases: i64 = conn.query_row(
        "SELECT coalesce(sum(c-1),0) FROM (
 SELECT count(*) c FROM (
   SELECT k FROM entry INDEXED BY by_identity WHERE g=?1 AND k<>'' GROUP BY k HAVING count(*)>1
 ) dup CROSS JOIN entry e INDEXED BY by_identity ON e.g=?1 AND e.k=dup.k AND e.k<>''
 WHERE e.folder=0 AND e.skip IS NULL GROUP BY e.k)",
        params![generation],
        |r| r.get(0),
    )?;
    let entities = paths_count - aliases;
    if raw != measured || entities != files {
        return Err(invalid_data("文件实体与目录汇总不符，保留上次索引。"));
    }
    Ok(())
}

/// 写回卷级最终账目：校验分类空间账、计算 `measured/files/breakdown/other/skipped`、
/// 包统计与扫描错误标记，并执行卷账目守恒校验。
pub(super) fn finalize_volume_account(
    conn: &Connection,
    generation: i64,
    v: &mut Volume,
    parts: &[StoragePart],
    totals: &AccountTotals,
) -> Result<()> {
    let total_by_kind = totals
        .classified
        .checked_add(v.shared)
        .and_then(|x| x.checked_add(v.pending_bytes))
        .ok_or_else(|| invalid_data("分类空间账不一致。"))?;
    if totals.measured != total_by_kind {
        return Err(invalid_data("分类空间账不一致。"));
    }
    v.measured = totals.measured;
    v.files = totals.files;
    let mut breakdown = compact(parts.to_vec());
    breakdown.sort_by_key(|p| std::cmp::Reverse(p.bytes));
    v.breakdown = breakdown;
    let app_game_bytes: i64 = parts
        .iter()
        .filter(|p| p.kind == Kind::APP || p.kind == Kind::GAME)
        .map(|p| p.bytes)
        .sum();
    v.other = totals.measured - v.shared - app_game_bytes;
    v.skipped = conn.query_row(
        "SELECT count(*) FROM entry INDEXED BY skipped WHERE g=?1 AND skip IS NOT NULL",
        params![generation],
        |r| r.get(0),
    )?;
    package_totals(conn, generation, v)?;
    v.scan_error = if v.whole_volume_known() && v.used() < totals.measured {
        Some("扫描期间空间读数变化，需复核".to_owned())
    } else {
        None
    };
    v.whole = true;
    v.generation = generation;
    verify_volume_ledger(v)?;
    Ok(())
}
