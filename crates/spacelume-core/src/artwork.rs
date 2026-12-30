//! 应用/游戏真实图标（本地只读提取）。
//!
//! 公开入口 [`list_app_icons`]：按前端当前活动应用列表的 `Installed.id`（大小写不敏感匹配快照），
//! 一次读取快照，为每个匹配应用尽力解析一个本机图标，返回 `data:image/png;base64,<...>`。
//! 找不到/解析失败的应用不放进结果映射（不报错）；只有快照读取失败才返回 `Err`。
//!
//! 单个应用的来源优先级（第一个成功即返回，失败继续下一个来源）：
//! 1. **MSIX / 应用包**：`package_family` 非空时，从 `应用本体` 包的安装目录读 `AppxManifest.xml`
//!    （只读、≤2 MiB、拒绝 DTD/外部实体），校验 Identity 与目录名/包族一致，按清单里的
//!    `Square44x44Logo` / `Square150x150Logo` / `<Properties><Logo>` 展开资源变体（优先接近 96px）。
//! 2. **Steam 本地缓存**：`steam_id` 为纯数字时，从任一 root 推导 Steam 库根
//!    （`\steamapps\common\` 之前），读 `appcache\librarycache` 下按 AppID 精确命名的图标缓存。
//! 3. **已登记主程序 `exe`**：盘符绝对路径、`.exe`、存在且为普通文件、不是安装器/助手等。
//! 4. **安装根目录评分候选**：仅 `应用本体`/`游戏本体`、非手动/非历史/无需复核的 root；
//!    单层扫描 root 与常见子目录的 `.exe`，用文件名/版本资源 `ProductName`/`FileDescription`
//!    与标题归一化打分，取最高分（同分取路径短/字典序）。
//! 5. **安装根目录直接图标文件**：同上 root 下的 `icon.png` / `icon.ico` 等一组固定文件名。
//!
//! 所有路径读取都是只读且受限的：不递归整棵树、不跟随符号链接目录、每应用候选/目录项数量封顶；
//! 同一路径在一次批处理内缓存结果。不联网、不写文件、不记路径、不 panic。

use std::collections::HashMap;
use std::fs;
use std::io::Read as _;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use quick_xml::Reader;
use quick_xml::events::{BytesRef, BytesStart, Event};

use crate::classify::product_artwork;
use crate::classify::steam::Steam;
use crate::model::ci::{CiSet, ci_cmp, ci_eq, ci_key, contains_ci, ends_with_ci, starts_with_ci};
use crate::model::models::{Installed, RootInfo, Snapshot};
use crate::model::paths;

/// 目标图标像素（单边）。
pub const ICON_PIXELS: u32 = 96;
/// 返回的 PNG data URL 前缀。
const PNG_DATA_URL_PREFIX: &str = "data:image/png;base64,";
/// `AppxManifest.xml` 读取上限（2 MiB）。
const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;
/// 包内图标资源读取上限（4 MiB）。
const MAX_PACKAGE_ASSET_BYTES: u64 = 4 * 1024 * 1024;
/// 每应用的目录项检查预算（所有候选 root 共用）。
const MAX_DIR_ENTRIES_PER_APP: usize = 2000;
/// 每应用的候选文件（`.exe` 与直接图标文件）检查预算。
const MAX_CANDIDATES_PER_APP: usize = 72;
/// 每应用最多尝试的安装根目录 `.exe` 候选数（按分数从高到低）。
const MAX_EXE_ATTEMPTS: usize = 3;
/// 每应用最多尝试的直接图标文件数。
const MAX_ICON_FILE_ATTEMPTS: usize = 8;
/// 每应用最多尝试的包安装目录数。
const MAX_PACKAGE_ROOTS: usize = 3;
/// 包清单内最多接受的入口数（超过视为无法唯一匹配）。
const MAX_APPLICATIONS: usize = 128;
/// 每个清单最多尝试读取的包内资源文件数。
const MAX_PACKAGE_ASSET_ATTEMPTS: usize = 8;
/// 包内清单 Logo 相对路径上限（字节）。
const MAX_ASSET_PATH_LEN: usize = 256;
/// 清单 XML 解析的事件上限与嵌套深度上限。
const MAX_XML_EVENTS: usize = 100_000;
const MAX_XML_DEPTH: usize = 64;
/// 清单 `<Logo>` 文本累计上限（字节）。
const MAX_LOGO_TEXT_BYTES: usize = 512;
/// 每个 Steam `<id>` 缓存目录最多检查的目录项。
const MAX_STEAM_DIR_ENTRIES: usize = 160;
/// 每个 Steam `<id>` 目录最多尝试的 40 位十六进制缓存图。
const MAX_STEAM_HEX_ICONS: usize = 6;
/// 安装根目录下允许扫描的常见子目录（相对 root，仅一层）。
const ROOT_SECTIONS: [&str; 12] = [
    "",
    "bin",
    "bin64",
    "bin\\x64",
    "bin\\win64",
    "x64",
    "Application",
    "Binaries\\Win64",
    "Client",
    "game",
    "game\\bin",
    "game\\bin\\win64",
];
/// 安装根目录下直接接受的图标文件名（小写，按优先级排序）。
const ICON_FILE_NAMES: [&str; 10] = [
    "icon.png",
    "icon.ico",
    "appicon.png",
    "appicon.ico",
    "gameicon.png",
    "game_icon.png",
    "app_icon.png",
    "icon.jpg",
    "icon.jpeg",
    "app.ico",
];
/// 清单 Logo 变体：常见 targetsize 档位。
const TARGET_SIZES: [u32; 19] = [
    16, 20, 24, 30, 32, 36, 40, 44, 48, 60, 64, 72, 80, 96, 128, 150, 180, 256, 512,
];
/// 清单 Logo 变体：常见缩放百分比。
const SCALE_PCTS: [u32; 7] = [100, 125, 150, 200, 250, 300, 400];
/// 认为“太小”的图标边（低于此值的候选排在后）。
const MIN_PREFERRED_ICON_SIZE: u32 = 72;
/// 可去掉的架构/位数装饰词（小写）。
const ARCH_TOKENS: [&str; 8] = [
    "x64", "x86", "32-bit", "64-bit", "32bit", "64bit", "x86-64", "amd64",
];

/// 列出指定应用的真实图标（PNG data URL）。
///
/// - `ids`：前端当前活动应用列表的 `Installed.id`；大小写不敏感匹配快照里的应用，重复项只解析一次；
/// - 返回 key 为匹配到的 `Installed.id` 原样，value 为 `data:image/png;base64,<...>`（PNG，
///   目标约 96×96 或保持更小的原始尺寸）；
/// - 找不到/失败的应用不出现在返回映射里，单个应用失败不影响其它应用；
/// - `ids` 为空时直接返回空映射；快照读取失败才返回 `Err`；未知 id 忽略。
pub fn list_app_icons(
    store: &crate::store::ReadStore,
    ids: &[String],
) -> crate::Result<HashMap<String, String>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let snapshot = store.read_snapshot()?;
    Ok(icons_from_snapshot(&snapshot, ids))
}

/// 在内存快照上解析一批应用 id 的图标（不触碰数据库）。
fn icons_from_snapshot(snapshot: &Snapshot, ids: &[String]) -> HashMap<String, String> {
    let mut out: HashMap<String, String> = HashMap::new();
    if ids.is_empty() {
        return out;
    }
    let mut seen_ids = CiSet::new();
    let mut cache = IconCache::default();
    for requested in ids {
        if requested.is_empty() || !seen_ids.insert(requested) {
            continue;
        }
        let Some(app) = snapshot.apps.iter().find(|a| ci_eq(&a.id, requested)) else {
            continue;
        };
        if out.contains_key(&app.id) {
            continue;
        }
        if let Some(url) = resolve_app_icon(app, &mut cache) {
            out.insert(app.id.clone(), url);
        }
    }
    out
}

/// 一次批处理内的路径结果缓存（key 为路径的大写折叠；value 为 PNG data URL 或失败）。
#[derive(Default)]
struct IconCache {
    items: HashMap<String, Option<String>>,
}

impl IconCache {
    /// 可执行文件图标（`win::icon::extract_file_icon_png`）；同路径只提取一次。
    fn file_icon(&mut self, path: &str) -> Option<String> {
        self.resolve(path, || {
            crate::win::icon::extract_file_icon_png(path, ICON_PIXELS)
        })
    }

    /// 图片/ICO 文件转 PNG（`win::icon::image_file_png`）；同路径只解码一次。
    fn image_icon(&mut self, path: &str) -> Option<String> {
        self.resolve(path, || crate::win::icon::image_file_png(path, ICON_PIXELS))
    }

    /// 缓存包装：首次调用 `load` 并把 PNG 转 data URL；后续命中直接返回。
    fn resolve(&mut self, path: &str, load: impl FnOnce() -> Option<Vec<u8>>) -> Option<String> {
        let key = ci_key(path);
        if let Some(hit) = self.items.get(&key) {
            return hit.clone();
        }
        let value = load().and_then(|png| png_to_data_url(&png));
        self.items.insert(key, value.clone());
        value
    }
}

/// 把 PNG 字节编码成 data URL；不是 PNG 签名的字节不产出（禁止非 PNG data URL）。
fn png_to_data_url(png: &[u8]) -> Option<String> {
    const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if !png.starts_with(&PNG_SIGNATURE) {
        return None;
    }
    Some(format!("{PNG_DATA_URL_PREFIX}{}", STANDARD.encode(png)))
}

/// 本地数据/外置 Mod 的归属键不是真实安装应用，不能拿它们的目录去猜图标。
fn is_excluded_owner(app: &Installed) -> bool {
    ci_eq(&app.id, "local-app:Codex") || starts_with_ci(&app.id, "game-mod:")
}

/// 按优先级（MSIX → Steam 缓存 → 登记 exe → 根目录评分候选 → 根目录直接图标）解析单个应用图标。
fn resolve_app_icon(app: &Installed, cache: &mut IconCache) -> Option<String> {
    if is_excluded_owner(app) {
        return None;
    }
    if let Some(url) = msix_icon(app, cache) {
        return Some(url);
    }
    if let Some(url) = steam_icon(app, cache) {
        return Some(url);
    }
    if let Some(url) = registered_exe_icon(app, cache) {
        return Some(url);
    }
    root_sources_icon(app, cache)
}

/// 是否为普通盘符绝对路径：`X:\...`，只含反斜杠分隔，且不含 `.`/`..` 段与 NUL。
fn is_plain_drive_path(path: &str) -> bool {
    if !paths::is_drive_path(path) || path.contains('/') || path.contains('\0') {
        return false;
    }
    path[3..].split('\\').all(|seg| seg != "." && seg != "..")
}

/// 取路径最后一段名称（去掉尾随反斜杠）；空路径/根路径返回空串。
fn leaf_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches('\\');
    trimmed.rsplit('\\').next().unwrap_or("")
}

/// 路径中是否有某一段（大小写不敏感）等于 `segment`。
fn path_has_segment(path: &str, segment: &str) -> bool {
    path.split(['\\', '/']).any(|seg| ci_eq(seg, segment))
}

/// 是否为存在的普通文件（跟随符号链接）。
fn is_regular_file(path: &str) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

/// 读取受限大小的普通文件：元数据大小在 `1..=max` 内，实际读取量也不超过 `max`。
fn read_limited(path: &Path, max: u64) -> Option<Vec<u8>> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > max {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > max {
        return None;
    }
    Some(bytes)
}

// ---------------------------------------------------------------------------
// MSIX / 应用包
// ---------------------------------------------------------------------------

/// 清单 `<VisualElements>` 中与图标有关的属性。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct VisualElement {
    display_name: String,
    square44: String,
    square150: String,
}

/// 清单 `<Application>` 入口。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct PackageEntry {
    id: String,
    visual: Option<VisualElement>,
}

/// 从 `AppxManifest.xml` 解析出的最小信息集。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ManifestInfo {
    name: String,
    version: String,
    package_logo: String,
    applications: Vec<PackageEntry>,
}

/// 拆分包族名 `Name_PublisherId`（最后一条下划线）：两部分都必须非空且名字不含路径分隔符等。
fn package_family_parts(family: &str) -> Option<(&str, &str)> {
    if family.is_empty()
        || family.len() > MAX_ASSET_PATH_LEN
        || family
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | ':' | '%'))
    {
        return None;
    }
    let (name, publisher) = family.rsplit_once('_')?;
    if name.is_empty() || publisher.is_empty() {
        return None;
    }
    Some((name, publisher))
}

/// 包版本是否形如 2–4 段非负十进制数（各段 ≤ 65535）。
fn valid_package_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    if !(2..=4).contains(&parts.len()) {
        return false;
    }
    parts.iter().all(|part| {
        !part.is_empty()
            && part.len() <= 5
            && part.bytes().all(|b| b.is_ascii_digit())
            && part.parse::<u16>().is_ok()
    })
}

/// 清单 Logo 相对路径校验：必须在包根内、单一分隔符风格、≤256 字节、后缀限 png/jpg/jpeg。
fn valid_relative_asset(value: &str) -> bool {
    if value.is_empty() || value.len() > MAX_ASSET_PATH_LEN || value.trim() != value {
        return false;
    }
    if value
        .chars()
        .any(|c| matches!(c, ':' | '%' | '\0') || c.is_control())
    {
        return false;
    }
    let has_slash = value.contains('/');
    let has_backslash = value.contains('\\');
    if has_slash && has_backslash {
        return false;
    }
    if value.starts_with('/') || value.starts_with('\\') {
        return false;
    }
    let ext = paths::extension(value).to_ascii_lowercase();
    if !matches!(ext.as_str(), ".png" | ".jpg" | ".jpeg") {
        return false;
    }
    let sep = if has_slash { '/' } else { '\\' };
    let mut segments = 0usize;
    for seg in value.split(sep) {
        if seg.is_empty() || seg == "." || seg == ".." {
            return false;
        }
        if seg.ends_with('.') || seg.ends_with(' ') {
            return false;
        }
        if seg.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*' | ':' | '/' | '\\')
        }) {
            return false;
        }
        segments += 1;
    }
    segments > 0
}

/// 读取清单中某个属性（不区分命名空间前缀；属性值必须能安全反转义）。
///
/// 返回 `None` 表示属性语法损坏（整份清单放弃），`Some(None)` 表示属性不存在。
fn attr_value(start: &BytesStart<'_>, wanted: &str) -> Option<Option<String>> {
    let mut found: Option<String> = None;
    for attr in start.attributes() {
        let attr = attr.ok()?;
        if attr.key.local_name().into_inner() == wanted {
            let value = attr
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()?;
            found = Some(value.into_owned());
        }
    }
    Some(found)
}

/// `stack` 是否恰好等于给定的路径（元素名精确匹配，忽略命名空间前缀）。
fn stack_is(stack: &[String], expected: &[&str]) -> bool {
    stack.len() == expected.len() && stack.iter().zip(expected).all(|(a, b)| a == b)
}

/// 应用一个开始/空元素事件到清单信息。
fn apply_element(
    info: &mut ManifestInfo,
    stack: &[String],
    local: &str,
    start: &BytesStart<'_>,
) -> Option<()> {
    if local == "Identity" && stack_is(stack, &["Package"]) {
        info.name = attr_value(start, "Name")?.unwrap_or_default();
        info.version = attr_value(start, "Version")?.unwrap_or_default();
    } else if local == "Application" && stack_is(stack, &["Package", "Applications"]) {
        if info.applications.len() >= MAX_APPLICATIONS {
            return None;
        }
        let id = attr_value(start, "Id")?.unwrap_or_default();
        info.applications.push(PackageEntry { id, visual: None });
    } else if local == "VisualElements"
        && stack_is(stack, &["Package", "Applications", "Application"])
    {
        let visual = VisualElement {
            display_name: attr_value(start, "DisplayName")?.unwrap_or_default(),
            square44: attr_value(start, "Square44x44Logo")?.unwrap_or_default(),
            square150: attr_value(start, "Square150x150Logo")?.unwrap_or_default(),
        };
        if let Some(entry) = info.applications.last_mut()
            && entry.visual.is_none()
        {
            entry.visual = Some(visual);
        }
    }
    Some(())
}

/// 解析清单文本中的既定 XML 实体引用；未知实体返回 `None`（整份清单放弃）。
fn resolve_entity_ref(reference: &BytesRef<'_>) -> Option<String> {
    let name: &str = reference.as_ref();
    match name {
        "amp" => Some("&".to_owned()),
        "lt" => Some("<".to_owned()),
        "gt" => Some(">".to_owned()),
        "quot" => Some("\"".to_owned()),
        "apos" => Some("'".to_owned()),
        _ => match reference.resolve_char_ref() {
            Ok(Some(ch)) => Some(ch.to_string()),
            _ => None,
        },
    }
}

/// 安全解析 `AppxManifest.xml` 文本。
///
/// - 拒绝 `DOCTYPE`（DTD/外部实体）；不支持的实体引用直接放弃；
/// - 限制事件数、嵌套深度、Logo 文本长度与入口数；
/// - 只取 `Package/Identity`、`Package/Applications/Application/VisualElements` 与
///   `Package/Properties/Logo`；其余元素忽略。
fn parse_manifest(xml: &str) -> Option<ManifestInfo> {
    let text = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut reader = Reader::from_str(text);
    reader.config_mut().check_end_names = true;
    let mut info = ManifestInfo::default();
    let mut stack: Vec<String> = Vec::new();
    let mut events = 0usize;
    let mut saw_package = false;
    let mut capturing_logo = false;
    let mut logo_text = String::new();
    loop {
        let event = reader.read_event().ok()?;
        events += 1;
        if events > MAX_XML_EVENTS {
            return None;
        }
        match event {
            Event::Start(start) => {
                if stack.len() >= MAX_XML_DEPTH {
                    return None;
                }
                let local = start.local_name().into_inner();
                if stack.is_empty() {
                    if saw_package || local != "Package" {
                        return None;
                    }
                    saw_package = true;
                }
                apply_element(&mut info, &stack, local, &start)?;
                if local == "Logo" && stack_is(&stack, &["Package", "Properties"]) {
                    capturing_logo = true;
                    logo_text.clear();
                }
                stack.push(local.to_owned());
            }
            Event::Empty(start) => {
                let local = start.local_name().into_inner();
                if stack.is_empty() {
                    if saw_package || local != "Package" {
                        return None;
                    }
                    saw_package = true;
                }
                apply_element(&mut info, &stack, local, &start)?;
                if local == "Logo" && stack_is(&stack, &["Package", "Properties"]) {
                    info.package_logo.clear();
                }
            }
            Event::End(end) => {
                let local = end.local_name().into_inner();
                let popped = stack.pop()?;
                if popped != local {
                    return None;
                }
                if capturing_logo && local == "Logo" {
                    capturing_logo = false;
                    info.package_logo = logo_text.trim().to_owned();
                    logo_text.clear();
                }
            }
            Event::Text(text) => {
                if capturing_logo {
                    let content = text.xml10_content();
                    if logo_text.len().saturating_add(content.len()) > MAX_LOGO_TEXT_BYTES {
                        return None;
                    }
                    logo_text.push_str(&content);
                }
            }
            Event::GeneralRef(reference) => {
                if capturing_logo {
                    let resolved = resolve_entity_ref(&reference)?;
                    if logo_text.len().saturating_add(resolved.len()) > MAX_LOGO_TEXT_BYTES {
                        return None;
                    }
                    logo_text.push_str(&resolved);
                }
            }
            Event::DocType(_) => return None,
            Event::Eof => break,
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::CData(_) => {}
        }
    }
    if !saw_package || !stack.is_empty() || capturing_logo {
        return None;
    }
    Some(info)
}

/// 清单 Identity 与包族/安装目录名是否一致：
/// 目录名须形如 `Identity.Name_Identity.Version_..._PublisherId`。
fn manifest_matches_root(manifest: &ManifestInfo, family: &str, root: &str) -> bool {
    let Some((family_name, publisher)) = package_family_parts(family) else {
        return false;
    };
    let name = manifest.name.trim();
    let version = manifest.version.trim();
    if name.is_empty() || !ci_eq(name, family_name) || !valid_package_version(version) {
        return false;
    }
    let leaf = leaf_name(root);
    let prefix = format!("{name}_{version}_");
    let suffix = format!("_{publisher}");
    starts_with_ci(leaf, &prefix)
        && ends_with_ci(leaf, &suffix)
        && leaf.len() >= prefix.len().saturating_add(suffix.len())
}

/// 为当前应用从清单中选择 Logo 相对路径与基础尺寸（按声明优先级）。
///
/// - 0 个入口：只用包级 `<Properties><Logo>`；
/// - 1 个入口：用该入口的 `Square44x44Logo`、`Square150x150Logo`，再回退包级 Logo；
/// - 多个入口：仅当恰好一个入口的 DisplayName 或 Id 与标题（大小写不敏感）相同时选用它，
///   否则返回 `None`（不做整包猜测）。
fn manifest_logo_paths(manifest: &ManifestInfo, title: &str) -> Option<Vec<(String, u32)>> {
    if manifest.applications.len() > MAX_APPLICATIONS {
        return None;
    }
    let selected: Option<&PackageEntry> = match manifest.applications.as_slice() {
        [] => None,
        [only] => Some(only),
        many => {
            let wanted = title.trim();
            if wanted.is_empty() {
                return None;
            }
            let mut matched: Option<&PackageEntry> = None;
            for entry in many {
                let display_match = entry.visual.as_ref().is_some_and(|v| {
                    !v.display_name.trim().is_empty() && ci_eq(v.display_name.trim(), wanted)
                });
                let id_match = !entry.id.trim().is_empty() && ci_eq(entry.id.trim(), wanted);
                if display_match || id_match {
                    if matched.is_some() {
                        return None;
                    }
                    matched = Some(entry);
                }
            }
            // 多入口无法唯一匹配（0 个或多个命中）时整份清单跳过，不用包级 Logo 猜测。
            Some(matched?)
        }
    };
    let mut out: Vec<(String, u32)> = Vec::new();
    let mut push = |value: &str, base_size: u32| {
        let trimmed = value.trim();
        if trimmed.is_empty() || out.iter().any(|(existing, _)| ci_eq(existing, trimmed)) {
            return;
        }
        out.push((trimmed.to_owned(), base_size));
    };
    if let Some(visual) = selected.and_then(|entry| entry.visual.as_ref()) {
        push(&visual.square44, 44);
        push(&visual.square150, 150);
    }
    push(&manifest.package_logo, 50);
    if out.is_empty() { None } else { Some(out) }
}

/// 清单 Logo 的一个资源变体。
#[derive(Clone, Debug, PartialEq, Eq)]
struct LogoVariant {
    /// 相对包根的路径（反斜杠分隔）。
    rel: String,
    /// 名义像素尺寸（用于挑选接近 96px 的资源）。
    size: u32,
    /// 同尺寸时的优先级：unplated(0) < lightunplated(1) < 普通 targetsize(2) < scale/base(3)。
    tie: u8,
}

/// 变体排序键：先排除过小尺寸（<72px），再按与 96px 的接近程度（小于 96 的双倍计距），
/// 最后按清晰度/无底板优先级。
fn variant_sort_key(variant: &LogoVariant) -> (bool, u32, u8) {
    let too_small = variant.size < MIN_PREFERRED_ICON_SIZE;
    let distance = if variant.size < ICON_PIXELS {
        ICON_PIXELS.saturating_sub(variant.size).saturating_mul(2)
    } else {
        variant.size.saturating_sub(ICON_PIXELS)
    };
    (too_small, distance, variant.tie)
}

/// 把目录与文件名拼成相对路径（反斜杠）。
fn join_rel(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}\\{name}")
    }
}

/// 按清单声明的相对 Logo 路径展开常见资源变体（不访问文件系统）。
///
/// 包括：原样、`.scale-{pct}`、`.targetsize-{size}_altform-unplated`、
/// `.altform-unplated_targetsize-{size}`、`.targetsize-{size}_altform-lightunplated`、
/// `.altform-lightunplated_targetsize-{size}`、`.targetsize-{size}`。
fn expand_logo_variants(rel: &str, base_size: u32) -> Vec<LogoVariant> {
    let normalized = rel.replace('/', "\\");
    let (dir, file) = match normalized.rsplit_once('\\') {
        Some(pair) => pair,
        None => ("", normalized.as_str()),
    };
    let Some(dot) = file.rfind('.') else {
        return Vec::new();
    };
    let stem = &file[..dot];
    let ext = &file[dot..];
    if stem.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<LogoVariant> = Vec::new();
    out.push(LogoVariant {
        rel: join_rel(dir, file),
        size: base_size,
        tie: 3,
    });
    for pct in SCALE_PCTS {
        out.push(LogoVariant {
            rel: join_rel(dir, &format!("{stem}.scale-{pct}{ext}")),
            size: base_size.saturating_mul(pct) / 100,
            tie: 3,
        });
    }
    for size in TARGET_SIZES {
        for (name, tie) in [
            (format!("{stem}.targetsize-{size}_altform-unplated{ext}"), 0),
            (format!("{stem}.altform-unplated_targetsize-{size}{ext}"), 0),
            (
                format!("{stem}.targetsize-{size}_altform-lightunplated{ext}"),
                1,
            ),
            (
                format!("{stem}.altform-lightunplated_targetsize-{size}{ext}"),
                1,
            ),
            (format!("{stem}.targetsize-{size}{ext}"), 2),
        ] {
            out.push(LogoVariant {
                rel: join_rel(dir, &name),
                size,
                tie,
            });
        }
    }
    out
}

/// 从包安装目录读取清单并解析图标：先按清单挑候选变体，再逐个校验文件在包根内并解码。
fn msix_icon_from_root(
    root: &str,
    family: &str,
    title: &str,
    cache: &mut IconCache,
) -> Option<String> {
    let root_path = if root.len() > 3 {
        root.trim_end_matches('\\')
    } else {
        root
    };
    if !is_plain_drive_path(root_path) {
        return None;
    }
    let canon_root = fs::canonicalize(root_path).ok()?;
    if !fs::metadata(&canon_root).ok()?.is_dir() {
        return None;
    }
    let manifest_path = paths::combine(root_path, "AppxManifest.xml");
    let canon_manifest = fs::canonicalize(&manifest_path).ok()?;
    if !canon_manifest.starts_with(&canon_root) {
        return None;
    }
    let bytes = read_limited(&canon_manifest, MAX_MANIFEST_BYTES)?;
    let text = String::from_utf8(bytes).ok()?;
    let manifest = parse_manifest(&text)?;
    if !manifest_matches_root(&manifest, family, root_path) {
        return None;
    }
    let logos = manifest_logo_paths(&manifest, title)?;

    let mut variants: Vec<(LogoVariant, usize)> = Vec::new();
    for (attr_index, (rel, base_size)) in logos.iter().enumerate() {
        if !valid_relative_asset(rel) {
            continue;
        }
        for variant in expand_logo_variants(rel, *base_size) {
            if valid_relative_asset(&variant.rel) {
                variants.push((variant, attr_index));
            }
        }
    }
    variants.sort_by(|(a, a_index), (b, b_index)| {
        variant_sort_key(a)
            .cmp(&variant_sort_key(b))
            .then_with(|| a_index.cmp(b_index))
            .then_with(|| ci_cmp(&a.rel, &b.rel))
    });

    let mut tried_rel = CiSet::new();
    let mut attempts = 0usize;
    for (variant, _) in &variants {
        if attempts >= MAX_PACKAGE_ASSET_ATTEMPTS {
            break;
        }
        if !tried_rel.insert(&variant.rel) {
            continue;
        }
        let full = paths::combine(root_path, &variant.rel);
        let Ok(target) = fs::canonicalize(&full) else {
            continue;
        };
        if !target.starts_with(&canon_root) {
            continue;
        }
        let Ok(meta) = fs::metadata(&target) else {
            continue;
        };
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_PACKAGE_ASSET_BYTES {
            continue;
        }
        attempts += 1;
        if let Some(url) = cache.image_icon(&full) {
            return Some(url);
        }
    }
    None
}

/// MSIX / 应用包来源：从应用 roots 中角色为 `应用本体` 的包安装目录解析清单图标。
fn msix_icon(app: &Installed, cache: &mut IconCache) -> Option<String> {
    let family = app.package_family.trim();
    let (family_name, publisher) = package_family_parts(family)?;
    let mut seen_roots = CiSet::new();
    let mut tried = 0usize;
    for root in &app.roots {
        if tried >= MAX_PACKAGE_ROOTS {
            break;
        }
        if root.role != "应用本体"
            || root.manual
            || root.historical
            || root.requires_review
            || !is_plain_drive_path(&root.path)
        {
            continue;
        }
        if !seen_roots.insert(&root.path) {
            continue;
        }
        let leaf = leaf_name(&root.path);
        let dir_matches = starts_with_ci(leaf, &format!("{family_name}_"))
            && ends_with_ci(leaf, &format!("_{publisher}"));
        let source_ok = contains_ci(&root.source, "系统包安装目录");
        if !source_ok && !(path_has_segment(&root.path, "WindowsApps") && dir_matches) {
            continue;
        }
        tried += 1;
        if let Some(url) = msix_icon_from_root(&root.path, family, app.name.trim(), cache) {
            return Some(url);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Steam 缓存
// ---------------------------------------------------------------------------

/// 从安装路径推导 Steam 库根：路径含 `\steamapps\common\` 时取 `\steamapps\` 之前的部分
/// （如 `D:\SteamLibrary\steamapps\common\Game` → `D:\SteamLibrary`；`D:\steamapps\common\Game` → `D:\`）。
fn steam_library_root(path: &str) -> Option<&str> {
    if !paths::is_drive_path(path) {
        return None;
    }
    let lower = path.to_ascii_lowercase();
    let needle = "\\steamapps\\common\\";
    let idx = match lower.find(needle) {
        Some(idx) => idx,
        None => lower
            .strip_suffix("\\steamapps\\common")
            .map(|head| head.len())?,
    };
    if idx == 2 {
        // 库就装在盘符根：`D:\steamapps\common\...` → `D:\`。
        return path.get(..3);
    }
    if idx > 3 {
        return path.get(..idx);
    }
    None
}

/// 是否为 Steam 缓存里 `<AppID>` 目录下的 40 位十六进制 + `.jpg` 文件名。
fn is_hex_icon_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 44
        && ends_with_ci(name, ".jpg")
        && bytes
            .get(..40)
            .is_some_and(|head| head.iter().all(u8::is_ascii_hexdigit))
}

/// 在 `<id>` 缓存目录中收集 40 位十六进制命名的 `.jpg` 候选（最多检查 160 个目录项、取 6 个）。
fn steam_hex_icon_candidates(dir: &str) -> Vec<String> {
    let Ok(iter) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = Vec::new();
    let mut inspected = 0usize;
    for entry in iter {
        if inspected >= MAX_STEAM_DIR_ENTRIES {
            break;
        }
        let Ok(entry) = entry else {
            continue;
        };
        inspected += 1;
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_file() {
            continue;
        }
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if is_hex_icon_name(&name) {
            names.push(name);
        }
    }
    names.sort_by(|a, b| ci_cmp(a, b));
    names
        .into_iter()
        .take(MAX_STEAM_HEX_ICONS)
        .map(|name| paths::combine(dir, &name))
        .collect()
}

/// 在单个 Steam 库根的 `appcache\librarycache` 下查找指定 AppID 的缓存图标。
fn steam_icon_in_library(library_root: &str, id: &str, cache: &mut IconCache) -> Option<String> {
    let cache_dir = paths::combine(library_root, "appcache\\librarycache");
    let sub_dir = paths::combine(&cache_dir, id);
    let mut candidates: Vec<String> = vec![
        paths::combine(&cache_dir, &format!("{id}_icon.jpg")),
        paths::combine(&cache_dir, &format!("{id}_icon.png")),
        paths::combine(&sub_dir, "icon.jpg"),
        paths::combine(&sub_dir, "icon.png"),
    ];
    candidates.extend(steam_hex_icon_candidates(&sub_dir));
    for path in candidates {
        if !is_regular_file(&path) {
            continue;
        }
        if let Some(url) = cache.image_icon(&path) {
            return Some(url);
        }
    }
    None
}

/// Steam 游戏来源：`steam_id` 为纯数字时，从应用 roots 推导出的库根查找精确 AppID 的本地图标缓存。
fn steam_icon(app: &Installed, cache: &mut IconCache) -> Option<String> {
    let id = app.steam_id.trim();
    if !Steam::number(id) {
        return None;
    }
    let mut libraries: Vec<String> = Vec::new();
    for root in &app.roots {
        let Some(library) = steam_library_root(&root.path) else {
            continue;
        };
        if library.len() <= 3 || !paths::is_drive_path(library) {
            continue;
        }
        if !libraries.iter().any(|existing| ci_eq(existing, library)) {
            libraries.push(library.to_owned());
        }
    }
    for library in &libraries {
        if let Some(url) = steam_icon_in_library(library, id, cache) {
            return Some(url);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 已登记 exe 与安装根目录候选
// ---------------------------------------------------------------------------

/// 当前应用是否属于游戏（用于 `steam.exe` / 启动器降权、`*-Win64-Shipping.exe` 加分）。
fn is_game_app(app: &Installed) -> bool {
    app.kind.contains("游戏")
        || !app.steam_id.is_empty()
        || starts_with_ci(&app.id, "steam:")
        || app.roots.iter().any(|r| r.role == "游戏本体")
}

/// 游戏条目中 `launcher.exe` / `starter.exe` 且标题不是在说启动器时，视为非游戏客户端而跳过。
fn not_game_client(title: &str, stem: &str) -> bool {
    let s = stem.to_ascii_lowercase();
    if !(s.ends_with("launcher") || s.ends_with("starter")) {
        return false;
    }
    let t = title.to_lowercase();
    !(title.contains("启动器") || t.contains("launcher") || t.contains("starter"))
}

/// 去掉 `(x64)` / `[32-bit]` 这类只说明架构/位数的括号装饰。
fn strip_bracket_decorations(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find(['(', '[']) {
        out.push_str(&rest[..pos]);
        let Some(open) = rest[pos..].chars().next() else {
            break;
        };
        let close = if open == '(' { ')' } else { ']' };
        let after = &rest[pos + open.len_utf8()..];
        if let Some(end) = after.find(close) {
            let inner = after[..end].trim();
            if is_arch_token(inner) {
                rest = &after[end + close.len_utf8()..];
            } else {
                out.push(open);
                rest = after;
            }
        } else {
            out.push(open);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// 是否为架构/位数装饰词（大小写不敏感）。
fn is_arch_token(token: &str) -> bool {
    let lower = token.trim().to_ascii_lowercase();
    ARCH_TOKENS.contains(&lower.as_str())
}

/// 末尾版本号词：`v?数字(.数字)+`，2–4 段。
fn is_version_token(token: &str) -> bool {
    let trimmed = token.trim();
    let body = match trimmed.strip_prefix(['v', 'V']) {
        Some(rest) if rest.as_bytes().first().is_some_and(u8::is_ascii_digit) => rest,
        _ => trimmed,
    };
    let parts: Vec<&str> = body.split('.').collect();
    if !(2..=4).contains(&parts.len()) {
        return false;
    }
    parts
        .iter()
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// 反复去掉末尾的版本号词（`v1.2.3`、`24.09`）与架构词（末尾的 `x64` 等）。
fn strip_trailing_decorations(s: &str) -> &str {
    let mut current = s.trim_end();
    loop {
        let Some(ws) = current.rfind(char::is_whitespace) else {
            return current;
        };
        let last = &current[ws + 1..];
        if last.is_empty() {
            current = &current[..ws];
            continue;
        }
        if is_version_token(last) || is_arch_token(last) {
            current = current[..ws].trim_end();
            continue;
        }
        return current;
    }
}

/// 标题/文件名归一化：去掉括号内架构装饰与末尾版本号/架构词，去非字母数字并转小写。
fn normalize_title(s: &str) -> String {
    let without_brackets = strip_bracket_decorations(s.trim());
    let cleaned = strip_trailing_decorations(&without_brackets);
    let mut out = String::with_capacity(cleaned.len());
    for ch in cleaned.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
        }
    }
    out
}

/// 标题的「首字母 + 数字」缩写（仅 ASCII）：每个字母词取首字母，纯数字词整体保留，
/// 如 `Counter-Strike 2` → `cs2`、`Left 4 Dead 2` → `l4d2`。中文等非 ASCII 标题返回空串，
/// 不参与缩写匹配。
fn compact_title_alias(title: &str) -> String {
    let without_brackets = strip_bracket_decorations(title.trim());
    let cleaned = strip_trailing_decorations(&without_brackets);
    let mut out = String::new();
    for word in cleaned.split(|ch: char| !ch.is_ascii_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        if word.bytes().all(|b| b.is_ascii_digit()) {
            out.push_str(word);
        } else if let Some(first) = word.chars().next() {
            out.push(first.to_ascii_lowercase());
        }
    }
    if out.len() >= 2 && out.bytes().all(|b| b.is_ascii_alphanumeric()) {
        out
    } else {
        String::new()
    }
}

/// 给 `.exe` 候选打分（0 = 不用）。
///
/// - 明显安装器/助手等（[`product_artwork::ignore`]）直接 0 分；
/// - 游戏条目排除 `steam.exe`；`*launcher.exe` / `*starter.exe` 在标题不是启动器时只在
///   文件名/版本资源能匹配标题时保留，并降 20 分；
/// - 文件名（去扩展名）归一化后与标题完全相同 → 100 分起；
/// - 游戏且为 `*-Win64-Shipping.exe` → 80 分起；
/// - 版本资源 `ProductName` / `FileDescription` 归一化后等于标题 → 60 分起；
/// - 文件名为标题的 ASCII 首字母+数字缩写且不等于完整标题 → 50 分起（如 `Counter-Strike 2` → `cs2.exe`）；
/// - 标题以文件名（≥5 字符）为前缀/后缀 → 40 分起；
/// - 以上命中可叠加少量加分（product +6、description +4、alias +2、exact 且 shipping +5）。
fn score_exe(title: &str, file: &str, product: &str, description: &str, game: bool) -> i32 {
    let file_name = paths::file_name(file);
    if file_name.is_empty() || product_artwork::ignore(file_name) {
        return 0;
    }
    let stem_raw = paths::file_name_without_extension(file_name);
    if game {
        let stem_lower = stem_raw.to_ascii_lowercase();
        if stem_lower == "steam" {
            return 0;
        }
    }
    let name = normalize_title(title);
    let stem = normalize_title(stem_raw);
    if name.chars().count() < 2 || stem.chars().count() < 2 {
        return 0;
    }
    let product_n = normalize_title(product);
    let description_n = normalize_title(description);
    let exact = stem == name;
    let product_ok = !product_n.is_empty() && product_n == name;
    let description_ok = !description_n.is_empty() && description_n == name;
    let compact = compact_title_alias(title);
    let compact_ok = !compact.is_empty() && compact != name && stem == compact;
    let alias = stem.chars().count() >= 5 && (name.ends_with(&stem) || name.starts_with(&stem));
    let shipping = game && ends_with_ci(file_name, "-Win64-Shipping.exe");
    let mut score = if exact {
        100
    } else if shipping {
        80
    } else if product_ok || description_ok {
        60
    } else if compact_ok {
        50
    } else if alias {
        40
    } else {
        return 0;
    };
    if product_ok {
        score += 6;
    }
    if description_ok {
        score += 4;
    }
    if alias && !exact {
        score += 2;
    }
    if shipping && exact {
        score += 5;
    }
    if game && not_game_client(title, stem_raw) {
        score -= 20;
        if score <= 0 {
            return 0;
        }
    }
    score
}

/// 文件名对当前应用是否属于应忽略的候选（安装器、助手等；游戏条目另排除 `steam.exe`）。
/// 启动器/引导程序不在此处排除，由 [`score_exe`] 在版本资源/文件名能匹配标题时降分保留。
fn exe_ignored_for_app(_title: &str, file_name: &str, game: bool) -> bool {
    if file_name.is_empty() || product_artwork::ignore(file_name) {
        return true;
    }
    if !game {
        return false;
    }
    let stem = paths::file_name_without_extension(file_name);
    ci_eq(stem, "steam")
}

/// 已登记主程序来源：`app.exe` 为盘符绝对路径、`.exe`、存在且不是目录；忽略安装器/助手与游戏条目的 `steam.exe`。
fn registered_exe_icon(app: &Installed, cache: &mut IconCache) -> Option<String> {
    let exe = app.exe.trim();
    if exe.is_empty() || !is_plain_drive_path(exe) || !ci_eq(paths::extension(exe), ".exe") {
        return None;
    }
    let game = is_game_app(app);
    if exe_ignored_for_app(app.name.as_str(), paths::file_name(exe), game) {
        return None;
    }
    let meta = fs::metadata(exe).ok()?;
    if !meta.is_file() {
        return None;
    }
    cache.file_icon(exe)
}

/// 可用于安装根目录扫描的 root：角色为 `应用本体`/`游戏本体`、非手动/非历史/无需复核、盘符绝对路径。
fn is_eligible_install_root(root: &RootInfo) -> bool {
    (root.role == "应用本体" || root.role == "游戏本体")
        && !root.manual
        && !root.historical
        && !root.requires_review
        && is_plain_drive_path(&root.path)
}

/// 安装根目录扫描收集到的候选。
#[derive(Default)]
struct RootCandidates {
    /// `(score, path)`：按分数降序、路径长度、大小写不敏感字典序排列。
    exes: Vec<(i32, String)>,
    /// `(section 序号, 文件名优先级, path)`。
    icons: Vec<(u8, usize, String)>,
}

/// 评估一个 `.exe` 候选：忽略规则命中直接跳过（不读版本资源），否则读版本信息并打分。
fn push_exe_candidate(
    app: &Installed,
    game: bool,
    path: &str,
    exes: &mut Vec<(i32, String)>,
    seen: &mut CiSet,
) {
    if !seen.insert(path) {
        return;
    }
    let file_name = paths::file_name(path);
    if exe_ignored_for_app(app.name.as_str(), file_name, game) {
        return;
    }
    let info = crate::win::file_version::read(path);
    let score = score_exe(
        app.name.as_str(),
        file_name,
        &info.product_name,
        &info.file_description,
        game,
    );
    if score > 0 {
        exes.push((score, path.to_owned()));
    }
}

/// 有限扫描应用的安装根目录：只读一层子目录/文件，受每应用目录项与候选数预算约束，不跟随符号链接。
fn collect_root_candidates(app: &Installed) -> RootCandidates {
    let mut result = RootCandidates::default();
    let game = is_game_app(app);
    let mut seen_roots = CiSet::new();
    let mut seen_paths = CiSet::new();
    let mut inspected_files = 0usize;
    let mut entries_seen = 0usize;

    'roots: for root in &app.roots {
        if inspected_files >= MAX_CANDIDATES_PER_APP || entries_seen >= MAX_DIR_ENTRIES_PER_APP {
            break;
        }
        if !is_eligible_install_root(root) || !seen_roots.insert(&root.path) {
            continue;
        }
        let root_path = if root.path.len() > 3 {
            root.path.trim_end_matches('\\')
        } else {
            root.path.as_str()
        };
        let Ok(root_meta) = fs::symlink_metadata(root_path) else {
            continue;
        };
        let root_type = root_meta.file_type();
        if root_type.is_symlink() {
            continue;
        }
        if root_type.is_file() {
            if ci_eq(paths::extension(root_path), ".exe")
                && inspected_files < MAX_CANDIDATES_PER_APP
            {
                inspected_files += 1;
                push_exe_candidate(app, game, root_path, &mut result.exes, &mut seen_paths);
            }
            continue;
        }
        if !root_type.is_dir() {
            continue;
        }
        for (section_index, section) in ROOT_SECTIONS.iter().enumerate() {
            if inspected_files >= MAX_CANDIDATES_PER_APP || entries_seen >= MAX_DIR_ENTRIES_PER_APP
            {
                break 'roots;
            }
            let dir = if section.is_empty() {
                root_path.to_owned()
            } else {
                paths::combine(root_path, section)
            };
            let Ok(dir_meta) = fs::symlink_metadata(&dir) else {
                continue;
            };
            let dir_type = dir_meta.file_type();
            if dir_type.is_symlink() || !dir_type.is_dir() {
                continue;
            }
            let Ok(iter) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in iter {
                if entries_seen >= MAX_DIR_ENTRIES_PER_APP
                    || inspected_files >= MAX_CANDIDATES_PER_APP
                {
                    break 'roots;
                }
                let Ok(entry) = entry else {
                    continue;
                };
                entries_seen += 1;
                // `DirEntry::file_type` 不跟随符号链接：只接受普通文件，目录/链接/重解析点跳过。
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if !kind.is_file() {
                    continue;
                }
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let Ok(path) = entry.path().into_os_string().into_string() else {
                    continue;
                };
                let lower = name.to_ascii_lowercase();
                if lower.ends_with(".exe") {
                    inspected_files += 1;
                    push_exe_candidate(app, game, &path, &mut result.exes, &mut seen_paths);
                } else if let Some(name_rank) =
                    ICON_FILE_NAMES.iter().position(|n| *n == lower.as_str())
                {
                    inspected_files += 1;
                    if seen_paths.insert(&path) {
                        result.icons.push((
                            u8::try_from(section_index).unwrap_or(u8::MAX),
                            name_rank,
                            path,
                        ));
                    }
                }
            }
        }
    }

    result.exes.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.len().cmp(&b.1.len()))
            .then_with(|| ci_cmp(&a.1, &b.1))
    });
    result.icons.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| ci_cmp(&a.2, &b.2))
    });
    result
}

/// 安装根目录来源：评分最高的 `.exe` 候选（最多尝试 3 个），失败再尝试直接图标文件（最多 8 个）。
fn root_sources_icon(app: &Installed, cache: &mut IconCache) -> Option<String> {
    let candidates = collect_root_candidates(app);
    for (_, path) in candidates.exes.iter().take(MAX_EXE_ATTEMPTS) {
        if let Some(url) = cache.file_icon(path) {
            return Some(url);
        }
    }
    for (_, _, path) in candidates.icons.iter().take(MAX_ICON_FILE_ATTEMPTS) {
        if let Some(url) = cache.image_icon(path) {
            return Some(url);
        }
    }
    None
}

#[cfg(test)]
mod tests;
