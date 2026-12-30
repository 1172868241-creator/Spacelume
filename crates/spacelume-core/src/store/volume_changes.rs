//! 只保存上一修订到当前修订的汇总对比（新增/消失/移动/改归属/改大小/首次覆盖）。
//! `VolumeChanges` DTO 在 `model::models`。
//!
//! 写入连接长期复用，因此：
//! - [`begin`] 先清掉上次可能残留的临时触发器/表再创建；
//! - [`cleanup`] 必须在提交/回滚前后显式调用（`update` 流程已保证），否则临时触发器会
//!   继续挂在本连接上，影响更新以外的写入。
//!
//! SQL 语义：`prior` 只捕获首次变更前的计费行；`newly_covered` 由 [`covered`] 填充。

use rusqlite::{Connection, params};

use crate::error::Result;
use crate::model::models::{Volume, VolumeChanges};
use crate::model::paths;
use crate::win::ntfs::now_ticks;

/// 建立本修订的变更捕获临时表；非全量时同时挂上记录 `prior` 的触发器。
pub fn begin(conn: &Connection, full: bool) -> Result<()> {
    // 先清残留（见模块头约定）。
    cleanup(conn)?;
    conn.execute_batch("CREATE TEMP TABLE newly_covered(k TEXT PRIMARY KEY) WITHOUT ROWID;")?;
    if full {
        return Ok(());
    }
    conn.execute_batch(
        "CREATE TEMP TABLE prior(k TEXT PRIMARY KEY, amount INTEGER, t INTEGER, parent INTEGER, name TEXT) WITHOUT ROWID;
CREATE TEMP TRIGGER before_new BEFORE INSERT ON main.entry WHEN NEW.folder=0 AND NEW.k<>'' AND NEW.skip IS NULL BEGIN
  INSERT OR IGNORE INTO prior SELECT k,bytes,bill,p,name FROM entry INDEXED BY by_identity
    WHERE g=NEW.g AND k=NEW.k AND k<>'' AND bill>0;
  INSERT OR IGNORE INTO prior(k) VALUES(NEW.k);
END;
CREATE TEMP TRIGGER before_gone BEFORE DELETE ON main.entry WHEN OLD.bill>0 BEGIN
  INSERT OR IGNORE INTO prior VALUES(OLD.k,OLD.bytes,OLD.bill,OLD.p,OLD.name);
END;
CREATE TEMP TRIGGER before_adjust BEFORE UPDATE OF bill,bytes ON main.entry
  WHEN OLD.bill>0 AND (OLD.bill<>NEW.bill OR OLD.bytes<>NEW.bytes) BEGIN
  INSERT OR IGNORE INTO prior VALUES(OLD.k,OLD.bytes,OLD.bill,OLD.p,OLD.name);
END;",
    )?;
    Ok(())
}

/// 清掉 [`begin`] 创建的临时触发器/表（可重复调用；不报错）。
pub fn cleanup(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DROP TRIGGER IF EXISTS temp.before_new;
DROP TRIGGER IF EXISTS temp.before_gone;
DROP TRIGGER IF EXISTS temp.before_adjust;
DROP TABLE IF EXISTS temp.newly_covered;
DROP TABLE IF EXISTS temp.prior;",
    )?;
    Ok(())
}

/// 把 `start < n <= end` 区间内新变得可读的文件记入 `newly_covered`。
pub fn covered(conn: &Connection, generation: i64, start: i64, end: i64) -> Result<()> {
    if end <= start {
        return Ok(());
    }
    conn.execute(
        "INSERT OR IGNORE INTO newly_covered SELECT k FROM entry
WHERE g=?1 AND n>?2 AND n<=?3 AND folder=0 AND skip IS NULL AND k<>''",
        params![generation, start, end],
    )?;
    Ok(())
}

/// 生成上一修订到当前修订的汇总对比（新增/消失/移动/改归属/改大小/首次覆盖）。
pub fn compare(
    conn: &Connection,
    before: &Volume,
    after: &Volume,
    full: bool,
    metadata: bool,
) -> Result<VolumeChanges> {
    let mode = if metadata {
        "归属更新"
    } else if full {
        "完整核对"
    } else {
        "增量核对"
    };
    let mut change = VolumeChanges {
        from_generation: before.generation,
        from_revision: before.revision,
        compared_at: now_ticks(),
        mode: mode.to_owned(),
        comparable: before.generation > 0
            && before.index_error.is_none()
            && paths::same(&before.index_root, &after.index_root),
        pending_change: after.pending_bytes - before.pending_bytes,
        scope_change: after.skipped - before.skipped,
        ..VolumeChanges::default()
    };
    if !change.comparable {
        return Ok(change);
    }
    change.reserved_change = after
        .last_measured_reserve
        .zip(before.last_measured_reserve)
        .and_then(|(a, b)| a.checked_sub(b));
    change.used_change = after
        .last_measured_used
        .zip(before.last_measured_used)
        .and_then(|(a, b)| a.checked_sub(b));
    // 两个完整代用各自的计费路径比较；增量只访问发生过写入的键。
    let previous = if full {
        "SELECT e.k,e.bytes amount,e.bill t,p.dir parent,e.name FROM entry e
LEFT JOIN entry p ON p.g=e.g AND p.n=e.p WHERE e.g=?2 AND e.bill>0"
    } else {
        "SELECT k,amount,t,parent,name FROM prior WHERE ?2>0"
    };
    let parent = if full { "np.dir" } else { "n.p" };
    let mut sql = format!(
        "WITH old AS ({previous})
SELECT o.amount,n.bytes,o.parent IS NOT {parent} OR o.name IS NOT n.name,
       a.owner IS NOT b.owner OR a.kind IS NOT b.kind OR a.role IS NOT b.role, c.k IS NOT NULL
FROM old o LEFT JOIN entry n INDEXED BY by_identity ON n.g=?1 AND n.k=o.k AND n.k<>'' AND n.bill>0
{}
LEFT JOIN decision a ON a.t=o.t LEFT JOIN decision b ON b.t=n.bill
LEFT JOIN newly_covered c ON c.k=o.k
WHERE o.amount IS NOT n.bytes OR o.parent IS NOT {parent} OR o.name IS NOT n.name
   OR a.owner IS NOT b.owner OR a.kind IS NOT b.kind OR a.role IS NOT b.role",
        if full {
            "LEFT JOIN entry np ON np.g=n.g AND np.n=n.p"
        } else {
            ""
        },
    );
    if full {
        sql.push_str(
            "
UNION ALL SELECT NULL,n.bytes,0,0,c.k IS NOT NULL FROM entry n
LEFT JOIN newly_covered c ON c.k=n.k
WHERE n.g=?1 AND n.bill>0 AND NOT EXISTS(
 SELECT 1 FROM entry e INDEXED BY by_identity WHERE e.g=?2 AND e.k=n.k AND e.k<>'' AND e.bill>0)",
        );
    }
    {
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params![after.generation, before.generation])?;
        while let Some(r) = rows.next()? {
            let old_amount: Option<i64> = r.get(0)?;
            let new_bytes: Option<i64> = r.get(1)?;
            if old_amount.is_none() {
                let Some(bytes) = new_bytes else {
                    continue;
                };
                if r.get::<_, i64>(4)? != 0 {
                    change.covered_files += 1;
                    change.covered_bytes += bytes;
                } else {
                    change.new_files += 1;
                    change.new_bytes += bytes;
                }
            } else if new_bytes.is_none() {
                change.gone_files += 1;
                change.gone_bytes += old_amount.unwrap_or(0);
            } else {
                let amount = old_amount.unwrap_or(0);
                let bytes = new_bytes.unwrap_or(0);
                if r.get::<_, i64>(2)? != 0 {
                    change.moved += 1;
                }
                if r.get::<_, i64>(3)? != 0 {
                    change.reassigned += 1;
                    change.reassigned_bytes += bytes;
                }
                let delta = bytes - amount;
                if delta != 0 {
                    change.resized += 1;
                    change.resized_bytes += delta;
                }
            }
        }
    }
    // 汇总有误则不展示推测的变化；首要计量仍由独立的单实体守恒校验保护。
    change.comparable = after.measured - before.measured
        == change.new_bytes + change.covered_bytes - change.gone_bytes + change.resized_bytes
        && after.files - before.files
            == change.new_files + change.covered_files - change.gone_files;
    Ok(change)
}

#[cfg(test)]
mod tests;
