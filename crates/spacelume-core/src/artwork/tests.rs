//! `crates/spacelume-core/src/artwork.rs` 的单元测试。
//!
//! 全部使用合成字符串、内存构造的快照与系统临时目录下的合成文件；不访问真实磁盘位置、
//! 真实用户目录、注册表或数据库，也不对真实可执行文件调用 Win32 图标提取。

use std::cell::Cell;
use std::fs;
use std::io::Cursor;
use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use image::{
    GenericImageView as _, ImageEncoder as _, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage,
};

use super::*;
use crate::model::models::{Installed, RootInfo, Snapshot};
use crate::test_support::TempDir;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// 生成一张合成的纯色 PNG。
fn png_bytes(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let image = RgbaImage::from_pixel(width, height, Rgba(color));
    let mut cursor = Cursor::new(Vec::new());
    image
        .write_to(&mut cursor, ImageFormat::Png)
        .expect("编码合成 PNG");
    cursor.into_inner()
}

/// 生成一张合成的纯色 JPEG（100×50）。
fn jpg_bytes(width: u32, height: u32) -> Vec<u8> {
    let image = RgbImage::from_pixel(width, height, Rgb([20, 60, 180]));
    let mut cursor = Cursor::new(Vec::new());
    image
        .write_to(&mut cursor, ImageFormat::Jpeg)
        .expect("编码合成 JPEG");
    cursor.into_inner()
}

/// 写入合成文件（自动创建父目录）。
fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("创建合成测试子目录");
    }
    fs::write(path, bytes).expect("写入合成测试文件");
}

/// 构造一个最小应用条目。
fn app_entry(id: &str, name: &str) -> Installed {
    Installed {
        id: id.to_owned(),
        name: name.to_owned(),
        ..Installed::default()
    }
}

/// 构造一个安装根。
fn root_info(path: &str, role: &str) -> RootInfo {
    RootInfo {
        path: path.to_owned(),
        role: role.to_owned(),
        ..RootInfo::default()
    }
}

/// 校验并解码 PNG data URL，返回 PNG 字节。
fn decode_icon_url(url: &str) -> Vec<u8> {
    let encoded = url
        .strip_prefix("data:image/png;base64,")
        .expect("图标必须是 PNG data URL");
    let bytes = STANDARD
        .decode(encoded)
        .expect("data URL 必须可 base64 解码");
    assert!(
        bytes.starts_with(&PNG_SIGNATURE),
        "解码结果必须具备 PNG 签名"
    );
    bytes
}

/// 取 PNG 字节的尺寸。
fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    let image = image::load_from_memory(bytes).expect("应当是有效可解码图片");
    image.dimensions()
}

/// 单个 `<Application>` 片段（带命名空间前缀的 VisualElements）。
fn app_xml(id: &str, display: &str, sq44: &str, sq150: &str) -> String {
    format!(
        r#"<Application Id="{id}"><uap:VisualElements DisplayName="{display}" Square44x44Logo="{sq44}" Square150x150Logo="{sq150}" /></Application>"#
    )
}

/// 合成一份最小合法的 `AppxManifest.xml`（Identity Name 固定为 `Contoso.Notes`）。
fn package_manifest(version: &str, package_logo: &str, apps_xml: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10">
  <Identity Name="Contoso.Notes" Publisher="CN=Contoso" Version="{version}" ProcessorArchitecture="x64" />
  <Properties><DisplayName>Contoso Notes</DisplayName><Logo>{package_logo}</Logo></Properties>
  <Applications>{apps_xml}</Applications>
</Package>"#
    )
}

/// 在临时目录下写入一个名为 `WindowsApps\<package_dir>` 的合成包目录：清单 + 给定相对路径的资源。
fn write_package(
    dir: &TempDir,
    package_dir: &str,
    manifest: &str,
    files: &[(&str, Vec<u8>)],
) -> String {
    let root = dir.child(&format!("WindowsApps\\{package_dir}"));
    let root_path = Path::new(&root);
    write_file(&root_path.join("AppxManifest.xml"), manifest.as_bytes());
    for (rel, bytes) in files {
        write_file(&root_path.join(rel), bytes);
    }
    root
}

/// 为合成包根构造一个 MSIX 应用条目。
fn msix_app(id: &str, name: &str, family: &str, root: &str) -> Installed {
    let mut app = app_entry(id, name);
    app.package_family = family.to_owned();
    app.roots.push(RootInfo {
        path: root.to_owned(),
        role: "应用本体".to_owned(),
        source: "系统包安装目录".to_owned(),
        ..RootInfo::default()
    });
    app
}

#[test]
fn title_normalization_and_exe_scoring_rules() {
    // 归一化：括号架构装饰、末尾版本号、非字母数字、大小写。
    assert_eq!(normalize_title("My Game (x64) v1.2.3"), "mygame");
    assert_eq!(normalize_title("My Game [32-bit] 2.0.1.0"), "mygame");
    assert_eq!(normalize_title("7-Zip 24.09 (x64)"), "7zip");
    assert_eq!(normalize_title("   "), "");
    assert_eq!(
        normalize_title("MyGame-Win64-Shipping"),
        "mygamewin64shipping"
    );

    // 文件名归一化后与标题完全相同 → 最高档（100）。
    assert_eq!(score_exe("My Game", "MyGame.exe", "", "", false), 100);

    // 明显的安装器/助手/更新器/运行库等一律 0 分。
    for ignored in [
        "Setup.exe",
        "MyGameUpdater.exe",
        "unins000.exe",
        "GameHelper.exe",
        "Updater.exe",
        "vcredist_x64.exe",
        "WebView2.exe",
        "CrashReporter.exe",
    ] {
        assert_eq!(
            score_exe("My Game", ignored, "My Game", "My Game", true),
            0,
            "{ignored} 应被忽略"
        );
    }

    // ProductName / FileDescription 与标题匹配可得正分，但低于文件名完全匹配。
    let by_product = score_exe("My Game", "client.exe", "My Game", "", false);
    let by_description = score_exe("My Game", "client.exe", "", "My Game", false);
    assert!(by_product > 0 && by_product < 100);
    assert!(by_description > 0 && by_description < by_product);
    assert_eq!(
        score_exe("My Game", "other.exe", "Other", "Other", false),
        0
    );

    // 游戏：*-Win64-Shipping.exe 加分；非游戏不靠 shipping 得分。
    let shipping = score_exe("Other Title", "MyGame-Win64-Shipping.exe", "", "", true);
    assert!(shipping > 0);
    assert_eq!(
        score_exe("Other Title", "MyGame-Win64-Shipping.exe", "", "", false),
        0
    );
    let shipping_matched = score_exe(
        "My Game",
        "MyGame-Win64-Shipping.exe",
        "My Game",
        "My Game",
        true,
    );
    assert!(shipping_matched > shipping);

    // 游戏的 launcher/starter 在标题不是启动器时跳过；标题本身是启动器时正常打分。
    assert_eq!(score_exe("My Game", "launcher.exe", "", "", true), 0);
    assert_eq!(score_exe("My Game", "GameStarter.exe", "", "", true), 0);
    assert!(score_exe("My Game Launcher", "launcher.exe", "", "", true) > 0);
    // 启动器仅凭版本资源/文件名确实匹配标题时保留并降分（如 Wallpaper Engine 的 launcher.exe）。
    let launcher_by_product = score_exe(
        "Wallpaper Engine",
        "launcher.exe",
        "Wallpaper Engine",
        "Wallpaper Engine Launcher",
        true,
    );
    assert!(launcher_by_product > 0);
    assert!(
        launcher_by_product < 60,
        "启动器应比普通 ProductName 匹配低"
    );
    let launcher_as_app = score_exe(
        "Wallpaper Engine",
        "launcher.exe",
        "Wallpaper Engine",
        "Wallpaper Engine Launcher",
        false,
    );
    assert!(
        launcher_by_product < launcher_as_app,
        "启动器降分只作用于游戏"
    );
    assert_eq!(
        score_exe("My Game", "launcher.exe", "Other", "Other", true),
        0
    );
    assert!(!exe_ignored_for_app(
        "Wallpaper Engine",
        "launcher.exe",
        true
    ));
    assert!(exe_ignored_for_app(
        "Wallpaper Engine",
        "installer.exe",
        true
    ));
    assert!(exe_ignored_for_app("Some Game", "steam.exe", true));

    // 首字母+数字缩写：Counter-Strike 2 → cs2.exe；标题缩写不匹配其他文件名。
    assert_eq!(compact_title_alias("Counter-Strike 2"), "cs2");
    assert_eq!(compact_title_alias("Left 4 Dead 2"), "l4d2");
    assert_eq!(compact_title_alias("微信"), "");
    assert_eq!(score_exe("Counter-Strike 2", "cs2.exe", "", "", true), 50);
    assert_eq!(
        score_exe("Counter-Strike 2", "vconsole2.exe", "", "", true),
        0
    );
    assert_eq!(score_exe("Counter-Strike 2", "cs2.exe", "", "", false), 50);
    assert!(ROOT_SECTIONS.contains(&"game\\bin\\win64"));

    // steam.exe 不当 Steam 游戏的图标；Steam 客户端自身（非游戏）允许。
    assert_eq!(score_exe("Steam", "steam.exe", "Steam", "Steam", true), 0);
    assert!(score_exe("Steam", "steam.exe", "Steam", "Steam", false) > 0);
}

#[test]
fn root_scan_reaches_deep_game_subdirectory_for_exe_candidates() {
    // 合成目录树：只验证候选收集（文件名缩写评分与固定子目录扫描），不调用真实 PE 图标提取。
    // 合成 exe 没有版本资源，launcher 仅凭 ProductName 命中的情形由 score_exe/忽略规则单测覆盖。
    let dir = TempDir::new("artwork-roots");
    let cs_root = dir.child("Counter-Strike Global Offensive");
    let win64 = Path::new(&cs_root).join("game").join("bin").join("win64");
    write_file(&win64.join("cs2.exe"), b"");
    write_file(&win64.join("vconsole2.exe"), b"");
    let mut cs = app_entry("steam:730", "Counter-Strike 2");
    cs.kind = "Steam 游戏".to_owned();
    cs.roots.push(root_info(&cs_root, "游戏本体"));
    let cs_candidates = collect_root_candidates(&cs);
    let cs_exes: Vec<&str> = cs_candidates
        .exes
        .iter()
        .map(|(_, path)| paths::file_name(path))
        .collect();
    assert_eq!(
        cs_exes,
        vec!["cs2.exe"],
        "应扫描到 game\\bin\\win64 并只保留与标题缩写匹配的 cs2.exe"
    );
}

#[test]
fn manifest_parsing_entry_selection_identity_and_safe_paths() {
    // 单入口：解析 Identity/Logo/入口属性，并给出候选顺序（44 → 150 → 包级 Logo）。
    let single_apps = app_xml(
        "App",
        "Contoso Notes",
        r"Assets\Square44x44Logo.png",
        r"Assets\Square150x150Logo.png",
    );
    let single_xml = package_manifest("1.2.3.4", r"Assets\StoreLogo.png", &single_apps);
    let manifest = parse_manifest(&single_xml).expect("合法清单应能解析");
    assert_eq!(manifest.name, "Contoso.Notes");
    assert_eq!(manifest.version, "1.2.3.4");
    assert_eq!(manifest.package_logo, r"Assets\StoreLogo.png");
    assert_eq!(manifest.applications.len(), 1);
    let logos = manifest_logo_paths(&manifest, "任意标题").expect("单入口直接可用");
    assert_eq!(
        logos,
        vec![
            (r"Assets\Square44x44Logo.png".to_owned(), 44),
            (r"Assets\Square150x150Logo.png".to_owned(), 150),
            (r"Assets\StoreLogo.png".to_owned(), 50),
        ]
    );

    // 多入口：按 DisplayName / Id 与标题大小写不敏感唯一匹配。
    let multi_apps = format!(
        "{}{}",
        app_xml(
            "Maps",
            "Contoso Maps",
            r"Assets\Maps44.png",
            r"Assets\Maps150.png"
        ),
        app_xml(
            "Notes",
            "Contoso Notes",
            r"Assets\Notes44.png",
            r"Assets\Notes150.png"
        )
    );
    let multi_xml = package_manifest("1.2.3.4", r"Assets\StoreLogo.png", &multi_apps);
    let multi = parse_manifest(&multi_xml).expect("多入口清单应能解析");
    assert_eq!(multi.applications.len(), 2);
    let notes = manifest_logo_paths(&multi, "contoso notes").expect("按 DisplayName 唯一匹配");
    assert_eq!(notes[0], (r"Assets\Notes44.png".to_owned(), 44));
    assert_eq!(notes[1], (r"Assets\Notes150.png".to_owned(), 150));
    let by_id = manifest_logo_paths(&multi, "MAPS").expect("按入口 Id 唯一匹配");
    assert_eq!(by_id[0].0, r"Assets\Maps44.png");
    assert!(manifest_logo_paths(&multi, "没有这个入口").is_none());
    assert!(manifest_logo_paths(&multi, "  ").is_none());

    // 多入口重名导致不唯一 → 跳过（不用包级 Logo 猜）。
    let dup_apps = format!(
        "{}{}",
        app_xml("A", "Same", "", ""),
        app_xml("B", "Same", "", "")
    );
    let dup = parse_manifest(&package_manifest(
        "1.2.3.4",
        r"Assets\StoreLogo.png",
        &dup_apps,
    ))
    .expect("重名清单应能解析");
    assert!(manifest_logo_paths(&dup, "Same").is_none());

    // 身份校验：目录名须匹配 Identity.Name + Version + 包族发布者。
    let family = "Contoso.Notes_8wekyb3d8bbwe";
    assert!(manifest_matches_root(
        &manifest,
        family,
        r"C:\Program Files\WindowsApps\Contoso.Notes_1.2.3.4_x64__8wekyb3d8bbwe"
    ));
    assert!(!manifest_matches_root(
        &manifest,
        family,
        r"C:\Program Files\WindowsApps\Contoso.Notes_1.2.3.5_x64__8wekyb3d8bbwe"
    ));
    assert!(!manifest_matches_root(
        &manifest,
        "Other.Name_8wekyb3d8bbwe",
        r"C:\Program Files\WindowsApps\Contoso.Notes_1.2.3.4_x64__8wekyb3d8bbwe"
    ));
    assert!(!manifest_matches_root(
        &manifest,
        "Contoso.Notes_otherowner",
        r"C:\Program Files\WindowsApps\Contoso.Notes_1.2.3.4_x64__8wekyb3d8bbwe"
    ));

    // DTD / 外部实体、畸形 XML、非 Package 根一律拒绝。
    let dtd = r#"<?xml version="1.0"?><!DOCTYPE Package [<!ENTITY xxe SYSTEM "file:///C:/Windows/win.ini">]><Package><Identity Name="Contoso.Notes" Version="1.0.0.0"/></Package>"#;
    assert!(parse_manifest(dtd).is_none());
    assert!(parse_manifest("<Package><Identity Name='x'").is_none());
    assert!(parse_manifest("<Other><Identity Name='x' Version='1.0.0.0'/></Other>").is_none());

    // 相对 Logo 路径安全校验：拒绝越界、绝对路径、盘符、混用分隔符、超长与非图片后缀。
    for bad in [
        "",
        r"..\evil.png",
        r"Assets\..\..\evil.png",
        r"Assets/../evil.png",
        r"C:\evil.png",
        r"C:/evil.png",
        r"\absolute.png",
        "/absolute.png",
        r"Assets\Sub/Logo.png",
        "%2e%2e/evil.png",
        "Assets\\Logo.png ",
        "  Assets\\Logo.png",
        r"Assets\Logo.svg",
        r"Assets\Logo.ico",
        r"Assets\Logo.exe",
        r"Assets\Logo.png.",
        r"Assets\Dir.\Logo.png",
        r"Assets\Dir \Logo.png",
        r"Assets\Sub\\Logo.png",
        r"Assets\\",
    ] {
        assert!(!valid_relative_asset(bad), "{bad:?} 应被拒绝");
    }
    let long_path = format!(r"Assets\{}.png", "a".repeat(260));
    assert!(!valid_relative_asset(&long_path));
    for good in [
        r"Assets\Square44x44Logo.png",
        r"Assets/Square44x44Logo.png",
        r"Square.png",
        r"Assets\Sub\Logo.jpg",
        r"Assets\Sub\Logo.JPEG",
    ] {
        assert!(valid_relative_asset(good), "{good:?} 应是合法相对资源路径");
    }

    // 变体展开与排序：优先接近 96px 的 unplated 资源，而不是声明的 44px 原图或过小资源。
    let variants = expand_logo_variants(r"Assets/Square44x44Logo.png", 44);
    assert!(variants.iter().any(|v| {
        v.rel == r"Assets\Square44x44Logo.targetsize-96_altform-unplated.png"
            && v.size == 96
            && v.tie == 0
    }));
    let mut sorted = variants;
    sorted.sort_by_key(variant_sort_key);
    assert_eq!(
        sorted[0].rel,
        r"Assets\Square44x44Logo.targetsize-96_altform-unplated.png"
    );
    assert!(
        sorted
            .iter()
            .any(|v| v.rel == r"Assets\Square44x44Logo.scale-200.png" && v.size == 88)
    );
}

#[test]
fn image_file_png_decodes_png_jpg_ico_scales_and_rejects_bad_files() {
    let dir = TempDir::new("artwork-img");

    // 160×80 PNG → 96×48。
    let big = dir.child("big.png");
    write_file(Path::new(&big), &png_bytes(160, 80, [200, 30, 40, 255]));
    let out = crate::win::icon::image_file_png(&big, 96).expect("合成 PNG 应解码成功");
    assert!(out.starts_with(&PNG_SIGNATURE));
    assert_eq!(png_dimensions(&out), (96, 48));

    // 40×30 PNG 不放大，保持原尺寸。
    let small = dir.child("small.png");
    write_file(Path::new(&small), &png_bytes(40, 30, [10, 20, 30, 255]));
    let out = crate::win::icon::image_file_png(&small, 96).expect("小 PNG 应解码成功");
    assert_eq!(png_dimensions(&out), (40, 30));

    // 200×100 JPEG → 96×48 PNG。
    let jpg = dir.child("photo.jpg");
    write_file(Path::new(&jpg), &jpg_bytes(200, 100));
    let out = crate::win::icon::image_file_png(&jpg, 96).expect("合成 JPG 应解码成功");
    assert!(out.starts_with(&PNG_SIGNATURE));
    assert_eq!(png_dimensions(&out), (96, 48));

    // 32×32 ICO：用 image 的 ICO 编码器合成 → PNG 32×32。
    let ico = dir.child("app.ico");
    let mut ico_cursor = Cursor::new(Vec::new());
    let ico_image = RgbaImage::from_pixel(32, 32, Rgba([5, 6, 7, 255]));
    image::codecs::ico::IcoEncoder::new(&mut ico_cursor)
        .write_image(ico_image.as_raw(), 32, 32, image::ExtendedColorType::Rgba8)
        .expect("编码合成 ICO");
    write_file(Path::new(&ico), ico_cursor.get_ref());
    let out = crate::win::icon::image_file_png(&ico, 96).expect("合成 ICO 应解码成功");
    assert!(out.starts_with(&PNG_SIGNATURE));
    assert_eq!(png_dimensions(&out), (32, 32));

    // 空文件、损坏文件、截断 PNG、缺失文件、max_pixels = 0 → None（不 panic）。
    let empty = dir.child("empty.png");
    write_file(Path::new(&empty), b"");
    assert!(crate::win::icon::image_file_png(&empty, 96).is_none());

    let broken = dir.child("broken.png");
    write_file(Path::new(&broken), b"this is definitely not an image");
    assert!(crate::win::icon::image_file_png(&broken, 96).is_none());

    let truncated = dir.child("truncated.png");
    let full = png_bytes(64, 64, [1, 2, 3, 255]);
    write_file(Path::new(&truncated), &full[..full.len() / 3]);
    assert!(crate::win::icon::image_file_png(&truncated, 96).is_none());

    let missing = dir.child("missing.png");
    assert!(crate::win::icon::image_file_png(&missing, 96).is_none());
    assert!(crate::win::icon::image_file_png(&small, 0).is_none());
    assert!(crate::win::icon::image_file_png("", 96).is_none());
}

#[test]
fn snapshot_icons_returns_png_data_urls_and_skips_unknown_or_failed() {
    let dir = TempDir::new("artwork-snap");

    // 正常应用：root 下直接放合成 icon.png；登记 exe 指向不存在的文件，应回退到根目录图标。
    let good_root = dir.child("Good");
    write_file(
        &Path::new(&good_root).join("icon.png"),
        &png_bytes(64, 64, [9, 80, 200, 255]),
    );
    let mut good = app_entry("app:Good", "Good App");
    good.exe = dir.child("not-there.exe");
    good.roots.push(root_info(&good_root, "应用本体"));

    // 失败应用：root 不存在 → 不返回。
    let mut broken = app_entry("app:Broken", "Broken App");
    broken
        .roots
        .push(root_info(&dir.child("Missing"), "应用本体"));

    // 需要复核的 root → 跳过。
    let review_root = dir.child("Review");
    write_file(
        &Path::new(&review_root).join("icon.png"),
        &png_bytes(32, 32, [1, 2, 3, 255]),
    );
    let mut review = app_entry("app:Review", "Review App");
    review.roots.push(RootInfo {
        requires_review: true,
        ..root_info(&review_root, "应用本体")
    });

    // 角色不是应用/游戏本体（如缓存目录）→ 不扫描。
    let cache_root = dir.child("Cache");
    write_file(
        &Path::new(&cache_root).join("icon.png"),
        &png_bytes(32, 32, [1, 2, 3, 255]),
    );
    let mut cached = app_entry("app:Cached", "Cached App");
    cached.roots.push(root_info(&cache_root, "缓存（只读）"));

    // 非真实安装应用的归属键（本地数据占位）→ 不解析。
    let codex_root = dir.child("Codex");
    write_file(
        &Path::new(&codex_root).join("icon.png"),
        &png_bytes(32, 32, [1, 2, 3, 255]),
    );
    let mut codex = app_entry("local-app:Codex", "Codex");
    codex.roots.push(root_info(&codex_root, "应用本体"));

    // 游戏本体角色同样可用（直接图标文件）。
    let game_root = dir.child("Game");
    write_file(
        &Path::new(&game_root).join("icon.ico"),
        &png_bytes(48, 48, [7, 7, 7, 255]),
    );
    let mut game = app_entry("app:Game", "Some Game");
    game.kind = "游戏".to_owned();
    game.roots.push(root_info(&game_root, "游戏本体"));

    let snapshot = Snapshot {
        apps: vec![good, broken, review, cached, codex, game],
        ..Snapshot::default()
    };
    let ids: Vec<String> = vec![
        "app:Good".to_owned(),
        "APP:GOOD".to_owned(), // 重复（大小写不敏感）只解析一次
        "app:Broken".to_owned(),
        "app:Review".to_owned(),
        "app:Cached".to_owned(),
        "local-app:Codex".to_owned(),
        "app:Game".to_owned(),
        "app:Unknown".to_owned(),
        String::new(),
    ];
    let icons = icons_from_snapshot(&snapshot, &ids);

    assert_eq!(icons.len(), 2, "只应返回 Good 与 Game 两个应用图标");
    let good_url = icons.get("app:Good").expect("Good 应用应有图标");
    assert!(good_url.starts_with("data:image/png;base64,"));
    let good_png = decode_icon_url(good_url);
    assert_eq!(png_dimensions(&good_png), (64, 64));

    let game_url = icons.get("app:Game").expect("游戏应有直接图标文件");
    assert_eq!(png_dimensions(&decode_icon_url(game_url)), (48, 48));

    for absent in [
        "app:Broken",
        "app:Review",
        "app:Cached",
        "local-app:Codex",
        "app:Unknown",
    ] {
        assert!(!icons.contains_key(absent), "{absent} 不应出现在结果里");
    }

    // key 使用匹配到的 Installed.id 原样；空 ids 快速返回空映射。
    let lower = icons_from_snapshot(&snapshot, &["APP:GOOD".to_owned()]);
    assert_eq!(lower.len(), 1);
    assert!(lower.contains_key("app:Good"));
    assert!(icons_from_snapshot(&snapshot, &[]).is_empty());
    assert!(icons_from_snapshot(&snapshot, &["app:Unknown".to_owned()]).is_empty());
}

#[test]
fn msix_manifest_icon_end_to_end_and_unsafe_paths_rejected() {
    let dir = TempDir::new("artwork-msix");

    // 多入口包：按标题选中对应入口的 96px 变体（另一个入口的文件不被选中）。
    let family = "Contoso.Notes_8wekyb3d8bbwe";
    let version = "3.0.0.0";
    let pkg_dir = format!("Contoso.Notes_{version}_x64__8wekyb3d8bbwe");
    let apps = format!(
        "{}{}",
        app_xml("Maps", "Contoso Maps", r"Assets\Maps44.png", ""),
        app_xml(
            "Notes",
            "Contoso Notes",
            r"Assets\Notes44.png",
            r"Assets\Notes150.png"
        )
    );
    let manifest = package_manifest(version, r"Assets\StoreLogo.png", &apps);
    let root = write_package(
        &dir,
        &pkg_dir,
        &manifest,
        &[
            (
                r"Assets\Maps44.targetsize-96_altform-unplated.png",
                png_bytes(64, 64, [20, 120, 220, 255]),
            ),
            (
                r"Assets\Notes44.targetsize-96_altform-unplated.png",
                png_bytes(96, 96, [200, 60, 30, 255]),
            ),
            (
                r"Assets\Notes150.png",
                png_bytes(150, 150, [200, 60, 30, 255]),
            ),
            (r"Assets\StoreLogo.png", png_bytes(50, 50, [1, 2, 3, 255])),
        ],
    );
    let maps_app = msix_app(
        "msix:Contoso.Notes_8wekyb3d8bbwe",
        "contoso maps",
        family,
        &root,
    );
    let notes_app = msix_app("msix:notes", "Contoso Notes", family, &root);
    let unknown_entry_app = msix_app("msix:unknown-entry", "No Such Entry", family, &root);
    let snapshot = Snapshot {
        apps: vec![
            maps_app.clone(),
            notes_app.clone(),
            unknown_entry_app.clone(),
        ],
        ..Snapshot::default()
    };
    let icons = icons_from_snapshot(
        &snapshot,
        &[
            maps_app.id.clone(),
            notes_app.id.clone(),
            unknown_entry_app.id.clone(),
        ],
    );
    let maps_url = icons
        .get(&maps_app.id)
        .expect("按 DisplayName 选中 Maps 入口");
    assert_eq!(png_dimensions(&decode_icon_url(maps_url)), (64, 64));
    let notes_url = icons
        .get(&notes_app.id)
        .expect("按 DisplayName 选中 Notes 入口");
    assert_eq!(png_dimensions(&decode_icon_url(notes_url)), (96, 96));
    assert!(
        !icons.contains_key(&unknown_entry_app.id),
        "多入口无法唯一匹配时跳过"
    );

    // 身份不符（目录名里的版本与清单 Identity.Version 不一致）→ 不出图标。
    let wrong_version_dir = "Contoso.Notes_9.9.9.9_x64__8wekyb3d8bbwe";
    let wrong_root = write_package(
        &dir,
        wrong_version_dir,
        &package_manifest(
            version,
            r"Assets\StoreLogo.png",
            &app_xml("App", "Contoso Notes", r"Assets\Notes44.png", ""),
        ),
        &[(
            r"Assets\Notes44.targetsize-96_altform-unplated.png",
            png_bytes(96, 96, [1, 1, 1, 255]),
        )],
    );
    let bad = msix_app("msix:bad-identity", "Contoso Notes", family, &wrong_root);
    let bad_snapshot = Snapshot {
        apps: vec![bad.clone()],
        ..Snapshot::default()
    };
    assert!(icons_from_snapshot(&bad_snapshot, std::slice::from_ref(&bad.id)).is_empty());

    // 路径安全：清单里所有 Logo 都是越界/非图片路径；即使包外存在同名 PNG 也不得采用。
    let outside = dir.child("outside.png");
    write_file(Path::new(&outside), &png_bytes(48, 48, [250, 0, 0, 255]));
    let unsafe_version = "2.0.0.0";
    let unsafe_dir = "Contoso.Notes_2.0.0.0_x64__8wekyb3d8bbwe";
    let unsafe_manifest = package_manifest(
        unsafe_version,
        r"..\outside.png",
        &app_xml("App", "Contoso Notes", r"..\outside.png", r"C:\outside.png"),
    );
    let unsafe_root = write_package(
        &dir,
        unsafe_dir,
        &unsafe_manifest,
        &[(
            r"Assets\Notes44.targetsize-96_altform-unplated.png",
            png_bytes(96, 96, [0, 0, 0, 255]),
        )],
    );
    let unsafe_app = msix_app("msix:unsafe-paths", "Contoso Notes", family, &unsafe_root);
    let unsafe_snapshot = Snapshot {
        apps: vec![unsafe_app.clone()],
        ..Snapshot::default()
    };
    assert!(
        icons_from_snapshot(&unsafe_snapshot, std::slice::from_ref(&unsafe_app.id)).is_empty(),
        "越界/绝对路径 Logo 不得被采用"
    );

    // 清单 DTD 的包：直接跳过（即使目录与资源都存在）。
    let dtd_manifest = format!(
        "<!DOCTYPE Package [<!ENTITY xxe SYSTEM \"file:///C:/Windows/win.ini\">]>{}",
        package_manifest(
            "4.0.0.0",
            r"Assets\StoreLogo.png",
            &app_xml("App", "Contoso Notes", r"Assets\Notes44.png", "")
        )
    );
    let dtd_root = write_package(
        &dir,
        "Contoso.Notes_4.0.0.0_x64__8wekyb3d8bbwe",
        &dtd_manifest,
        &[
            (
                r"Assets\Notes44.targetsize-96_altform-unplated.png",
                png_bytes(96, 96, [1, 2, 3, 255]),
            ),
            (r"Assets\StoreLogo.png", png_bytes(50, 50, [1, 2, 3, 255])),
        ],
    );
    let dtd_app = msix_app("msix:dtd", "Contoso Notes", family, &dtd_root);
    let dtd_snapshot = Snapshot {
        apps: vec![dtd_app.clone()],
        ..Snapshot::default()
    };
    assert!(icons_from_snapshot(&dtd_snapshot, std::slice::from_ref(&dtd_app.id)).is_empty());
}

#[test]
fn steam_cache_icons_found_by_app_id_and_library_root() {
    assert_eq!(
        steam_library_root(r"D:\SteamLibrary\steamapps\common\Cool Game"),
        Some(r"D:\SteamLibrary")
    );
    assert_eq!(
        steam_library_root(r"E:\steamapps\common\Game"),
        Some(r"E:\")
    );
    assert_eq!(
        steam_library_root(r"D:\SteamLibrary\steamapps\common"),
        Some(r"D:\SteamLibrary")
    );
    assert_eq!(steam_library_root(r"D:\Games\Cool"), None);
    assert_eq!(steam_library_root(r"relative\steamapps\common\Game"), None);

    let dir = TempDir::new("artwork-steam");
    let library = dir.child("Library");
    let cache = paths::combine(&library, "appcache\\librarycache");
    write_file(
        Path::new(&paths::combine(&cache, "570_icon.png")),
        &png_bytes(64, 64, [10, 200, 30, 255]),
    );
    // AppID 目录下的 40 位十六进制 `.jpg` 缓存：合成 200×100 JPEG，输出应为 96×48 PNG。
    let hex_name = "0123456789abcdef0123456789abcdef01234567.jpg";
    write_file(
        Path::new(&paths::combine(&paths::combine(&cache, "730"), hex_name)),
        &jpg_bytes(200, 100),
    );

    let make_steam_app = |id: &str, steam_id: &str, title: &str| {
        let common = paths::combine(&library, &format!("steamapps\\common\\{title}"));
        fs::create_dir_all(&common).expect("创建合成 Steam 游戏目录");
        let mut app = app_entry(id, title);
        app.steam_id = steam_id.to_owned();
        app.kind = "Steam 游戏".to_owned();
        app.roots.push(root_info(&common, "游戏本体"));
        app
    };
    let flatten = make_steam_app("steam:570", "570", "Cool Game");
    let hex_app = make_steam_app("steam:730", "730", "Hex Cache Game");
    let bogus = make_steam_app("steam:bogus", "12ab", "Bogus Game");
    let missing = make_steam_app("steam:999", "999", "Missing Cache Game");

    let snapshot = Snapshot {
        apps: vec![
            flatten.clone(),
            hex_app.clone(),
            bogus.clone(),
            missing.clone(),
        ],
        ..Snapshot::default()
    };
    let ids: Vec<String> = snapshot.apps.iter().map(|a| a.id.clone()).collect();
    let icons = icons_from_snapshot(&snapshot, &ids);

    let flat_url = icons.get(&flatten.id).expect("应命中 <id>_icon.png");
    assert_eq!(png_dimensions(&decode_icon_url(flat_url)), (64, 64));

    let hex_url = icons
        .get(&hex_app.id)
        .expect("应命中 <id> 目录下 40 位十六进制 .jpg");
    assert_eq!(png_dimensions(&decode_icon_url(hex_url)), (96, 48));

    assert!(!icons.contains_key(&bogus.id), "非纯数字 steam_id 不查缓存");
    assert!(
        !icons.contains_key(&missing.id),
        "没有缓存的游戏不出现在结果里"
    );
    assert!(is_hex_icon_name(hex_name));
    assert!(!is_hex_icon_name(
        "0123456789abcdef0123456789abcdef0123456.jpg"
    ));
    assert!(!is_hex_icon_name(
        "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz.jpg"
    ));
    assert!(!is_hex_icon_name(
        "0123456789abcdef0123456789abcdef01234567.png"
    ));
}

#[test]
fn icon_cache_reuses_same_path_within_batch() {
    let mut cache = IconCache::default();
    let png = png_bytes(4, 4, [1, 2, 3, 255]);
    let loads = Cell::new(0u32);
    let first = cache.resolve(r"C:\Fake\App\icon.png", || {
        loads.set(loads.get() + 1);
        Some(png.clone())
    });
    let second = cache.resolve(r"c:\fake\app\ICON.PNG", || {
        loads.set(loads.get() + 1);
        Some(png.clone())
    });
    assert_eq!(
        loads.get(),
        1,
        "同一路径（大小写不敏感）在一次批处理中只加载一次"
    );
    assert!(first.is_some());
    assert_eq!(first, second);

    // 失败结果同样缓存（同路径只尝试一次）。
    let failures = Cell::new(0u32);
    let a = cache.resolve(r"C:\Fake\bad.exe", || {
        failures.set(failures.get() + 1);
        None
    });
    let b = cache.resolve(r"C:\Fake\BAD.EXE", || {
        failures.set(failures.get() + 1);
        None
    });
    assert!(a.is_none() && b.is_none());
    assert_eq!(failures.get(), 1);
}
