//! 分类器集成式单测：用**全内存合成目录树**驱动 [`LocalClassifier`](super::ownership::LocalClassifier)：
//! 不写真实盘、不访问真实用户目录、不建库。
//!
//! [`walk`](common::walk) 模拟目录遍历：父目录先判定，子目录以父的 `FolderFacts`
//! 为上下文；证据（`evidence_below`、`rail:` 标记、平台子项）用内存数据注入。
//!
//! 目录（按主题拆分）：
//! - `common`：共享 DSL、内存证据、运行入口与跨主题共用构造器；
//! - `wegame`：WeGame 库、rail 标识、跨库同 ID、组件角色；
//! - `companion`：剪辑工程/代理/缓存、Resolve、Prism 应用数据、QQ 音乐、开发/建模/设计工程；
//! - `dedicated`：Codex 专属目录、外置 Mod 与管理器自身数据；
//! - `product`：产品目录与结构核验；
//! - `verified`：已核实伴随（证据查询、锚点、正则式目录名、Unity 规则）；
//! - `matrix`：分类矩阵代表样例；
//! - `evidence`：证据装载器、偏好覆盖与平台加载。

mod common;
mod companion;
mod dedicated;
mod evidence;
mod matrix;
mod product;
mod verified;
mod wegame;
