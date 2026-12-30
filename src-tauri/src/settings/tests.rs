//! `src-tauri/src/settings.rs` 的单元测试（从内嵌 `mod tests` 拆出；测试逻辑未改）。

use super::*;

/// 合成临时目录：只在本进程自建的 `std::env::temp_dir()` 子目录里读写，Drop 时只清理它自己。
/// 绝不触碰真实 `date` 数据目录。
struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "spacelume-settings-test-{tag}-{}-{nanos}-{serial}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("创建临时测试目录");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // 只清理本测试在系统临时目录里自建的合成目录；清理失败只报告原因。
        if let Err(error) = fs::remove_dir_all(&self.path) {
            eprintln!("清理临时测试目录失败：{error}");
        }
    }
}

fn dir_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("读目录")
        .map(|entry| {
            entry
                .expect("目录项")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn defaults_match_architecture_and_design() {
    let defaults = default_settings();
    assert_eq!(defaults.theme, Theme::Dark);
    assert_eq!(defaults.wallpaper, "builtin:star-city.jpg");
    assert_eq!(
        defaults.window,
        WindowSettings {
            width: 1500,
            height: 940,
        }
    );
    assert_eq!(defaults.window, default_window());
    // 与 tauri.conf.json 的 minWidth/minHeight 一致。
    assert_eq!((MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT), (1100, 700));
    assert_eq!((MAX_WINDOW_WIDTH, MAX_WINDOW_HEIGHT), (16384, 16384));
}

#[test]
fn default_path_targets_date_data_directory() {
    if let Some(data_dir) = spacelume_core::store::default_data_directory() {
        let path = default_settings_path().expect("有数据目录时应得到路径");
        assert_eq!(path, data_dir.join("settings.json"));
    } else {
        assert!(default_settings_path().is_none());
    }
}

#[test]
fn missing_file_returns_defaults_without_creating_anything() {
    let temp = TempDir::new("missing");
    let path = temp.path().join("does-not-exist").join("settings.json");
    assert_eq!(load(&path), default_settings());
    assert!(!path.exists(), "读取不得创建设置文件");
    assert!(!path.parent().expect("父目录").exists(), "读取不得创建目录");
}

#[test]
fn corrupt_and_non_object_json_fall_back_to_defaults() {
    let temp = TempDir::new("corrupt");
    let path = temp.path().join("settings.json");
    for raw in ["{ not json", "", "[]", "\"dark\"", "null", "123", "true"] {
        fs::write(&path, raw).expect("写测试内容");
        assert_eq!(load(&path), default_settings(), "内容 {raw:?} 应回退默认值");
    }
    // 非法 UTF-8 也按损坏处理。
    fs::write(&path, [0xff, 0xfe, 0xfd]).expect("写非 UTF-8 内容");
    assert_eq!(load(&path), default_settings());
}

#[test]
fn missing_fields_are_filled_from_defaults() {
    let temp = TempDir::new("partial");
    let path = temp.path().join("settings.json");

    fs::write(&path, "{}").expect("写测试内容");
    assert_eq!(load(&path), default_settings());

    fs::write(&path, r#"{"theme":"light"}"#).expect("写测试内容");
    let loaded = load(&path);
    assert_eq!(loaded.theme, Theme::Light);
    assert_eq!(loaded.wallpaper, default_settings().wallpaper);
    assert_eq!(loaded.window, default_window());

    fs::write(&path, r#"{"window":{"width":1280}}"#).expect("写测试内容");
    let loaded = load(&path);
    assert_eq!(loaded.theme, Theme::Dark);
    assert_eq!(
        loaded.window,
        WindowSettings {
            width: 1280,
            height: 940,
        },
        "缺少的 height 用默认值"
    );

    fs::write(&path, r#"{"wallpaper":123,"window":"big"}"#).expect("写测试内容");
    let loaded = load(&path);
    assert_eq!(loaded.wallpaper, default_settings().wallpaper);
    assert_eq!(loaded.window, default_window());
}

#[test]
fn invalid_theme_falls_back_to_dark_and_keeps_other_fields() {
    let temp = TempDir::new("theme");
    let path = temp.path().join("settings.json");
    for raw_theme in ["\"blue\"", "\"Dark\"", "1", "null", "{}"] {
        let json = format!(
            r#"{{"theme":{raw_theme},"wallpaper":"solid","window":{{"width":1300,"height":800}}}}"#
        );
        fs::write(&path, json).expect("写测试内容");
        let loaded = load(&path);
        assert_eq!(loaded.theme, Theme::Dark, "theme={raw_theme} 应回退深色");
        assert_eq!(loaded.wallpaper, "solid", "其他字段不应被主题非法牵连");
        assert_eq!(
            loaded.window,
            WindowSettings {
                width: 1300,
                height: 800,
            }
        );
    }
}

#[test]
fn wallpaper_string_is_preserved_verbatim_even_if_unknown_or_empty() {
    let temp = TempDir::new("wallpaper");
    let path = temp.path().join("settings.json");
    for wallpaper in [
        "user:deleted-file.png",
        "builtin:missing.jpg",
        "",
        "weird id",
    ] {
        let json = serde_json::json!({
            "theme": "dark",
            "wallpaper": wallpaper,
            "window": { "width": 1500, "height": 940 },
        });
        fs::write(&path, serde_json::to_vec(&json).expect("序列化")).expect("写测试内容");
        let loaded = load(&path);
        assert_eq!(
            loaded.wallpaper, wallpaper,
            "壁纸标识应原样保留，由 list_wallpapers 的 current 负责回退"
        );
    }
}

#[test]
fn window_below_minimum_and_above_maximum_are_clamped() {
    let temp = TempDir::new("clamp");
    let path = temp.path().join("settings.json");

    fs::write(&path, r#"{"window":{"width":800,"height":500}}"#).expect("写测试内容");
    assert_eq!(
        load(&path).window,
        WindowSettings {
            width: MIN_WINDOW_WIDTH,
            height: MIN_WINDOW_HEIGHT,
        }
    );

    fs::write(&path, r#"{"window":{"width":999999,"height":1000000}}"#).expect("写测试内容");
    assert_eq!(
        load(&path).window,
        WindowSettings {
            width: MAX_WINDOW_WIDTH,
            height: MAX_WINDOW_HEIGHT,
        }
    );

    // 混合：一边低于下限、一边高于上限；另一个合法维度不受影响。
    fs::write(&path, r#"{"window":{"width":800,"height":20000}}"#).expect("写测试内容");
    assert_eq!(
        load(&path).window,
        WindowSettings {
            width: 1100,
            height: 16384,
        }
    );
}

#[test]
fn window_zero_negative_non_integer_fall_back_per_field() {
    let temp = TempDir::new("invalid-window");
    let path = temp.path().join("settings.json");
    let cases = [
        (r#"{"window":{"width":0,"height":900}}"#, 1500, 900),
        (r#"{"window":{"width":-5,"height":900}}"#, 1500, 900),
        (r#"{"window":{"width":"1500","height":900}}"#, 1500, 900),
        (r#"{"window":{"width":1600.5,"height":900}}"#, 1500, 900),
        // 超过上限但仍在 u32 内 → 夹到上限。
        (
            r#"{"window":{"width":2147483648,"height":900}}"#,
            16384,
            900,
        ),
        // 超过 u32 上限也按上限收，不溢出回绕。
        (
            r#"{"window":{"width":4294967296,"height":900}}"#,
            16384,
            900,
        ),
    ];
    for (raw, expected_width, expected_height) in cases {
        fs::write(&path, raw).expect("写测试内容");
        let window = load(&path).window;
        assert_eq!(
            (window.width, window.height),
            (expected_width, expected_height),
            "内容 {raw}"
        );
    }
}

#[test]
fn prepare_for_save_clamps_window_and_keeps_theme_and_wallpaper() {
    let input = Settings {
        theme: Theme::Light,
        wallpaper: "user:not-exist.png".to_owned(),
        window: WindowSettings {
            width: 0,
            height: 99999,
        },
    };
    let prepared = prepare_for_save(&input);
    assert_eq!(prepared.theme, Theme::Light);
    assert_eq!(prepared.wallpaper, "user:not-exist.png");
    assert_eq!(
        prepared.window,
        WindowSettings {
            width: DEFAULT_WINDOW_WIDTH,
            height: MAX_WINDOW_HEIGHT,
        }
    );

    let too_small = Settings {
        theme: Theme::Dark,
        wallpaper: "solid".to_owned(),
        window: WindowSettings {
            width: 900,
            height: 600,
        },
    };
    assert_eq!(
        prepare_for_save(&too_small).window,
        WindowSettings {
            width: 1100,
            height: 700,
        }
    );
}

#[test]
fn save_creates_directory_and_roundtrips() {
    let temp = TempDir::new("roundtrip");
    let path = temp
        .path()
        .join("nested")
        .join("Spacelume")
        .join("settings.json");
    let settings = Settings {
        theme: Theme::Light,
        wallpaper: "user:abc123.png".to_owned(),
        window: WindowSettings {
            width: 1280,
            height: 800,
        },
    };
    save(&path, &settings).expect("原子写入设置");
    assert!(path.is_file());
    assert_eq!(load(&path), settings);

    // 文件内容字段名与 architecture §7 对齐。
    let raw = fs::read_to_string(&path).expect("读回设置文件");
    let value: Value = serde_json::from_str(&raw).expect("设置文件是合法 JSON");
    assert_eq!(value["theme"], "light");
    assert_eq!(value["wallpaper"], "user:abc123.png");
    assert_eq!(value["window"]["width"], 1280);
    assert_eq!(value["window"]["height"], 800);

    // 同目录只留下 settings.json：临时文件已被 rename 消耗。
    let names = dir_names(path.parent().expect("父目录"));
    assert_eq!(names, vec!["settings.json".to_owned()]);
}

#[test]
fn save_overwrites_existing_file() {
    let temp = TempDir::new("overwrite");
    let path = temp.path().join("settings.json");
    let first = default_settings();
    let second = Settings {
        theme: Theme::Light,
        wallpaper: "solid".to_owned(),
        window: WindowSettings {
            width: 1600,
            height: 900,
        },
    };
    save(&path, &first).expect("首次写入");
    save(&path, &second).expect("覆盖写入");
    assert_eq!(load(&path), second);
    let names = dir_names(temp.path());
    assert_eq!(
        names,
        vec!["settings.json".to_owned()],
        "覆盖写入不得残留临时文件"
    );
}

#[test]
fn save_cleans_temp_file_when_rename_fails() {
    let temp = TempDir::new("rename-fail");
    // 把目标路径变成目录 → rename 临时文件到该路径必失败（Windows 与类 Unix 均如此）。
    let target = temp.path().join("settings.json");
    fs::create_dir_all(&target).expect("建同名目录");
    let error = save(&target, &default_settings()).expect_err("目标是目录时写入应失败");
    assert_ne!(
        error.kind(),
        io::ErrorKind::NotFound,
        "应是 rename 阶段的失败：{error}"
    );
    let names = dir_names(temp.path());
    assert_eq!(
        names,
        vec!["settings.json".to_owned()],
        "失败的写入必须清理临时文件，实际：{names:?}"
    );
    assert!(target.is_dir(), "不得破坏原目标");
}

#[test]
fn state_snapshots_once_and_replace_returns_previous() {
    let temp = TempDir::new("state");
    let path = temp.path().join("settings.json");
    let state = SettingsState::load(Some(path.clone()));
    assert_eq!(state.snapshot(), default_settings());
    assert_eq!(state.path(), Some(path.as_path()));

    let next = Settings {
        theme: Theme::Light,
        wallpaper: "solid".to_owned(),
        window: WindowSettings {
            width: 1200,
            height: 760,
        },
    };
    let previous = state.replace(next.clone());
    assert_eq!(previous, default_settings());
    assert_eq!(state.snapshot(), next);

    // path = None：使用默认值、不可持久化。
    let memory_only = SettingsState::load(None);
    assert_eq!(memory_only.snapshot(), default_settings());
    assert_eq!(memory_only.path(), None);
}

#[test]
fn stored_wallpaper_id_feeds_list_wallpapers_current() {
    use spacelume_core::wallpapers::{DEFAULT_WALLPAPER_ID, list_wallpapers_in};

    let temp = TempDir::new("wallpaper-list");
    let path = temp.path().join("settings.json");
    let wallpaper_dir = temp.path().join("user-wallpapers");

    // 失效的用户壁纸：settings 保留原值，列表 current 由 core 回退默认，且不回写设置。
    fs::write(
        &path,
        r#"{"theme":"dark","wallpaper":"user:deleted.png","window":{"width":1500,"height":940}}"#,
    )
    .expect("写测试内容");
    let loaded = load(&path);
    assert_eq!(loaded.wallpaper, "user:deleted.png");
    let list = list_wallpapers_in(&wallpaper_dir, Some(&loaded.wallpaper)).expect("列出壁纸");
    assert_eq!(list.current, DEFAULT_WALLPAPER_ID);
    assert_eq!(
        load(&path).wallpaper,
        "user:deleted.png",
        "列表回退不得改写 settings 里的原值"
    );

    // 有效标识：列表 current 等于设置值。
    fs::write(
        &path,
        r#"{"theme":"light","wallpaper":"solid","window":{"width":1500,"height":940}}"#,
    )
    .expect("写测试内容");
    let loaded = load(&path);
    assert_eq!(loaded.theme, Theme::Light);
    let list = list_wallpapers_in(&wallpaper_dir, Some(&loaded.wallpaper)).expect("列出壁纸");
    assert_eq!(list.current, "solid");
}
