//! 反向引用扫描的进程内解析缓存（有界、不落盘、按路径 + 文件大小 + 修改时间校验）。
//!
//! 关联画板每次重新核对（尤其是保存人工规则后的刷新）都会重新扫描同一批候选引用文档。
//! 解析结果只取决于文件内容，因此按「不区分大小写的路径 + 文件字节数 + 修改时间」缓存：
//! 文件未变化时直接复用上次报告，变化时重新经 [`references::file_references`] 只读解析。
//! 缓存只在当前进程内存中保留至多 [`CAPACITY`] 条，按最近最少使用淘汰；不写磁盘、不联网。
//! 文件元数据读取失败（文件消失/不可读）时不使用缓存，直接交给引用解析返回 `None`。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use crate::model::ci::ci_key;
use crate::references::{self, ReferenceReport};

/// 最多保留的解析结果条数（同时覆盖「无结果」的结果）。
const CAPACITY: usize = 256;

struct Entry {
    size: u64,
    modified: Option<SystemTime>,
    report: Option<ReferenceReport>,
    stamp: u64,
    #[cfg(test)]
    hits: u64,
}

struct ParseCache {
    entries: HashMap<String, Entry>,
    tick: u64,
}

fn cache() -> &'static Mutex<ParseCache> {
    static CACHE: OnceLock<Mutex<ParseCache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(ParseCache {
            entries: HashMap::new(),
            tick: 0,
        })
    })
}

/// 只读读取文件的字节数与修改时间；不存在、是目录或元数据不可读时返回 `None`。
fn file_stamp(path: &str) -> Option<(u64, Option<SystemTime>)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some((meta.len(), meta.modified().ok()))
}

fn cache_key(path: &str) -> String {
    ci_key(path.trim_end_matches('\\'))
}

/// 取文件的引用报告（带进程内有界缓存）。
///
/// 命中缓存时返回上次结果（同样克隆一份，调用方可自由修改）；未命中时经
/// [`references::file_references`] 的安全路径校验与限量读取解析后写入缓存。
pub(super) fn parse(path: &str) -> Option<ReferenceReport> {
    let Some((size, modified)) = file_stamp(path) else {
        return references::file_references(path);
    };
    let key = cache_key(path);
    {
        let mut guard = cache()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.tick = guard.tick.wrapping_add(1);
        let tick = guard.tick;
        if let Some(entry) = guard.entries.get_mut(&key)
            && entry.size == size
            && entry.modified == modified
        {
            entry.stamp = tick;
            #[cfg(test)]
            {
                entry.hits = entry.hits.saturating_add(1);
            }
            return entry.report.clone();
        }
    }
    let report = references::file_references(path);
    let mut guard = cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.entries.len() >= CAPACITY
        && !guard.entries.contains_key(&key)
        && let Some(oldest) = guard
            .entries
            .iter()
            .min_by_key(|(_, entry)| entry.stamp)
            .map(|(key, _)| key.clone())
    {
        guard.entries.remove(&oldest);
    }
    guard.tick = guard.tick.wrapping_add(1);
    let stamp = guard.tick;
    guard.entries.insert(
        key,
        Entry {
            size,
            modified,
            report: report.clone(),
            stamp,
            #[cfg(test)]
            hits: 0,
        },
    );
    report
}

/// 清空缓存（测试用，避免用例之间共享状态影响断言）。
#[cfg(test)]
pub(super) fn clear() {
    let mut guard = cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.entries.clear();
}

/// 该路径当前缓存条目的命中次数（测试用）。
#[cfg(test)]
pub(super) fn hits(path: &str) -> Option<u64> {
    let guard = cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.entries.get(&cache_key(path)).map(|entry| entry.hits)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::test_support::TempDir;

    const XMP: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>样本</dc:title></rdf:Description></rdf:RDF></x:xmpmeta>"#;

    #[test]
    fn parse_cache_hits_for_unchanged_file_and_revalidates_after_change() {
        clear();
        let dir = TempDir::new("relation-cache");
        let path = dir.path().join("sample.xmp");
        fs::write(&path, XMP).expect("写入样本 XMP");
        let text = path.to_string_lossy().into_owned();

        let first = parse(&text).expect("首次解析应返回报告");
        assert_eq!(first.format, "XMP");
        assert_eq!(hits(&text), Some(0), "首次解析不应记为命中");

        let second = parse(&text).expect("未变化文件应命中缓存");
        assert_eq!(second, first);
        assert_eq!(hits(&text), Some(1), "第二次解析应命中缓存");

        // 内容变化（长度不同）后应重新解析，而不是返回旧报告。
        let changed = format!("{XMP}<!-- 变更 -->");
        fs::write(&path, &changed).expect("改写样本 XMP");
        let third = parse(&text).expect("变化后的文件应重新解析");
        assert_eq!(third, first);
        assert_eq!(hits(&text), Some(0), "文件变化后缓存命中计数应重置");
        let fourth = parse(&text).expect("新内容再次命中缓存");
        assert_eq!(fourth, third);
        assert_eq!(hits(&text), Some(1));
    }

    #[test]
    fn parse_cache_does_not_store_results_for_missing_file() {
        clear();
        let dir = TempDir::new("relation-cache-missing");
        let missing = dir.path().join("gone.xmp");
        let text = missing.to_string_lossy().into_owned();
        assert!(parse(&text).is_none(), "缺失文件应返回 None");
        assert_eq!(hits(&text), None, "元数据不可用时不应写入缓存");
    }
}
