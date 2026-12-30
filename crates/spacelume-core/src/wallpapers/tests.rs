//! `crates/spacelume-core/src/wallpapers.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;
use crate::test_support::TempDir;

fn write_png(path: &Path, red: u8) {
    let image = image::RgbImage::from_pixel(2, 2, image::Rgb([red, 20, 30]));
    let mut bytes = Vec::new();
    image
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .expect("编码测试 PNG");
    std::fs::write(path, bytes).expect("写入测试 PNG");
}

fn ids(list: &WallpaperList) -> Vec<&str> {
    list.items.iter().map(|item| item.id.as_str()).collect()
}

#[test]
fn builtin_catalog_matches_design() {
    assert_eq!(DEFAULT_WALLPAPER_ID, "builtin:star-city.jpg");
    let files: Vec<&str> = BUILTIN_WALLPAPERS.iter().map(|item| item.file).collect();
    assert_eq!(
        files,
        [
            "star-city.jpg",
            "sunset-cityscape.jpg",
            "your-name.jpg",
            "walk-in-rain.jpg"
        ]
    );
    let names: Vec<&str> = BUILTIN_WALLPAPERS.iter().map(|item| item.name).collect();
    assert_eq!(
        names,
        [
            "星空之城 4K",
            "Sunset Cityscape",
            "你的名字",
            "Walk in the rain"
        ]
    );
    let positions: Vec<&str> = BUILTIN_WALLPAPERS
        .iter()
        .map(|item| item.position)
        .collect();
    assert_eq!(positions, ["50% 42%", "32% 50%", "50% 35%", "50% 55%"]);
}

#[test]
fn format_rules_match_v1() {
    for extension in [
        "jpg", "jpeg", "png", "webp", "bmp", "gif", "JPG", "Png", "GiF",
    ] {
        assert!(is_supported_extension(extension), "{extension} 应该支持");
    }
    for extension in ["avif", "AVIF", "svg", "ico", "tiff", "txt", ""] {
        assert!(!is_supported_extension(extension), "{extension} 不应该支持");
    }
    assert_eq!(
        UNSUPPORTED_FORMAT_MESSAGE,
        "不支持该格式（支持 JPG/PNG/WebP/BMP/GIF）"
    );
}

#[test]
fn empty_dir_gives_builtins_then_solid_with_default_current() {
    let temp = TempDir::new("empty");
    let wallpapers_dir = temp.path().join("user-wallpapers");
    assert!(!wallpapers_dir.exists());

    let list = list_wallpapers_in(&wallpapers_dir, None).expect("列出壁纸");
    assert!(wallpapers_dir.is_dir(), "用户壁纸目录应被自动创建");
    assert_eq!(
        ids(&list),
        [
            "builtin:star-city.jpg",
            "builtin:sunset-cityscape.jpg",
            "builtin:your-name.jpg",
            "builtin:walk-in-rain.jpg",
            "solid",
        ]
    );
    assert_eq!(list.current, DEFAULT_WALLPAPER_ID);
    assert_eq!(list.items[0].kind, WallpaperKind::Builtin);
    assert_eq!(list.items[0].name, "星空之城 4K");
    assert_eq!(
        list.items[0].url.as_deref(),
        Some("/wallpapers/star-city.jpg")
    );
    assert!(list.items[0].path.is_none());
    let solid = list.items.last().expect("solid 垫底");
    assert_eq!(solid.kind, WallpaperKind::Solid);
    assert_eq!(solid.name, "纯色背景");
    assert!(solid.url.is_none() && solid.path.is_none());
}

#[test]
fn lists_valid_user_files_sorted_and_skips_invalid_ones() {
    let temp = TempDir::new("mixed");
    let dir = temp.path();
    write_png(&dir.join("b-photo.PNG"), 1);
    write_png(&dir.join("A-photo.png"), 2);
    std::fs::write(dir.join("broken.jpg"), b"not an image").expect("写损坏图片");
    std::fs::write(dir.join("notes.txt"), b"text").expect("写非图片");
    // 扩展名不在 v1 列表（内容是合法 PNG 也必须跳过）。
    write_png(&dir.join("hidden.avif"), 3);
    std::fs::create_dir_all(dir.join("sub.png")).expect("建子目录");

    let list = list_wallpapers_in(dir, None).expect("列出壁纸");
    let user_ids: Vec<&str> = ids(&list)
        .into_iter()
        .filter(|id| id.starts_with("user:"))
        .collect();
    assert_eq!(user_ids, ["user:A-photo.png", "user:b-photo.PNG"]);
    let first_user = list
        .items
        .iter()
        .find(|item| item.id == "user:A-photo.png")
        .expect("找到用户图");
    assert_eq!(first_user.kind, WallpaperKind::User);
    assert_eq!(first_user.name, "A-photo");
    assert!(first_user.url.is_none());
    let user_path = first_user.path.as_deref().expect("用户图应有绝对路径");
    assert!(Path::new(user_path).is_absolute());
    assert!(user_path.ends_with("A-photo.png"));

    // 内置在用户图前，solid 垫底。
    let all_ids = ids(&list);
    assert_eq!(all_ids[0], "builtin:star-city.jpg");
    assert_eq!(all_ids[4], "user:A-photo.png");
    assert_eq!(all_ids[5], "user:b-photo.PNG");
    assert_eq!(*all_ids.last().expect("最后一项"), "solid");
}

#[test]
fn current_accepts_existing_ids_and_falls_back_silently() {
    let temp = TempDir::new("current");
    let dir = temp.path();
    write_png(&dir.join("mine.png"), 9);

    let defaulted = list_wallpapers_in(dir, None).expect("列出壁纸");
    assert_eq!(defaulted.current, DEFAULT_WALLPAPER_ID);
    let empty = list_wallpapers_in(dir, Some("")).expect("列出壁纸");
    assert_eq!(empty.current, DEFAULT_WALLPAPER_ID);
    let missing = list_wallpapers_in(dir, Some("user:deleted.png")).expect("列出壁纸");
    assert_eq!(missing.current, DEFAULT_WALLPAPER_ID);
    let user = list_wallpapers_in(dir, Some("user:mine.png")).expect("列出壁纸");
    assert_eq!(user.current, "user:mine.png");
    let solid = list_wallpapers_in(dir, Some(SOLID_WALLPAPER_ID)).expect("列出壁纸");
    assert_eq!(solid.current, SOLID_WALLPAPER_ID);
    let builtin = list_wallpapers_in(dir, Some("builtin:your-name.jpg")).expect("列出壁纸");
    assert_eq!(builtin.current, "builtin:your-name.jpg");
}

#[test]
fn import_copies_with_sha256_prefix_name_and_dedups() {
    let source_dir = TempDir::new("import-src");
    let user_dir = TempDir::new("import-dst");
    let source = source_dir.path().join("My Photo.JPG.png");
    write_png(&source, 77);

    let first = import_wallpaper_into(&source, user_dir.path()).expect("导入成功");
    let bytes = std::fs::read(&source).expect("读源图");
    let digest = Sha256::digest(&bytes);
    let mut expected_hex = String::new();
    for byte in &digest[..8] {
        expected_hex.push_str(&format!("{byte:02x}"));
    }
    assert_eq!(expected_hex.len(), 16);
    assert_eq!(first.name, expected_hex);
    assert_eq!(first.id, format!("user:{expected_hex}.png"));
    assert_eq!(
        first.path,
        user_dir
            .path()
            .join(format!("{expected_hex}.png"))
            .to_string_lossy()
    );
    assert!(Path::new(&first.path).is_file());
    assert_eq!(std::fs::read(&first.path).expect("读目标图"), bytes);
    // 同图重复导入：命中同一文件名，不重复复制/不增加文件。
    let second = import_wallpaper_into(&source, user_dir.path()).expect("重复导入成功");
    assert_eq!(first, second);
    let entries: Vec<_> = std::fs::read_dir(user_dir.path())
        .expect("读用户目录")
        .map(|entry| entry.expect("目录项").file_name())
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0],
        std::ffi::OsString::from(format!("{expected_hex}.png"))
    );

    // 不同内容 → 不同 hash 文件名。
    let other = source_dir.path().join("other.png");
    write_png(&other, 88);
    let third = import_wallpaper_into(&other, user_dir.path()).expect("导入另一张");
    assert_ne!(third.id, first.id);
    assert_eq!(
        std::fs::read_dir(user_dir.path())
            .expect("读用户目录")
            .count(),
        2
    );

    // 导入后出现在壁纸列表里（位于内置之后、solid 之前）。
    let list = list_wallpapers_in(user_dir.path(), Some(&third.id)).expect("列出壁纸");
    assert_eq!(list.current, third.id);
    let listed: Vec<&str> = ids(&list)
        .into_iter()
        .filter(|id| id.starts_with("user:"))
        .collect();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&first.id.as_str()));
    assert!(listed.contains(&third.id.as_str()));
}

#[test]
fn import_normalizes_uppercase_extension_to_lowercase() {
    let source_dir = TempDir::new("ext-src");
    let user_dir = TempDir::new("ext-dst");
    let source = source_dir.path().join("Photo.PNG");
    write_png(&source, 5);
    let imported = import_wallpaper_into(&source, user_dir.path()).expect("导入成功");
    assert!(
        imported.id.ends_with(".png"),
        "扩展名应小写：{}",
        imported.id
    );
    assert!(imported.path.ends_with(".png"));
}

#[test]
fn import_rejects_unsupported_extension_corrupt_file_and_directory() {
    let source_dir = TempDir::new("reject-src");
    let user_dir = TempDir::new("reject-dst");

    // 内容是合法 PNG，但扩展名是 v1 不支持的 avif → 按扩展名拒绝。
    let avif_named = source_dir.path().join("fake.avif");
    write_png(&avif_named, 1);
    let error = import_wallpaper_into(&avif_named, user_dir.path()).expect_err("avif 应被拒");
    assert!(
        matches!(error, SpacelumeError::InvalidData(ref message) if message == UNSUPPORTED_FORMAT_MESSAGE)
    );

    let no_extension = source_dir.path().join("README");
    std::fs::write(&no_extension, b"x").expect("写文件");
    let error = import_wallpaper_into(&no_extension, user_dir.path()).expect_err("无扩展名应被拒");
    assert!(
        matches!(error, SpacelumeError::InvalidData(ref message) if message == UNSUPPORTED_FORMAT_MESSAGE)
    );

    let broken = source_dir.path().join("broken.png");
    std::fs::write(&broken, b"not a png").expect("写损坏文件");
    let error = import_wallpaper_into(&broken, user_dir.path()).expect_err("损坏图应被拒");
    assert!(matches!(error, SpacelumeError::InvalidData(message) if message.contains("损坏")));

    let dir_named_png = source_dir.path().join("folder.png");
    std::fs::create_dir_all(&dir_named_png).expect("建目录");
    let error = import_wallpaper_into(&dir_named_png, user_dir.path()).expect_err("目录应被拒");
    assert!(matches!(error, SpacelumeError::InvalidData(message) if message.contains("不是文件")));

    let missing = source_dir.path().join("missing.png");
    let error = import_wallpaper_into(&missing, user_dir.path()).expect_err("不存在的文件应报错");
    assert!(matches!(error, SpacelumeError::Io(_)));

    // 所有失败都不应在目标目录留下文件或 .part。
    let leftover = std::fs::read_dir(user_dir.path())
        .expect("读用户目录")
        .count();
    assert_eq!(leftover, 0, "失败导入不应留下残留文件");
}
