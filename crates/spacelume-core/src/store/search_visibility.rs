//! 为一次搜索生成卷内排除条件。
//!
//! 隐私空间功能不在范围内（`docs/scope.md` §3、`architecture.md` §11）：不生成排除 SQL，
//! 入口始终返回空条件（搜索不排除任何条目）；也不注册隐私相关的排序规则与自定义函数。

use rusqlite::Connection;

/// 搜索可见性条件的构造入口。
pub struct SearchVisibility;

impl SearchVisibility {
    /// 返回卷内排除条件：恒为空串，不修改 `args`。
    pub fn where_clause(
        _conn: &Connection,
        _disk: &crate::model::models::Volume,
        _generation: &str,
        _args: &mut Vec<rusqlite::types::Value>,
    ) -> &'static str {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_is_empty_without_private_space() {
        let conn = Connection::open_in_memory().expect("内存库");
        let disk = crate::model::models::Volume::default();
        let mut args = Vec::new();
        assert_eq!(
            SearchVisibility::where_clause(&conn, &disk, "?1", &mut args),
            ""
        );
        assert!(args.is_empty());
    }
}
