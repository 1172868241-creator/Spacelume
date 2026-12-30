//! 归属依据与分类入口：`Ownership`、`FolderFacts`、`IndexedChild`、`Definitions`
//! （decision 表缓存）与 `LocalClassifier` 主结构/入口（`known`/`extra`/`location`/
//! `decide_folder`/`decide_file`/`plain`）。
//!
//! 说明（跨模块接线）：
//! - `Kind` 位于 [`super::kind::Kind`]（固定 13 类映射口径见该文件模块注释）。
//! - `ReviewRule` 在此定义为 serde DTO，供 `LocalClassifier::new` 的 `reviews: &[ReviewRule]`
//!   使用；`store` 直接复用本类型。
//! - `Definitions` 通过 [`DecisionRepository`] 注入 DB 读写，`store` 层实现 trait；测试用内存实现。
//! - 证据存在性查询通过 [`EvidenceSource`] trait（`evidence_below(folder_id, members)`）注入；
//!   未注入时返回 false。
//! - `load_game_evidence`/`load_platforms`/`load_package_evidence` 的 SQL 查询在 `store`/`scan`
//!   层完成：classify 只保留数据装载后的判定逻辑，装载入口接收纯数据行。
//! - `FolderFacts.private_scope` 是「AppData/Program Files 内文件一律降级为待确认」的缓存位，
//!   与隐私权限判断无关。

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::error::SpacelumeError;
use crate::model::app_purpose::AppPurpose;
use crate::model::ci::{CiMap, CiSet, ci_cmp, ci_eq, contains_ci};
use crate::model::models::{Info, Installed, Preference, RootInfo, Snapshot, Volume};
use crate::model::paths;

use super::kind::Kind;
use super::product_catalog::ProductCatalog;
use super::verified_companions::ClassificationAreas;

/// 人工纠正规则（用户元数据）。
///
/// JSON 字段名按 v1 约定用 snake_case。
/// `origin` 默认「人工」。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewRule {
    pub seq: i64,
    pub volume: String,
    pub key: String,
    pub kind: String,
    pub owner: String,
    pub title: String,
    pub role: String,
    pub association: String,
    pub batch: String,
    pub origin: String,
    pub subtree: bool,
    pub disabled: bool,
    pub prior: i64,
    pub changed: i64,
}

impl Default for ReviewRule {
    fn default() -> Self {
        Self {
            seq: 0,
            volume: String::new(),
            key: String::new(),
            kind: String::new(),
            owner: String::new(),
            title: String::new(),
            role: String::new(),
            association: String::new(),
            batch: String::new(),
            origin: "人工".to_owned(),
            subtree: false,
            disabled: false,
            prior: 0,
            changed: 0,
        }
    }
}

impl ReviewRule {
    /// 返回自身副本。
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

/// 一个对象（目录/文件）的归属依据。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ownership {
    pub category: String,
    pub owner: String,
    pub title: String,
    pub role: String,
    pub reason: String,
    pub related: String,
    pub origin: String,
}

impl Ownership {
    /// 复制并改角色；`evidence` 非空时替换原因；`link` 非空时并入 `related`。
    pub fn as_role(&self, role: &str, evidence: Option<&str>, link: Option<&str>) -> Ownership {
        let mut copy = self.clone();
        copy.role = role.to_owned();
        if let Some(evidence) = evidence {
            copy.reason = evidence.to_owned();
        }
        if let Some(link) = link
            && !link.is_empty()
        {
            copy.related = Self::merge_links(&[copy.related.as_str(), link]);
        }
        copy
    }

    /// 合并关联链接：
    /// 跳过空串 → 按 `|` 拆开 → 去空 → 大小写不敏感去重 → 按大小写不敏感排序 → `|` 连接。
    pub fn merge_links(values: &[&str]) -> String {
        let mut seen = CiSet::new();
        let mut items: Vec<&str> = Vec::new();
        for value in values {
            for part in value.split('|') {
                if !part.is_empty() && seen.insert(part) {
                    items.push(part);
                }
            }
        }
        items.sort_by(|a, b| ci_cmp(a, b));
        items.join("|")
    }

    /// 构造共享占用归属。
    /// `owner = "share:" + Info.Id(role + "|" + parties + "|" + origin)`。
    pub fn shared(role: &str, evidence: &str, parties: &str, origin: &str) -> Ownership {
        Ownership {
            category: Kind::SHARED.to_owned(),
            owner: format!("share:{}", Info::id(&format!("{role}|{parties}|{origin}"))),
            title: role.to_owned(),
            reason: evidence.to_owned(),
            role: role.to_owned(),
            related: parties.to_owned(),
            origin: origin.to_owned(),
        }
    }

    /// 由人工纠正规则生成归属：
    /// - `rule.kind == ""` 且 prior 存在：保留 prior、角色不变，原因追加「 · 人工关联」，并入关联；
    /// - `rule.kind == ""` 且 prior 不存在：返回 `None`；
    /// - 否则以规则生成新归属，原因 `<origin>确认 · 目录及其内容|仅此对象`，关联并入既有关联与既有 Owner。
    pub fn from_rule(
        rule: &ReviewRule,
        prior: Option<&Ownership>,
        path: &str,
    ) -> Option<Ownership> {
        if rule.kind.is_empty() {
            return prior.map(|p| {
                let reason = format!("{} · 人工关联", p.reason);
                p.as_role(&p.role.clone(), Some(&reason), Some(&rule.association))
            });
        }
        let mut related: Vec<&str> = Vec::with_capacity(3);
        related.push(rule.association.as_str());
        if let Some(p) = prior {
            related.push(p.related.as_str());
            if p.owner != rule.owner {
                related.push(p.owner.as_str());
            }
        }
        Some(Ownership {
            category: rule.kind.clone(),
            owner: rule.owner.clone(),
            title: rule.title.clone(),
            role: if rule.role.is_empty() {
                "已确认".to_owned()
            } else {
                rule.role.clone()
            },
            reason: format!(
                "{}确认 · {}",
                rule.origin,
                if rule.subtree {
                    "目录及其内容"
                } else {
                    "仅此对象"
                }
            ),
            origin: path.to_owned(),
            related: Self::merge_links(&related),
        })
    }
}

/// 分类器处理一个目录时的全部事实。
///
/// `private_scope` 是「路径含 `\AppData\` 或作用域为 Program Files/ProgramData 时把文件
/// 降级为待确认」的缓存位，**与隐私权限判断无关**。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FolderFacts {
    pub id: i64,
    pub parent: i64,
    pub path: String,
    pub key: String,
    pub scope: String,
    pub mark: String,
    pub protect: bool,
    pub manager_store: bool,
    pub has_registered_children: Option<bool>,
    pub private_scope: Option<bool>,
    pub scope_label: Option<String>,
    pub extra: String,
    pub boundary: Option<Ownership>,
}

impl FolderFacts {
    /// 目录显示名：路径长度超过 3 时取文件名，否则返回原路径。
    pub fn name(&self) -> &str {
        if self.path.chars().count() > 3 {
            paths::file_name(&self.path)
        } else {
            &self.path
        }
    }
}

/// 给定目录的一个直接子项（文件或目录）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IndexedChild {
    pub id: i64,
    pub tag: i64,
    pub bill: i64,
    pub key: String,
    pub name: String,
    pub marker: String,
    pub folder: bool,
}

/// `Definitions` 所依赖的 decision 表 DB 读写接口。
///
/// `store` 层实现；SQL 语义：
/// - `has_decisions_beyond`: `SELECT 1 FROM decision INDEXED BY by_owner WHERE g=$0 LIMIT 1 OFFSET $1`
/// - `load_all_decisions`: `SELECT t,kind,owner,title,role,why,related,origin FROM decision WHERE g=$0`
/// - `load_decision`: 同上 + `AND t=$1`
/// - `load_decisions_by_owner`: 同上 + `INDEXED BY by_owner WHERE g=$0 AND owner=$1`
/// - `insert_decision`: 插入归属依据（store 分配 `t` 并落库）
pub trait DecisionRepository {
    /// `LIMIT 1 OFFSET $offset` 是否存在行。
    fn has_decisions_beyond(
        &mut self,
        generation: i64,
        offset: i64,
    ) -> Result<bool, SpacelumeError>;
    /// 全量读取当前代。
    fn load_all_decisions(
        &mut self,
        generation: i64,
    ) -> Result<Vec<(i64, Ownership)>, SpacelumeError>;
    /// 按主键 `t` 读单条。
    fn load_decision(
        &mut self,
        generation: i64,
        id: i64,
    ) -> Result<Option<(i64, Ownership)>, SpacelumeError>;
    /// 按 owner 读取（惰性模式）。
    fn load_decisions_by_owner(
        &mut self,
        generation: i64,
        owner: &str,
    ) -> Result<Vec<(i64, Ownership)>, SpacelumeError>;
    /// 插入归属依据，返回新行的 `t`。
    fn insert_decision(
        &mut self,
        generation: i64,
        ownership: &Ownership,
    ) -> Result<i64, SpacelumeError>;
}

type DecisionKey = (String, String, String, String, String, String, String);

/// `decision` 表的归属依据去重缓存。
///
/// `new(repo, generation, incremental)`：增量且当前代记录数超过 2048（`OFFSET 2048` 有行）时进入
/// 惰性模式（不预载，按 `t`/`owner` 回查）；否则全量载入。
#[derive(Clone, Debug, Default)]
pub struct Definitions {
    generation: i64,
    ids: HashMap<DecisionKey, i64>,
    facts: HashMap<i64, Ownership>,
    lazy: bool,
    /// 惰性模式下已加载的 owner 集合（区分大小写）。
    loaded: HashSet<String>,
}

impl Definitions {
    fn key(o: &Ownership) -> DecisionKey {
        (
            o.category.clone(),
            o.owner.clone(),
            o.title.clone(),
            o.role.clone(),
            o.reason.clone(),
            o.related.clone(),
            o.origin.clone(),
        )
    }

    /// 创建归属依据缓存。
    pub fn new(
        repo: &mut dyn DecisionRepository,
        generation: i64,
        incremental: bool,
    ) -> Result<Self, SpacelumeError> {
        let lazy = incremental && repo.has_decisions_beyond(generation, 2048)?;
        let mut defs = Self {
            generation,
            lazy,
            ..Self::default()
        };
        if !lazy {
            for (t, o) in repo.load_all_decisions(generation)? {
                defs.remember(t, o);
            }
        }
        Ok(defs)
    }

    /// 当前索引代。
    pub fn generation(&self) -> i64 {
        self.generation
    }

    /// 是否惰性模式。
    pub fn is_lazy(&self) -> bool {
        self.lazy
    }

    /// 已缓存的依据条数。
    pub fn cached_len(&self) -> usize {
        self.facts.len()
    }

    /// 缓存 `facts[t]=o` 并登记 `ids[Key(o)]=t`（同键后者覆盖）。
    fn remember(&mut self, t: i64, o: Ownership) {
        let key = Self::key(&o);
        self.facts.insert(t, o);
        self.ids.insert(key, t);
    }

    /// `id==0` → `Ok(None)`；
    /// 惰性缺失时回查 DB；仍无 → `InvalidData("缺少已计量对象的归属依据。")`。
    pub fn get(
        &mut self,
        repo: &mut dyn DecisionRepository,
        id: i64,
    ) -> Result<Option<Ownership>, SpacelumeError> {
        if id == 0 {
            return Ok(None);
        }
        if self.lazy
            && !self.facts.contains_key(&id)
            && let Some((t, o)) = repo.load_decision(self.generation, id)?
        {
            self.remember(t, o);
        }
        match self.facts.get(&id) {
            Some(o) => Ok(Some(o.clone())),
            None => Err(SpacelumeError::InvalidData(
                "缺少已计量对象的归属依据。".to_owned(),
            )),
        }
    }

    /// `None` → `0`；命中缓存直接返回；
    /// 惰性模式下每个 `owner` 只回查一次；仍未命中则 `insert_decision` 分配新 id 并登记。
    pub fn index(
        &mut self,
        repo: &mut dyn DecisionRepository,
        o: Option<&Ownership>,
    ) -> Result<i64, SpacelumeError> {
        let Some(o) = o else {
            return Ok(0);
        };
        let key = Self::key(o);
        if let Some(&id) = self.ids.get(&key) {
            return Ok(id);
        }
        if self.lazy && self.loaded.insert(o.owner.clone()) {
            for (t, loaded) in repo.load_decisions_by_owner(self.generation, &o.owner)? {
                self.remember(t, loaded);
            }
            if let Some(&id) = self.ids.get(&key) {
                return Ok(id);
            }
        }
        let id = repo.insert_decision(self.generation, o)?;
        self.facts.insert(id, o.clone());
        self.ids.insert(key, id);
        Ok(id)
    }
}

/// 只读存在性查询（`evidence_below`）：
/// 从 `folder_id` 起依次验证 `members[i]` 为直接子项：非末项要求 `folder=1`，末项 `folder=0`；
/// 均要求 `skip IS NULL AND k<>''`，名称大小写不敏感。SQL：
/// `SELECT n FROM entry INDEXED BY by_parent WHERE g=$0 AND p=$1 AND name=$2 COLLATE NOCASE
///  AND folder=$3 AND skip IS NULL AND k<>'' LIMIT 1`。
pub trait EvidenceSource {
    fn evidence_below(&self, folder_id: i64, members: &[&str]) -> bool;
}

/// 一次游戏证据查询结果行：
/// `app.n`（含 `rail_files` 的目录，即游戏目录 id）、`app.p`（游戏库目录 id）、
/// `mark.marker`（`rail:<id>` 文本）、`lib.name`（游戏库目录名，如 `WeGameApps`）、
/// `has_launcher`（`WeGameLauncher` 目录下存在 `launcher.exe` 文件）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RailEvidenceRow {
    pub app_id: i64,
    pub app_parent: i64,
    pub marker: String,
    pub library_name: String,
    pub has_launcher: bool,
}

/// 分类器主结构，持有规则、应用登记与判定缓存；入口方法见本模块及相关子模块。
pub struct LocalClassifier {
    pub(super) root: String,
    pub(super) preferences: CiMap<Preference>,
    pub(super) rules: CiMap<ReviewRule>,
    pub(super) apps: CiMap<Installed>,
    pub(super) areas: ClassificationAreas,
    pub(super) evidence: Option<Box<dyn EvidenceSource>>,
    pub(super) roots: CiMap<Vec<(Installed, RootInfo)>>,
    pub(super) registered_parents: CiSet,
    pub(super) loose: CiMap<CiMap<Ownership>>,
    // 游戏/平台识别（WeGame、Resolve、QQ 音乐、生成名）
    pub(super) games: HashMap<i64, String>,
    pub(super) libraries: HashSet<i64>,
    pub(super) wegame: Option<Installed>,
    pub(super) resolve: Option<Installed>,
    pub(super) qq: Option<Installed>,
    pub(super) generated_names: CiMap<Installed>,
    // 伴随应用
    pub(super) companion_apps: CiMap<Installed>,
    // 通用 AppData 应用数据目录绑定（安装身份派生别名与保护路径）
    pub(super) appdata_links: super::companion_data::AppDataLinks,
    // OpenAI 桌面版与独立 CLI
    pub(super) desktop_openai: Option<Installed>,
    pub(super) standalone_cli: Option<Installed>,
    // 启动器与游戏库
    pub(super) split_launchers: CiMap<Installed>,
    pub(super) library_groups: HashMap<i64, String>,
    pub(super) launcher_roots: HashMap<i64, String>,
    pub(super) clients: HashMap<i64, ClientInfo>,
    pub(super) verified_web_games: HashSet<i64>,
    // 已登记产品与歧义名
    pub(super) products: CiMap<Installed>,
    pub(super) ambiguous: CiSet,
    // 已核实伴随目录与游戏
    pub(super) verified_paths: CiMap<String>,
    pub(super) verified_games: CiSet,
    // MSIX 包根归属
    pub(super) package_roots: HashMap<i64, Ownership>,
}

/// 游戏客户端登记信息：`title` 可空（未登记游戏：名称取自安装文件夹）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ClientInfo {
    pub title: Option<String>,
    pub platform: String,
    pub reason: String,
}

/// 目录显示名：路径长度超过 3 时取文件名，否则取前 2 个字符加「 根目录」。
pub(super) fn leaf(p: &str) -> String {
    if p.chars().count() > 3 {
        paths::file_name(p).to_owned()
    } else {
        format!("{} 根目录", p.chars().take(2).collect::<String>())
    }
}

/// 在已安装应用中按名称或 exe 名匹配（保持候选顺序，最多取前 2 个判唯一）。
fn identify_installed(apps: &CiMap<Installed>, names: &[&str]) -> Option<Installed> {
    let hits: Vec<&Installed> = apps
        .values()
        .filter(|a| {
            names
                .iter()
                .any(|s| ci_eq(&a.name, s) || ci_eq(paths::file_name_without_extension(&a.exe), s))
        })
        .take(2)
        .collect();
    if hits.len() == 1 {
        Some(hits[0].clone())
    } else {
        None
    }
}

impl LocalClassifier {
    /// 从快照、卷、根路径、偏好与人工规则创建分类器。
    ///
    /// 错误：应用 Id 重复或规则 Key 仅大小写不同而冲突时返回 `SpacelumeError::InvalidData`（不静默吞掉）。
    pub fn new(
        snapshot: &Snapshot,
        volume: &Volume,
        root: &str,
        preferences: &CiMap<Preference>,
        reviews: &[ReviewRule],
        areas: Option<&ClassificationAreas>,
    ) -> Result<Self, SpacelumeError> {
        let mut apps: CiMap<Installed> = CiMap::new();
        for a in &snapshot.apps {
            if apps.contains_key(&a.id) {
                return Err(SpacelumeError::InvalidData(format!(
                    "应用登记 Id 重复：{}",
                    a.id
                )));
            }
            apps.insert(&a.id, a.clone());
        }
        // 只取当前卷的规则（区分大小写）→ 按 Key 分组（区分大小写）
        // → 每组取最后一条 → 过滤 disabled → 构造大小写不敏感的规则表
        let mut last: HashMap<String, ReviewRule> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for r in reviews {
            if r.volume == volume.id {
                if !last.contains_key(&r.key) {
                    order.push(r.key.clone());
                }
                last.insert(r.key.clone(), r.clone());
            }
        }
        let mut rules: CiMap<ReviewRule> = CiMap::new();
        for key in order {
            let Some(rule) = last.get(&key) else {
                continue;
            };
            if rule.disabled {
                continue;
            }
            if rules.contains_key(&rule.key) {
                return Err(SpacelumeError::InvalidData(format!(
                    "人工规则 Key 冲突（仅大小写不同）：{}",
                    rule.key
                )));
            }
            rules.insert(&rule.key, rule.clone());
        }
        let area = areas.cloned().unwrap_or_else(ClassificationAreas::from_env);
        let mut this = Self {
            root: root.to_owned(),
            preferences: preferences.clone(),
            rules,
            apps,
            areas: area,
            evidence: None,
            roots: CiMap::new(),
            registered_parents: CiSet::new(),
            loose: CiMap::new(),
            games: HashMap::new(),
            libraries: HashSet::new(),
            wegame: None,
            resolve: None,
            qq: None,
            generated_names: CiMap::new(),
            companion_apps: CiMap::new(),
            appdata_links: super::companion_data::AppDataLinks::default(),
            desktop_openai: None,
            standalone_cli: None,
            split_launchers: CiMap::new(),
            library_groups: HashMap::new(),
            launcher_roots: HashMap::new(),
            clients: HashMap::new(),
            verified_web_games: HashSet::new(),
            products: CiMap::new(),
            ambiguous: CiSet::new(),
            verified_paths: CiMap::new(),
            verified_games: CiSet::new(),
            package_roots: HashMap::new(),
        };
        this.find_products();
        this.index_products();
        this.index_companions();
        this.register_companions(snapshot);
        for a in &snapshot.apps {
            for r in &a.roots {
                if r.vol_id == volume.id
                    && !r.requires_review
                    && !r.historical
                    && paths::inside(&r.path, root)
                {
                    if r.from_index {
                        continue;
                    }
                    if !this.roots.contains_key(&r.path) {
                        this.roots.insert(&r.path, Vec::new());
                    }
                    if let Some(list) = this.roots.get_mut(&r.path) {
                        list.push((a.clone(), r.clone()));
                    }
                    // 登记根可能是单个文件。只有它的直接父目录需要逐文件拼接长路径。
                    if let Some(slash_byte) = r.path.rfind('\\') {
                        let slash_chars = r.path[..slash_byte].chars().count();
                        if slash_chars >= 2 {
                            let parent = if slash_chars >= 3 {
                                r.path[..slash_byte].to_owned()
                            } else {
                                r.path.chars().take(3).collect()
                            };
                            this.registered_parents.insert(&parent);
                        }
                    }
                }
            }
        }
        this.index_appdata_links();
        Ok(this)
    }

    /// 注入 `entry` 存在性查询来源。
    pub fn use_evidence(&mut self, source: Box<dyn EvidenceSource>) {
        self.evidence = Some(source);
    }

    /// 查询从 `folder` 起沿 `members` 是否存在直接子项路径（未注入来源时返回 false）。
    pub(super) fn evidence_below(&self, folder: i64, members: &[&str]) -> bool {
        match &self.evidence {
            Some(source) => source.evidence_below(folder, members),
            None => false,
        }
    }

    /// 装载游戏证据行：行结构见 [`RailEvidenceRow`]，SQL 查询由 `store`/`scan` 层负责。
    pub fn load_game_evidence(&mut self, rows: impl IntoIterator<Item = RailEvidenceRow>) {
        for row in rows {
            // 保留存在启动器、或已登记 WeGame 且位于 WeGameApps 库的行。
            if !row.has_launcher
                && !(self.wegame.is_some() && ci_eq(&row.library_name, "WeGameApps"))
            {
                continue;
            }
            // 游戏标识取 `rail:` 前缀后的部分（SQL 已限定 marker GLOB 'rail:*'）。
            let game = row.marker.strip_prefix("rail:").unwrap_or("").to_owned();
            self.games.insert(row.app_id, game);
            if ci_eq(&row.library_name, "WeGameApps") {
                self.libraries.insert(row.app_parent);
            }
        }
    }

    /// 识别 WeGame/Resolve/QQ 音乐（名称或 exe 名唯一命中）与唯一的生成名。
    fn find_products(&mut self) {
        self.wegame = identify_installed(&self.apps, &["WeGame", "腾讯WeGame", "WeGameLauncher"]);
        self.resolve = identify_installed(
            &self.apps,
            &["DaVinci Resolve", "DaVinci Resolve Studio", "Resolve"],
        );
        self.qq = identify_installed(&self.apps, &["QQ音乐", "QQ 音乐", "QQMusic"]);
        let mut counts: CiMap<(usize, Installed)> = CiMap::new();
        for a in self
            .apps
            .values()
            .filter(|a| !a.offline && (5..=90).contains(&a.name.chars().count()) && !a.only_manual)
        {
            let next = match counts.get(&a.name) {
                Some((n, app)) => (*n + 1, app.clone()),
                None => (1, a.clone()),
            };
            counts.insert(&a.name, next);
        }
        self.generated_names = CiMap::new();
        for (name, (n, app)) in counts.iter() {
            if *n == 1 {
                self.generated_names.insert(name, app.clone());
            }
        }
    }

    /// 已登记根目录的归属判定：候选人工优先；多个 owner 时优先独立游戏启动器，否则记为共用安装目录；
    /// 单一 owner 按偏好与产品登记给出归属。
    fn known(&self, path: &str, key: &str) -> Option<Ownership> {
        let candidates = self.roots.get(path)?;
        let mut valid: Vec<&(Installed, RootInfo)> = candidates
            .iter()
            .filter(|(_, r)| {
                !r.manual || r.confirmed_identity.is_empty() || r.confirmed_identity == key
            })
            .collect();
        if valid.is_empty() {
            return None;
        }
        valid.sort_by_key(|entry| std::cmp::Reverse(entry.1.manual));
        let chosen = valid[0];
        let owners: Vec<&str> = {
            let mut seen = CiSet::new();
            valid
                .iter()
                .filter(|(_, r)| r.manual == chosen.1.manual)
                .map(|(a, _)| a.id.as_str())
                .filter(|id| seen.insert(id))
                .collect()
        };
        if owners.len() > 1 {
            if let Some(launcher) = self.split_launchers.get(path) {
                let assigned = AppPurpose::resolve(launcher, self.preferences.get(&launcher.id));
                return Some(Ownership {
                    category: assigned.name,
                    owner: launcher.id.clone(),
                    title: launcher.name.clone(),
                    role: "游戏启动器".to_owned(),
                    origin: path.to_owned(),
                    reason: "安装登记重叠，已核对独立游戏目录，启动器仅计其余组件".to_owned(),
                    ..Ownership::default()
                });
            }
            return Some(Ownership::shared(
                "共用安装目录",
                "多个软件登记指向同一目录，容量只记一次。",
                &Ownership::merge_links(&owners),
                path,
            ));
        }
        let pref = self.preferences.get(&chosen.0.id);
        let purpose = AppPurpose::resolve(&chosen.0, pref);
        let product = ProductCatalog::registered(Some(&chosen.0));
        let identified = product.is_some() && !chosen.1.manual && chosen.1.role == "应用本体";
        let role = if identified
            && (purpose.name == Kind::GAME || product == Some(ProductCatalog::MUSIC))
        {
            ProductCatalog::role(product.unwrap_or("")).to_owned()
        } else {
            chosen.1.role.clone()
        };
        let reason = if chosen.1.manual {
            "人工关联的已核验目录".to_owned()
        } else if identified {
            format!("{} · {}", purpose.reason, chosen.1.source)
        } else {
            format!("软件登记 · {}", chosen.1.source)
        };
        Some(Ownership {
            category: purpose.name,
            owner: chosen.0.id.clone(),
            title: chosen.0.name.clone(),
            role,
            reason,
            origin: path.to_owned(),
            ..Ownership::default()
        })
    }

    /// 目录的额外关联：命中无 `kind` 的人工规则时，把规则关联并入父级 `extra`；否则沿用父级 `extra`。
    pub fn extra(&self, f: &FolderFacts, parent: Option<&FolderFacts>) -> String {
        let parent_extra = parent.map(|p| p.extra.as_str());
        match self.rules.get(&f.key) {
            Some(rule) if rule.kind.is_empty() => {
                Ownership::merge_links(&[parent_extra.unwrap_or(""), rule.association.as_str()])
            }
            _ => parent_extra.unwrap_or("").to_owned(),
        }
    }

    /// 计算目录作用域：
    /// 根/Users 子层/User 目录直属下一级各成一个作用域；判断 `\Users` 用不区分大小写的后缀比较。
    pub fn location(&self, f: &FolderFacts, parent: Option<&FolderFacts>) -> String {
        let Some(parent) = parent else {
            return f.path.clone();
        };
        if parent.path == self.root || ci_eq(parent.name(), "Users") {
            return f.path.clone();
        }
        if let Some(last) = parent.path.rfind('\\') {
            let before = &parent.path[..last];
            if before.len() >= 6 && before.is_char_boundary(before.len() - 6) {
                let suffix = &before[before.len() - 6..];
                if ci_eq(suffix, "\\Users") {
                    return f.path.clone();
                }
            }
        }
        parent.scope.clone()
    }

    /// 目录归属入口：计算作用域、继承边界，按包根/已登记目录/各识别规则更新归属，
    /// 最后应用整子树的规则覆盖。
    pub fn decide_folder(
        &self,
        f: &mut FolderFacts,
        parent: Option<&FolderFacts>,
        children: &[IndexedChild],
    ) {
        f.scope = self.location(f, parent);
        f.extra = parent.map(|p| p.extra.clone()).unwrap_or_default();
        let known = self.known(&f.path, &f.key);
        f.boundary = known
            .clone()
            .or_else(|| parent.and_then(|p| p.boundary.clone()));
        if ci_eq(&f.path, &self.areas.windows) {
            f.boundary = Some(Ownership {
                category: Kind::SYSTEM.to_owned(),
                owner: "windows".to_owned(),
                title: "Windows".to_owned(),
                role: "系统文件".to_owned(),
                origin: f.path.clone(),
                reason: "Windows 系统目录".to_owned(),
                ..Ownership::default()
            });
        }
        if let Some(package) = self.package_roots.get(&f.id) {
            f.protect = true;
            if !known
                .as_ref()
                .map(|k| k.reason.starts_with("人工"))
                .unwrap_or(false)
            {
                f.boundary = Some(package.clone());
            }
        } else {
            let parent_is_package = parent
                .and_then(|p| p.boundary.as_ref())
                .map(|b| matches!(b.role.as_str(), "应用包" | "应用框架" | "应用资源包"))
                .unwrap_or(false);
            if known.is_some() || !parent_is_package {
                self.detect(f, parent, children, known.as_ref());
            }
        }
        if let Some(rule) = self.rules.get(&f.key)
            && rule.subtree
        {
            f.boundary = Ownership::from_rule(rule, f.boundary.as_ref(), &f.path);
            if rule.kind.is_empty() {
                f.extra = Ownership::merge_links(&[f.extra.as_str(), rule.association.as_str()]);
            }
        }
    }

    /// 是否位于已登记根目录的直接父目录（带懒缓存）。
    fn registered_children(&self, folder: &mut FolderFacts) -> bool {
        if let Some(value) = folder.has_registered_children {
            return value;
        }
        let value = self.registered_parents.contains(&folder.path);
        folder.has_registered_children = Some(value);
        value
    }

    /// 是否需要逐文件 key：存在人工规则，或目录位于已登记根目录的直接父目录。
    pub fn needs_child_keys(&self, folder: &mut FolderFacts) -> bool {
        !self.rules.is_empty() || self.registered_children(folder)
    }

    /// 文件归属判定：按边界/已登记路径进入文件级角色细化或按类型兜底，并应用逐文件人工规则
    /// 与父级额外关联；始终返回非空归属（`plain` 兜底）。
    pub fn decide_file(&mut self, folder: &mut FolderFacts, file: &IndexedChild) -> Ownership {
        let path: Option<String> = if self.registered_children(folder) {
            Some(paths::combine(&folder.path, &file.name))
        } else {
            None
        };
        let base = match &path {
            None => folder.boundary.clone(),
            Some(p) => self.known(p, &file.key).or_else(|| folder.boundary.clone()),
        };
        let ext = paths::extension(&file.name).to_owned();
        let mut result = match self.file_role(folder, file, base.as_ref(), &ext) {
            Some(role) => role,
            None => self.plain(folder, &file.name, &ext),
        };
        if !self.rules.is_empty()
            && let Some(rule) = self.rules.get(&file.key)
        {
            let path = path
                .clone()
                .unwrap_or_else(|| paths::combine(&folder.path, &file.name));
            if let Some(r) = Ownership::from_rule(rule, Some(&result), &path) {
                result = r;
            }
        }
        if !folder.extra.is_empty() {
            let link = folder.extra.clone();
            let role = result.role.clone();
            result = result.as_role(&role, None, Some(&link));
        }
        result
    }

    /// 按扩展名/位置归类到媒体/文档/归档/下载/待确认/系统，并按作用域缓存归属对象。
    fn plain(&mut self, dir: &mut FolderFacts, name: &str, ext: &str) -> Ownership {
        let mut type_ = kind_for_ext(ext);
        // 缺少脚本或样式时，单凭入口文件名无法划出网页工程的边界。
        if ci_eq(name, "index.html") || ci_eq(name, "index.htm") {
            type_ = Kind::PENDING;
        }
        if dir.path == self.root && system_roots().contains(name) {
            type_ = Kind::SYSTEM;
        }
        if dir.scope_label.is_none() {
            dir.scope_label = Some(leaf(&dir.scope));
        }
        if dir.private_scope.is_none() {
            let label = dir.scope_label.clone().unwrap_or_default();
            let value = contains_ci(&dir.path, "\\AppData\\")
                || ci_eq(&label, "Program Files")
                || ci_eq(&label, "Program Files (x86)")
                || ci_eq(&label, "ProgramData");
            dir.private_scope = Some(value);
        }
        if dir.private_scope == Some(true) {
            type_ = Kind::PENDING;
        }
        if type_ == Kind::PENDING
            && ci_eq(ext, ".exe")
            && (ci_eq(dir.name(), "Downloads")
                || ci_eq(dir.name(), "下载")
                || ci_eq(dir.name(), "迅雷下载")
                || ci_eq(dir.name(), "LeStoreDownload"))
        {
            type_ = Kind::DOWNLOADS;
        }
        let scope = dir.scope.clone();
        if !self.loose.contains_key(&scope) {
            self.loose.insert(&scope, CiMap::new());
        }
        // 恒成立：上一段已在此作用域缺失时插入映射，这里紧接取回同一键。
        let kinds = self
            .loose
            .get_mut(&scope)
            .expect("刚插入的作用域映射必然存在");
        if let Some(o) = kinds.get(type_) {
            return o.clone();
        }
        let bucket = format!("{type_}|{scope}");
        let label = dir.scope_label.clone().unwrap_or_default();
        let o = Ownership {
            category: type_.to_owned(),
            title: label,
            owner: format!("location:{}", Info::id(&bucket)),
            role: if type_ == Kind::PENDING {
                "归属不明".to_owned()
            } else {
                type_.to_owned()
            },
            origin: scope.clone(),
            reason: if type_ == Kind::PENDING {
                "缺少可靠的归属依据".to_owned()
            } else if type_ == Kind::SYSTEM {
                "系统根文件".to_owned()
            } else {
                "文件类型与位置".to_owned()
            },
            ..Ownership::default()
        };
        kinds.insert(type_, o.clone());
        o
    }
}

fn system_roots() -> &'static CiSet {
    static SET: std::sync::LazyLock<CiSet> = std::sync::LazyLock::new(|| {
        CiSet::from_slice(&[
            "pagefile.sys",
            "swapfile.sys",
            "hiberfil.sys",
            "bootmgr",
            "bootnxt",
            "memory.dmp",
            "dumpstack.log.tmp",
        ])
    });
    &SET
}

/// 按扩展名给出分类：照片/视频/音乐、文档、AI 模型、数据文件、备份与归档、下载，未知为待确认。
/// 供逐文件归类与公共素材库/媒体缓存等文件级细化共用。
pub(super) fn kind_for_ext(ext: &str) -> &'static str {
    use super::markers::{
        AI_MODEL_EXTS, DATA_FILE_EXTS, DOCS_EXTS, INSTALLER_EXTS, MUSIC_EXTS, PHOTO_EXTS,
        VIDEO_EXTS, ZIP_EXTS,
    };
    if PHOTO_EXTS.contains(ext) {
        Kind::PHOTO
    } else if VIDEO_EXTS.contains(ext) {
        Kind::VIDEO
    } else if MUSIC_EXTS.contains(ext) {
        Kind::MUSIC
    } else if DOCS_EXTS.contains(ext) {
        Kind::DOCS
    } else if AI_MODEL_EXTS.contains(ext) {
        Kind::AI_MODELS
    } else if DATA_FILE_EXTS.contains(ext) {
        Kind::DATA_FILES
    } else if ZIP_EXTS.contains(ext) {
        Kind::ARCHIVE
    } else if INSTALLER_EXTS.contains(ext) {
        Kind::DOWNLOADS
    } else {
        Kind::PENDING
    }
}

/// 分类器版本标识，供 `store`/`scan` 层引用。
pub const CLASSIFIER_EDITION: &str = "local-8.3.0";

#[cfg(test)]
mod tests;
