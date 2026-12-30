//! 按顶层位置的分类聚合（只存汇总计数，从不存文件列表）。
//!
//! 固定分类映射：本文件 `add()` 只产生 `系统 / 媒体 / 文档 / 其他已用` 等内部桶（另有 `应用`、`游戏`），
//! 展示层用 `classify::kind::Kind::category()` 归并到固定 13 类口径（见 `classify/kind.rs` 模块注释）。
//! `StoragePart` 只保留归属/计量字段；目录浏览页条目/海报、图标与包展示
//! （`scope.md` §3 明确不做）不在模型内。

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use super::ci::{CiSet, ci_eq, contains_ci, starts_with_ci};
use super::paths;

/// 一个顶层位置（或合并桶）的分类聚合。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoragePart {
    pub kind: String,
    pub owner: String,
    pub title: String,
    pub role: String,
    pub reason: String,
    pub association: String,
    pub path: String,
    pub bytes: i64,
    pub files: i64,
}

impl StoragePart {
    /// 拷贝一份聚合结果。
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

fn set(values: &[&str]) -> CiSet {
    CiSet::from_slice(values)
}

fn media_exts() -> &'static CiSet {
    static SET: LazyLock<CiSet> = LazyLock::new(|| {
        set(&[
            ".bmp", ".png", ".gif", ".jpg", ".jpeg", ".webp", ".heif", ".heic", ".avif", ".tif",
            ".tiff", ".cr2", ".nef", ".dng", ".raw", ".arw", ".mp4", ".avi", ".mov", ".mkv",
            ".webm", ".wmv", ".m4v", ".mpg", ".mpeg", ".flv", ".mxf", ".braw", ".mp3", ".wma",
            ".wav", ".flac", ".ogg", ".m4a", ".aac", ".opus", ".aiff",
        ])
    });
    &SET
}

fn doc_exts() -> &'static CiSet {
    static SET: LazyLock<CiSet> = LazyLock::new(|| {
        set(&[
            ".doc", ".docx", ".docm", ".ppt", ".pptx", ".xls", ".xlsx", ".xlsm", ".pdf", ".txt",
            ".md", ".csv", ".pptm", ".odt", ".ods", ".rtf", ".epub", ".mobi", ".wps", ".et",
            ".pages", ".key", ".numbers", ".one",
        ])
    });
    &SET
}

fn system_roots() -> &'static CiSet {
    static SET: LazyLock<CiSet> = LazyLock::new(|| {
        set(&[
            "pagefile.sys",
            "hiberfil.sys",
            "swapfile.sys",
            "bootmgr",
            "bootnxt",
            "dumpstack.log.tmp",
            "memory.dmp",
        ])
    });
    &SET
}

fn default_windows_dir() -> String {
    std::env::var("WINDIR")
        .or_else(|_| std::env::var("SystemRoot"))
        .unwrap_or_else(|_| "C:\\Windows".to_owned())
}

/// 从 `path` 的第 `skip_chars` 个字符起找 `target` 的字节位置（不拆 UTF-8 边界）。
fn find_from_char(path: &str, target: char, skip_chars: usize) -> Option<usize> {
    path.char_indices()
        .skip(skip_chars)
        .find(|&(_, c)| c == target)
        .map(|(i, _)| i)
}

/// 分类聚合器：按顶层位置累计文件数与字节数。
///
/// 构造时注入 Windows 目录；默认读环境 `WINDIR`/`SystemRoot`。
pub struct DiskBreakdown {
    windows: String,
    buckets: HashMap<String, usize>,
    parts: Vec<StoragePart>,
}

impl Default for DiskBreakdown {
    fn default() -> Self {
        Self::new()
    }
}

impl DiskBreakdown {
    pub const SYSTEM_FILES: &'static str = "系统";
    pub const MEDIA: &'static str = "媒体";
    pub const DOCUMENTS: &'static str = "文档";
    pub const OTHER: &'static str = "其他已用";
    /// 同时是固定分类展示名。
    pub const APPS: &'static str = "应用";
    /// 同时是固定分类展示名。
    pub const GAMES: &'static str = "游戏";

    /// 以系统 Windows 目录（环境变量）创建。
    pub fn new() -> Self {
        Self::with_windows_dir(&default_windows_dir())
    }

    /// 以指定 Windows 目录创建（测试用合成值，不读真实盘）。
    pub fn with_windows_dir(windows_dir: &str) -> Self {
        Self {
            windows: (windows_dir.to_owned()).trim_end_matches('\\').to_owned() + "\\",
            buckets: HashMap::new(),
            parts: Vec::new(),
        }
    }

    /// 累计一个文件并返回所属桶。
    ///
    /// 边界：不假定 `path` 至少 3 个字符；短路径按整串/前缀安全处理，不 panic。
    pub fn add(&mut self, path: &str, bytes: i64) -> &mut StoragePart {
        let mut kind = Self::OTHER;
        let boundary = find_from_char(path, '\\', 3);
        let tail3: String = path.chars().skip(3).collect();
        let mut dir: String = match boundary {
            None => path.chars().take(3).collect(),
            Some(b) => path[..b].to_owned(),
        };
        if starts_with_ci(path, &self.windows)
            || (boundary.is_none() && system_roots().contains(&tail3))
        {
            kind = Self::SYSTEM_FILES;
        } else {
            // 软件与配置目录下的资源不算个人媒体。
            let top: &str = dir.get(3..).unwrap_or("");
            if !ci_eq(top, "Program Files")
                && !ci_eq(top, "Program Files (x86)")
                && !ci_eq(top, "ProgramData")
                && !contains_ci(path, "\\AppData\\")
            {
                let ext = paths::extension(path);
                if media_exts().contains(ext) {
                    kind = Self::MEDIA;
                } else if doc_exts().contains(ext) {
                    kind = Self::DOCUMENTS;
                }
                if ci_eq(top, "Users")
                    && let Some(b) = boundary
                {
                    // user：boundary 之后下一个分隔符的位置；next：user 之后下一个分隔符的位置。
                    let user = path
                        .get(b + 1..)
                        .and_then(|rest| rest.find('\\'))
                        .map(|i| b + 1 + i);
                    let next = user.and_then(|u| {
                        path.get(u + 1..)
                            .and_then(|rest| rest.find('\\'))
                            .map(|i| u + 1 + i)
                    });
                    if let Some(n) = next {
                        // 只接受 >0 的位置；盘符路径的 next 必然 >0
                        dir = path[..n].to_owned();
                    } else if let Some(u) = user
                        && u > 0
                    {
                        dir = path[..u].to_owned();
                    }
                }
            }
        }
        let mut key = format!("{kind}|{dir}");
        if self.parts.len() >= 1800 {
            key = format!("{kind}|");
            dir.clear();
        }
        let idx = match self.buckets.get(&key) {
            Some(&i) => i,
            None => {
                let i = self.parts.len();
                self.parts.push(StoragePart {
                    kind: kind.to_owned(),
                    path: dir,
                    ..StoragePart::default()
                });
                self.buckets.insert(key, i);
                i
            }
        };
        let part = &mut self.parts[idx];
        part.bytes += bytes;
        part.files += 1;
        part
    }

    /// 只返回有文件的桶，按字节降序（稳定排序）。
    pub fn results(&self) -> Vec<StoragePart> {
        let mut out: Vec<StoragePart> =
            self.parts.iter().filter(|e| e.files > 0).cloned().collect();
        out.sort_by_key(|part| std::cmp::Reverse(part.bytes));
        out
    }
}

#[cfg(test)]
mod tests;
