//! 大小写不敏感的字符串集合。
//!
//! 以「键统一转大写」的方式提供大小写不敏感的映射、集合、比较与子串判定。
//!
//! 说明：大小写折叠用 `str::to_uppercase()`，对 ASCII / 中文 / 希腊字母等常见字符大小写
//! 不敏感；对极少数会扩展长度的字符（如 `ß` → `SS`），与按单字符比较的规则不完全等价。
//! 当前比较的路径、产品名、分类名均不涉及这类字符。

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fmt;

/// 键归一化：大小写不敏感比较用的大写键。
pub fn ci_key(value: &str) -> String {
    if value.is_ascii() {
        value.to_ascii_uppercase()
    } else {
        value.to_uppercase()
    }
}

/// 大小写不敏感相等（`a`、`b` 均可为空串）。
pub fn ci_eq(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(b)
    } else {
        a.to_uppercase() == b.to_uppercase()
    }
}

/// 大小写不敏感前缀判断。
pub fn starts_with_ci(value: &str, prefix: &str) -> bool {
    if value.is_ascii() && prefix.is_ascii() {
        value
            .as_bytes()
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
    } else {
        value.to_uppercase().starts_with(&prefix.to_uppercase())
    }
}

/// 大小写不敏感后缀判断。
pub fn ends_with_ci(value: &str, suffix: &str) -> bool {
    if value.is_ascii() && suffix.is_ascii() {
        value
            .as_bytes()
            .get(value.len().saturating_sub(suffix.len())..)
            .is_some_and(|tail| {
                value.len() >= suffix.len() && tail.eq_ignore_ascii_case(suffix.as_bytes())
            })
    } else {
        value.to_uppercase().ends_with(&suffix.to_uppercase())
    }
}

/// 大小写不敏感子串包含判断（空串恒包含）。
pub fn contains_ci(value: &str, part: &str) -> bool {
    if part.is_empty() {
        return true;
    }
    if value.is_ascii() && part.is_ascii() {
        value
            .to_ascii_uppercase()
            .contains(&part.to_ascii_uppercase())
    } else {
        value.to_uppercase().contains(&part.to_uppercase())
    }
}

/// 大小写不敏感比较器（稳定排序由调用方的稳定排序保证）。
pub fn ci_cmp(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        a.to_ascii_uppercase().cmp(&b.to_ascii_uppercase())
    } else {
        a.to_uppercase().cmp(&b.to_uppercase())
    }
}

/// 大小写不敏感的字符串键映射。
///
/// 存储时把键转为大写；迭代顺序不保证，不对枚举顺序作契约。
#[derive(Clone, PartialEq)]
pub struct CiMap<V> {
    inner: HashMap<String, V>,
}

impl<V: fmt::Debug> fmt::Debug for CiMap<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.inner.iter()).finish()
    }
}

impl<V> Default for CiMap<V> {
    fn default() -> Self {
        Self {
            inner: HashMap::new(),
        }
    }
}

impl<V> CiMap<V> {
    /// 空映射。
    pub fn new() -> Self {
        Self::default()
    }

    /// 预分配容量。
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            inner: HashMap::with_capacity(capacity),
        }
    }

    /// 条目数。
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// 大小写不敏感查找。
    pub fn get(&self, key: &str) -> Option<&V> {
        self.inner.get(&ci_key(key))
    }

    /// 大小写不敏感查找（可变）。
    pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.inner.get_mut(&ci_key(key))
    }

    /// 是否包含键（大小写不敏感）。
    pub fn contains_key(&self, key: &str) -> bool {
        self.inner.contains_key(&ci_key(key))
    }

    /// 插入；返回被替换的旧值。
    pub fn insert(&mut self, key: &str, value: V) -> Option<V> {
        self.inner.insert(ci_key(key), value)
    }

    /// 移除。
    pub fn remove(&mut self, key: &str) -> Option<V> {
        self.inner.remove(&ci_key(key))
    }

    /// 清空。
    pub fn clear(&mut self) {
        self.inner.clear();
    }

    /// 值迭代。
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.inner.values()
    }

    /// 可变值迭代。
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.inner.values_mut()
    }

    /// 键迭代（统一为大写后的键）。
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.inner.keys().map(String::as_str)
    }

    /// 键值迭代（键为大写后的键）。
    pub fn iter(&self) -> impl Iterator<Item = (&str, &V)> {
        self.inner.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// 可变键值迭代。
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&str, &mut V)> {
        self.inner.iter_mut().map(|(k, v)| (k.as_str(), v))
    }
}

impl<V> FromIterator<(String, V)> for CiMap<V> {
    fn from_iter<I: IntoIterator<Item = (String, V)>>(iter: I) -> Self {
        let mut map = Self::default();
        for (k, v) in iter {
            map.inner.insert(ci_key(&k), v);
        }
        map
    }
}

impl<V> Extend<(String, V)> for CiMap<V> {
    fn extend<I: IntoIterator<Item = (String, V)>>(&mut self, iter: I) {
        for (k, v) in iter {
            self.inner.insert(ci_key(&k), v);
        }
    }
}

/// 大小写不敏感的字符串集合。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CiSet {
    inner: HashSet<String>,
}

impl CiSet {
    /// 空集合。
    pub fn new() -> Self {
        Self::default()
    }

    /// 从字符串切片构造（大小写不敏感）。
    pub fn from_slice(values: &[&str]) -> Self {
        let mut set = Self::default();
        for v in values {
            set.insert(v);
        }
        set
    }

    /// 是否包含（大小写不敏感）。
    pub fn contains(&self, value: &str) -> bool {
        self.inner.contains(&ci_key(value))
    }

    /// 插入；返回是否为新元素。
    pub fn insert(&mut self, value: &str) -> bool {
        self.inner.insert(ci_key(value))
    }

    /// 移除。
    pub fn remove(&mut self, value: &str) -> bool {
        self.inner.remove(&ci_key(value))
    }

    /// 条目数。
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// 迭代（统一为大写后的字符串）。
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.inner.iter().map(String::as_str)
    }

    /// 两个集合是否有共同元素。
    pub fn overlaps(&self, other: &CiSet) -> bool {
        !self.inner.is_disjoint(&other.inner)
    }
}

impl FromIterator<String> for CiSet {
    fn from_iter<I: IntoIterator<Item = String>>(iter: I) -> Self {
        let mut set = Self::default();
        for v in iter {
            set.insert(&v);
        }
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci_map_and_set_are_case_insensitive() {
        let mut map = CiMap::new();
        map.insert("Game", 1);
        assert_eq!(map.get("game"), Some(&1));
        assert_eq!(map.get("GAME"), Some(&1));
        assert_eq!(map.insert("gAME", 2), Some(1));
        assert_eq!(map.len(), 1);

        let mut set = CiSet::from_slice(&["WeGameApps", "users"]);
        assert!(set.contains("wegameapps"));
        assert!(set.contains("USERS"));
        assert!(!set.contains("Games"));
        assert!(!set.insert("users"));
        assert!(set.insert("WeGame"));
    }

    #[test]
    fn ci_eq_handles_non_ascii_and_cmp_is_ordered() {
        assert!(ci_eq("Ä", "ä"));
        assert!(ci_eq("", ""));
        assert!(!ci_eq("a", "ab"));
        assert_eq!(ci_cmp("a", "B"), Ordering::Less);
        assert_eq!(ci_cmp("A", "a"), Ordering::Equal);
        assert_eq!(ci_cmp("中文", "中文"), Ordering::Equal);
    }
}
