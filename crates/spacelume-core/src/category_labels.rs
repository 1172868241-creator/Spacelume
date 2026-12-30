//! 手动改分类规则（`docs/scope.md` §4.11、`docs/design.md` §3.2、`docs/architecture.md` §5/§7）。
//!
//! - 规则保存「目录（盘符根下第 1 至第 5 级）→ 固定分类」或「应用 → 固定分类」；目标分类必须是
//!   [`ASSIGNABLE_CATEGORIES`] 之一，`category` 为空即删除规则、恢复自动分类。
//! - 只写入自有数据库（默认项目根下 `date\spacelume.db`）的 `category_rules` 辅助表：
//!   不修改扫描决策、索引或任何用户文件，不移动/删除文件。
//! - 读取时（`query::online_category_bytes` / `disk_categories`）在内存中把目录或应用命中的字节
//!   改记到规则分类；规则优先级：更深的目录规则 > 更浅的目录规则 > 应用 > 自动分类。
//! - 目录规则只接受盘符根下第 1 至第 5 级目录（`X:\a` … `X:\a\b\c\d\e`）；
//!   盘符根、盘符根下第 6 级及更深目录拒绝。
//!   「照片」「视频」「音乐」「AI 模型」「数据文件」等固定分类对全部目录与应用生效。

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::classify::Kind;
use crate::error::{Result, SpacelumeError};
use crate::store::db::{ReadStore, Store};

/// 可手动选择的固定分类（固定 13 类中排除兜底的「其他已用」）。
pub const ASSIGNABLE_CATEGORIES: [&str; 12] = [
    Kind::CATEGORY_PHOTO,
    Kind::CATEGORY_VIDEO,
    Kind::CATEGORY_MUSIC,
    Kind::CATEGORY_GAMES,
    Kind::CATEGORY_PROJECTS,
    Kind::CATEGORY_DOCS,
    Kind::CATEGORY_APPS,
    Kind::CATEGORY_WINDOWS_SYSTEM,
    Kind::CATEGORY_AI_MODELS,
    Kind::CATEGORY_DATA_FILES,
    Kind::CATEGORY_BACKUP_ARCHIVE,
    Kind::CATEGORY_DOWNLOADS,
];

/// 规则作用域：目录。
pub const SCOPE_DIR: &str = "dir";
/// 规则作用域：应用。
pub const SCOPE_APP: &str = "app";

/// 目录规则路径最大字符数（`trim()` 之后）。
const MAX_PATH_CHARS: usize = 1024;
/// 应用规则标识最大字符数（`trim()` 之后）。
const MAX_APP_KEY_CHARS: usize = 200;
/// 目录规则允许的最大层级（盘符根不算层级：`X:\a` 为第 1 级，`X:\a\b\c\d\e` 为第 5 级）。
pub const MAX_DIR_DEPTH: usize = 5;

/// 目录行（`list_manual_category_targets` 的 `directories[]` / `children[]` 与
/// `list_manual_category_children` 的直接子目录列表）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct CategoryDirRow {
    /// 目录绝对路径（如 `G:\data`、`G:\data\sub`）。
    pub path: String,
    /// 目录名（路径最后一段）。
    pub name: String,
    /// 该目录子树当前 head 的字节合计。
    pub bytes: u64,
    /// 该目录子树的文件数合计。
    pub files: u64,
    /// 自动分类（该目录下自然归属字节最多的固定分类）。
    pub auto_category: String,
    /// 该目录自身的手动分类规则；未设置时不返回该字段。下级目录未设置而最近祖先目录有规则时，
    /// 前端按最近祖先规则显示「跟随」提示；生效优先级为更深的目录规则 > 更浅的目录规则 > 应用 > 自动。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual: Option<String>,
    /// 初始目标中一级目录行带二级目录；更深的子目录由 `list_manual_category_children` 按需返回
    /// （懒加载行该字段为空数组）。
    #[serde(default)]
    pub children: Vec<CategoryDirRow>,
}

/// 应用行（`list_manual_category_targets` 的 `apps[]`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct CategoryAppRow {
    /// 应用归属标识（`decision.owner`，如 `steam:730`、`app:...`）。
    pub id: String,
    /// 中文展示名。
    pub name: String,
    /// 占用字节数。
    pub bytes: u64,
    /// 自动分类（`游戏` 或 `应用`）。
    pub auto_category: String,
    /// 该应用的手动分类规则；未设置时不返回该字段。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual: Option<String>,
}

/// 手动改分类面板的全部可选目标（目录 + 应用）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export))]
pub struct ManualCategoryTargets {
    /// 一级目录列表（初始只带二级目录 `children`；更深目录按需通过 `list_manual_category_children`
    /// 展开展示），按字节降序。
    pub directories: Vec<CategoryDirRow>,
    /// 应用列表，按字节降序。
    pub apps: Vec<CategoryAppRow>,
    /// 当前全部目录规则条数（含第 3–5 级未随初始树返回的规则）。
    pub manual_dir_count: u64,
}

/// 已保存的手动分类规则集合（规范化键 → 固定分类展示名）。
#[derive(Debug, Clone, Default)]
pub(crate) struct ManualRules {
    /// 目录规则：规范化目录路径（小写）→ 分类。
    pub(crate) dirs: BTreeMap<String, String>,
    /// 应用规则：小写应用标识 → 分类。
    pub(crate) apps: BTreeMap<String, String>,
}

impl ManualRules {
    /// 应用命中规则时返回分类。
    pub(crate) fn app_category(&self, owner: &str) -> Option<&str> {
        let key = owner.trim().to_lowercase();
        if key.is_empty() {
            return None;
        }
        self.apps.get(&key).map(String::as_str)
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1",
            params![name],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

/// 比较用目录键：去首尾空白、斜杠统一为反斜杠、去尾部反斜杠、转小写。
/// 仅用于规则比较，不用于文件操作。
pub(crate) fn normalized_dir_key(path: &str) -> String {
    path.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// 规范化目录键的层级（盘符根不算层级：`g:\a` → 1，`g:\a\b` → 2）；非法键返回 0。
pub(crate) fn dir_key_depth(key: &str) -> usize {
    let bytes = key.as_bytes();
    if bytes.len() < 4 || bytes[1] != b':' || bytes[2] != b'\\' {
        return 0;
    }
    key[2..]
        .split('\\')
        .filter(|segment| !segment.is_empty())
        .count()
}

/// 规范化目录键的直接父目录键（`g:\a\b` → `g:\a`）；一级目录或非法键返回 `None`。
pub(crate) fn parent_dir_key(key: &str) -> Option<String> {
    let idx = key.rfind('\\')?;
    if idx <= 2 {
        return None;
    }
    Some(key[..idx].to_owned())
}

/// 校验并规范化目录规则路径：必须为本机盘符绝对路径，且为盘符根下第 1 至第 5 级目录
/// （`X:\a` … `X:\a\b\c\d\e`）；拒绝盘符根、更深目录、控制字符、空段与 `.`/`..`。
/// 返回 `(规范化键, 显示路径)`。
pub(crate) fn normalize_dir_rule_path(input: &str) -> Result<(String, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(SpacelumeError::InvalidData("标注路径不能为空。".to_owned()));
    }
    if trimmed.chars().count() > MAX_PATH_CHARS {
        return Err(SpacelumeError::InvalidData(format!(
            "标注路径不能超过 {MAX_PATH_CHARS} 个字符。"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(SpacelumeError::InvalidData(
            "标注路径包含非法控制字符。".to_owned(),
        ));
    }
    let unified = trimmed.replace('/', "\\");
    let bytes = unified.as_bytes();
    let has_drive =
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    if !has_drive {
        return Err(SpacelumeError::InvalidData(
            "仅支持本机盘符绝对路径的目录（如 G:\\data 或 G:\\data\\sub）。".to_owned(),
        ));
    }
    let trimmed_end = unified.trim_end_matches('\\');
    if trimmed_end.len() <= 2 {
        return Err(SpacelumeError::InvalidData(format!(
            "手动分类只支持盘符根下第 1 至第 {MAX_DIR_DEPTH} 级目录（如 G:\\data 或 G:\\data\\sub），不能是盘符根目录。"
        )));
    }
    // 前三字节必为 ASCII（盘符 + 冒号 + 反斜杠），第 4 字节起是目录部分。
    let tail = &trimmed_end[3..];
    let segments: Vec<&str> = tail.split('\\').collect();
    if segments
        .iter()
        .any(|segment| segment.is_empty() || *segment == "." || *segment == "..")
    {
        return Err(SpacelumeError::InvalidData(
            "标注路径不能包含空目录段、`.` 或 `..`。".to_owned(),
        ));
    }
    if segments.len() > MAX_DIR_DEPTH {
        return Err(SpacelumeError::InvalidData(format!(
            "手动分类最多支持第 {MAX_DIR_DEPTH} 级目录（如 E:\\SteamLibrary\\steamapps\\common\\游戏），不支持更深的目录。"
        )));
    }
    Ok((trimmed_end.to_lowercase(), trimmed_end.to_owned()))
}

/// 校验应用规则标识：去首尾空白后非空、不含控制字符、长度受限。返回 `(规范化键, 显示标识)`。
fn normalize_app_rule_key(input: &str) -> Result<(String, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(SpacelumeError::InvalidData("应用标识不能为空。".to_owned()));
    }
    if trimmed.chars().count() > MAX_APP_KEY_CHARS {
        return Err(SpacelumeError::InvalidData(format!(
            "应用标识不能超过 {MAX_APP_KEY_CHARS} 个字符。"
        )));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(SpacelumeError::InvalidData(
            "应用标识包含非法控制字符。".to_owned(),
        ));
    }
    Ok((trimmed.to_lowercase(), trimmed.to_owned()))
}

/// 读取手动分类规则；旧库 / 尚无辅助表时返回空规则。
pub(crate) fn rules(store: &ReadStore) -> Result<ManualRules> {
    store.with_conn(|conn| {
        if !table_exists(conn, "category_rules")? {
            return Ok(ManualRules::default());
        }
        let mut stmt = conn.prepare("SELECT scope, key, category FROM category_rules")?;
        let mut rows = stmt.query([])?;
        let mut out = ManualRules::default();
        while let Some(row) = rows.next()? {
            let scope: String = row.get(0)?;
            let key: String = row.get(1)?;
            let category: String = row.get(2)?;
            if !ASSIGNABLE_CATEGORIES.contains(&category.as_str()) {
                continue;
            }
            match scope.as_str() {
                SCOPE_DIR => {
                    out.dirs.insert(key, category);
                }
                SCOPE_APP => {
                    out.apps.insert(key, category);
                }
                _ => {}
            }
        }
        Ok(out)
    })
}

/// 设置或清除一条手动分类规则：
/// - `scope` 为 `"dir"`（目录第 1 至第 5 级）或 `"app"`（应用标识）；
/// - `category` 去空白后为空 = 删除规则、恢复自动分类；否则必须是 [`ASSIGNABLE_CATEGORIES`] 之一；
/// - 只写自有数据库 `category_rules` 辅助表，`BEGIN IMMEDIATE` 事务内完成，失败回滚。
pub fn set_manual_category(store: &Store, scope: &str, key: &str, category: &str) -> Result<()> {
    let scope = scope.trim();
    let category = category.trim();
    let clearing = category.is_empty();
    if !clearing && !ASSIGNABLE_CATEGORIES.contains(&category) {
        return Err(SpacelumeError::InvalidData(format!(
            "不支持的手动分类：{category}。"
        )));
    }
    let (norm_scope, norm_key, display) = match scope {
        SCOPE_DIR => {
            let (norm_key, display) = normalize_dir_rule_path(key)?;
            (SCOPE_DIR, norm_key, display)
        }
        SCOPE_APP => {
            let (norm_key, display) = normalize_app_rule_key(key)?;
            (SCOPE_APP, norm_key, display)
        }
        other => {
            return Err(SpacelumeError::InvalidData(format!(
                "不支持的手动分类范围：{other}（应为 dir 或 app）。"
            )));
        }
    };
    let stamp = now_secs();
    store.begin_immediate()?;
    let result = store.with_conn(|conn| {
        if clearing {
            conn.execute(
                "DELETE FROM category_rules WHERE scope=?1 AND key=?2",
                params![norm_scope, norm_key],
            )?;
        } else {
            conn.execute(
                "INSERT INTO category_rules(scope,key,path,category,created) VALUES(?1,?2,?3,?4,?5) \
                 ON CONFLICT(scope,key) DO UPDATE SET path=excluded.path, category=excluded.category",
                params![norm_scope, norm_key, display, category, stamp],
            )?;
        }
        Ok(())
    });
    match result {
        Ok(()) => match store.commit() {
            Ok(()) => Ok(()),
            Err(error) => {
                store.rollback();
                Err(error)
            }
        },
        Err(error) => {
            store.rollback();
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests;
