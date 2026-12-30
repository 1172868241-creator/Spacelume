//! Spacelume 核心库（单个 crate）。
//!
//! 模块职责见 `docs/architecture.md` §2。模块间允许互相调用；`unsafe` 只允许出现在
//! [`win`] 模块目录内，其他位置一律安全 Rust。

pub mod artwork;
pub mod category_labels;
pub mod classify;
pub mod collections;
pub mod error;
pub mod history;
pub mod ipc;
pub mod model;
pub mod query;
pub mod references;
pub mod relations;
pub mod scan;
pub mod store;
#[cfg(test)]
mod test_support;
pub mod thumbnails;
pub mod wallpapers;
pub mod win;

pub use error::{Result, SpacelumeError};

/// 产品名（窗口标题、日志前缀共用）。
pub const APP_NAME: &str = "Spacelume";
