//! 人工纠正规则日志 `review_log`（只存用户元数据）。
//!
//! `ReviewRule` DTO 由 `classify::ownership::ReviewRule` 提供，按 JSON 约定落盘（字段 snake_case）。
//!
//! 约定：每次保存写入新记录并把 `prior` 设为同一 (vol, entity) 上一条的 `seq`；
//! `changed` 写当前 UTC ticks；撤销也是一条新记录（`origin="撤销"`、新的 `batch`，恢复上一条
//! 非本批规则或生成 `disabled=true` 的禁用规则）。
//! 撤销批次号由时间/进程/计数器经 SHA-256 生成 32 位 hex（不引入随机数依赖，进程内唯一）。

use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

use crate::classify::ownership::ReviewRule;
use crate::error::Result;
use crate::model::models::Info;
use crate::win::ntfs::now_ticks;

use super::db::{Store, invalid_data};

static UNDO_COUNTER: AtomicU64 = AtomicU64::new(0);

fn new_undo_batch() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let counter = UNDO_COUNTER.fetch_add(1, Ordering::SeqCst);
    let mut hash = Sha256::new();
    hash.update(nanos.to_le_bytes());
    hash.update(std::process::id().to_le_bytes());
    hash.update(counter.to_le_bytes());
    let digest = hash.finalize();
    let mut out = String::with_capacity(32);
    for byte in digest.iter().take(16) {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn reviews_conn(conn: &Connection, volume: Option<&str>) -> Result<Vec<ReviewRule>> {
    let mut stmt =
        conn.prepare("SELECT seq,doc FROM review_log WHERE (?1 IS NULL OR vol=?1) ORDER BY seq")?;
    let rows = stmt.query_map(params![volume], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut list = Vec::new();
    for row in rows {
        let (seq, doc) = row?;
        let mut rule: ReviewRule = Info::read(&doc)?;
        rule.seq = seq;
        list.push(rule);
    }
    Ok(list)
}

fn save_reviews_conn(conn: &Connection, changes: &mut [ReviewRule]) -> Result<()> {
    conn.execute_batch("BEGIN IMMEDIATE")?;
    let body = (|| -> Result<()> {
        for rule in changes.iter_mut() {
            if rule.volume.trim().is_empty() || rule.key.trim().is_empty() {
                return Err(invalid_data("对象身份不稳定，不能保存规则。"));
            }
            let last: i64 = conn.query_row(
                "SELECT ifnull(max(seq),0) FROM review_log WHERE vol=?1 AND entity=?2",
                params![rule.volume, rule.key],
                |r| r.get(0),
            )?;
            rule.prior = last;
            rule.changed = now_ticks();
            let doc = Info::json(rule)?;
            conn.execute(
                "INSERT INTO review_log(vol,entity,doc) VALUES(?1,?2,?3)",
                params![rule.volume, rule.key, doc],
            )?;
        }
        Ok(())
    })();
    match body {
        Ok(()) => {
            conn.execute_batch("COMMIT")?;
            Ok(())
        }
        Err(err) => {
            super::db::rollback_quietly(conn);
            Err(err)
        }
    }
}

impl Store {
    /// 按 `seq` 升序读规则（可按卷过滤）。
    pub fn reviews(&self, volume: Option<&str>) -> Result<Vec<ReviewRule>> {
        self.with_conn(|conn| reviews_conn(conn, volume))
    }

    /// 该卷规则日志的最大 `seq`（没有则 0）。
    pub fn rule_revision(&self, volume: &str) -> Result<i64> {
        self.with_conn(|conn| {
            let rev: i64 = conn.query_row(
                "SELECT ifnull(max(seq),0) FROM review_log WHERE vol=?1",
                params![volume],
                |r| r.get(0),
            )?;
            Ok(rev)
        })
    }

    /// 保存人工纠正规则：每条规则在同一事务里写新记录并回填 `prior`/`changed`
    /// （调用方可见更新后的值）。
    pub fn save_reviews(&self, changes: &mut [ReviewRule]) -> Result<()> {
        self.with_conn(|conn| save_reviews_conn(conn, changes))
    }

    /// 撤销指定批次（追加新记录，不删除历史）。
    pub fn undo_reviews(&self, batch: &str) -> Result<Vec<ReviewRule>> {
        if batch.trim().is_empty() {
            return Ok(Vec::new());
        }
        self.with_conn(|conn| {
            let all = reviews_conn(conn, None)?;
            // 按 (volume, key) 分组（区分大小写，保留首次出现顺序；组内按 seq 升序）。
            let mut order: Vec<(String, String)> = Vec::new();
            let mut groups: std::collections::HashMap<(String, String), Vec<ReviewRule>> =
                std::collections::HashMap::new();
            for rule in all {
                let key = (rule.volume.clone(), rule.key.clone());
                if !groups.contains_key(&key) {
                    order.push(key.clone());
                }
                groups.entry(key).or_default().push(rule);
            }
            let undo_batch = new_undo_batch();
            let mut restore: Vec<ReviewRule> = Vec::new();
            for key in order {
                let Some(group) = groups.get(&key) else {
                    continue;
                };
                let Some(current) = group.last() else {
                    continue;
                };
                if current.batch != batch {
                    continue;
                }
                let previous = group.iter().rev().find(|x| x.batch != batch);
                let mut change = match previous {
                    Some(prev) => prev.clone(),
                    None => ReviewRule {
                        key: current.key.clone(),
                        volume: current.volume.clone(),
                        disabled: true,
                        ..ReviewRule::default()
                    },
                };
                change.seq = 0;
                change.batch = undo_batch.clone();
                change.origin = "撤销".to_owned();
                restore.push(change);
            }
            save_reviews_conn(conn, &mut restore)?;
            Ok(restore)
        })
    }
}

#[cfg(test)]
mod tests;
