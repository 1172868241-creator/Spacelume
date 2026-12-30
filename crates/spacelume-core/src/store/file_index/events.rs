//! 扫描期变更事件捕获（`ScanEvents`）：对应 `file_index.rs` 的「事件捕获」职责，
//! 在全量扫描写入不可见新代期间保留监听事件并落 `dirty`；只有 `published()`（head
//! 已提交）才向监听器确认，未发布析构时回写剩余事件，写库失败则通知 `lost()`。

use rusqlite::params;

use crate::error::Result;
use crate::win::ChangeFeed;
use crate::win::ntfs::now_ticks;

use super::super::db::Store;

/// 全量扫描期间保留监听事件，写入不可见新代的同时把事件路径记入 `dirty`；
/// 只有 `published()`（head 已提交）才向监听器确认。
/// 未发布就析构时把剩余事件重新落 `dirty`；写库失败则通知监听器 `lost()`。
pub(super) struct ScanEvents<'a> {
    store: &'a Store,
    feed: &'a ChangeFeed,
    batch: Option<Vec<(String, i64)>>,
    committed: bool,
}

impl<'a> ScanEvents<'a> {
    pub(super) fn new(store: &'a Store, feed: &'a ChangeFeed) -> Self {
        Self {
            store,
            feed,
            batch: None,
            committed: false,
        }
    }

    /// 取监听器待核对目录快照并以单独的短事务写入 `dirty(vol,path,seq=now)`，返回路径列表。
    pub(super) fn capture(&mut self, now: i64) -> Result<Vec<String>> {
        let batch = self.feed.capture();
        if !batch.is_empty() {
            let volume = self.feed.volume().to_owned();
            self.store.with_conn(|conn| {
                conn.execute_batch("BEGIN IMMEDIATE")?;
                let body = (|| -> Result<()> {
                    for (path, _version) in &batch {
                        conn.execute(
                            "INSERT OR REPLACE INTO dirty(vol,path,seq) VALUES(?1,?2,?3)",
                            params![volume, path, now],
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
                        super::super::db::rollback_quietly(conn);
                        Err(err)
                    }
                }
            })?;
        }
        let keys: Vec<String> = batch.iter().map(|(p, _)| p.clone()).collect();
        self.batch = Some(batch);
        Ok(keys)
    }

    /// head 已提交，向监听器确认本批版本号。
    pub(super) fn published(&mut self) {
        self.committed = true;
        if let Some(batch) = &self.batch {
            self.feed.confirm(batch);
        }
    }
}

impl Drop for ScanEvents<'_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        // 扫描准备期也可能取消，或在分类期间又收到新事件。写库失败仍保留内存队列。
        let remaining = self.feed.capture();
        if remaining.is_empty() {
            return;
        }
        let paths: Vec<String> = remaining.iter().map(|(p, _)| p.clone()).collect();
        if self
            .store
            .mark_dirty(self.feed.volume(), &paths, now_ticks())
            .is_err()
        {
            self.feed.lost();
        }
    }
}
