//! 大文件候选（≥100 MiB）的后台分页查询。
//!
//! 约定：
//! - 策略过滤（保护路径、着色器数据、私有数据等）属于规则/清理模块，store 不反向依赖，
//!   通过 [`LargeItemPolicy`] 由调用方注入。
//! - 读取由 [`ReadStore`] 的只读连接提供同一快照语义。
//! - [`LargeFile::modified_utc`] 保留原始 FILETIME 100ns 刻度（`FileFact.modified`），
//!   由查询层换算 Unix 秒/本地时间。
//! - SQL 过滤（`bill>0 AND bytes>=100MiB AND links=1`、父目录可读、归属类别不在
//!   系统/共享/应用/游戏）；策略过滤不计入页偏移；`has_more` 在读到第 `size+1` 个候选时置位。

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::model::models::Volume;
use crate::model::paths;
use crate::win::CancelToken;

use super::db::{ReadStore, invalid_data, io_other};
use super::index_queries::active_generation;

/// 大文件下限：100 MiB。
pub const LARGE_MINIMUM: i64 = 100 * 1024 * 1024;

/// 大文件候选的过滤谓词。
pub const LARGE_FILTER: &str = "folder=0 AND skip IS NULL AND bill>0 AND bytes>=104857600";

/// 大文件候选的覆盖索引定义。
pub const LARGE_INDEX: &str = "CREATE INDEX IF NOT EXISTS by_large ON entry(g,bytes DESC,n) WHERE folder=0 AND skip IS NULL AND bill>0 AND bytes>=104857600";

/// 大文件候选行（数据库层，尚未做实时文件核对）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LargeCandidate {
    /// 文件身份键 `entry.k`。
    pub key: String,
    /// 文件名 `entry.name`。
    pub name: String,
    /// 计费字节 `entry.bytes`。
    pub bytes: i64,
    /// 父目录 `entry.dir`。
    pub parent_dir: String,
    /// 拼接后的完整路径。
    pub path: String,
    /// `entry.changed`（FILETIME 刻度）。
    pub changed: i64,
    /// 归属类别 `decision.kind`。
    pub kind: String,
    /// 归属 `decision.owner`。
    pub owner: String,
}

/// 通过实时核对的大文件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LargeFile {
    /// 完整路径。
    pub path: String,
    /// 文件身份键。
    pub key: String,
    /// 所在卷 Id。
    pub volume: String,
    /// 实际分配字节（`FileFact.allocated`）。
    pub allocated: i64,
    /// 修改时间（FILETIME 100ns 刻度）。
    pub modified_utc: i64,
}

/// 大文件分页结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LargePage {
    /// 本页条目。
    pub items: Vec<LargeFile>,
    /// 被策略或实时核对跳过的条数。
    pub skipped: u32,
    /// 是否还有下一页。
    pub has_more: bool,
}

/// 大文件列表的策略过滤：返回 `true` 表示该路径不应进入大文件列表（计入 `skipped`）。
pub trait LargeItemPolicy {
    /// 是否屏蔽该路径。
    fn blocked(&self, path: &str) -> bool;
}

/// 默认不屏蔽任何路径（测试/无策略场景）。
impl LargeItemPolicy for () {
    fn blocked(&self, _path: &str) -> bool {
        false
    }
}

/// 按 `bytes DESC, n` 返回满足条件的大文件候选（`minimum >= LARGE_MINIMUM` 由调用方校验）。
pub fn large_candidates(
    conn: &Connection,
    generation: i64,
    minimum: i64,
) -> Result<Vec<LargeCandidate>> {
    let has_index: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='index' AND name='by_large'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let hint = if has_index.is_some() {
        " INDEXED BY by_large "
    } else {
        " "
    };
    let sql = format!(
        "WITH ranked AS (SELECT n,p,k,bytes,name,bill,changed FROM entry{hint} WHERE g=?1 AND {LARGE_FILTER} AND bytes>=?2 AND links=1)
SELECT e.k,e.name,e.bytes,p.dir,e.changed,p.n,d.kind,d.owner FROM ranked e
CROSS JOIN entry p ON p.g=?1 AND p.n=e.p
CROSS JOIN decision d ON d.t=e.bill AND d.g=?1
WHERE d.kind NOT IN ('系统','共享占用','应用','游戏') AND p.skip IS NULL ORDER BY e.bytes DESC,e.n"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![generation, minimum], |r| {
        let key: String = r.get(0)?;
        let name: String = r.get(1)?;
        let bytes: i64 = r.get(2)?;
        let parent_dir: String = r.get(3)?;
        let changed: i64 = r.get(4)?;
        let kind: String = r.get(6)?;
        let owner: String = r.get(7)?;
        let path = paths::combine(&parent_dir, &name);
        Ok(LargeCandidate {
            key,
            name,
            bytes,
            parent_dir,
            path,
            changed,
            kind,
            owner,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

/// 实时核对：路径安全、卷一致、最终路径一致，且仍是非目录、单链接、身份键相同、分配大小相同的文件。
///
/// 策略项由调用方通过 [`LargeItemPolicy::blocked`] 提前过滤。
pub fn large_file_current(
    path: &str,
    volume: &str,
    key: &str,
    size: i64,
) -> Option<crate::win::FileFact> {
    use crate::win::ntfs;
    if ntfs::safe_parents(path, true).is_err() {
        return None;
    }
    if ntfs::volume_at(path).ok()?.id != volume {
        return None;
    }
    let handle = ntfs::open(path).ok()?;
    if !ntfs::same(&ntfs::final_name(&handle).ok()?, path) {
        return None;
    }
    let fact = ntfs::fact_handle(&handle, path).ok()?;
    if fact.folder() || fact.links != 1 || fact.tag_key() != key || fact.allocated != size {
        return None;
    }
    Some(fact)
}

impl ReadStore {
    /// 分页读取通过实时核对的大文件；策略屏蔽或核对失败的候选计入 `skipped`。
    ///
    /// 错误：盘不支持/无索引代或需要重新核对 → `Io`；分页/下限参数越界 → `InvalidData`。
    pub fn large_items(
        &self,
        disk: &Volume,
        policy: &dyn LargeItemPolicy,
        minimum: i64,
        page: i32,
        size: i32,
        token: &CancelToken,
    ) -> Result<LargePage> {
        if !disk.supported() || disk.generation <= 0 {
            return Err(io_other("所选盘暂时没有在线索引。"));
        }
        if !(1..=100).contains(&size) || minimum < LARGE_MINIMUM || !(0..=100_000).contains(&page) {
            return Err(invalid_data("大文件分页参数超出范围。"));
        }
        let candidates = self.with_conn(|conn| {
            let g = active_generation(conn, disk)?;
            large_candidates(conn, g, minimum)
        })?;
        let mut result = LargePage::default();
        let mut skip: i64 = i64::from(page) * i64::from(size);
        let mut visited: i32 = 0;
        for cand in candidates {
            token.check()?;
            if policy.blocked(&cand.path) {
                result.skipped += 1;
                continue;
            }
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if visited == size {
                result.has_more = true;
                break;
            }
            visited += 1;
            match large_file_current(&cand.path, &disk.id, &cand.key, cand.bytes) {
                Some(fact) if fact.modified > 0 => result.items.push(LargeFile {
                    path: cand.path,
                    key: cand.key,
                    volume: disk.id.clone(),
                    allocated: fact.allocated,
                    modified_utc: fact.modified,
                }),
                _ => result.skipped += 1,
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
