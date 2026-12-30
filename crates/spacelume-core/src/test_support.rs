//! 测试支撑：`spacelume-core` 共享的合成临时目录夹具（只在测试编译）。
//!
//! `TempDir` 只在 `std::env::temp_dir()` 下自建唯一子目录（pid + 进程内自增序号 +
//! 纳秒 + tag），并解析为规范长路径（避免 Windows 8.3 短名/联接与产品长路径结果不一致）；
//! `Drop` 只清理本测试自己创建的那个目录，绝不接触真实用户数据。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::paths;
use crate::win::ntfs;

/// 把临时目录路径解析为规范长路径（去掉 `\\?\` 前缀）。
///
/// Windows CI 的 `%TEMP%` 常含 8.3 短名（如 `RUNNER~1`），而产品侧通过
/// `GetFinalPathNameByHandleW` 拿到的是长名；夹具统一使用长名，避免把这两者的差异
/// 误当成业务结果差异。
fn canonical_temp_dir(path: &Path) -> PathBuf {
    let resolved = fs::canonicalize(path).expect("规范化测试临时目录");
    let text = resolved.to_string_lossy();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(local) = text.strip_prefix(r"\\?\") {
        PathBuf::from(local)
    } else {
        resolved
    }
}

/// 进程内序号：保证同一测试进程里的每次构造都拿到不同的目录名。
static SEQ: AtomicU64 = AtomicU64::new(0);

/// 每个测试独占的合成临时目录（在系统临时目录下；`Drop` 只清理自己创建的目录）。
pub(crate) struct TempDir {
    /// 规范化后的真实目录长路径（可传给文件系统 API）。
    pub(crate) raw: PathBuf,
    /// `ntfs::normalize` 后的规范盘符路径字符串（可传给按字符串比较的查询/数据库 API）。
    pub(crate) norm: String,
}

impl TempDir {
    /// 在系统临时目录下新建唯一子目录；`tag` 只用于让目录名可读（仅限 ASCII 字母、
    /// 数字、`-`、`_`，防止标签里带上路径分隔符跑到系统临时目录之外）。
    pub(crate) fn new(tag: &str) -> Self {
        assert!(
            !tag.is_empty()
                && tag
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "临时目录标签只能包含 ASCII 字母、数字、'-' 或 '_'：{tag:?}"
        );
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let created = std::env::temp_dir().join(format!(
            "spacelume-test-{tag}-{}-{nanos}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&created).expect("创建测试临时目录");
        let raw = canonical_temp_dir(&created);
        let norm = ntfs::normalize(&raw.to_string_lossy());
        assert!(
            ntfs::is_drive_path(&norm),
            "测试临时目录应规范为盘符路径: {raw:?} -> {norm:?}"
        );
        Self { raw, norm }
    }

    /// 临时目录根路径（未规范化）。
    pub(crate) fn path(&self) -> &Path {
        &self.raw
    }

    /// 合成数据库路径（不会创建数据库文件本身）。
    pub(crate) fn db_path(&self) -> PathBuf {
        self.raw.join("spacelume.db")
    }

    /// 拼接相对路径并规范化为字符串路径（与 `model::paths::combine` 的规则一致）。
    pub(crate) fn child(&self, rel: &str) -> String {
        paths::combine(&self.norm, rel)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // 只清理本测试在系统临时目录下自建的合成目录；失败只提示到测试输出。
        if let Err(err) = fs::remove_dir_all(&self.raw) {
            eprintln!("清理测试临时目录失败：{err}");
        }
    }
}
