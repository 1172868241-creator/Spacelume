//! Steam 本地清单（VDF/ACF）的受限 KV1 解析、库路径发现与已安装游戏清单读取。
//!
//! 说明：
//! - [`LocalKv`]：只解析 Steam 本地清单所需 KV1 文本；禁止 `#include` 类外部指令、无限嵌套
//!   （>24 层）、超大字段（>65536 字符）、超大文档（>8 MiB）、关键字段重复（`path`/`installdir`/
//!   `appid`/`libraryfolders`/`AppState`，不区分大小写）；字符串只反转义 `\\` 与 `\"`。
//! - [`LocalKv::load_with`]/[`Steam::read_with_fs`] 通过 [`FileSystem`] 注入文件系统：
//!   真实运行用 [`RealFs`]（安全 std，不跟随重解析点/占位）；单测用内存实现 `MemoryFs`，
//!   **不写真实盘、不访问真实用户目录**。
//! - Steam 安装路径的注册表候选由
//!   `win::steam_registry_candidates` 只读读取（`HKCU`/`HKLM` × `Registry32`/`Registry64` 的
//!   `SOFTWARE\Valve\Steam` 下 `SteamPath`/`InstallPath`，`REG_SZ`/`REG_EXPAND_SZ` 原始值不展开；
//!   注册表卸载项识别不在本模块范围）；[`Steam::install_roots`] 接收这些候选值，完成规范化、
//!   长度与本地盘过滤、去重，并补充 `Program Files (x86)\Steam` 默认路径。
//! - Steam 读取的取消检查使用 `&F where F: Fn() -> bool`，取消返回 `Err(OperationCancelled)`。
//! - 可恢复错误（清单损坏/读取失败/目录枚举失败）写入 `warnings` 并计数，不失败返回。

use crate::error::SpacelumeError;
use crate::model::cancel::OperationCancelled;
use crate::model::ci::{CiSet, ci_eq, ends_with_ci, starts_with_ci};
use crate::model::models::{Info, Installed, RootInfo};
use crate::model::paths;

use super::fs::{FileSystem, RealFs};

const MAX_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;
const MAX_FIELD_CHARS: usize = 65536;
const MAX_DEPTH: usize = 24;
const MAX_ITEMS: usize = 200_000;

#[derive(Clone, Debug, PartialEq, Eq)]
struct KvField {
    key: String,
    /// 标量字段的值（`sub` 为 `None` 时有效）。
    value: Option<String>,
    /// 子对象（`value` 为 `None` 时有效）。
    sub: Option<LocalKv>,
}

/// 受限 KV1 文档（字段保序；按大小写不敏感匹配取首个子项）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalKv {
    fields: Vec<KvField>,
}

fn invalid(message: &str) -> SpacelumeError {
    SpacelumeError::InvalidData(message.to_owned())
}

fn is_critical_key(key: &str) -> bool {
    ci_eq(key, "path")
        || ci_eq(key, "installdir")
        || ci_eq(key, "appid")
        || ci_eq(key, "libraryfolders")
        || ci_eq(key, "AppState")
}

impl LocalKv {
    /// 首个大小写不敏感同名**标量**字段的值；同名子对象或不存在 → `""`。
    pub fn value(&self, key: &str) -> &str {
        self.fields
            .iter()
            .find(|f| ci_eq(&f.key, key))
            .and_then(|f| f.value.as_deref())
            .unwrap_or("")
    }

    /// 首个大小写不敏感同名**子对象**；标量/不存在 → `None`。
    pub fn child(&self, key: &str) -> Option<&LocalKv> {
        self.fields
            .iter()
            .find(|f| ci_eq(&f.key, key))
            .and_then(|f| f.sub.as_ref())
    }

    /// 取 `libraryfolders` 子对象（无则取根）；只认键可解析为 `u32`（仅 ASCII 数字）的项；
    /// 旧格式直接值、新格式取 `path` 子项；经 `paths::normalize` 后长度 > 3 的才返回。
    pub fn library_paths(&self) -> Vec<String> {
        let parent = self.child("libraryfolders").unwrap_or(self);
        let mut out = Vec::new();
        for row in &parent.fields {
            if row.key.is_empty() || !row.key.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            if row.key.parse::<u32>().is_err() {
                continue;
            }
            let location: &str = match &row.sub {
                Some(sub) => sub.value("path"),
                None => row.value.as_deref().unwrap_or(""),
            };
            let safe = paths::normalize(location);
            if safe.chars().count() > 3 {
                out.push(safe);
            }
        }
        out
    }

    /// 解析 KV1 文本：字符数超过 8 MiB（8 × 1024 × 1024）→
    /// `InvalidData("清单超过读取上限")`。
    pub fn parse(s: &str) -> Result<LocalKv, SpacelumeError> {
        if s.chars().count() > 8 * 1024 * 1024 {
            return Err(invalid("清单超过读取上限"));
        }
        let mut reader = Reader {
            text: s,
            pos: 0,
            items: 0,
        };
        reader.read(0)
    }

    /// 从真实文件系统读取并解析 KV1 文档。
    pub fn load(file: &str) -> Result<LocalKv, SpacelumeError> {
        Self::load_with(&RealFs, file)
    }

    /// 同 [`LocalKv::load`]，文件系统可注入（测试用内存实现）。
    pub fn load_with(fs: &dyn FileSystem, file: &str) -> Result<LocalKv, SpacelumeError> {
        fs.safe_parents(file)
            .map_err(|reason| SpacelumeError::Io(std::io::Error::other(reason)))?;
        let text = fs.read_text(file, MAX_MANIFEST_BYTES)?;
        Self::parse(&text)
    }
}

struct Reader<'a> {
    text: &'a str,
    /// 字节位置（始终落在 UTF-8 字符边界）。
    pos: usize,
    items: usize,
}

impl<'a> Reader<'a> {
    fn skip_trivia(&mut self) {
        loop {
            if self.pos >= self.text.len() {
                break;
            }
            let bytes = self.text.as_bytes();
            let b = bytes[self.pos];
            if b.is_ascii_whitespace() {
                self.pos += 1;
                continue;
            }
            // 跳过 UTF-8 BOM 字符（U+FEFF）。
            if self.text[self.pos..].starts_with('\u{feff}') {
                self.pos += '\u{feff}'.len_utf8();
                continue;
            }
            if b == b'/' && bytes.get(self.pos + 1) == Some(&b'/') {
                self.pos += 2;
                while self.pos < self.text.len() {
                    let c = bytes[self.pos];
                    self.pos += 1;
                    if c == b'\n' {
                        break;
                    }
                }
                continue;
            }
            if b >= 0x80
                && let Some(c) = self.text[self.pos..].chars().next()
                && c.is_whitespace()
            {
                self.pos += c.len_utf8();
                continue;
            }
            break;
        }
    }

    /// 读取下一个令牌：返回 `None`（EOF）、`"{"`、`"}"` 或令牌文本（引号串已解转义）。
    fn token(&mut self) -> Result<Option<String>, SpacelumeError> {
        self.skip_trivia();
        if self.pos >= self.text.len() {
            return Ok(None);
        }
        let lead = self.text[self.pos..]
            .chars()
            .next()
            .ok_or_else(|| invalid("清单结构无效"))?;
        self.pos += lead.len_utf8();
        if lead == '{' || lead == '}' {
            return Ok(Some(lead.to_string()));
        }
        if lead == '"' {
            let mut result = String::new();
            let mut units = 0usize;
            while self.pos < self.text.len() {
                if units > MAX_FIELD_CHARS {
                    return Err(invalid("清单文本不完整或字段过长"));
                }
                let Some(mut c) = self.text[self.pos..].chars().next() else {
                    break;
                };
                self.pos += c.len_utf8();
                if c == '"' {
                    return Ok(Some(result));
                }
                if c == '\\'
                    && self.pos < self.text.len()
                    && let Some(next) = self.text[self.pos..].chars().next()
                    && (next == '\\' || next == '"')
                {
                    c = next;
                    self.pos += next.len_utf8();
                }
                if c == '\0' {
                    return Err(invalid("无效字符"));
                }
                units += c.len_utf16();
                result.push(c);
            }
            return Err(invalid("清单文本不完整或字段过长"));
        }
        // 未加引号的令牌：从 lead 起直到空白、'{'、'}' 或 EOF
        let start = self.pos - lead.len_utf8();
        while self.pos < self.text.len() {
            let Some(c) = self.text[self.pos..].chars().next() else {
                break;
            };
            if c.is_whitespace() || c == '{' || c == '}' {
                break;
            }
            self.pos += c.len_utf8();
        }
        if self.text[start..self.pos].chars().count() > MAX_FIELD_CHARS {
            return Err(invalid("清单字段过长"));
        }
        Ok(Some(self.text[start..self.pos].to_owned()))
    }

    /// 递归读取一个 KV1 对象。
    fn read(&mut self, depth: usize) -> Result<LocalKv, SpacelumeError> {
        if depth > MAX_DEPTH {
            return Err(invalid("清单嵌套过深"));
        }
        let mut result = LocalKv::default();
        let mut seen = CiSet::new();
        loop {
            let key = self.token()?;
            match key.as_deref() {
                None if depth == 0 => return Ok(result),
                Some("}") if depth > 0 => return Ok(result),
                _ => {}
            }
            let Some(key) = key else {
                return Err(invalid("清单结构无效"));
            };
            if key == "}" || key == "{" || key.starts_with('#') {
                return Err(invalid("清单结构无效"));
            }
            self.items += 1;
            if self.items > MAX_ITEMS {
                return Err(invalid("清单结构无效"));
            }
            if !seen.insert(&key) && is_critical_key(&key) {
                return Err(invalid("清单关键字段重复"));
            }
            let value = self.token()?;
            match value.as_deref() {
                None | Some("}") => return Err(invalid("清单缺少值")),
                Some("{") => {
                    let sub = self.read(depth + 1)?;
                    result.fields.push(KvField {
                        key,
                        value: None,
                        sub: Some(sub),
                    });
                }
                Some(scalar) => result.fields.push(KvField {
                    key,
                    value: Some(scalar.to_owned()),
                    sub: None,
                }),
            }
        }
    }
}

/// Steam 清单发现与读取。
pub struct Steam;

impl Steam {
    /// 无符号十进制正整数的规范写法
    /// （仅 ASCII 数字、> 0、无前导零/正负号/空白、≤ u32::MAX）。
    pub fn number(id: &str) -> bool {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        match id.parse::<u32>() {
            Ok(v) => v > 0 && id == v.to_string(),
            Err(_) => false,
        }
    }

    /// 汇总 Steam 安装根目录。
    ///
    /// `registry_candidates`：由 `win::steam_registry_candidates` 读取的注册表候选
    /// （`SteamPath`/`InstallPath` 原始字符串；HKCU/HKLM × 32/64 视图，`REG_EXPAND_SZ` 不展开）。
    /// 规范化 → 长度 > 3 且本机盘 → 去重；再补 `Program Files (x86)\Steam`
    /// （`safe_parents` 通过才加入）。
    pub fn install_roots(registry_candidates: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for raw in registry_candidates {
            let p = paths::normalize(raw);
            if p.chars().count() > 3 && RealFs.local_drive(&p) && !out.iter().any(|x| ci_eq(x, &p))
            {
                out.push(p);
            }
        }
        if let Ok(pf86) = std::env::var("ProgramFiles(x86)")
            && !pf86.is_empty()
        {
            let def = paths::combine(&pf86, "Steam");
            if RealFs.safe_parents(&def).is_ok() && !out.iter().any(|x| ci_eq(x, &def)) {
                out.push(def);
            }
        }
        out
    }

    /// 读取所有库中的已安装 Steam 游戏（真实文件系统版本）。
    pub fn read<F: Fn() -> bool>(
        base_paths: &[String],
        warnings: &mut Vec<String>,
        cancelled: F,
    ) -> Result<Vec<Installed>, OperationCancelled> {
        Self::read_with_fs(base_paths, warnings, &cancelled, &RealFs)
    }

    /// 同 [`Steam::read`]，文件系统可注入（测试用内存实现，不触碰真实盘）。
    ///
    /// 行为要点：
    /// - 每个基路径若 `safe_parents` 不过则跳过；读 `steamapps\libraryfolders.vdf`（最多取 80 条库路径，
    ///   本机盘才加入）；读取失败 → `warnings` 追加「未读取部分 Steam 游戏库。」与错误摘要；
    /// - 库按发现顺序处理（按加入顺序，结果确定、可复现）；
    /// - `steamapps` 下只认 `appmanifest_<数字>.acf`（长度 ≥ 17，不区分大小写）；
    /// - `AppState.appid` 必须等于文件名中的 id；`installdir` 必须是非空、非 `.`/`..`、≤255 字符、
    ///   不含非法文件名字符、首尾不能是空格或点；`normalize(common\installdir)` 必须在 `common` 之下；
    /// - 同一 AppID 跨库合并（添加多个根）；安装目录存在才加根（游戏本体 + 已存在的 `shadercache\<id>`
    ///   与 `workshop\content\<id>`）；不存在 → `note = "清单中的安装目录不可用"` 且 `missing++`；
    /// - 无效清单 `invalid++`；可恢复错误归入 `invalid`/`missing`；
    /// - `warnings` 末尾追加 `跳过 N 份无效 Steam 清单` / `有 N 个 Steam 库或安装位置不可用`。
    pub fn read_with_fs<F: Fn() -> bool>(
        base_paths: &[String],
        warnings: &mut Vec<String>,
        cancelled: &F,
        fs: &dyn FileSystem,
    ) -> Result<Vec<Installed>, OperationCancelled> {
        let mut libraries: Vec<String> = Vec::new();
        for b in base_paths {
            if cancelled() {
                return Err(OperationCancelled);
            }
            if fs.safe_parents(b).is_err() {
                continue;
            }
            if !libraries.iter().any(|x| ci_eq(x, b)) {
                libraries.push(b.clone());
            }
            let path = paths::combine(b, "steamapps\\libraryfolders.vdf");
            if fs.safe_parents(&path).is_ok() {
                match LocalKv::load_with(fs, &path) {
                    Ok(kv) => {
                        for p in kv.library_paths().into_iter().take(80) {
                            if fs.local_drive(&p) && !libraries.iter().any(|x| ci_eq(x, &p)) {
                                libraries.push(p);
                            }
                        }
                    }
                    Err(e) => {
                        warnings.push(format!(
                            "未读取部分 Steam 游戏库。{}",
                            Info::short_error(&e)
                        ));
                    }
                }
            }
        }
        let mut invalid = 0i64;
        let mut missing = 0i64;
        let mut apps: Vec<Installed> = Vec::new();
        for p in &libraries {
            if cancelled() {
                return Err(OperationCancelled);
            }
            let dir = paths::combine(p, "steamapps");
            if fs.safe_parents(&dir).is_err() {
                missing += 1;
                continue;
            }
            let entries = match fs.enumerate(&dir) {
                Ok(entries) => entries,
                Err(_) => {
                    missing += 1;
                    continue;
                }
            };
            for file in entries {
                if cancelled() {
                    return Err(OperationCancelled);
                }
                if file.is_dir || file.indirect {
                    continue;
                }
                let n = paths::file_name(&file.path).to_owned();
                if !starts_with_ci(&n, "appmanifest_")
                    || !ends_with_ci(&n, ".acf")
                    || n.chars().count() < 17
                {
                    continue;
                }
                // "appmanifest_" 12 字节 + id + ".acf" 4 字节（前缀/后缀均已按 ASCII CI 校验）
                let Some(id) = n.get(12..n.len().saturating_sub(4)) else {
                    continue;
                };
                if !Self::number(id) {
                    continue;
                }
                let id = id.to_owned();
                // 单条清单解析失败（可恢复错误）计入 invalid。
                let parsed: Result<Option<(String, String)>, SpacelumeError> = (|| {
                    let root = LocalKv::load_with(fs, &file.path)?;
                    let Some(data) = root.child("AppState") else {
                        return Ok(None);
                    };
                    if data.value("appid") != id {
                        return Ok(None);
                    }
                    let folder = data.value("installdir").to_owned();
                    let title = Info::clean(data.value("name"), 256);
                    if folder.is_empty()
                        || folder == "."
                        || folder == ".."
                        || folder.chars().count() > 255
                        || crate::classify::util::has_invalid_file_name_char(&folder)
                        || folder.trim_matches(|c| c == ' ' || c == '.') != folder
                    {
                        return Ok(None);
                    }
                    let common = paths::combine(&dir, "common");
                    let path = paths::normalize(&paths::combine(&common, &folder));
                    if !paths::under(&path, &common) {
                        return Ok(None);
                    }
                    Ok(Some((title, path)))
                })();
                let (title, path) = match parsed {
                    Ok(Some(v)) => v,
                    Ok(None) | Err(_) => {
                        invalid += 1;
                        continue;
                    }
                };
                let idx = match apps.iter().position(|a| a.steam_id == id) {
                    Some(i) => i,
                    None => {
                        apps.push(Installed {
                            id: format!("steam:{id}"),
                            name: if title.is_empty() {
                                format!("Steam 游戏 {id}")
                            } else {
                                title
                            },
                            steam_id: id.clone(),
                            kind: "Steam 游戏".to_owned(),
                            source: "Steam 本地清单".to_owned(),
                            publisher: "Steam".to_owned(),
                            keys: vec![format!("steam:{id}")],
                            ..Installed::default()
                        });
                        apps.len() - 1
                    }
                };
                let app = &mut apps[idx];
                if fs.safe_parents(&path).is_ok() && fs.is_dir(&path) {
                    app.roots.push(RootInfo {
                        path: path.clone(),
                        role: "游戏本体".to_owned(),
                        source: n.clone(),
                        ..RootInfo::default()
                    });
                    for (sub, role) in [
                        ("shadercache", "着色器缓存"),
                        ("workshop\\content", "创意工坊"),
                    ] {
                        let extra = paths::combine(&paths::combine(&dir, sub), &id);
                        if fs.safe_parents(&extra).is_ok() && fs.is_dir(&extra) {
                            app.roots.push(RootInfo {
                                path: extra,
                                role: role.to_owned(),
                                source: format!("Steam AppID {id}"),
                                ..RootInfo::default()
                            });
                        }
                    }
                } else {
                    app.note = "清单中的安装目录不可用".to_owned();
                    missing += 1;
                }
            }
        }
        if invalid != 0 {
            warnings.push(format!("跳过 {invalid} 份无效 Steam 清单"));
        }
        if missing != 0 {
            warnings.push(format!("有 {missing} 个 Steam 库或安装位置不可用"));
        }
        Ok(apps)
    }
}

/// 供测试用内存文件系统使用的大小写不敏感路径键（与 `CiMap` 同一规则）。
#[cfg(test)]
fn memory_path_key(path: &str) -> String {
    crate::model::ci::ci_key(path.trim_end_matches('\\'))
}

#[cfg(test)]
mod tests;
