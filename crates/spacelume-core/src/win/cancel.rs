//! 协作式取消令牌。
//!
//! 取消以 `SpacelumeError::Io(ErrorKind::Interrupted)` 表示，用 [`is_cancelled_error`] 识别。
//! 令牌初始为未取消状态；不需要取消时使用默认令牌且不调用 [`CancelToken::cancel`]。

use crate::error::SpacelumeError;
use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// 可克隆的取消令牌（内部共享一个原子标志）。
#[derive(Clone, Debug, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    /// 新建未取消的令牌。
    pub fn new() -> Self {
        Self::default()
    }

    /// 请求取消（协作式：正在阻塞的 Win32 调用不会被强行打断）。
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// 是否已请求取消。
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// 已取消时返回中断错误，否则返回 `Ok(())`。
    pub fn check(&self) -> crate::Result<()> {
        if self.is_cancelled() {
            Err(cancelled_error())
        } else {
            Ok(())
        }
    }
}

/// 构造"操作已取消"错误。
pub fn cancelled_error() -> SpacelumeError {
    SpacelumeError::Io(std::io::Error::new(ErrorKind::Interrupted, "操作已取消"))
}

/// 判断错误是否由 [`CancelToken::check`] 返回（`ErrorKind::Interrupted`）。
pub fn is_cancelled_error(err: &SpacelumeError) -> bool {
    matches!(err, SpacelumeError::Io(e) if e.kind() == ErrorKind::Interrupted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_starts_active_and_reports_cancel() {
        let token = CancelToken::new();
        assert!(!token.is_cancelled());
        assert!(token.check().is_ok());

        let clone = token.clone();
        token.cancel();
        assert!(clone.is_cancelled());
        let err = clone.check().expect_err("取消后 check 必须失败");
        assert!(is_cancelled_error(&err));
        assert!(err.to_string().contains("操作已取消"));
    }

    #[test]
    fn non_cancel_errors_are_not_misclassified() {
        let other = crate::error::SpacelumeError::InvalidData("x".into());
        assert!(!is_cancelled_error(&other));
        let interrupted_io = crate::error::SpacelumeError::Io(std::io::Error::new(
            ErrorKind::Interrupted,
            "其它中断",
        ));
        assert!(is_cancelled_error(&interrupted_io));
    }
}
