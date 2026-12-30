//! 已核实伴随：证据查询、锚点、正则式目录名与 Unity 规则。

use crate::model::ci::CiMap;

use super::super::kind::Kind;
use super::common::*;

// ---------------------------------------------------------------------------
// 已核实伴随：证据查询、锚点、正则式目录名、Unity 规则
// ---------------------------------------------------------------------------

#[test]
fn verified_companions_use_evidence_anchors_and_patterns() {
    let hex32 = "0123456789abcdef0123456789abcdef".to_owned();
    let hex16 = "0123456789abcdef".to_owned();
    let tree = D::new()
        .dir(
            "Users",
            D::new().dir(
                "Alice",
                D::new().dir(
                    "AppData",
                    D::new().dir(
                        "Local",
                        D::new()
                            .dir(
                                "Microsoft",
                                D::new().dir(
                                    "Windows",
                                    D::new().dir(
                                        "Explorer",
                                        D::new().files(&["iconcache_16.db", "thumbcache_256.db"]),
                                    ),
                                ),
                            )
                            .dir(
                                "D3DSCache",
                                D::new().dir(&hex16, D::new().files(&["shader.idx", "shader.val"])),
                            )
                            .dir(
                                "NVIDIA",
                                D::new().dir(
                                    "GLCache",
                                    D::new().dir(
                                        &hex32,
                                        D::new().dir(
                                            &hex16,
                                            D::new().files(&["shaders.toc", "shaders.bin"]),
                                        ),
                                    ),
                                ),
                            )
                            .dir(
                                "JetBrains",
                                D::new().dir(
                                    "PyCharm2024.1",
                                    D::new()
                                        .dir("LocalHistory", D::new().file("change.storage"))
                                        .dir("index", D::new().file("idx"))
                                        .dir("caches", D::new().file("c")),
                                ),
                            )
                            .dir(
                                "antigravity-updater",
                                D::new().file("installer.exe").dir(
                                    "pending",
                                    D::new().files(&["update-info.json", "Antigravity-x64.exe"]),
                                ),
                            ),
                    ),
                ),
            ),
        )
        .dir(
            "UnityGame",
            D::new()
                .file("UnityPlayer.dll")
                .file("GameAssembly.dll")
                .file("MyGame.exe")
                .dir(
                    "MyGame_Data",
                    D::new().file("boot.config").file("globalgamemanagers"),
                ),
        )
        .dir(
            "BadUnity",
            D::new()
                .file("UnityPlayer.dll")
                .file("GameAssembly.dll")
                .file("MyGame.exe")
                .dir("MyGame_Data", D::new().file("boot.config")),
        );
    let apps = vec![
        app(
            "app:ag",
            "Antigravity",
            "Google",
            "Antigravity\\Antigravity.exe",
            "桌面应用",
        ),
        app(
            "app:pycharm",
            "PyCharm",
            "JetBrains",
            "PyCharm\\PyCharm.exe",
            "桌面应用",
        ),
        app(
            "app:nv",
            "NVIDIA 图形驱动程序 560.94",
            "NVIDIA Corporation",
            "NVIDIA\\installer.exe",
            "桌面应用",
        ),
    ];
    let areas = test_areas(&tree, "Users\\Alice");
    let out = run(&tree, apps, &CiMap::new(), Some(areas));

    // 独立 Unity 应用：主程序 + 同名 _Data + UnityPlayer + GameAssembly + 证据文件
    let unity_dir = out.folder("UnityGame");
    let ub = unity_dir.boundary.as_ref().unwrap();
    assert_eq!(ub.category, CAT_APP);
    assert_eq!(ub.title, "MyGame");
    assert_eq!(ub.role, "独立 Unity 应用");
    assert_eq!(
        ub.reason,
        "核实依据 · 独立主程序、同名资源树、运行库、引擎配置与发布结构。未推断作品类型"
    );
    assert!(unity_dir.protect);
    let ugame = out.own("UnityGame\\MyGame.exe");
    assert_eq!(ugame.category, CAT_APP);
    assert_eq!(ugame.title, "MyGame");
    assert!(ugame.owner.starts_with("unity:"));
    // 证据不全（缺 globalgamemanagers）→ 不认
    assert!(out.folder("BadUnity").boundary.is_none());
    assert_eq!(out.own("BadUnity\\MyGame.exe").category, CAT_PENDING);

    // 资源管理器图标/缩略图数据库锚点
    let icon =
        out.own("Users\\Alice\\AppData\\Local\\Microsoft\\Windows\\Explorer\\iconcache_16.db");
    assert_eq!(icon.category, Kind::SYSTEM);
    assert_eq!(icon.title, "文件资源管理器");
    assert_eq!(icon.owner, "system:explorer");
    assert_eq!(icon.role, "图标与缩略图索引");
    assert!(
        out.folder("Users\\Alice\\AppData\\Local\\Microsoft\\Windows\\Explorer")
            .protect
    );

    // Direct3D：D3DSCache 锚点下、目录名 ≥8 字符、含 .idx 与同名 .val 配对
    let d3d = out.folder(&format!("Users\\Alice\\AppData\\Local\\D3DSCache\\{hex16}"));
    let db = d3d.boundary.as_ref().unwrap();
    assert_eq!(db.category, Kind::SYSTEM);
    assert_eq!(db.title, "Direct3D");
    assert_eq!(db.owner, "system:d3d-shaders");
    assert_eq!(db.role, "着色器缓存（只读）");
    assert_eq!(
        db.reason,
        "核实依据 · 本机 D3DSCache 专用位置和配对索引。保留"
    );
    assert!(d3d.protect);
    let shader = out.own(&format!(
        "Users\\Alice\\AppData\\Local\\D3DSCache\\{hex16}\\shader.idx"
    ));
    assert_eq!(shader.category, Kind::SYSTEM);
    assert_eq!(shader.title, "Direct3D");
    assert_eq!(shader.role, "着色器缓存（只读）");
    assert_eq!(shader.owner, "system:d3d-shaders");

    // NVIDIA OpenGL 缓存：16 位 hex 目录（父为 32 位 hex，祖为上登记的 GLCache），.toc + 同名 .bin 配对；
    // 该规则默认 installed=true：必须有登记的 NVIDIA 图形驱动程序才会认
    let gl = out.folder(&format!(
        "Users\\Alice\\AppData\\Local\\NVIDIA\\GLCache\\{hex32}\\{hex16}"
    ));
    let gb = gl.boundary.as_ref().unwrap();
    assert_eq!(gb.category, CAT_APP);
    // 显示名取已登记应用名（带版本号），不是标签名
    assert_eq!(gb.title, "NVIDIA 图形驱动程序 560.94");
    assert_eq!(gb.owner, "app:nv");
    assert_eq!(gb.role, "着色器缓存（只读）");
    assert_eq!(
        gb.reason,
        "核实依据 · 显卡驱动登记与已知 OpenGL 缓存的索引和数据配对"
    );
    assert!(gl.protect);
    assert_eq!(
        out.own(&format!(
            "Users\\Alice\\AppData\\Local\\NVIDIA\\GLCache\\{hex32}\\{hex16}\\shaders.toc"
        ))
        .category,
        CAT_APP
    );

    // JetBrains 版本目录（PyCharm 已登记）+ LocalHistory/index/caches
    let py = out.folder("Users\\Alice\\AppData\\Local\\JetBrains\\PyCharm2024.1");
    let pb = py.boundary.as_ref().unwrap();
    assert_eq!(pb.category, CAT_APP);
    assert_eq!(pb.title, "PyCharm");
    assert_eq!(pb.owner, "app:pycharm");
    assert_eq!(pb.role, "开发工具索引与本地历史");
    assert_eq!(
        pb.reason,
        "核实依据 · PyCharm 登记、版本化位置、历史与 Python 索引。保留恢复资料"
    );
    assert!(py.protect);
    let hist = out.own(
        "Users\\Alice\\AppData\\Local\\JetBrains\\PyCharm2024.1\\LocalHistory\\change.storage",
    );
    assert_eq!(hist.category, CAT_APP);
    assert_eq!(hist.title, "PyCharm");

    // Antigravity 更新器：installer.exe + pending + 两处证据文件
    let ag = out.folder("Users\\Alice\\AppData\\Local\\antigravity-updater");
    let ab = ag.boundary.as_ref().unwrap();
    assert_eq!(ab.category, CAT_APP);
    assert_eq!(ab.title, "Antigravity");
    assert_eq!(ab.owner, "app:ag");
    assert_eq!(ab.role, "更新与回滚组件");
    assert_eq!(
        ab.reason,
        "核实依据 · 产品登记、安装器和专用更新包并存，未判断更新任务结束"
    );
    assert!(ag.protect);
    let payload =
        out.own("Users\\Alice\\AppData\\Local\\antigravity-updater\\pending\\Antigravity-x64.exe");
    assert_eq!(payload.category, CAT_APP);
    assert_eq!(payload.title, "Antigravity");
}
