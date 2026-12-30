//! 分类规则用的文件名/扩展名/目录名集合、`affects_boundary`、`project_type`，
//! 以及 WeGame 游戏标识 `rail_game_identify.json` 的读取与解析。
//!
//! - 集合用 `LazyLock<CiSet>` 提供大小写不敏感查找。
//! - [`read_rail_marker`] 用安全 `std::fs`（路径安全校验 + 大小/加密/重解析点检查 + 严格 UTF-8）
//!   读取清单；纯解析部分 [`parse_rail_game_identify`] 使用手写 JSON 语法校验，不引入额外依赖，
//!   单独可测。

use std::sync::LazyLock;

use crate::model::ci::{CiSet, ci_eq};
use crate::model::models::Installed;
use crate::model::paths;

use super::fs::FileSystem;
use super::fs::RealFs;
use super::kind::Kind;
use super::ownership::{FolderFacts, IndexedChild, Ownership};

fn set(values: &[&str]) -> CiSet {
    CiSet::from_slice(values)
}

/// 视频类扩展名（旧 `MEDIA_EXTS` 拆分之一）。
pub(super) static VIDEO_EXTS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".mp4", ".mov", ".mkv", ".avi", ".m4v", ".wmv", ".mxf", ".braw", ".flv", ".webm", ".ts",
        ".mpeg", ".mpg", ".m2ts", ".mts", ".av1", ".h264", ".h265", ".r3d",
    ])
});

/// 音乐类扩展名。
pub(super) static MUSIC_EXTS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".mp3", ".wav", ".aac", ".m4a", ".flac", ".ogg", ".opus", ".aiff", ".wma", ".mka", ".m4b",
        ".aif", ".oga", ".alac",
    ])
});

/// 照片类扩展名。
pub(super) static PHOTO_EXTS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".jpg", ".jpeg", ".heic", ".heif", ".tiff", ".tif", ".bmp", ".png", ".avif", ".webp",
        ".gif", ".cr2", ".nef", ".arw", ".raw", ".dng", ".svg", ".jxl", ".jfif", ".orf", ".raf",
        ".rw2", ".cr3",
    ])
});

/// AI 模型权重文件扩展名（只列明确的模型格式，不含 `.bin` 等易混淆后缀）。
pub(super) static AI_MODEL_EXTS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".safetensors",
        ".gguf",
        ".ckpt",
        ".pth",
        ".pt",
        ".onnx",
        ".ggml",
        ".sft",
    ])
});

/// 数据文件扩展名（数据集 / 列式数据 / 数组文件）。
pub(super) static DATA_FILE_EXTS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".parquet", ".arrow", ".feather", ".h5", ".hdf5", ".npy", ".npz", ".orc", ".avro",
    ])
});

/// 全部媒体扩展名（照片 + 视频 + 音乐）；供目录结构识别（公共素材库等）统一判断。
pub(super) static MEDIA_EXTS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".mp4", ".mov", ".mkv", ".avi", ".m4v", ".wmv", ".mxf", ".braw", ".flv", ".webm", ".ts",
        ".mpeg", ".mpg", ".mp3", ".wav", ".aac", ".m4a", ".flac", ".ogg", ".opus", ".aiff", ".wma",
        ".jpg", ".jpeg", ".heic", ".heif", ".tiff", ".tif", ".bmp", ".png", ".avif", ".webp",
        ".gif", ".cr2", ".nef", ".arw", ".raw", ".dng", ".svg", ".jxl", ".jfif", ".m2ts", ".mts",
        ".mka", ".m4b", ".aif", ".oga", ".alac", ".av1", ".h264", ".h265", ".r3d", ".orf", ".raf",
        ".rw2", ".cr3",
    ])
});

pub(super) static DOCS_EXTS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".doc",
        ".docx",
        ".docm",
        ".pdf",
        ".rtf",
        ".txt",
        ".xls",
        ".xlsx",
        ".xlsm",
        ".xlsb",
        ".ppt",
        ".pptx",
        ".pptm",
        ".md",
        ".markdown",
        ".csv",
        ".tsv",
        ".wps",
        ".epub",
        ".odt",
        ".odp",
        ".ods",
        ".mobi",
        ".one",
        ".xps",
        ".oxps",
        ".et",
        ".dps",
        ".pages",
        ".numbers",
        ".key",
        ".tex",
        ".odg",
        ".odf",
        ".azw3",
        ".fb2",
        ".html",
        ".htm",
        ".xhtml",
        ".mht",
        ".mhtml",
        ".adoc",
        ".rst",
        ".eml",
        ".ics",
    ])
});

pub(super) static ZIP_EXTS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".zip", ".7z", ".tar", ".rar", ".gz", ".tgz", ".xz", ".bak", ".backup", ".bz2", ".cab",
        ".wim", ".vhd", ".vhdx", ".zst", ".zstd", ".txz", ".tbz", ".tbz2", ".tzst", ".lz4",
        ".lzma", ".lzh", ".bzip2", ".gzip", ".cpio", ".zipx", ".arj", ".cbz", ".cbr", ".esd",
        ".tib", ".tibx", ".mrimg",
    ])
});

pub(super) static INSTALLER_EXTS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".msi",
        ".msix",
        ".appx",
        ".msixbundle",
        ".iso",
        ".img",
        ".apk",
        ".appxbundle",
        ".msu",
        ".deb",
        ".rpm",
        ".crdownload",
        ".partdownload",
        ".appinstaller",
    ])
});

pub(super) static PATCHES: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "patch",
        "patches",
        "updates",
        "update",
        "downloading",
        "download",
        "temp",
        "更新包",
        "补丁",
    ])
});
pub(super) static PUBLIC_LIB: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "common",
        "redist",
        "_commonredist",
        "runtime",
        "runtimes",
        "commonredist",
        "公共组件",
    ])
});
pub(super) static SAVES: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "save",
        "saves",
        "savedgames",
        "savedata",
        "savegames",
        "存档",
        "游戏存档",
    ])
});
pub(super) static PROXIES: LazyLock<CiSet> =
    LazyLock::new(|| set(&["ProxyMedia", "Proxies", "Proxy", "代理", "代理媒体"]));
pub(super) static RENDERS: LazyLock<CiSet> =
    LazyLock::new(|| set(&["CacheClip", "RenderCache", "渲染缓存", "OptimizedMedia"]));
pub(super) static MEDIA_BINS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "footage",
        "original",
        "raw",
        "sources",
        "clips",
        "素材",
        "原始素材",
        "原片",
        "媒体",
        "照片",
        "贴图",
        "textures",
    ])
});
pub(super) static DELIVERIES: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "renders", "export", "exports", "delivery", "交付", "成片", "导出", "输出", "成品",
    ])
});
pub(super) static BACKUPS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "backups",
        "backup",
        "archive",
        "archives",
        "归档",
        "备份",
        "历史备份",
    ])
});
pub(super) static DEPENDENCIES: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "node_modules",
        "vendor",
        ".venv",
        "venv",
        "__pycache__",
        "site-packages",
        ".gradle",
        ".nuget",
        "packages",
        ".yarn",
        "bower_components",
        ".pnpm-store",
        ".cargo",
        "第三方依赖",
    ])
});
pub(super) static DERIVED: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "dist",
        "build",
        "bin",
        "obj",
        "target",
        ".next",
        ".cache",
        ".vs",
        ".vite",
        "coverage",
        "intermediate",
        ".git",
        ".svn",
        "__MACOSX",
    ])
});
pub(super) static CACHE_NAMES: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "GPUCache",
        "CodeCache",
        "Cache_Data",
        "cache",
        "temp",
        "Caches",
        "缓存",
    ])
});
pub(super) static EXCHANGE: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".max", ".blend", ".sldasm", ".sldprt", ".c4d", ".ma", ".mb", ".hip", ".rvt", ".skp",
        ".3dm", ".gltf", ".glb", ".usd", ".usda", ".usdc", ".abc", ".3ds",
    ])
});
pub(super) static EDITING: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".drp",
        ".dra",
        ".prproj",
        ".aep",
        ".veg",
        ".fcpxml",
        ".kdenlive",
        ".mlt",
        ".otio",
        ".osp",
        ".edl",
    ])
});
pub(super) static DESIGN: LazyLock<CiSet> =
    LazyLock::new(|| set(&[".psd", ".psb", ".ai", ".afdesign", ".cdr", ".indd", ".fig"]));
pub(super) static SOLUTIONS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        ".sln",
        ".slnx",
        ".csproj",
        ".vbproj",
        ".fsproj",
        ".vcxproj",
        ".uproject",
        ".xcodeproj",
        ".code-workspace",
        ".godot",
    ])
});
pub(super) static BUILD_SPEC: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "package.json",
        "pyproject.toml",
        "setup.py",
        "vite.config.ts",
        "Cargo.toml",
        "go.mod",
        "pom.xml",
        "CMakeLists.txt",
        "requirements.txt",
        "build.gradle",
        "tsconfig.json",
    ])
});
pub(super) static PROJECT_SIGNALS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "src",
        "source",
        "app",
        "public",
        "assets",
        "scenes",
        "materials",
        "models",
        "media",
        "maps",
        "assets_data",
        "sourceimages",
        "资源",
        "数据",
        "源码",
        "projects",
        "sequences",
        "textures",
        "footage",
        "贴图",
    ])
});
pub(super) static GENERIC: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "Users",
        "Desktop",
        "Downloads",
        "Documents",
        "Music",
        "Videos",
        "Pictures",
        "项目",
        "下载",
        "文档",
        "桌面",
        "新建文件夹",
        "项目合集",
        "工程",
        "工作",
        "资料",
        "Projects",
        "Work",
        "Workspace",
        "OneDrive",
        "GitHub",
        "GitHubProjects",
        "ProgramData",
        "Windows",
        "Temp",
    ])
});
/// `project_type` 用的源码扩展名：`.cs .cpp .fs .vb .ts .h`。
static SOLUTION_SOURCE_EXTS: LazyLock<CiSet> =
    LazyLock::new(|| set(&[".cs", ".cpp", ".fs", ".vb", ".ts", ".h"]));
/// `project_type` 用的开发语言扩展名：`.py .tsx .jsx .ts .cpp .go .rs .vue`。
static DEV_SOURCE_EXTS: LazyLock<CiSet> =
    LazyLock::new(|| set(&[".py", ".tsx", ".jsx", ".ts", ".cpp", ".go", ".rs", ".vue"]));
pub(super) static ADDED_SIGNALS: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "portable.mode",
        "Spacelume.exe",
        "SpaceManager.exe",
        "index.db",
        "space.db",
        "XXMI_Launcher.exe",
        "XXMI Launcher Config.json",
        "d3dx.ini",
        "d3d11.dll",
    ])
});
pub(super) static EVIDENCE_NAMES: LazyLock<CiSet> = LazyLock::new(|| {
    set(&[
        "javac.exe",
        "java.exe",
        "release",
        ".rels",
        "UnityPlayer.dll",
        "boot.config",
        "globalgamemanagers",
        "Figma.exe",
        "Update.exe",
        "Filee.exe",
        "Filee.Core.dll",
        "Filee.runtimeconfig.json",
        "installer.exe",
        "chrome-headless-shell.exe",
        "chrome.exe",
        "electron_wer.dll",
        "pyvenv.cfg",
        "python.exe",
        "pythonw.exe",
        "jetbrainsd.exe",
    ])
});

/// 生成一条归属记录。
pub(super) fn identify(
    f: &FolderFacts,
    category: &str,
    title: &str,
    owner: &str,
    role: &str,
    evidence: &str,
    related: Option<&Installed>,
) -> Ownership {
    Ownership {
        category: category.to_owned(),
        title: title.to_owned(),
        owner: owner.to_owned(),
        origin: f.path.clone(),
        role: role.to_owned(),
        reason: evidence.to_owned(),
        related: related.map(|a| a.id.clone()).unwrap_or_default(),
    }
}

/// 生成应用产品的归属记录（类别为应用）。
pub(super) fn product(f: &FolderFacts, app: &Installed, role: &str, why: &str) -> Ownership {
    identify(f, Kind::APP, &app.name, &app.id, role, why, None)
}

/// 路径任一段是否属于给定名称集合。
pub(super) fn in_path(path: &str, components: &CiSet) -> bool {
    path.split('\\').any(|part| components.contains(part))
}

/// 增量分类用：判断目录/文件名是否影响归属边界。
pub fn affects_boundary(name: &str, directory: bool) -> bool {
    if directory {
        return true;
    }
    let ext = paths::extension(name);
    super::verified_companions::touch_evidence(name)
        || super::product_catalog::ProductCatalog::affects(name)
        || MEDIA_EXTS.contains(ext)
        || SOLUTIONS.contains(ext)
        || EXCHANGE.contains(ext)
        || EDITING.contains(ext)
        || DESIGN.contains(ext)
        || BUILD_SPEC.contains(name)
        || ci_eq(name, ".git")
        || ci_eq(name, "rail_game_identify.json")
        || ci_eq(name, "launcher.exe")
        || ci_eq(name, "project.db")
        || ci_eq(name, "index.html")
        || ci_eq(name, "index.htm")
        || ci_eq(name, "workflow.json")
        || ci_eq(ext, ".js")
        || ci_eq(ext, ".css")
        || ci_eq(ext, ".cache")
        || ci_eq(ext, ".cs")
        || ci_eq(ext, ".py")
        || ci_eq(ext, ".fbx")
        || ci_eq(ext, ".obj")
}

/// 仅凭目录结构判断工程类型；`""` 表示不是工程。用于 `detect` 的工程识别与
/// `external_mod` 的排除（有工程结构的外置 Mod 目录不当作 Mod）。
pub(super) fn project_type(f: &FolderFacts, members: &[IndexedChild]) -> &'static str {
    let name = f.name();
    if GENERIC.contains(name) || f.parent == 0 || DEPENDENCIES.contains(name) {
        return "";
    }
    let folders: CiSet = members
        .iter()
        .filter(|x| x.folder)
        .map(|x| x.name.clone())
        .collect();
    let files: CiSet = members
        .iter()
        .filter(|x| !x.folder)
        .map(|x| x.name.clone())
        .collect();
    let exts: CiSet = members
        .iter()
        .map(|x| paths::extension(&x.name).to_owned())
        .collect();
    let media = folders.overlaps(&MEDIA_BINS)
        || folders.overlaps(&PROJECT_SIGNALS)
        || folders.overlaps(&DELIVERIES)
        || folders.overlaps(&RENDERS)
        || folders.overlaps(&PROXIES);
    if exts.overlaps(&EDITING) && (media || exts.overlaps(&MEDIA_EXTS)) {
        return "剪辑工程";
    }
    if exts.overlaps(&EXCHANGE)
        && (media
            || exts.contains(".fbx")
            || exts.contains(".obj")
            || members
                .iter()
                .filter(|x| !x.folder && EXCHANGE.contains(paths::extension(&x.name)))
                .count()
                >= 2)
    {
        return "建模工程";
    }
    if exts.overlaps(&DESIGN) && (media || folders.contains("links")) {
        return "设计工程";
    }
    if (folders.contains("workflows") || files.contains("workflow.json"))
        && (folders.contains("models") || folders.contains("custom_nodes"))
        && (files.overlaps(&BUILD_SPEC) || folders.contains(".venv"))
    {
        return "AI 工作流";
    }
    if folders.contains(".git") || (files.contains(".git") && files.overlaps(&BUILD_SPEC)) {
        return "开发工程";
    }
    if exts.overlaps(&SOLUTIONS)
        && (folders.overlaps(&PROJECT_SIGNALS)
            || exts.overlaps(&SOLUTION_SOURCE_EXTS)
            || (exts.contains(".sln") && !folders.is_empty()))
    {
        return "开发工程";
    }
    if files.overlaps(&BUILD_SPEC)
        && (folders.contains("src")
            || folders.contains("app")
            || folders.contains("source")
            || exts.overlaps(&DEV_SOURCE_EXTS))
    {
        return "开发工程";
    }
    if (files.contains("index.html") || files.contains("index.htm"))
        && (exts.contains(".js") || folders.contains("js"))
        && (exts.contains(".css") || folders.contains("css"))
    {
        return "网页工程";
    }
    if crate::model::ci::ends_with_ci(name, ".dra")
        && (folders.contains("MediaFiles") || exts.contains(".drp"))
    {
        return "剪辑归档";
    }
    ""
}

/// 解析 `rail_game_identify.json` 文本 → `Some("rail:<id>")`。
///
/// 按 JSON 语法解析（容器嵌套最多 8 层）；根必须是对象；取 `game_id` 属性：
/// 数字时按其 JSON 原始文本、字符串时按其值，用十进制非负整数（不允许符号/空白/千分位/
/// 小数点/指数）解析；`id > 0` → `"rail:" + id`。解析失败/类型不符/为 0 → `None`。
pub fn parse_rail_game_identify(text: &str) -> Option<String> {
    let mut parser = JsonParser { text, pos: 0 };
    let root = parser.parse_document()?;
    let JsonNode::Object(fields) = root else {
        return None;
    };
    // 同名属性重复时取最后一个。
    let mut found: Option<&JsonNode> = None;
    for (key, value) in &fields {
        if key == "game_id" {
            found = Some(value);
        }
    }
    let id = match found? {
        JsonNode::Number(raw) => parse_ulong_none(raw)?,
        JsonNode::String(value) => parse_ulong_none(value)?,
        _ => return None,
    };
    if id == 0 {
        return None;
    }
    Some(format!("rail:{id}"))
}

/// 解析非负十进制整数：只允许 ASCII 十进制数字（不允许符号/空白/千分位/小数点/指数）；溢出失败。
fn parse_ulong_none(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u64>().ok()
}

/// 读取 WeGame 游戏标识 `rail_game_identify.json`。
///
/// 路径必须以 `\rail_files\rail_game_identify.json` 结尾；用安全 `std::fs` 校验路径安全、
/// 非目录、大小 2..=65536、未加密、非重解析点/占位，按严格 UTF-8 读取（去掉开头 U+FEFF）。
/// 检查通过后走 [`parse_rail_game_identify`]。
pub fn read_rail_marker(path: &str) -> Option<String> {
    if !crate::model::ci::ends_with_ci(path, "\\rail_files\\rail_game_identify.json") {
        return None;
    }
    RealFs.safe_parents(path).ok()?;
    let ext = format!("\\\\?\\{path}");
    let meta = std::fs::symlink_metadata(&ext).ok()?;
    if meta.is_dir() || meta.len() < 2 || meta.len() > 65536 {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x4000 != 0 {
            return None; // FILE_ATTRIBUTE_ENCRYPTED
        }
        // 暂不检查硬链接计数：std 的 MetadataExt::number_of_links 在本工具链仍是 unstable。
    }
    if super::fs::metadata_indirect(&meta) {
        return None;
    }
    let file = std::fs::File::open(&ext).ok()?;
    let mut bytes = Vec::new();
    use std::io::Read;
    file.take(65536 + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() != usize::try_from(meta.len()).ok()? {
        return None;
    }
    let text = std::str::from_utf8(&bytes).ok()?;
    let text = text.trim_start_matches('\u{feff}');
    if text.chars().count() > 65536 {
        return None;
    }
    parse_rail_game_identify(text)
}

// ---------------------------------------------------------------------------
// 最小严格 JSON 解析（容器嵌套最多 8 层）
// ---------------------------------------------------------------------------

enum JsonNode {
    Null,
    Bool,
    Number(String),
    String(String),
    /// 数组元素已完整校验，不需要保留（本解析只消费根对象的 `game_id`）。
    Array,
    Object(Vec<(String, JsonNode)>),
}

struct JsonParser<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn rest(&self) -> &'a [u8] {
        &self.text.as_bytes()[self.pos..]
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_document(&mut self) -> Option<JsonNode> {
        self.skip_ws();
        let value = self.parse_value(0)?;
        self.skip_ws();
        (self.pos == self.text.len()).then_some(value)
    }

    fn parse_value(&mut self, depth: usize) -> Option<JsonNode> {
        self.skip_ws();
        match self.peek()? {
            b'{' => self.parse_object(depth),
            b'[' => self.parse_array(depth),
            b'"' => Some(JsonNode::String(self.parse_string()?)),
            b't' => {
                self.expect_literal("true")?;
                Some(JsonNode::Bool)
            }
            b'f' => {
                self.expect_literal("false")?;
                Some(JsonNode::Bool)
            }
            b'n' => {
                self.expect_literal("null")?;
                Some(JsonNode::Null)
            }
            b'-' | b'0'..=b'9' => Some(JsonNode::Number(self.parse_number()?)),
            _ => None,
        }
    }

    fn expect_literal(&mut self, literal: &str) -> Option<()> {
        if self.rest().starts_with(literal.as_bytes()) {
            self.pos += literal.len();
            Some(())
        } else {
            None
        }
    }

    fn parse_object(&mut self, depth: usize) -> Option<JsonNode> {
        // 容器嵌套超过 8 层视为无效。
        if depth >= 8 {
            return None;
        }
        self.pos += 1; // {
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Some(JsonNode::Object(fields));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return None;
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return None;
            }
            self.pos += 1;
            let value = self.parse_value(depth + 1)?;
            fields.push((key, value));
            self.skip_ws();
            match self.peek()? {
                b',' => {
                    self.pos += 1;
                }
                b'}' => {
                    self.pos += 1;
                    return Some(JsonNode::Object(fields));
                }
                _ => return None,
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Option<JsonNode> {
        if depth >= 8 {
            return None;
        }
        self.pos += 1; // [
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Some(JsonNode::Array);
        }
        loop {
            let _ = self.parse_value(depth + 1)?;
            self.skip_ws();
            match self.peek()? {
                b',' => {
                    self.pos += 1;
                }
                b']' => {
                    self.pos += 1;
                    return Some(JsonNode::Array);
                }
                _ => return None,
            }
        }
    }

    fn parse_number(&mut self) -> Option<String> {
        let start = self.pos;
        let bytes = self.text.as_bytes();
        if bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        // int: 0 或 [1-9][0-9]*
        match bytes.get(self.pos) {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return None,
        }
        if bytes.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            let digits_start = self.pos;
            while matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == digits_start {
                return None;
            }
        }
        if matches!(bytes.get(self.pos), Some(b'e') | Some(b'E')) {
            self.pos += 1;
            if matches!(bytes.get(self.pos), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            let digits_start = self.pos;
            while matches!(bytes.get(self.pos), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == digits_start {
                return None;
            }
        }
        Some(self.text[start..self.pos].to_owned())
    }

    fn parse_string(&mut self) -> Option<String> {
        let bytes = self.text.as_bytes();
        if bytes.get(self.pos) != Some(&b'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let b = *bytes.get(self.pos)?;
            match b {
                b'"' => {
                    self.pos += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = *bytes.get(self.pos)?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.read_hex4()?;
                            let code = if (0xD800..=0xDBFF).contains(&hi) {
                                // 高代理必须紧跟 \u 低代理
                                if bytes.get(self.pos) != Some(&b'\\')
                                    || bytes.get(self.pos + 1) != Some(&b'u')
                                {
                                    return None;
                                }
                                self.pos += 2;
                                let lo = self.read_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&lo) {
                                    return None;
                                }
                                0x10000
                                    + ((u32::from(hi) - 0xD800) << 10)
                                    + (u32::from(lo) - 0xDC00)
                            } else if (0xDC00..=0xDFFF).contains(&hi) {
                                return None;
                            } else {
                                u32::from(hi)
                            };
                            out.push(char::from_u32(code)?);
                        }
                        _ => return None,
                    }
                }
                0x00..=0x1f => return None,
                _ => {
                    // 正常字符（可能是多字节 UTF-8）：按 char 解码
                    let ch = self.text[self.pos..].chars().next()?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
    }

    fn read_hex4(&mut self) -> Option<u16> {
        let bytes = self.text.as_bytes();
        let slice = bytes.get(self.pos..self.pos + 4)?;
        let mut value: u16 = 0;
        for b in slice {
            let digit = match b {
                b'0'..=b'9' => u16::from(*b - b'0'),
                b'a'..=b'f' => u16::from(*b - b'a') + 10,
                b'A'..=b'F' => u16::from(*b - b'A') + 10,
                _ => return None,
            };
            value = value * 16 + digit;
        }
        self.pos += 4;
        Some(value)
    }
}

#[cfg(test)]
mod tests;
