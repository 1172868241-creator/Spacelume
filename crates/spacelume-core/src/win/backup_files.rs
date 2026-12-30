//! SQLite 数据库文件位置与伴随日志的安全检查。
//!
//! 打开主库前核实数据库及其 `-wal` / `-shm` / `-journal` 伴随文件都不是链接、占位文件或同名目录；
//! 只包含数据库打开路径用到的检查。

use super::ntfs;
use super::util::{io_other, is_win32_code};
use crate::error::{Result, SpacelumeError};

/// 打开 SQLite 前核实主库及其 `-wal` / `-shm` / `-journal` 都不是链接、占位文件或同名目录。
///
/// 返回 `Ok(true)` 表示主库已存在（调用方用 ReadWrite 打开）；`Ok(false)` 表示主库不存在且
/// 没有遗留日志（调用方用 ReadWriteCreate 新建）。
/// 失败：父级路径不可核实 / 发现链接或同名目录 / 只有日志没有主库，都返回 `Io`；
/// `GetFileAttributesW` 等系统调用失败返回 `Win32`。
pub fn check_database_path(file: &str) -> Result<bool> {
    // includeFile = false：只核实父目录链，不要求主文件已存在。
    if let Err(err) = ntfs::safe_parents(file, false) {
        let reason = match &err {
            SpacelumeError::InvalidData(msg) => msg.clone(),
            SpacelumeError::Win32 { code, .. } => ntfs::message(*code),
            other => other.to_string(),
        };
        return Err(io_other(&format!("无法核实数据库位置。{reason}")));
    }
    let exists = ordinary(file, file)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        if ordinary(&format!("{file}{suffix}"), file)? && !exists {
            return Err(io_other(
                "只找到数据库日志。请保留原目录，使用完整副本恢复。",
            ));
        }
    }
    Ok(exists)
}

/// 检查单个路径上的数据库或日志文件。
///
/// 只有"普通、非目录、非间接、硬链接数恰为 1"的已存在文件返回 `Ok(true)`；
/// 不存在返回 `Ok(false)`。伴随日志在两次检查之间消失（`ERROR_FILE_NOT_FOUND`）按不存在处理
/// （其它连接关闭时 SQLite 会回收临时日志）。
fn ordinary(path: &str, main: &str) -> Result<bool> {
    let flags = match ntfs::file_attributes(path) {
        Ok(f) => f,
        Err(err) => {
            if is_win32_code(&err, 2) {
                // ERROR_FILE_NOT_FOUND
                return Ok(false);
            }
            // 除"文件不存在"外的 GetFileAttributes 失败统一返回 Io 错误。
            return Err(io_other("无法核实数据库或日志文件。"));
        }
    };
    if ntfs::indirect(flags) || (flags & ntfs::DIRECTORY_FLAG) != 0 {
        return Err(io_other(
            "数据库或日志存在链接、占位文件或同名目录，已停止打开。",
        ));
    }
    match ntfs::fact(path) {
        Ok(f) => {
            if f.links == 1 {
                Ok(true)
            } else {
                Err(io_other(
                    "数据库或日志存在链接、占位文件或同名目录，已停止打开。",
                ))
            }
        }
        Err(err) => {
            // 只有非主库文件遇到 Win32 错误码 2（文件不存在）才返回 false；
            // 其它错误向外传播。
            if path != main && is_win32_code(&err, 2) {
                Ok(false)
            } else {
                Err(err)
            }
        }
    }
}

#[cfg(test)]
mod tests;
