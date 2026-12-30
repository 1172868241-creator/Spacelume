//! 协作式取消的轻量信号。
//!
//! v1 的扫描编排另有自己的取消标志；这里只给纯逻辑函数提供最小抽象，不引入异步运行时。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use thiserror::Error;

/// 操作已按调用方要求取消（`Info::short_error` 映射为「已取消」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("已取消")]
pub struct OperationCancelled;

/// 可克隆的取消标志；`cancel()` 之后所有 `is_cancelled()` 返回真。
#[derive(Debug, Clone, Default)]
pub struct CancelFlag {
    flag: Arc<AtomicBool>,
}

impl CancelFlag {
    /// 新建未取消的标志。
    pub fn new() -> Self {
        Self::default()
    }

    /// 请求取消。
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    /// 是否已请求取消。
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    /// 若已取消则返回 [`OperationCancelled`]。
    pub fn check(&self) -> Result<(), OperationCancelled> {
        if self.is_cancelled() {
            Err(OperationCancelled)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_flag_is_shared_between_clones() {
        let flag = CancelFlag::new();
        let clone = flag.clone();
        assert!(flag.check().is_ok());
        clone.cancel();
        assert!(flag.is_cancelled());
        assert_eq!(flag.check(), Err(OperationCancelled));
        assert_eq!(OperationCancelled.to_string(), "已取消");
    }
}
