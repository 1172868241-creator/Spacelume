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
        defaults.wallpaper_tuning,
        WallpaperTuning {
            background_blur: 0,
            frost: 100,
            glass_transparency: 0,
            saturation: 100,
            edge_highlight: 100,
        },
        "默认参数保持现有观感（docs/scope.md §4.14）"
    );
    assert_eq!(defaults.wallpaper_tuning, WallpaperTuning::default());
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
        wallpaper_tuning: WallpaperTuning {
            background_blur: 30,
            frost: -5,
            glass_transparency: 101,
            saturation: 49,
            edge_highlight: 1000,
        },
        window: WindowSettings {
            width: 0,
            height: 99999,
        },
    };
    let prepared = prepare_for_save(&input);
    assert_eq!(prepared.theme, Theme::Light);
    assert_eq!(prepared.wallpaper, "user:not-exist.png");
    assert_eq!(
        prepared.wallpaper_tuning,
        WallpaperTuning {
            background_blur: 24,
            frost: 100,
            glass_transparency: 100,
            saturation: 50,
            edge_highlight: 100,
        }
    );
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
        wallpaper_tuning: WallpaperTuning::default(),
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
        wallpaper_tuning: WallpaperTuning {
            background_blur: 12,
            frost: 65,
            glass_transparency: 40,
            saturation: 135,
            edge_highlight: 25,
        },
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
    assert_eq!(value["wallpaper_tuning"]["background_blur"], 12);
    assert_eq!(value["wallpaper_tuning"]["frost"], 65);
    assert_eq!(value["wallpaper_tuning"]["glass_transparency"], 40);
    assert_eq!(value["wallpaper_tuning"]["saturation"], 135);
    assert_eq!(value["wallpaper_tuning"]["edge_highlight"], 25);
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
        wallpaper_tuning: WallpaperTuning {
            background_blur: 3,
            frost: 0,
            glass_transparency: 100,
            saturation: 150,
            edge_highlight: 0,
        },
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
        wallpaper_tuning: WallpaperTuning {
            background_blur: 24,
            frost: 50,
            glass_transparency: 10,
            saturation: 75,
            edge_highlight: 80,
        },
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

/// 读取原始 JSON 字符串里的壁纸参数（经 `sanitize` 的容错路径）。
fn tuning_of(raw: &str) -> WallpaperTuning {
    let value: Value = serde_json::from_str(raw).expect("测试 JSON 合法");
    sanitize(&value).0.wallpaper_tuning
}

#[test]
fn legacy_settings_missing_tuning_load_defaults_and_keep_other_fields() {
    let temp = TempDir::new("legacy-tuning");
    let path = temp.path().join("settings.json");
    fs::write(
        &path,
        r#"{"theme":"light","wallpaper":"solid","window":{"width":1280,"height":800}}"#,
    )
    .expect("写旧版设置文件");
    let loaded = load(&path);
    assert_eq!(loaded.theme, Theme::Light);
    assert_eq!(loaded.wallpaper, "solid");
    assert_eq!(
        loaded.window,
        WindowSettings {
            width: 1280,
            height: 800,
        }
    );
    assert_eq!(
        loaded.wallpaper_tuning,
        WallpaperTuning::default(),
        "旧 settings.json 缺 wallpaper_tuning 应加载默认值"
    );

    // Tauri set_settings 的入参走 serde 反序列化：旧结构缺 wallpaper_tuning 时同样取默认值。
    let parsed: Settings = serde_json::from_value(serde_json::json!({
        "theme": "dark",
        "wallpaper": "builtin:star-city.jpg",
        "window": { "width": 1500, "height": 940 }
    }))
    .expect("旧 Settings JSON 应可反序列化");
    assert_eq!(parsed.wallpaper_tuning, WallpaperTuning::default());

    // 对象内缺字段同样逐字段取默认值（serde 层与 sanitize 层一致）。
    let partial: Settings = serde_json::from_value(serde_json::json!({
        "theme": "dark",
        "wallpaper": "builtin:star-city.jpg",
        "wallpaper_tuning": { "frost": 40 },
        "window": { "width": 1500, "height": 940 }
    }))
    .expect("部分参数的 Settings JSON 应可反序列化");
    assert_eq!(partial.wallpaper_tuning.frost, 40);
    assert_eq!(partial.wallpaper_tuning.background_blur, 0);
    assert_eq!(partial.wallpaper_tuning.glass_transparency, 0);
    assert_eq!(partial.wallpaper_tuning.saturation, 100);
    assert_eq!(partial.wallpaper_tuning.edge_highlight, 100);
}

#[test]
fn non_object_tuning_falls_back_to_defaults_without_blocking_startup() {
    let temp = TempDir::new("tuning-not-object");
    let path = temp.path().join("settings.json");
    for raw_tuning in ["\"big\"", "123", "true", "null", "[]", "[1,2,3]"] {
        let raw = format!(
            r#"{{"theme":"light","wallpaper":"solid","wallpaper_tuning":{raw_tuning},"window":{{"width":1400,"height":820}}}}"#
        );
        fs::write(&path, raw).expect("写测试内容");
        let loaded = load(&path);
        assert_eq!(
            loaded.wallpaper_tuning,
            WallpaperTuning::default(),
            "wallpaper_tuning={raw_tuning} 应全部回退默认"
        );
        assert_eq!(loaded.theme, Theme::Light, "其它字段不应被牵连");
        assert_eq!(loaded.wallpaper, "solid");
        assert_eq!(
            loaded.window,
            WindowSettings {
                width: 1400,
                height: 820,
            }
        );
    }

    // 顶层非对象：整段默认。
    assert_eq!(tuning_of(r#""not-an-object""#), WallpaperTuning::default());
    let value = serde_json::json!(["wrong root"]);
    let (settings, issues) = sanitize(&value);
    assert_eq!(settings.wallpaper_tuning, WallpaperTuning::default());
    assert!(issues.iter().any(|issue| issue == "root:not-object"));
}

#[test]
fn invalid_tuning_fields_fall_back_per_field() {
    let defaults = WallpaperTuning::default();
    // 每个字段分别缺省/非整数/负数 → 只回退该字段默认值。
    let bad_values = [
        serde_json::json!("12"),
        serde_json::json!(12.5),
        serde_json::json!(true),
        serde_json::json!(null),
        serde_json::json!(-1),
        serde_json::json!(-999),
        serde_json::json!([]),
        serde_json::json!({}),
    ];
    for field in [
        "background_blur",
        "frost",
        "glass_transparency",
        "saturation",
        "edge_highlight",
    ] {
        for bad in &bad_values {
            let mut tuning = serde_json::Map::new();
            tuning.insert(field.to_owned(), bad.clone());
            let value = serde_json::json!({ "wallpaper_tuning": Value::Object(tuning) });
            let (settings, issues) = sanitize(&value);
            assert_eq!(
                settings.wallpaper_tuning, defaults,
                "{field}={bad} 应回退该项默认值"
            );
            let expected_issue = format!("wallpaper_tuning.{field}:invalid");
            assert!(
                issues.contains(&expected_issue),
                "{field}={bad} 非整数/负数应记 invalid"
            );
        }
    }

    // 一个字段非法不牵连其它字段。
    let mixed = tuning_of(
        r#"{"wallpaper_tuning":{"background_blur":12,"frost":50,"glass_transparency":"oops","saturation":130,"edge_highlight":-3}}"#,
    );
    assert_eq!(
        mixed,
        WallpaperTuning {
            background_blur: 12,
            frost: 50,
            glass_transparency: 0,
            saturation: 130,
            edge_highlight: 100,
        }
    );

    // 字段缺失逐项取默认：只给 background_blur 时其余保持默认。
    let partial = tuning_of(r#"{"wallpaper_tuning":{"background_blur":7}}"#);
    assert_eq!(
        partial,
        WallpaperTuning {
            background_blur: 7,
            ..defaults
        }
    );
}

#[test]
fn out_of_range_tuning_is_clamped_in_both_directions() {
    // 各字段上界越界 → clamp 到上界（含远超 u32 的正整数，不回绕）。
    let high = tuning_of(
        r#"{"wallpaper_tuning":{"background_blur":999,"frost":101,"glass_transparency":4294967296,"saturation":999,"edge_highlight":18446744073709551615}}"#,
    );
    assert_eq!(
        high,
        WallpaperTuning {
            background_blur: 24,
            frost: 100,
            glass_transparency: 100,
            saturation: 150,
            edge_highlight: 100,
        }
    );

    // 下界越界：saturation 的非负整数低于 50 → clamp 到 50（非负数走 clamp，不回退默认）。
    let low = tuning_of(
        r#"{"wallpaper_tuning":{"background_blur":0,"frost":0,"glass_transparency":0,"saturation":0,"edge_highlight":0}}"#,
    );
    assert_eq!(
        low,
        WallpaperTuning {
            background_blur: 0,
            frost: 0,
            glass_transparency: 0,
            saturation: 50,
            edge_highlight: 0,
        }
    );
    assert_eq!(
        tuning_of(r#"{"wallpaper_tuning":{"saturation":49}}"#).saturation,
        50
    );

    // 边界值合法、不产生纠正原因。
    let value = serde_json::json!({
        "wallpaper_tuning": {
            "background_blur": 24,
            "frost": 100,
            "glass_transparency": 100,
            "saturation": 150,
            "edge_highlight": 100
        }
    });
    let (settings, issues) = sanitize(&value);
    assert_eq!(
        settings.wallpaper_tuning,
        WallpaperTuning {
            background_blur: 24,
            frost: 100,
            glass_transparency: 100,
            saturation: 150,
            edge_highlight: 100,
        }
    );
    assert!(
        issues
            .iter()
            .all(|issue| !issue.starts_with("wallpaper_tuning.")),
        "边界合法值不应产生纠正原因：{issues:?}"
    );

    // 纠正原因只含字段名与原因，不含任何路径分隔符。
    let value = serde_json::json!({
        "wallpaper_tuning": { "background_blur": 99, "frost": -1 }
    });
    let (_, issues) = sanitize(&value);
    assert!(
        issues
            .iter()
            .filter(|issue| issue.starts_with("wallpaper_tuning."))
            .all(|issue| !issue.contains('\\') && !issue.contains('/')),
        "日志原因不得携带路径：{issues:?}"
    );
    assert!(issues.contains(&"wallpaper_tuning.background_blur:clamped".to_owned()));
    assert!(issues.contains(&"wallpaper_tuning.frost:invalid".to_owned()));
}

#[test]
fn prepare_for_save_clamps_tuning_and_persists_roundtrip() {
    let temp = TempDir::new("tuning-save");
    let path = temp.path().join("settings.json");
    let raw = Settings {
        theme: Theme::Light,
        wallpaper: "solid".to_owned(),
        wallpaper_tuning: WallpaperTuning {
            background_blur: i32::MIN,
            frost: 150,
            glass_transparency: -1,
            saturation: 10,
            edge_highlight: i32::MAX,
        },
        window: WindowSettings {
            width: 1500,
            height: 940,
        },
    };
    let prepared = prepare_for_save(&raw);
    assert_eq!(
        prepared.wallpaper_tuning,
        WallpaperTuning {
            background_blur: 0,
            frost: 100,
            glass_transparency: 0,
            saturation: 50,
            edge_highlight: 100,
        },
        "保存前：负数回退默认，越界正整数夹到范围"
    );
    save(&path, &prepared).expect("写入设置");
    let loaded = load(&path);
    assert_eq!(loaded, prepared);
    let value: Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("读回设置")).expect("合法 JSON");
    assert_eq!(value["wallpaper_tuning"]["background_blur"], 0);
    assert_eq!(value["wallpaper_tuning"]["frost"], 100);
    assert_eq!(value["wallpaper_tuning"]["glass_transparency"], 0);
    assert_eq!(value["wallpaper_tuning"]["saturation"], 50);
    assert_eq!(value["wallpaper_tuning"]["edge_highlight"], 100);

    // 合法值保存/读取不变（roundtrip）。
    let custom = Settings {
        theme: Theme::Dark,
        wallpaper: "builtin:your-name.jpg".to_owned(),
        wallpaper_tuning: WallpaperTuning {
            background_blur: 24,
            frost: 0,
            glass_transparency: 100,
            saturation: 150,
            edge_highlight: 0,
        },
        window: WindowSettings {
            width: 1280,
            height: 800,
        },
    };
    save(&path, &prepare_for_save(&custom)).expect("写入合法参数");
    assert_eq!(load(&path), custom);

    // clamp_tuning 直接调用与 prepare_for_save 一致。
    assert_eq!(
        clamp_tuning(&raw.wallpaper_tuning),
        prepared.wallpaper_tuning
    );
    assert_eq!(
        clamp_tuning(&custom.wallpaper_tuning),
        custom.wallpaper_tuning
    );
}

#[test]
fn legacy_json_without_tuning_resaves_with_default_tuning() {
    let temp = TempDir::new("legacy-resave");
    let path = temp.path().join("settings.json");
    fs::write(
        &path,
        r#"{"theme":"dark","wallpaper":"builtin:star-city.jpg","window":{"width":1500,"height":940}}"#,
    )
    .expect("写旧版设置");
    let loaded = load(&path);
    save(&path, &prepare_for_save(&loaded)).expect("保存补全后的设置");
    let raw = fs::read_to_string(&path).expect("读回设置");
    let value: Value = serde_json::from_str(&raw).expect("合法 JSON");
    assert_eq!(value["wallpaper_tuning"]["background_blur"], 0);
    assert_eq!(value["wallpaper_tuning"]["frost"], 100);
    assert_eq!(value["wallpaper_tuning"]["glass_transparency"], 0);
    assert_eq!(value["wallpaper_tuning"]["saturation"], 100);
    assert_eq!(value["wallpaper_tuning"]["edge_highlight"], 100);
    assert_eq!(load(&path), loaded, "补默认保存后再次读取应与首次加载一致");
}
