//! 分类浏览用到的入口覆盖索引定义（`by_size` / `by_empty_charge`）。
//!
//! 本模块只提供索引 DDL 常量；分页与浏览查询由上层查询模块实现。

/// 有正计费字节的普通文件的过滤条件。
pub const CHARGED_FILES: &str = "folder=0 AND skip IS NULL AND bill>0 AND bytes>0";

/// 已计费但分配大小为 0 的普通文件的过滤条件。
pub const EMPTY_FILES: &str = "folder=0 AND skip IS NULL AND bill>0 AND bytes=0";

/// 按大小与空文件计费的覆盖索引定义。
pub const CATALOG_SCHEMA: &str = "CREATE INDEX IF NOT EXISTS by_size ON entry(g,bytes DESC,n,bill) WHERE folder=0 AND skip IS NULL AND bill>0 AND bytes>0;\
CREATE INDEX IF NOT EXISTS by_empty_charge ON entry(g,bill) WHERE folder=0 AND skip IS NULL AND bill>0 AND bytes=0;";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_schema_matches_old_predicates() {
        assert!(CATALOG_SCHEMA.contains("by_size ON entry(g,bytes DESC,n,bill)"));
        assert!(CATALOG_SCHEMA.contains("by_empty_charge ON entry(g,bill)"));
        assert!(CHARGED_FILES.contains("bill>0"));
        assert!(EMPTY_FILES.contains("bytes=0"));
    }
}
