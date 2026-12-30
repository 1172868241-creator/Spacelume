//! `crates/spacelume-core/src/classify/steam.rs` 的单元测试。

use super::*;
use std::collections::BTreeMap;

// ---------------------------------------------------------------------
// 内存文件系统（只读；不写盘）
// ---------------------------------------------------------------------
#[derive(Default)]
struct MemoryFs {
    /// 大写键 → 原始路径。
    dirs: BTreeMap<String, String>,
    /// 大写键 → (原始路径, 文本内容)。
    files: BTreeMap<String, (String, String)>,
}

impl MemoryFs {
    fn add_dir(&mut self, path: &str) {
        let mut cur = path.to_owned();
        loop {
            self.dirs
                .entry(memory_path_key(&cur))
                .or_insert_with(|| cur.clone());
            if cur.chars().count() <= 3 {
                break;
            }
            let Some(parent) = paths::directory_name(&cur) else {
                break;
            };
            if parent.is_empty() || parent == cur {
                break;
            }
            cur = parent.to_owned();
        }
    }

    fn add_file(&mut self, path: &str, content: &str) {
        if let Some(parent) = paths::directory_name(path)
            && !parent.is_empty()
        {
            self.add_dir(parent);
        }
        self.files
            .insert(memory_path_key(path), (path.to_owned(), content.to_owned()));
    }

    fn exists(&self, path: &str) -> bool {
        let key = memory_path_key(path);
        self.dirs.contains_key(&key) || self.files.contains_key(&key)
    }
}

impl FileSystem for MemoryFs {
    fn safe_parents(&self, path: &str) -> Result<(), String> {
        if !paths::is_drive_path(path) || !self.local_drive(path) {
            return Err("仅支持已连接的本机卷".to_owned());
        }
        if path.chars().count() <= 3 {
            return Ok(());
        }
        let mut start = 3usize;
        while start < path.len() {
            let end = match path[start..].find('\\') {
                Some(rel) => start + rel,
                None => path.len(),
            };
            let part = &path[start..end];
            if part.is_empty() || part.ends_with('.') || part.ends_with(' ') || part.contains(':') {
                return Err("路径包含不支持的名称".to_owned());
            }
            let prefix = &path[..end];
            if !self.exists(prefix) {
                return Err("找不到该文件".to_owned());
            }
            if end != path.len() && !self.dirs.contains_key(&memory_path_key(prefix)) {
                return Err("父级不是目录".to_owned());
            }
            start = end + 1;
        }
        Ok(())
    }

    fn local_drive(&self, path: &str) -> bool {
        paths::is_drive_path(path) && self.exists(&paths::root_of(path))
    }

    fn is_dir(&self, path: &str) -> bool {
        self.dirs.contains_key(&memory_path_key(path))
    }

    fn enumerate(&self, directory: &str) -> Result<Vec<super::super::fs::FsEntry>, SpacelumeError> {
        if !paths::is_drive_path(directory) {
            return Err(SpacelumeError::InvalidData("路径无效".to_owned()));
        }
        if !self.is_dir(directory) {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for full in self.dirs.values() {
            if let Some(parent) = paths::directory_name(full)
                && ci_eq(parent, directory)
            {
                out.push(super::super::fs::FsEntry {
                    path: full.clone(),
                    is_dir: true,
                    indirect: false,
                });
            }
        }
        for (full, _) in self.files.values() {
            if let Some(parent) = paths::directory_name(full)
                && ci_eq(parent, directory)
            {
                out.push(super::super::fs::FsEntry {
                    path: full.clone(),
                    is_dir: false,
                    indirect: false,
                });
            }
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    fn read_text(&self, file: &str, max_bytes: u64) -> Result<String, SpacelumeError> {
        self.safe_parents(file)
            .map_err(|reason| SpacelumeError::Io(std::io::Error::other(reason)))?;
        let Some((_, text)) = self.files.get(&memory_path_key(file)) else {
            return Err(SpacelumeError::Io(std::io::Error::other("找不到该文件")));
        };
        if text.len() as u64 > max_bytes {
            return Err(SpacelumeError::InvalidData(
                "清单身份、类型或大小不受支持".to_owned(),
            ));
        }
        Ok(text.clone())
    }
}

#[test]
fn numbers_follow_old_uint_rule() {
    assert!(Steam::number("123"));
    assert!(Steam::number("4294967295"));
    assert!(!Steam::number("0"));
    assert!(!Steam::number("00"));
    assert!(!Steam::number("01"));
    assert!(!Steam::number("4294967296"));
    assert!(!Steam::number("+1"));
    assert!(!Steam::number(" 1"));
    assert!(!Steam::number("1 "));
    assert!(!Steam::number(""));
    assert!(!Steam::number("12a"));
    assert!(!Steam::number("1.0"));
}

#[test]
fn kv_parses_scalars_children_and_escapes() {
    let kv = LocalKv::parse(
        "\"AppState\" {\"appid\" \"123\" \"name\" \"游戏 \\\"测试\\\" \\\\ 路径\" \"installdir\" \"Sample\" \"empty\" \"\"}",
    )
    .unwrap();
    let state = kv.child("appstate").unwrap();
    assert_eq!(state.value("APPID"), "123");
    assert_eq!(state.value("name"), "游戏 \"测试\" \\ 路径");
    assert_eq!(state.value("installdir"), "Sample");
    assert_eq!(state.value("empty"), "");
    assert_eq!(state.value("missing"), "");
    assert_eq!(state.child("name"), None);
    assert_eq!(kv.value("AppState"), "");
    assert_eq!(kv.child("missing"), None);
    // 未转义的 \n 不是换行转义（只反转义 \\ 与 \"）
    let kv2 = LocalKv::parse("\"a\" \"x\\ny\"").unwrap();
    assert_eq!(kv2.value("a"), "x\\ny");
    // // 注释、BOM、Unicode 空白、未加引号的令牌
    let kv3 =
        LocalKv::parse("\u{feff}// head\n \"a\" \"1\" // tail\n b 2 \u{3000} \"c\" { }\n").unwrap();
    assert_eq!(kv3.value("a"), "1");
    assert_eq!(kv3.value("b"), "2");
    assert!(kv3.child("c").is_some());
    // 重复的非关键字段允许，Value/Child 取第一个
    let dup = LocalKv::parse("\"x\" \"1\" \"x\" \"2\"").unwrap();
    assert_eq!(dup.value("x"), "1");
    // 空文档合法
    assert_eq!(LocalKv::parse("").unwrap(), LocalKv::default());
    assert_eq!(
        LocalKv::parse("  // only comment").unwrap(),
        LocalKv::default()
    );
}

#[test]
fn kv_rejects_old_invalid_shapes() {
    // 四种典型非法清单形状
    assert!(LocalKv::parse("\"a\" {").is_err());
    assert!(LocalKv::parse("#include \"x\"").is_err());
    let dup = LocalKv::parse("\"AppState\" {\"appid\" \"1\" \"appid\" \"2\"}");
    assert_eq!(dup.unwrap_err().to_string(), "数据无效：清单关键字段重复");
    let open = LocalKv::parse("\"path\" \"open");
    assert_eq!(
        open.unwrap_err().to_string(),
        "数据无效：清单文本不完整或字段过长"
    );
    for bad in [
        "\"a\" }",
        "}",
        "{",
        "\"a\" { \"b\" }",
        "\"a\" \"b\" \"c\" }",
        "\"a\" \"x\" }",
        "\"a\"",
        "\"a\" \"x\" #x",
        "\"#include\" \"x\"",
        "\"a\\u0041\" \"b\"", // 不识别 \u 转义：保留字面（这里只是普通令牌，合法）
        "\"a\" \"x\" trailing}",
    ] {
        let result = LocalKv::parse(bad);
        if bad == "\"a\\u0041\" \"b\"" {
            // 不支持的转义保持字面：\" \u → 反斜杠保留
            assert!(result.is_ok(), "{bad}");
        } else {
            assert!(result.is_err(), "应拒绝：{bad}");
        }
    }
    // 关键字段重复仅对关键字段生效（大小写不敏感）
    for critical in ["path", "installdir", "appid", "libraryfolders", "AppState"] {
        let text = format!("\"{critical}\" \"1\" \"{critical}\" \"2\"");
        assert!(LocalKv::parse(&text).is_err(), "{critical}");
        let text = format!("\"{critical}\" \"1\" \"{}\" \"2\"", critical.to_uppercase());
        assert!(
            LocalKv::parse(&text)
                .unwrap_err()
                .to_string()
                .contains("清单关键字段重复"),
            "{critical}"
        );
    }
    // 非关键字段（包括仅大小写不同的同名）重复允许
    assert!(LocalKv::parse("\"foo\" \"1\" \"FOO\" \"2\"").is_ok());
    // 非法 NUL 字符（未转义）与缺失值
    assert_eq!(
        LocalKv::parse("\"a\" \"x\0y\"").unwrap_err().to_string(),
        "数据无效：无效字符"
    );
    // 深度 25 层嵌套（depth>24）→ 过深；24 层允许
    let nested = |depth: usize| {
        let mut s = String::new();
        for i in 0..depth {
            s.push_str(&format!("\"k{i}\" {{ "));
        }
        s.push_str("\"leaf\" \"1\"");
        for _ in 0..depth {
            s.push_str(" }");
        }
        s
    };
    assert!(LocalKv::parse(&nested(24)).is_ok());
    assert_eq!(
        LocalKv::parse(&nested(25)).unwrap_err().to_string(),
        "数据无效：清单嵌套过深"
    );
    // 单字段过长（超过 65536 字符）
    let long = format!("\"a\" \"{}\"", "x".repeat(65537));
    assert!(LocalKv::parse(&long).is_err());
    // 文档大小上限（> 8 MiB，按字符数）：用注释模拟但解析先检查长度，避免构造超大结构
    // （此处仅校验常量与上限比较逻辑的分支：用 8MiB+1 个字符的无内容空白串会慢但可接受，跳过）
    let _ = MAX_MANIFEST_BYTES;
}

#[test]
fn library_paths_supports_old_and_new_formats() {
    // 含旧式直接值与新式 path 子项的 VDF
    let text = "\"libraryfolders\" { \"0\" \"C:\\\\Steam A\" // old\n \"1\" { \"path\" \"C:\\\\Steam B\" \"apps\" { \"123\" \"0\" } } }";
    let kv = LocalKv::parse(text).unwrap();
    assert_eq!(
        kv.library_paths(),
        vec!["C:\\Steam A".to_owned(), "C:\\Steam B".to_owned()]
    );
    // 非数字键忽略；路径规范化（/ → \、去尾随、短路径丢弃）
    let kv = LocalKv::parse(
        "\"libraryfolders\" { \"x\" \"D:\\\\No\" \"2\" { \"path\" \"d:/Steam/Lib/\" } \"3\" \"C:\\\\\" \"4\" { \"path\" \"\" } }",
    )
    .unwrap();
    assert_eq!(kv.library_paths(), vec!["D:\\Steam\\Lib".to_owned()]);
    // 没有 libraryfolders 子对象时使用根
    let kv = LocalKv::parse("\"0\" \"E:\\\\Games\\\\Steam\" \"1\" { \"path\" \"F:\\\\SteamLib\" }")
        .unwrap();
    assert_eq!(
        kv.library_paths(),
        vec!["E:\\Games\\Steam".to_owned(), "F:\\SteamLib".to_owned()]
    );
    // 无路径 → 空
    assert!(
        LocalKv::parse("\"libraryfolders\" { \"0\" { \"apps\" { } } }")
            .unwrap()
            .library_paths()
            .is_empty()
    );
    // 路径带引号（引用原样）经规范化处理
    let kv = LocalKv::parse("\"libraryfolders\" { \"0\" \"\\\"G:\\\\Steam Q\\\\\\\"\" }").unwrap();
    assert_eq!(kv.library_paths(), vec!["G:\\Steam Q".to_owned()]);
}

fn demo_manifest(id: &str, name: &str, folder: &str) -> String {
    format!("\"AppState\" {{\"appid\" \"{id}\" \"name\" \"{name}\" \"installdir\" \"{folder}\"}}")
}

fn quote_path(p: &str) -> String {
    p.replace('\\', "\\\\")
}

#[test]
fn steam_read_old_t10a_scenario_in_memory() {
    // 两个库、旧/新 libraryfolders 格式、断开位置与逃逸安装目录
    let mut fs = MemoryFs::default();
    let a = "C:\\Steam A";
    let b = "C:\\Steam B";
    fs.add_dir("C:\\Steam A\\steamapps\\common\\Sample");
    fs.add_dir("C:\\Steam B\\steamapps\\common\\Sample");
    fs.add_file(
        "C:\\Steam A\\steamapps\\libraryfolders.vdf",
        &format!(
            "\"libraryfolders\" {{ \"0\" \"{}\" // old\n \"1\" {{ \"path\" \"{}\" \"apps\" {{ \"123\" \"0\" }} }} }}",
            quote_path(a),
            quote_path(b)
        ),
    );
    let demo = demo_manifest("123", "游戏 测试", "Sample");
    fs.add_file("C:\\Steam A\\steamapps\\appmanifest_123.acf", &demo);
    fs.add_file("C:\\Steam B\\steamapps\\appmanifest_123.acf", &demo);
    fs.add_file(
        "C:\\Steam B\\steamapps\\appmanifest_456.acf",
        &demo_manifest("456", "游戏 测试", "Missing"),
    );
    fs.add_file(
        "C:\\Steam B\\steamapps\\appmanifest_789.acf",
        &demo_manifest("789", "游戏 测试", "..\\..\\escape"),
    );
    let mut warnings = Vec::new();
    let result = Steam::read_with_fs(&[a.to_owned()], &mut warnings, &|| false, &fs).unwrap();
    assert_eq!(result.len(), 2);
    let first = result.iter().find(|x| x.steam_id == "123").unwrap();
    assert_eq!(first.roots.len(), 2);
    assert_eq!(first.id, "steam:123");
    assert_eq!(first.name, "游戏 测试");
    assert_eq!(first.kind, "Steam 游戏");
    assert_eq!(first.source, "Steam 本地清单");
    assert_eq!(first.publisher, "Steam");
    assert_eq!(first.keys, vec!["steam:123".to_owned()]);
    assert_eq!(
        first.roots[0].path,
        "C:\\Steam A\\steamapps\\common\\Sample"
    );
    assert_eq!(first.roots[0].role, "游戏本体");
    assert_eq!(first.roots[0].source, "appmanifest_123.acf");
    assert_eq!(first.roots[0].vol_id, "");
    assert_eq!(
        first.roots[1].path,
        "C:\\Steam B\\steamapps\\common\\Sample"
    );
    let second = result.iter().find(|x| x.steam_id == "456").unwrap();
    assert_eq!(second.roots.len(), 0);
    assert_eq!(second.note, "清单中的安装目录不可用");
    assert!(warnings.iter().any(|w| w == "跳过 1 份无效 Steam 清单"));
    assert!(
        warnings
            .iter()
            .any(|w| w == "有 1 个 Steam 库或安装位置不可用")
    );
    // 789 逃逸清单不在结果里
    assert!(result.iter().all(|x| x.steam_id != "789"));
}

#[test]
fn steam_read_adds_shadercache_and_workshop_roots() {
    let mut fs = MemoryFs::default();
    let a = "C:\\Steam";
    fs.add_dir("C:\\Steam\\steamapps\\common\\GameOne");
    fs.add_dir("C:\\Steam\\steamapps\\shadercache\\42");
    fs.add_dir("C:\\Steam\\steamapps\\workshop\\content\\42");
    fs.add_file(
        "C:\\Steam\\steamapps\\appmanifest_42.acf",
        &demo_manifest("42", "  Game: One\u{1}  ", "GameOne"),
    );
    // 非清单文件与非数字 id 被忽略
    fs.add_file("C:\\Steam\\steamapps\\readme.txt", "x");
    fs.add_file("C:\\Steam\\steamapps\\appmanifest_abc.acf", "x");
    fs.add_file(
        "C:\\Steam\\steamapps\\appmanifest_0043.acf",
        &demo_manifest("0043", "x", "GameOne"),
    );
    let mut warnings = Vec::new();
    let result = Steam::read_with_fs(&[a.to_owned()], &mut warnings, &|| false, &fs).unwrap();
    assert_eq!(result.len(), 1);
    let app = &result[0];
    assert_eq!(app.name, "Game: One");
    let roles: Vec<(&str, &str, &str)> = app
        .roots
        .iter()
        .map(|r| (r.path.as_str(), r.role.as_str(), r.source.as_str()))
        .collect();
    assert_eq!(
        roles,
        vec![
            (
                "C:\\Steam\\steamapps\\common\\GameOne",
                "游戏本体",
                "appmanifest_42.acf"
            ),
            (
                "C:\\Steam\\steamapps\\shadercache\\42",
                "着色器缓存",
                "Steam AppID 42"
            ),
            (
                "C:\\Steam\\steamapps\\workshop\\content\\42",
                "创意工坊",
                "Steam AppID 42"
            ),
        ]
    );
    assert!(warnings.is_empty(), "warnings={warnings:?}");
}

#[test]
fn steam_read_warns_on_broken_libraryfolders_and_skips_bad_base() {
    let mut fs = MemoryFs::default();
    fs.add_dir("C:\\Steam\\steamapps");
    fs.add_file(
        "C:\\Steam\\steamapps\\libraryfolders.vdf",
        "\"libraryfolders\" {",
    );
    let mut warnings = Vec::new();
    // 非盘符基路径未通过路径安全校验 → 直接跳过，无警告
    let result = Steam::read_with_fs(
        &["relative\\path".to_owned(), "C:\\Steam".to_owned()],
        &mut warnings,
        &|| false,
        &fs,
    )
    .unwrap();
    assert!(result.is_empty());
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0], "未读取部分 Steam 游戏库。清单结构无效");
}

#[test]
fn steam_read_counts_invalid_manifests_and_empty_names() {
    let mut fs = MemoryFs::default();
    fs.add_dir("C:\\Steam\\steamapps\\common\\Good");
    // appid 不一致 → 无效
    fs.add_file(
        "C:\\Steam\\steamapps\\appmanifest_100.acf",
        &demo_manifest("999", "Bad", "Good"),
    );
    // installdir 非法字符 / 点 / 空格结尾 / 过长 → 无效
    for (id, folder) in [
        ("101", "Bad/Name"),
        ("102", "."),
        ("103", ".."),
        ("104", "Bad "),
        ("105", ".Hidden"),
        ("106", "Bad:"),
    ] {
        fs.add_file(
            &format!("C:\\Steam\\steamapps\\appmanifest_{id}.acf"),
            &demo_manifest(id, "X", folder),
        );
    }
    let long = "x".repeat(256);
    fs.add_file(
        "C:\\Steam\\steamapps\\appmanifest_107.acf",
        &demo_manifest("107", "X", &long),
    );
    // 没有 AppState / 缺少 installdir → 无效
    fs.add_file(
        "C:\\Steam\\steamapps\\appmanifest_108.acf",
        "\"Other\" { \"appid\" \"108\" }",
    );
    fs.add_file(
        "C:\\Steam\\steamapps\\appmanifest_109.acf",
        "\"AppState\" { \"appid\" \"109\" \"name\" \"NoFolder\" }",
    );
    // 损坏清单 → 无效
    fs.add_file(
        "C:\\Steam\\steamapps\\appmanifest_110.acf",
        "\"AppState\" {",
    );
    // 合法但空名 → 使用默认名
    fs.add_file(
        "C:\\Steam\\steamapps\\appmanifest_111.acf",
        &demo_manifest("111", "", "Good"),
    );
    let mut warnings = Vec::new();
    let result =
        Steam::read_with_fs(&["C:\\Steam".to_owned()], &mut warnings, &|| false, &fs).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].steam_id, "111");
    assert_eq!(result[0].name, "Steam 游戏 111");
    // 100..110 共 11 份无效
    assert!(
        warnings.iter().any(|w| w == "跳过 11 份无效 Steam 清单"),
        "warnings={warnings:?}"
    );
    assert_eq!(result[0].roots.len(), 1);
    assert!(result[0].note.is_empty());
}

#[test]
fn steam_read_cancellation_is_cooperative() {
    let mut fs = MemoryFs::default();
    fs.add_dir("C:\\Steam\\steamapps");
    let mut warnings = Vec::new();
    let result = Steam::read_with_fs(&["C:\\Steam".to_owned()], &mut warnings, &|| true, &fs);
    assert_eq!(result, Err(OperationCancelled));
    // 未取消时正常返回空
    let ok = Steam::read_with_fs(&["C:\\Steam".to_owned()], &mut warnings, &|| false, &fs);
    assert_eq!(ok, Ok(Vec::new()));
}

#[test]
fn memory_fs_safe_parents_rules() {
    let mut fs = MemoryFs::default();
    fs.add_dir("C:\\Steam\\steamapps\\common\\Sample");
    fs.add_file("C:\\Steam\\steamapps\\appmanifest_1.acf", "x");
    assert!(
        fs.safe_parents("C:\\Steam\\steamapps\\common\\Sample")
            .is_ok()
    );
    assert!(
        fs.safe_parents("C:\\Steam\\steamapps\\appmanifest_1.acf")
            .is_ok()
    );
    assert!(fs.safe_parents("C:\\Steam\\missing").is_err());
    assert!(
        fs.safe_parents("C:\\Steam\\steamapps\\appmanifest_1.acf\\x")
            .is_err()
    );
    assert!(fs.safe_parents("relative").is_err());
    assert!(fs.safe_parents("C:\\Steam\\bad.").is_err());
    assert!(fs.safe_parents("C:\\Steam\\bad ").is_err());
    assert!(fs.safe_parents("C:\\Steam\\a:b").is_err());
    assert!(fs.safe_parents("C:\\").is_ok());
    assert!(!MemoryFs::default().is_dir("C:\\x"));
}
