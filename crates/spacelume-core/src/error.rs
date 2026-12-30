//! 核心错误类型（`architecture.md` §10）。

use thiserror::Error;

/// Spacelume 核心库的统一错误。
#[derive(Debug, Error)]
pub enum SpacelumeError {
    /// 文件系统读写失败。
    #[error("文件读写失败：{0}")]
    Io(#[from] std::io::Error),
    /// SQLite 访问失败（M3 接入 `rusqlite` 后改为具体错误透传）。
    #[error("数据库错误：{0}")]
    Sqlite(String),
    /// Windows API 调用失败。
    #[error("Windows API 调用失败：{api}（错误码 {code}）")]
    Win32 {
        /// Win32 错误码。
        code: u32,
        /// 调用的 API 名称。
        api: &'static str,
    },
    /// 请求的数据不存在。
    #[error("未找到：{0}")]
    NotFound(String),
    /// 数据内容不符合预期。
    #[error("数据无效：{0}")]
    InvalidData(String),
    /// 当前平台或当前版本不支持该能力。
    #[error("暂不支持：{0}")]
    Unsupported(String),
    /// 用户主动请求的外部程序启动失败（例如系统文件管理器）。
    #[error("{0}")]
    Launch(String),
}

/// 核心库统一结果类型。
pub type Result<T> = std::result::Result<T, SpacelumeError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_messages_are_chinese() {
        let err = SpacelumeError::Unsupported("AVIF".to_owned());
        assert_eq!(err.to_string(), "暂不支持：AVIF");
    }
}
