//! 专用数据：Codex 专属目录、外置 Mod 整合包与管理器（Spacelume/SpaceManager）自身数据。

use crate::model::ci::CiMap;
use crate::model::models::Installed;

use super::super::dedicated_data::{MANAGER_ID, OPENAI_FAMILY};
use super::super::kind::Kind;
use super::super::ownership::Ownership;
use super::common::*;

// ---------------------------------------------------------------------------
// 场景 D01 / D02 / D03（Codex 专属目录、外置 Mod、管理器自身数据）
// ---------------------------------------------------------------------------

fn codex_client(publisher: &str) -> Installed {
    Installed {
        id: format!("msix:{OPENAI_FAMILY}"),
        name: "ChatGPT".to_owned(),
        publisher: publisher.to_owned(),
        package_family: OPENAI_FAMILY.to_owned(),
        kind: "商店应用".to_owned(),
        ..Installed::default()
    }
}

fn codex_fake() -> Installed {
    Installed {
        id: "fake".to_owned(),
        name: "ChatGPT".to_owned(),
        publisher: "其他".to_owned(),
        exe: "C:\\Other\\chatgpt.exe".to_owned(),
        ..Installed::default()
    }
}

fn dedicated_tree() -> D {
    D::new()
        .dir(
            "User",
            D::new()
                .dir(
                    ".codex",
                    D::new().dir("sessions", D::new().file("work.dat")).dir(
                        "plugins",
                        D::new().dir("other", D::new().dir("assets", D::new().file("icon.png"))),
                    ),
                )
                .dir(
                    "AppData",
                    D::new()
                        .dir(
                            "Local",
                            D::new()
                                .dir(
                                    "OpenAI",
                                    D::new().dir(
                                        "Codex",
                                        D::new()
                                            .dir("bin", D::new().file("codex.exe"))
                                            .dir("runtimes", D::new()),
                                    ),
                                )
                                .dir(
                                    "YHMX",
                                    D::new().dir(
                                        "SpaceManager",
                                        D::new().file("index.db").file("space.db"),
                                    ),
                                ),
                        )
                        .dir(
                            "Roaming",
                            D::new()
                                .dir("Codex", D::new().dir("web", D::new().file("profile.db")))
                                .dir(
                                    "Prism Studio",
                                    D::new().dir("GPUCache", D::new().file("data_1")),
                                ),
                        ),
                )
                .dir(
                    ".cache",
                    D::new().dir(
                        "codex-runtimes",
                        D::new().dir("codex-primary-runtime", D::new().file("bin.dat")),
                    ),
                ),
        )
        .dir(
            "Backup",
            D::new().dir(
                ".codex",
                D::new()
                    .dir("sessions", D::new().file("work.dat"))
                    .dir("plugins", D::new()),
            ),
        )
        .dir("CLI", D::new().file("codex.exe"))
        .dir("散落", D::new().dir("Mods", D::new().file("未核实.dds")))
        .dir(
            "整合包",
            D::new().file("购买记录.pdf").dir(
                "XXMI-Endfield",
                D::new()
                    .file("XXMI Launcher Config.json")
                    .file("XXMI_Launcher.exe")
                    .dir("Resources", D::new())
                    .dir(
                        "资源",
                        D::new().dir("Mods", D::new().dir("测试", D::new().file("贴图.dds"))),
                    ),
            ),
        )
        .dir(
            "其他",
            D::new().dir(
                "扩展包",
                D::new()
                    .file("d3dx.ini")
                    .file("d3d11.dll")
                    .dir("ShaderFixes", D::new())
                    .dir("Mods", D::new().file("贴图.dds")),
            ),
        )
        .dir(
            "开发目录",
            D::new()
                .file("d3dx.ini")
                .file("d3d11.dll")
                .dir(".git", D::new())
                .dir("ShaderFixes", D::new())
                .dir("Mods", D::new().file("项目.dds")),
        )
        .dir(
            "新版",
            D::new().file("Spacelume.exe").file("portable.mode").dir(
                "Data",
                D::new().file("index.db").file("space.db").file("说明.pdf"),
            ),
        )
        .dir(
            "旧版",
            D::new().file("SpaceManager.exe").file("portable.mode").dir(
                "Data",
                D::new().file("index.db").file("space.db").file("说明.pdf"),
            ),
        )
        .dir(
            "同名",
            D::new()
                .file("portable.mode")
                .dir("Data", D::new().file("index.db").file("space.db")),
        )
        .dir("归档", D::new().file("备份.tar.zst"))
        .dir("报表", D::new().file("日期.tsv"))
}

#[test]
fn dedicated_codex_directories_and_app_identity() {
    let tree = dedicated_tree();
    let areas = test_areas(&tree, "User");
    let client = codex_client("OpenAI");
    let out = run(
        &tree,
        vec![client.clone(), codex_fake()],
        &CiMap::new(),
        Some(areas.clone()),
    );

    // D01：五个 Codex 专属目录都归到已核实包身份的 ChatGPT
    for rel in [
        "User\\.codex\\sessions\\work.dat",
        "User\\.codex\\plugins\\other\\assets\\icon.png",
        "User\\AppData\\Local\\OpenAI\\Codex\\bin\\codex.exe",
        "User\\AppData\\Roaming\\Codex\\web\\profile.db",
        "User\\.cache\\codex-runtimes\\codex-primary-runtime\\bin.dat",
    ] {
        let o = out.own(rel);
        assert_eq!(o.title, "ChatGPT", "{rel}");
        assert_eq!(o.owner, client.id, "{rel}");
        assert_eq!(o.category, CAT_APP, "{rel}");
    }
    let codex_dir = out.folder("User\\.codex");
    let b = codex_dir.boundary.as_ref().unwrap();
    assert_eq!(b.role, "本机工作数据");
    assert_eq!(
        b.reason,
        "已核实 OpenAI 桌面应用的包身份和当前显示名。沿用 Codex 目录的会话、配置和扩展可能也由命令行使用。"
    );
    // 同名备份和其他发布者的 ChatGPT 不误判；个人资料/扩展的角色细化
    assert_ne!(
        out.own("Backup\\.codex\\sessions\\work.dat").owner,
        client.id
    );
    assert_eq!(
        out.own("Backup\\.codex\\sessions\\work.dat").category,
        CAT_PENDING
    );
    assert_eq!(out.own("CLI\\codex.exe").category, CAT_PENDING);
    assert_eq!(
        out.folder("User\\.codex\\sessions")
            .boundary
            .as_ref()
            .unwrap()
            .role,
        "会话与用户资料"
    );
    assert_eq!(
        out.folder("User\\.codex\\plugins")
            .boundary
            .as_ref()
            .unwrap()
            .role,
        "扩展组件"
    );

    // 加入独立 Codex CLI 后：Codex 工作目录成为「桌面版与命令行的工作数据」共享；host 仍归桌面版
    let cli = Installed {
        id: "cli".to_owned(),
        publisher: "OpenAI".to_owned(),
        name: "Codex CLI".to_owned(),
        exe: format!("{ROOT}\\CLI\\codex.exe"),
        kind: "桌面应用".to_owned(),
        ..Installed::default()
    };
    let out2 = run(
        &tree,
        vec![client.clone(), codex_fake(), cli],
        &CiMap::new(),
        Some(areas.clone()),
    );
    let shared = out2.folder("User\\.codex").boundary.clone().unwrap();
    assert_eq!(shared.category, Kind::SHARED);
    assert_eq!(shared.role, "桌面版与命令行的工作数据");
    assert_eq!(
        shared.reason,
        "同时登记了桌面应用和独立 Codex CLI，公共配置与会话仅计一次。"
    );
    assert_eq!(
        shared.related,
        Ownership::merge_links(&[client.id.as_str(), "cli"])
    );
    assert!(shared.owner.starts_with("share:"));
    assert_eq!(
        out2.own("User\\AppData\\Local\\OpenAI\\Codex\\bin\\codex.exe")
            .owner,
        client.id
    );

    // 桌面版发布者变成「其他」→ 没有唯一桌面应用登记 → local-app:Codex
    let out3 = run(
        &tree,
        vec![codex_client("其他"), codex_fake()],
        &CiMap::new(),
        Some(areas),
    );
    let anon = out3.folder("User\\.codex").boundary.clone().unwrap();
    assert_eq!(anon.owner, "local-app:Codex");
    assert_eq!(anon.title, "Codex 工作数据");
    assert_eq!(
        anon.reason,
        "当前账户的 Codex 工作目录与专用组件。没有唯一的桌面应用登记。"
    );
    assert_ne!(
        out3.own("User\\.codex\\sessions\\work.dat").owner,
        client.id
    );
}

#[test]
fn dedicated_external_mods_and_manager_store() {
    let tree = dedicated_tree();
    let areas = test_areas(&tree, "User");
    let apps = vec![codex_client("OpenAI"), codex_fake()];
    let out = run(&tree, apps.clone(), &CiMap::new(), Some(areas.clone()));

    // D02：外置 Mod 整合包需要成套证据
    let mod_file = out.own("整合包\\XXMI-Endfield\\资源\\Mods\\测试\\贴图.dds");
    assert_eq!(mod_file.category, CAT_GAME);
    assert_eq!(mod_file.title, "终末地 Mod 整合包");
    assert_eq!(mod_file.role, "外置 Mod");
    assert_eq!(mod_file.related, "product:明日方舟：终末地");
    let mod_dir = out.folder("整合包\\XXMI-Endfield");
    assert_eq!(
        mod_dir.boundary.as_ref().unwrap().owner,
        format!("game-mod:{}", mod_dir.key)
    );
    assert_eq!(
        mod_dir.boundary.as_ref().unwrap().reason,
        "XXMI 启动程序、配置清单与资源目录同时存在，单独计量外置内容。"
    );
    assert!(mod_dir.protect);
    let generic = out.own("其他\\扩展包\\Mods\\贴图.dds");
    assert_eq!(generic.category, CAT_GAME);
    assert_eq!(generic.role, "外置 Mod");
    assert_eq!(generic.title, "扩展包 · 外置 Mod");
    assert_eq!(
        out.folder("其他\\扩展包").boundary.as_ref().unwrap().reason,
        "Mod、着色器目录与配套配置、运行组件同时存在，未指定游戏本体。"
    );
    assert_eq!(out.own("散落\\Mods\\未核实.dds").category, CAT_PENDING);
    // 污染保护：有 .git 的目录是工程，不是 Mod
    let project = out.own("开发目录\\Mods\\项目.dds");
    assert_eq!(project.category, CAT_PROJECT);
    assert_eq!(
        out.folder("开发目录").boundary.as_ref().unwrap().role,
        "开发工程"
    );
    assert_eq!(out.own("整合包\\购买记录.pdf").category, CAT_DOCS);

    // 去掉配置清单 → 外置 Mod 证据不完整 → 退回待确认；恢复后复归
    let mut broken = dedicated_tree();
    let xm = broken
        .dirs
        .get_mut("整合包")
        .unwrap()
        .dirs
        .get_mut("XXMI-Endfield")
        .unwrap();
    xm.files.retain(|f| f != "XXMI Launcher Config.json");
    let out_broken = run(&broken, apps.clone(), &CiMap::new(), Some(areas.clone()));
    assert_eq!(
        out_broken
            .own("整合包\\XXMI-Endfield\\资源\\Mods\\测试\\贴图.dds")
            .category,
        CAT_PENDING
    );
    let out_restored = run(
        &dedicated_tree(),
        apps.clone(),
        &CiMap::new(),
        Some(areas.clone()),
    );
    assert_eq!(
        out_restored
            .own("整合包\\XXMI-Endfield\\资源\\Mods\\测试\\贴图.dds")
            .category,
        CAT_GAME
    );

    // D03：管理器自身数据（锚点 / 便携证据 / 同名反例）
    let branded = out.own("新版\\Data\\index.db");
    assert_eq!(branded.owner, MANAGER_ID);
    assert_eq!(branded.title, "Spacelume");
    assert_eq!(branded.category, CAT_APP);
    assert_eq!(branded.role, "其他数据目录");
    assert_eq!(
        branded.reason,
        "已核实安装数据位置或便携程序、模式文件和配套数据库。只计索引和记录，不读取数据库内容。"
    );
    let installed = out.own("User\\AppData\\Local\\YHMX\\SpaceManager\\index.db");
    assert_eq!(installed.owner, MANAGER_ID);
    assert_eq!(installed.title, "Spacelume");
    let portable = out.own("旧版\\Data\\index.db");
    assert_eq!(portable.owner, MANAGER_ID);
    assert_eq!(portable.title, "Spacelume");
    let fake = out.own("同名\\Data\\index.db");
    assert_eq!(fake.category, CAT_PENDING);
    assert_eq!(out.own("旧版\\Data\\说明.pdf").category, CAT_DOCS);
    assert_eq!(out.own("新版\\Data\\说明.pdf").category, CAT_DOCS);
    assert_eq!(out.own("报表\\日期.tsv").category, CAT_DOCS);
    assert_eq!(out.own("归档\\备份.tar.zst").category, CAT_ARCHIVE);
    assert!(out.folder("旧版\\Data").manager_store);
    assert!(out.folder("旧版\\Data").protect);

    // 去掉 portable.mode → 无证据；恢复后重新归管理器
    let mut no_flag = dedicated_tree();
    let sd = no_flag.dirs.get_mut("旧版").unwrap();
    sd.files.retain(|f| f != "portable.mode");
    let out_no_flag = run(&no_flag, apps.clone(), &CiMap::new(), Some(areas.clone()));
    assert_eq!(
        out_no_flag.own("旧版\\Data\\index.db").category,
        CAT_PENDING
    );
    let out_back = run(&dedicated_tree(), apps, &CiMap::new(), Some(areas));
    assert_eq!(out_back.own("旧版\\Data\\index.db").owner, MANAGER_ID);
}
