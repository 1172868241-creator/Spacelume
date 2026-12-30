//! 通用「安装身份 → AppData 应用数据目录」绑定层（`docs/scope.md` §4.16）。
//!
//! 只用已安装桌面应用（`id` 以 `app:` 开头且非离线）的显示名、可执行文件名干、安装根
//! 末级/直接父目录名，以及 `COMPANION_FINDS` 已匹配的伴随别名生成归一化别名；不按应用
//! 逐条硬编码，不读取发布商或其它角色根，也不把全部路径祖先当别名。
//!
//! 候选只限 `areas.local` / `areas.roaming` / `areas.local_low` 的直接子目录，以及
//! `areas.roaming` 的二级子目录；只处理非空目录（文件条目不进入）。所有命中合并到应用
//! id 集合，恰为一个才认领；歧义、停止词、安装根/锚点及其祖先全部跳过。

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::classify::kind::Kind;
use crate::classify::markers::identify;
use crate::classify::ownership::{FolderFacts, IndexedChild, LocalClassifier, Ownership};
use crate::classify::verified_companions::ClassificationAreas;
use crate::model::ci::{CiMap, CiSet, ci_eq};
use crate::model::models::Installed;
use crate::model::paths;

use super::COMPANION_FINDS;

/// 通用停止词：只用于避免泛词误配，不包含逐应用产品别名。
const STOP_TOKENS: &[&str] = &[
    "app",
    "apps",
    "application",
    "applications",
    "exe",
    "dll",
    "bin",
    "bit",
    "32",
    "64",
    "x86",
    "x64",
    "arm64",
    "aarch64",
    "data",
    "cache",
    "caches",
    "temp",
    "tmp",
    "log",
    "logs",
    "user",
    "users",
    "desktop",
    "windows",
    "window",
    "system",
    "system32",
    "syswow64",
    "program",
    "programs",
    "programdata",
    "common",
    "file",
    "files",
    "local",
    "roaming",
    "locallow",
    "local_low",
    "appdata",
    "packages",
    "package",
    "windowsapps",
    "winsxs",
    "update",
    "updates",
    "updater",
    "setup",
    "install",
    "installers",
    "installer",
    "uninstall",
    "launcher",
    "launchers",
    "service",
    "services",
    "manager",
    "client",
    "clients",
    "center",
    "centre",
    "runtime",
    "runtimes",
    "tools",
    "tool",
    "addon",
    "addons",
    "loader",
    "loaders",
    "shared",
    "network",
    "settings",
    "config",
    "configuration",
    "resources",
    "resource",
    "content",
    "contents",
    "code",
    "plugins",
    "plugin",
    "extensions",
    "extension",
    "modules",
    "module",
    "scripts",
    "script",
    "docs",
    "doc",
    "assets",
    "asset",
    "media",
    "static",
    "src",
    "dist",
    "build",
    "release",
    "debug",
    "beta",
    "alpha",
    "dev",
    "stable",
    "latest",
    "edition",
    "premium",
    "plus",
    "pro",
    "native",
    "framework",
    "corporation",
    "corp",
    "company",
    "software",
    "technology",
    "technologies",
    "limited",
    "ltd",
    "inc",
    "group",
    "global",
    "labs",
    "studio",
    "studios",
    "games",
    "entertainment",
    "interactive",
    "digital",
    // 厂商总目录/公司名（与示例表中的 microsoft 同类），不单独定位某个产品。
    "microsoft",
    "google",
    "tencent",
    "netease",
    "baidu",
    // 反向域名里的代码托管/命名空间标记（如 `io.github.<项目>`），不单独定位产品。
    "github",
    // 中文通用词。
    "应用",
    "应用程序",
    "程序",
    "数据",
    "缓存",
    "临时",
    "日志",
    "用户",
    "桌面",
    "系统",
    "更新",
    "安装",
    "卸载",
    "启动器",
    "服务",
    "管理器",
    "客户端",
    "中心",
    "运行时",
    "工具",
    "共享",
    "网络",
    "配置",
    "资源",
    "文件",
    "插件",
    "扩展",
    "模块",
    "微软",
];

/// 通用容器目录名：来自安装根的直接父目录时丢弃，避免整段厂商/系统目录被当别名。
const GENERIC_CONTAINERS: &[&str] = &[
    "program files",
    "program files (x86)",
    "programdata",
    "windows",
    "users",
    "appdata",
    "local",
    "roaming",
    "locallow",
    "local_low",
    "programs",
    "common",
    "common files",
    "system32",
    "syswow64",
    "winsxs",
    "packages",
    "windowsapps",
    "应用程序",
];

fn stop_tokens() -> &'static CiSet {
    static SET: LazyLock<CiSet> = LazyLock::new(|| CiSet::from_slice(STOP_TOKENS));
    &SET
}

fn is_stop_token(token: &str) -> bool {
    stop_tokens().contains(token)
}

fn is_generic_container(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty() && GENERIC_CONTAINERS.iter().any(|c| ci_eq(c, trimmed))
}

/// CJK 连续段（汉字及扩展区）按一个 token 切分。
fn is_cjk(ch: char) -> bool {
    matches!(
        ch,
        '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{2A6DF}'
    )
}

/// 归一化后的 token 序列与 compact（ASCII 小写；CJK 原样；去掉分隔符）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Tokens {
    tokens: Vec<String>,
    compact: String,
}

/// 按非字母数字/非 CJK 字符切分 token，并把所有字母数字与 CJK 字符拼成 compact。
fn tokenize(input: &str) -> Tokens {
    let mut tokens = Vec::new();
    let mut compact = String::new();
    let mut current = String::new();
    let mut current_cjk = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            if !current.is_empty() && current_cjk {
                tokens.push(std::mem::take(&mut current));
            }
            current_cjk = false;
            let lower = ch.to_ascii_lowercase();
            current.push(lower);
            compact.push(lower);
        } else if is_cjk(ch) {
            if !current.is_empty() && !current_cjk {
                tokens.push(std::mem::take(&mut current));
            }
            current_cjk = true;
            current.push(ch);
            compact.push(ch);
        } else if !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
            current_cjk = false;
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    Tokens { tokens, compact }
}

/// 去掉圆括号、方括号（含全角）及其内部的附加标记，例如 `(User)`、`（x64）`。
fn remove_bracketed(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut depth = 0u32;
    for ch in input.chars() {
        match ch {
            '(' | '（' | '[' | '【' => depth += 1,
            ')' | '）' | ']' | '】' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

/// 末尾的架构/位数后缀（如 `64 bit`、`64-bit`、`x64`、`x86`）。
fn strip_arch_suffix(input: &str) -> String {
    const SUFFIXES: &[&str] = &[
        "64 bit", "64-bit", "64bit", "32 bit", "32-bit", "32bit", "x64", "x86", "arm64", "aarch64",
    ];
    let trimmed = input.trim_end();
    for suffix in SUFFIXES {
        let Some(start) = trimmed.len().checked_sub(suffix.len()) else {
            continue;
        };
        let Some(head) = trimmed.get(..start) else {
            continue;
        };
        let Some(tail) = trimmed.get(start..) else {
            continue;
        };
        if tail.eq_ignore_ascii_case(suffix)
            && head
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_ascii_alphanumeric())
        {
            return head.trim_end().to_owned();
        }
    }
    input.to_owned()
}

/// 版本短语/版本号 token：`version`、`v2`、`v1.2.3`、`0.40.5`、`2.12.5` 等。
fn is_version_token(token: &str) -> bool {
    if ci_eq(token, "version") {
        return true;
    }
    let rest = token
        .strip_prefix('v')
        .or_else(|| token.strip_prefix('V'))
        .unwrap_or(token);
    let mut has_digit = false;
    for ch in rest.chars() {
        if ch.is_ascii_digit() {
            has_digit = true;
        } else if ch != '.' {
            return false;
        }
    }
    has_digit
}

/// 去掉末尾的版本号与 `version` 短语（可能连续多个，如 `Ollama version 0.40.5`）。
fn strip_version_suffix(input: &str) -> String {
    let trimmed = input.trim_end();
    if let Some((head, last)) = trimmed.rsplit_once(char::is_whitespace)
        && is_version_token(last.trim())
    {
        return head.trim_end().to_owned();
    }
    trimmed.to_owned()
}

/// 应用名归一化：去括号附加标记、末尾版本短语/版本号、架构/位数后缀，并去掉残留分隔符。
fn normalize_name(input: &str) -> String {
    let mut value = remove_bracketed(input);
    loop {
        let before = value.clone();
        value = value.trim().to_owned();
        value = value
            .trim_end_matches(|c: char| {
                matches!(
                    c,
                    '-' | '_' | '.' | ':' | '·' | '|' | '/' | '\\' | ' ' | '\t'
                )
            })
            .to_owned();
        value = strip_arch_suffix(&value);
        value = strip_version_suffix(&value);
        if value == before {
            break;
        }
    }
    value.trim().to_owned()
}

/// token 是否满足单 token 匹配门槛（非停止词；ASCII 长度 ≥5 或 CJK 长度 ≥2）。
fn token_eligible(token: &str) -> bool {
    if token.is_empty() || is_stop_token(token) {
        return false;
    }
    if token.chars().all(is_cjk) {
        token.chars().count() >= 2
    } else if token.is_ascii() {
        token.len() >= 5
    } else {
        false
    }
}

/// 短语包含里的单个 token 匹配：相等，或 ASCII 前缀关系且较短一侧长度 ≥4。
fn tokens_match(alias_token: &str, candidate_token: &str) -> bool {
    if alias_token == candidate_token {
        return true;
    }
    if !alias_token.is_ascii() || !candidate_token.is_ascii() {
        return false;
    }
    let (short, long) = if alias_token.len() <= candidate_token.len() {
        (alias_token, candidate_token)
    } else {
        (candidate_token, alias_token)
    };
    short.len() >= 4 && long.starts_with(short)
}

/// 一条归一化别名（归属某个已安装应用）。
#[derive(Clone, Debug)]
struct Alias {
    app_id: String,
    tokens: Vec<String>,
    compact: String,
}

/// 别名与 token 归属索引；`resolve` 只返回唯一命中的应用 id。
///
/// 匹配分两层：compact 精确与多 token 短语是强匹配，唯一时直接采用（反向域名中的
/// `github` 等 token 可能顺带命中其它应用的弱 token）；强匹配有多个应用或无强匹配时，
/// 再合并单 token/前缀弱匹配并只在唯一时认领。
#[derive(Clone, Debug, Default)]
struct AliasIndex {
    aliases: Vec<Alias>,
    /// token → 含有该 token 的应用 id 集合（用于判定单 token 是否唯一）。
    token_apps: HashMap<String, HashSet<String>>,
}

impl AliasIndex {
    /// 追加一条别名（同一应用、同一归一化结果去重）。
    fn add_alias(&mut self, app_id: &str, alias: &str) {
        let Tokens { tokens, compact } = tokenize(alias);
        if tokens.is_empty() || compact.is_empty() {
            return;
        }
        if self
            .aliases
            .iter()
            .any(|a| a.app_id == app_id && a.compact == compact && a.tokens == tokens)
        {
            return;
        }
        for token in &tokens {
            self.token_apps
                .entry(token.clone())
                .or_default()
                .insert(app_id.to_owned());
        }
        self.aliases.push(Alias {
            app_id: app_id.to_owned(),
            tokens,
            compact,
        });
    }

    /// 该 token 是否出现在多个不同应用的别名里（共享泛 token 视为歧义）。
    fn token_is_shared(&self, token: &str) -> bool {
        self.token_apps
            .get(token)
            .is_some_and(|owners| owners.len() > 1)
    }

    /// 对候选目录名做四级匹配，所有命中合并后恰为一个应用才返回其 id。
    fn resolve(&self, candidate_name: &str) -> Option<String> {
        let cand = tokenize(candidate_name);
        if cand.compact.is_empty() {
            return None;
        }
        let mut strong: HashSet<String> = HashSet::new();

        // 1. compact 精确相等（两侧 compact 长度 ≥3；纯停止词/泛词不参与）。
        if cand.compact.chars().count() >= 3 {
            for alias in &self.aliases {
                if alias.compact.chars().count() >= 3
                    && alias.compact == cand.compact
                    && alias.tokens.iter().any(|t| !is_stop_token(t))
                    && !(alias.tokens.len() == 1 && self.token_is_shared(&alias.tokens[0]))
                {
                    strong.insert(alias.app_id.clone());
                }
            }
        }

        // 2. 多 token 短语包含：别名 ≥2 token、compact 长度 ≥5 且含非停止 token；
        //    候选 token 逐一覆盖别名全部 token（相等，或 ASCII 前缀且较短长度 ≥4）。
        for alias in &self.aliases {
            if alias.tokens.len() < 2
                || alias.compact.chars().count() < 5
                || !alias.tokens.iter().any(|t| !is_stop_token(t))
            {
                continue;
            }
            if alias
                .tokens
                .iter()
                .all(|at| cand.tokens.iter().any(|ct| tokens_match(at, ct)))
            {
                strong.insert(alias.app_id.clone());
            }
        }
        // 强匹配已经唯一 → 直接采用；强匹配出现多个应用视为歧义。
        if strong.len() == 1 {
            return strong.into_iter().next();
        }
        if strong.len() > 1 {
            return None;
        }
        // 以下只在没有强匹配时作为弱兜底。
        let mut hits: HashSet<String> = HashSet::new();

        // 3. 单 token 唯一命中：候选 token 与别名 token 精确相等，且该 token 只归属唯一应用。
        for token in &cand.tokens {
            if !token_eligible(token) {
                continue;
            }
            if let Some(owners) = self.token_apps.get(token)
                && owners.len() == 1
                && let Some(owner) = owners.iter().next()
            {
                hits.insert(owner.clone());
            }
        }

        // 4. 单 token 别名的 compact 前缀唯一命中（较短一侧长度 ≥5、非停止词）。
        for alias in &self.aliases {
            if alias.tokens.len() != 1 {
                continue;
            }
            if self.token_is_shared(&alias.tokens[0]) {
                continue;
            }
            let cand_len = cand.compact.chars().count();
            let alias_len = alias.compact.chars().count();
            if cand_len.min(alias_len) < 5
                || is_stop_token(&alias.compact)
                || is_stop_token(&cand.compact)
            {
                continue;
            }
            if cand.compact.starts_with(&alias.compact) || alias.compact.starts_with(&cand.compact)
            {
                hits.insert(alias.app_id.clone());
            }
        }

        if hits.len() == 1 {
            hits.into_iter().next()
        } else {
            None
        }
    }
}

/// 从安装根路径取末级目录名与直接父目录名（父/叶为通用容器时丢弃）。
fn add_install_root_aliases(index: &mut AliasIndex, app_id: &str, root: &str) {
    let trimmed = root.trim_end_matches(['\\', '/']);
    if trimmed.is_empty() {
        return;
    }
    let leaf = paths::file_name(trimmed);
    if leaf.is_empty() || leaf.contains(':') {
        return;
    }
    add_component_alias(index, app_id, leaf);
    if let Some(parent) = paths::directory_name(trimmed) {
        let parent_leaf = paths::file_name(parent.trim_end_matches(['\\', '/']));
        if !parent_leaf.is_empty() && !parent_leaf.contains(':') && !ci_eq(parent_leaf, leaf) {
            add_component_alias(index, app_id, parent_leaf);
        }
    }
}

fn add_component_alias(index: &mut AliasIndex, app_id: &str, component: &str) {
    let name = component.trim();
    if name.is_empty() || is_generic_container(name) {
        return;
    }
    index.add_alias(app_id, name);
}

/// 别名索引与保护路径：在分类器初始化时一次性构建。
#[derive(Clone, Debug, Default)]
pub(crate) struct AppDataLinks {
    index: AliasIndex,
    /// 全部已安装应用的安装根、`exe` 所在目录与 `verified_paths` 锚点（用于祖先/相等保护）。
    protected: Vec<String>,
}

impl AppDataLinks {
    fn build(
        apps: &CiMap<Installed>,
        companions: &CiMap<Installed>,
        verified: &CiMap<String>,
    ) -> Self {
        let mut index = AliasIndex::default();
        let mut protected: Vec<String> = Vec::new();
        for app in apps.values() {
            if let Some(dir) = paths::directory_name(&app.exe)
                && !dir.is_empty()
            {
                protected.push(dir.to_owned());
            }
            for root in &app.roots {
                if !root.path.is_empty() {
                    protected.push(root.path.clone());
                }
            }
            if app.offline || !app.id.starts_with("app:") {
                continue;
            }

            // 来源 1：应用名归一化。
            let normalized = normalize_name(&app.name);
            if !normalized.is_empty() {
                index.add_alias(&app.id, &normalized);
            }

            // 来源 2：exe 词干；命中通用词或过短的单 token 不进入单 token 表。
            if !app.exe.is_empty() {
                let stem = paths::file_name_without_extension(&app.exe);
                let stem_tokens = tokenize(stem);
                let single_generic = stem_tokens.tokens.len() == 1
                    && (is_stop_token(&stem_tokens.tokens[0])
                        || stem_tokens.compact.chars().count() < 3);
                if !stem_tokens.tokens.is_empty() && !single_generic {
                    index.add_alias(&app.id, stem);
                }
            }

            // 来源 3：exe 所在目录 + 角色为「应用本体」「已知主程序」的安装根。
            if let Some(dir) = paths::directory_name(&app.exe) {
                add_install_root_aliases(&mut index, &app.id, dir);
            }
            for root in &app.roots {
                if root.path.is_empty() {
                    continue;
                }
                if !ci_eq(&root.role, "应用本体") && !ci_eq(&root.role, "已知主程序") {
                    continue;
                }
                let mut path = root.path.as_str();
                if ci_eq(paths::extension(path), ".exe")
                    && let Some(dir) = paths::directory_name(path)
                {
                    path = dir;
                }
                add_install_root_aliases(&mut index, &app.id, path);
            }
        }

        // 来源 4：COMPANION_FINDS 中已匹配到的伴随别名（仅 app: 非离线应用）。
        for (product, names) in COMPANION_FINDS {
            let Some(companion) = companions.get(product) else {
                continue;
            };
            if companion.offline || !companion.id.starts_with("app:") {
                continue;
            }
            let Some(installed) = apps.get(&companion.id) else {
                continue;
            };
            if installed.offline {
                continue;
            }
            for name in *names {
                index.add_alias(&installed.id, name);
            }
        }

        for anchor in verified.keys() {
            if !anchor.is_empty() {
                protected.push(anchor.to_owned());
            }
        }

        Self { index, protected }
    }

    /// 候选路径是否等于/位于任一保护路径之上（即候选是安装根或锚点的祖先，或与其相等）。
    fn is_protected(&self, candidate: &str) -> bool {
        self.protected
            .iter()
            .any(|path| paths::inside(path, candidate))
    }
}

/// 候选目录是否属于允许范围：Local/Roaming/LocalLow 直接子目录，或 Roaming 二级子目录。
fn in_candidate_scope(path: &str, parent: &FolderFacts, areas: &ClassificationAreas) -> bool {
    let Some(direct_parent) = paths::directory_name(path) else {
        return false;
    };
    if !paths::same(direct_parent, &parent.path) {
        return false;
    }
    if paths::same(&parent.path, &areas.local)
        || paths::same(&parent.path, &areas.roaming)
        || paths::same(&parent.path, &areas.local_low)
    {
        return true;
    }
    paths::directory_name(&parent.path).is_some_and(|grand| paths::same(grand, &areas.roaming))
}

/// 在分类器初始化末尾构建别名索引（`register_companions` 之后，`verified_paths` 已填充）。
pub(super) fn index(lc: &mut LocalClassifier) {
    let links = AppDataLinks::build(&lc.apps, &lc.companion_apps, &lc.verified_paths);
    lc.appdata_links = links;
}

/// 通用层匹配入口：命中唯一应用时建立 `Kind::APP` / `应用数据` 边界并只读保护。
pub(super) fn try_link(
    lc: &LocalClassifier,
    f: &mut FolderFacts,
    parent: &FolderFacts,
    rows: &[IndexedChild],
    known: Option<&Ownership>,
    upper: Option<&Ownership>,
) -> bool {
    if known.is_some()
        || parent.boundary.is_some()
        || upper.is_some()
        || rows.is_empty()
        || !in_candidate_scope(&f.path, parent, &lc.areas)
        || lc.appdata_links.is_protected(&f.path)
    {
        return false;
    }
    let candidate = f.name().to_owned();
    let Some(app_id) = lc.appdata_links.index.resolve(&candidate) else {
        return false;
    };
    let Some(app) = lc.apps.get(&app_id) else {
        return false;
    };
    if app.offline || !app.id.starts_with("app:") {
        return false;
    }
    let evidence = format!(
        "应用数据目录名与已安装应用「{}」的安装身份匹配，只读保护",
        app.name
    );
    let b = identify(
        f,
        Kind::APP,
        &app.name,
        &app.id,
        "应用数据",
        &evidence,
        None,
    );
    f.boundary = Some(b);
    f.protect = true;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index_with(pairs: &[(&str, &str)]) -> AliasIndex {
        let mut index = AliasIndex::default();
        for (app_id, alias) in pairs {
            index.add_alias(app_id, alias);
        }
        index
    }

    #[test]
    fn tokenize_splits_ascii_and_cjk_and_builds_compact() {
        let t = tokenize("io.github.clash-verge-rev.clash-verge-rev");
        assert_eq!(
            t.tokens,
            vec![
                "io", "github", "clash", "verge", "rev", "clash", "verge", "rev"
            ]
        );
        assert_eq!(t.compact, "iogithubclashvergerevclashvergerev");

        let t = tokenize("微信4-测试_APP");
        assert_eq!(t.tokens, vec!["微信", "4", "测试", "app"]);
        assert_eq!(t.compact, "微信4测试app");

        let t = tokenize("  UGREEN_Nas_Pro  ");
        assert_eq!(t.tokens, vec!["ugreen", "nas", "pro"]);
        assert_eq!(t.compact, "ugreennaspro");

        let t = tokenize("（空）");
        assert_eq!(t.tokens, vec!["空"]);
        assert_eq!(tokenize("---").tokens.len(), 0);
    }

    #[test]
    fn normalize_name_strips_brackets_versions_and_arch() {
        assert_eq!(normalize_name("TRAE CN (User)"), "TRAE CN");
        assert_eq!(normalize_name("Comfy Desktop 1.1.10"), "Comfy Desktop");
        assert_eq!(
            normalize_name("lx-music-desktop 2.12.5"),
            "lx-music-desktop"
        );
        assert_eq!(normalize_name("Ollama version 0.40.5"), "Ollama");
        assert_eq!(normalize_name("PotPlayer-64 bit"), "PotPlayer");
        assert_eq!(normalize_name("微信（x64）"), "微信");
        assert_eq!(normalize_name("雷神加速器 v2"), "雷神加速器");
        assert_eq!(normalize_name("Readest [Beta]"), "Readest");
        assert_eq!(normalize_name("Steam"), "Steam");
        assert_eq!(normalize_name("(仅括号)"), "");
    }

    #[test]
    fn stop_tokens_and_generic_containers_are_generic_only() {
        for token in [
            "microsoft",
            "programs",
            "desktop",
            "updater",
            "windows",
            "client",
            "manager",
        ] {
            assert!(is_stop_token(token), "{token}");
        }
        for token in [
            "trae",
            "steam",
            "arke",
            "thunder",
            "oray",
            "baidunetdisk",
            "ugreen",
            "potplayer",
            "comfy",
            "clash",
            "verge",
            "readest",
            "argus",
            "ollama",
            "lx",
        ] {
            assert!(!is_stop_token(token), "{token}");
        }
        assert!(is_generic_container("Program Files (x86)"));
        assert!(is_generic_container("ProgramData"));
        assert!(is_generic_container("Programs"));
        assert!(is_generic_container("Common"));
        assert!(!is_generic_container("Oray"));
        assert!(!is_generic_container("Thunder Network"));
    }

    #[test]
    fn compact_exact_matches_single_and_multi_token_names() {
        let index = index_with(&[
            ("app:trae", "TRAE CN"),
            ("app:steam", "Steam"),
            ("app:thunder", "Thunder Network"),
        ]);
        assert_eq!(index.resolve("Trae CN"), Some("app:trae".to_owned()));
        assert_eq!(index.resolve("trae_cn"), Some("app:trae".to_owned()));
        assert_eq!(index.resolve("Steam"), Some("app:steam".to_owned()));
        assert_eq!(
            index.resolve("thunder network"),
            Some("app:thunder".to_owned())
        );
        // compact 长度不足 3 的不命中
        let short = index_with(&[("app:qq", "QQ")]);
        assert_eq!(short.resolve("QQ"), None);
    }

    #[test]
    fn multi_token_phrase_contains_with_prefix_token() {
        let index = index_with(&[
            ("app:ugreen", "UGREEN NAS"),
            ("app:clash", "Clash Verge"),
            ("app:lx", "lx-music-desktop"),
            ("app:comfy", "Comfy Desktop"),
        ]);
        assert_eq!(
            index.resolve("UGREEN_Nas_Pro"),
            Some("app:ugreen".to_owned())
        );
        assert_eq!(
            index.resolve("io.github.clash-verge-rev.clash-verge-rev"),
            Some("app:clash".to_owned())
        );
        assert_eq!(
            index.resolve("lx-music-desktop-updater"),
            Some("app:lx".to_owned())
        );
        assert_eq!(
            index.resolve("comfyui-desktop-2-updater"),
            Some("app:comfy".to_owned())
        );
        // 别名 token 未被全部覆盖、且没有唯一命中的非前缀 token 时不命中
        assert_eq!(index.resolve("comfyui only"), None);
    }

    #[test]
    fn strong_phrase_wins_over_incidental_bundle_namespace_token() {
        // 真实快照中同时装有 GitHub CLI；`io.github.clash-verge-...` 里的 github 不应干扰
        // Clash Verge 的短语强匹配，也不应在缺少强匹配时误认成 GitHub CLI。
        let index = index_with(&[("app:clash", "Clash Verge"), ("app:gh", "GitHub CLI")]);
        assert_eq!(
            index.resolve("io.github.clash-verge-rev.clash-verge-rev"),
            Some("app:clash".to_owned())
        );
        let gh_only = index_with(&[("app:gh", "GitHub CLI")]);
        assert_eq!(
            gh_only.resolve("io.github.clash-verge-rev.clash-verge-rev"),
            None
        );
        assert_eq!(gh_only.resolve("GitHub CLI"), Some("app:gh".to_owned()));
    }

    #[test]
    fn single_token_unique_and_cjk_length_rules() {
        let index = index_with(&[
            ("app:readest", "Readest"),
            ("app:argus", "Argus"),
            ("app:ollama", "Ollama"),
            ("app:leigod", "雷神加速器"),
        ]);
        assert_eq!(
            index.resolve("com.bilingify.readest"),
            Some("app:readest".to_owned())
        );
        assert_eq!(
            index.resolve("dev.argus.taskmanager"),
            Some("app:argus".to_owned())
        );
        assert_eq!(
            index.resolve("ollama app.exe"),
            Some("app:ollama".to_owned())
        );
        assert_eq!(index.resolve("雷神加速器"), Some("app:leigod".to_owned()));
        // CJK 单 token 长度 2 的最小门槛（微信）。
        let wechat = index_with(&[("app:wechat", "微信")]);
        assert_eq!(wechat.resolve("微信"), Some("app:wechat".to_owned()));
    }

    #[test]
    fn single_token_compact_prefix_rule() {
        let index = index_with(&[("app:potplayer", "PotPlayer")]);
        assert_eq!(
            index.resolve("PotPlayerMini64"),
            Some("app:potplayer".to_owned())
        );
        assert_eq!(index.resolve("Pot"), None);
        // 前缀较短一侧不足 5 时不命中。
        let short = index_with(&[("app:oray", "Oray")]);
        assert_eq!(short.resolve("OrayUpdater"), None);
    }

    #[test]
    fn shared_token_is_ambiguous_but_exact_name_still_disambiguates() {
        let index = index_with(&[
            ("app:nv-a", "NVIDIA App"),
            ("app:nv-b", "NVIDIA 图形驱动程序"),
        ]);
        assert_eq!(index.resolve("NVIDIA Corporation"), None);
        assert_eq!(index.resolve("NVIDIA"), None);
        assert_eq!(index.resolve("NVIDIA App"), Some("app:nv-a".to_owned()));
        let dup = index_with(&[("app:a", "SharedTool"), ("app:b", "SharedTool")]);
        assert_eq!(dup.resolve("SharedTool"), None);
    }

    #[test]
    fn stop_token_does_not_match_generic_umbrella() {
        let index = index_with(&[("app:office", "Microsoft Office")]);
        assert_eq!(index.resolve("Microsoft"), None);
        assert_eq!(
            index.resolve("Microsoft Office"),
            Some("app:office".to_owned())
        );
        // 通用附加组件/加载器词不应仅凭单 token 命中多词应用（如 Windows SDK AddOn）。
        let sdk = index_with(&[("app:sdk-addon", "Windows SDK AddOn")]);
        assert_eq!(sdk.resolve("node-addon-native-custom-loader"), None);
    }
}
