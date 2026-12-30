//! `crates/spacelume-core/src/store/review_store.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use crate::test_support::TempDir;

fn rule(volume: &str, key: &str, owner: &str, batch: &str) -> ReviewRule {
    ReviewRule {
        volume: volume.into(),
        key: key.into(),
        kind: "文档".into(),
        owner: owner.into(),
        title: "人工规则".into(),
        role: "已确认".into(),
        batch: batch.into(),
        ..ReviewRule::default()
    }
}

#[test]
fn save_reviews_sets_prior_and_revision() {
    let dir = TempDir::new("review-save");
    let store = Store::open(dir.db_path()).expect("open");
    assert_eq!(store.rule_revision("C:").expect("revision"), 0);
    let mut first = vec![rule("C:", "k1", "o1", "b1")];
    store.save_reviews(&mut first).expect("save first");
    assert_eq!(first[0].prior, 0);
    assert!(first[0].changed > 0);
    // 保存时只把 seq 留在数据库里（读回时回填）；内存入参的 seq 仍是调用方给的值。
    let after_first = store.reviews(None).unwrap();
    assert_eq!(after_first.len(), 1);
    let seq1 = after_first[0].seq;
    assert!(seq1 > 0);
    assert_eq!(after_first[0].owner, "o1");
    let mut second = vec![rule("C:", "k1", "o2", "b2"), rule("D:", "k2", "o3", "b2")];
    store.save_reviews(&mut second).expect("save second");
    assert_eq!(second[0].prior, seq1);
    assert_eq!(second[1].prior, 0);
    let all = store.reviews(None).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].seq, seq1);
    assert_eq!(all[1].owner, "o2");
    let seq2 = all[1].seq;
    assert!(seq2 > seq1);
    assert!(all[2].seq > seq2);
    assert_eq!(store.rule_revision("C:").unwrap(), seq2);
    assert_eq!(store.rule_revision("D:").unwrap(), all[2].seq);
    assert_eq!(store.rule_revision("E:").unwrap(), 0);
    let c_only = store.reviews(Some("C:")).unwrap();
    assert_eq!(c_only.len(), 2);
    // 规则 JSON 字段（snake_case）落库
    let doc: String = store
        .with_conn(|conn| {
            let v: String =
                conn.query_row("SELECT doc FROM review_log ORDER BY seq LIMIT 1", [], |r| {
                    r.get(0)
                })?;
            Ok(v)
        })
        .unwrap();
    assert!(doc.contains("\"volume\":\"C:\""));
    assert!(doc.contains("\"origin\":\"人工\""));
}

#[test]
fn save_reviews_rejects_unstable_identity_in_transaction() {
    let dir = TempDir::new("review-bad");
    let store = Store::open(dir.db_path()).expect("open");
    let mut bad = vec![rule(" ", "k1", "o1", "b1")];
    assert!(store.save_reviews(&mut bad).is_err());
    assert_eq!(store.reviews(None).unwrap().len(), 0);
    let mut no_key = vec![rule("C:", "", "o1", "b1")];
    assert!(store.save_reviews(&mut no_key).is_err());
    assert!(store.reviews(None).unwrap().is_empty());
}

#[test]
fn undo_appends_restoring_or_disabling_rule() {
    let dir = TempDir::new("review-undo");
    let store = Store::open(dir.db_path()).expect("open");
    let mut r1 = vec![rule("C:", "k1", "o1", "b1"), rule("D:", "k2", "o9", "b1")];
    store.save_reviews(&mut r1).expect("save batch1");
    let mut r2 = vec![rule("C:", "k1", "o2", "b2")];
    store.save_reviews(&mut r2).expect("save batch2");
    let seq_r2 = store
        .reviews(Some("C:"))
        .unwrap()
        .iter()
        .map(|r| r.seq)
        .max()
        .unwrap();
    // 撤销 b2：C: 恢复到 b1 的 o1；撤销后再撤销空的 batch 无变化
    let restored = store.undo_reviews("b2").expect("undo b2");
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].owner, "o1");
    assert_eq!(restored[0].origin, "撤销");
    assert_ne!(restored[0].batch, "b2");
    assert_eq!(restored[0].prior, seq_r2);
    let after_undo = store.reviews(Some("C:")).unwrap();
    let last_row = after_undo.last().expect("撤销记录");
    assert!(last_row.seq > seq_r2);
    assert_eq!(last_row.owner, "o1");
    assert_eq!(last_row.origin, "撤销");
    assert_eq!(last_row.prior, seq_r2);
    assert_eq!(store.undo_reviews("   ").unwrap().len(), 0);
    // 此时 C: k1 的最新记录已是“撤销 b2”产生的新批次（batch != "b1"）；D: k2 最新仍是 b1 且没有
    // 更早记录 → 撤销 b1 只对 D: k2 追加一条 disabled=true 的禁用规则。
    let undo_b1 = store.undo_reviews("b1").expect("undo b1");
    assert_eq!(undo_b1.len(), 1);
    assert_eq!(undo_b1[0].key, "k2");
    assert!(undo_b1[0].disabled);
    assert_eq!(undo_b1[0].origin, "撤销");
    let all = store.reviews(Some("C:")).unwrap();
    // C: k1 最终有效规则是 b1 的 o1（撤销 b2 时写回）
    let last_c = all.iter().rev().find(|r| r.key == "k1").unwrap();
    assert_eq!(last_c.owner, "o1");
}
