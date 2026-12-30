//! `companion` 的目录结构规则表（私有子模块）：把顺序条件链拆成
//! 「纯条件判定函数 + 有序函数表」。每条规则自行返回命中动作，按 [`RULES`] 顺序调用，第一条命中
//! 即停，保持匹配优先级与条件短路顺序不变。
//!
//! 特殊规则（`Temp`、`Package Cache`、`WorkBuddy Files`）不走 `link_companion`，分别用
//! [`CompanionAction`] 的独立变体表示，由 `companion_data.rs` 的 `apply_companion_action` 执行。

use crate::classify::ownership::IndexedChild;
use crate::classify::util::version_try_parse;
use crate::classify::verified_companions::ClassificationAreas;
use crate::model::ci::{ci_eq, contains_ci, starts_with_ci};
use crate::model::paths;

/// 判定规则所需的只读目录事实（入参：当前目录名 `name`、父目录名 `ancestor`、父目录完整路径
/// `parent_path`、当前目录完整路径 `path`、直接子项 `rows` 与位置区域 `areas`）。
pub(super) struct CompanionFacts<'a> {
    name: &'a str,
    ancestor: &'a str,
    parent_path: &'a str,
    path: &'a str,
    rows: &'a [IndexedChild],
    areas: &'a ClassificationAreas,
}

impl<'a> CompanionFacts<'a> {
    /// 构造只读事实视图。
    pub(super) fn new(
        name: &'a str,
        ancestor: &'a str,
        parent_path: &'a str,
        path: &'a str,
        rows: &'a [IndexedChild],
        areas: &'a ClassificationAreas,
    ) -> Self {
        Self {
            name,
            ancestor,
            parent_path,
            path,
            rows,
            areas,
        }
    }

    /// 当前目录名忽略大小写等于 `value`。
    fn is(&self, value: &str) -> bool {
        ci_eq(self.name, value)
    }

    /// 父目录名忽略大小写等于 `value`。
    fn parent_is(&self, value: &str) -> bool {
        ci_eq(self.ancestor, value)
    }

    /// 直接子项中存在同名目录（忽略大小写）。
    fn folder(&self, leaf: &str) -> bool {
        self.rows.iter().any(|c| c.folder && ci_eq(&c.name, leaf))
    }

    /// 直接子项中存在同名文件（忽略大小写）。
    fn file(&self, leaf: &str) -> bool {
        self.rows.iter().any(|c| !c.folder && ci_eq(&c.name, leaf))
    }

    /// 当前完整路径忽略大小写包含 `area`。
    fn within(&self, area: &str) -> bool {
        contains_ci(self.path, area)
    }
}

/// 命中规则后的动作：普通规则转调 `link_companion`；三条特殊规则直接 `identify`。
pub(super) enum CompanionAction {
    /// 普通伴随规则：转调 `link_companion`，`protect` 恒为 `true`。
    Link {
        product: &'static str,
        role: &'static str,
        evidence: &'static str,
        require_installed: bool,
    },
    /// 游戏库规则：转调 `link_game`，产出 `Kind::GAME` 并归属对应产品（不可用 `link_companion` 的 `APP`）。
    Game {
        product: &'static str,
        role: &'static str,
        evidence: &'static str,
        require_installed: bool,
    },
    /// 当前账户临时目录：`identify(Kind::SYSTEM, "system:temp", ...)` 并置 `protect = true`。
    Temp,
    /// 公共 `Package Cache`：`identify(Kind::SYSTEM, "system:package-cache", ...)` 并置 `protect = true`。
    PackageCache,
    /// `WorkBuddy Files` 工作区：`identify(Kind::PROJECT, ...)` 并附 `WorkBuddy` 应用。
    WorkbuddyWorkspace,
}

/// 构造普通规则动作；入参为产品键、角色、证据与 `require_installed`。
fn link_action(
    product: &'static str,
    role: &'static str,
    evidence: &'static str,
    require_installed: bool,
) -> CompanionAction {
    CompanionAction::Link {
        product,
        role,
        evidence,
        require_installed,
    }
}

/// 构造游戏库规则动作；入参语义同 [`link_action`]，执行时类别为 `Kind::GAME`。
fn game_action(
    product: &'static str,
    role: &'static str,
    evidence: &'static str,
    require_installed: bool,
) -> CompanionAction {
    CompanionAction::Game {
        product,
        role,
        evidence,
        require_installed,
    }
}

/// 有序规则表：逐条求值，第一条命中即返回其动作（不再看后续规则）。
pub(super) const RULES: &[fn(&CompanionFacts<'_>) -> Option<CompanionAction>] = &[
    is_account_temp,
    is_ms_playwright,
    is_hyp_mihoyo,
    is_deepseek_updater,
    is_whalechat_data,
    is_microsoft_office,
    is_nvidia_app_components,
    is_lenovo_device_center,
    is_google_chrome,
    is_microsoft_edge,
    is_google_updater,
    is_nvidia_shader_cache,
    is_nvidia_app_update_framework,
    is_nvidia_ngx_models,
    is_doubao_work,
    is_antigravity_data,
    is_whisper_models,
    is_dotnet_runtime,
    is_wsl_components,
    is_windows_package_cache,
    is_wegame_data,
    is_qqmusic_app_data,
    is_wps_office_components,
    is_fenbi_student,
    is_mtool,
    is_maante_portable,
    is_wechat_files,
    is_xwechat_files,
    is_tencent_files,
    is_qqnt_version,
    is_qqmusic_cache,
    is_davinci_shared_support,
    is_davinci_app,
    is_nodejs_runtime,
    is_pnpm_store,
    is_gradle_data,
    is_huggingface_cache,
    is_workbuddy_data,
    is_deepseek_harness_data,
    is_workbuddy_models,
    is_workbuddy_workspace,
    is_pycharm_data,
    is_blender_app,
    is_asus_armoury_crate,
    is_rockstar_games_client,
    is_ea_client_components,
    is_netease_uu_data,
    is_hikari_field_games,
    is_qmt_trading_terminal,
];

/// 匹配当前账户临时目录（`Temp` 且父目录为本地 AppData 或自身为 temp）；入参 `f` 为只读事实。
fn is_account_temp(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("Temp")
        && (paths::same(f.parent_path, &f.areas.local)
            || paths::same(f.path, f.areas.temp.trim_end_matches('\\')))
    {
        return Some(CompanionAction::Temp);
    }
    None
}

/// 匹配 `ms-playwright`：父目录为本地 AppData、含 `.links` 目录及 chromium/firefox/webkit 版本目录；
/// 入参 `f` 为只读事实。
fn is_ms_playwright(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("ms-playwright")
        && paths::same(f.parent_path, &f.areas.local)
        && f.folder(".links")
        && f.rows.iter().any(|x| {
            x.folder
                && (starts_with_ci(&x.name, "chromium-")
                    || starts_with_ci(&x.name, "firefox-")
                    || starts_with_ci(&x.name, "webkit-"))
        })
    {
        return Some(link_action(
            "Playwright",
            "浏览器运行环境",
            "Playwright 浏览器与本地依赖目录",
            false,
        ));
    }
    None
}

/// 匹配 `HYP`：父目录 `miHoYo`、路径位于 Roaming 且至少有一个子目录；入参 `f` 为只读事实。
fn is_hyp_mihoyo(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("HYP")
        && f.parent_is("miHoYo")
        && f.within("\\AppData\\Roaming\\miHoYo\\")
        && f.rows.iter().any(|c| c.folder)
    {
        return Some(link_action(
            "米哈游启动器",
            "平台组件",
            "米哈游启动器漫游资料及登记",
            true,
        ));
    }
    None
}

/// 匹配 DeepSeek Harness 更新目录 `@deepseek-aidsh-desktop-updater`：父目录为本地 AppData、
/// 含 `installer.exe` 文件与 `pending` 目录；入参 `f` 为只读事实。
fn is_deepseek_updater(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("@deepseek-aidsh-desktop-updater")
        && paths::same(f.parent_path, &f.areas.local)
        && f.file("installer.exe")
        && f.folder("pending")
    {
        return Some(link_action(
            "DeepSeek Harness",
            "更新包",
            "本机 DeepSeek Harness 更新程序与暂存包",
            true,
        ));
    }
    None
}

/// 匹配 `WhaleChat`：父目录为本地 AppData 且含 `WebView`、`media` 目录；入参 `f` 为只读事实。
fn is_whalechat_data(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("WhaleChat")
        && paths::same(f.parent_path, &f.areas.local)
        && f.folder("WebView")
        && f.folder("media")
    {
        return Some(link_action(
            "WhaleChat",
            "本机工作数据",
            "应用专用 WebView 与媒体资料目录，个人数据只读保护",
            false,
        ));
    }
    None
}

/// 匹配 Microsoft Office 的 `Office`：父目录 `Microsoft`、位于 Local 且含 `SolutionPackages`、
/// `16.0` 目录；入参 `f` 为只读事实。
fn is_microsoft_office(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("Office")
        && f.parent_is("Microsoft")
        && f.within("\\AppData\\Local\\Microsoft\\")
        && f.folder("SolutionPackages")
        && f.folder("16.0")
    {
        return Some(link_action(
            "Microsoft Office",
            "扩展组件",
            "Office 版本目录和解决方案包",
            false,
        ));
    }
    None
}

/// 匹配 `NVIDIA App` 组件目录：父目录 `NVIDIA Corporation`，含 CEF 组件或 `CefCache` + `NvAccount`；
/// 入参 `f` 为只读事实。
fn is_nvidia_app_components(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("NVIDIA App")
        && f.parent_is("NVIDIA Corporation")
        && ((f.folder("CEF")
            && (f.folder("NvContainer") || f.folder("NvBackend") || f.folder("MessageBus")))
            || (f.folder("CefCache") && f.folder("NvAccount")))
    {
        return Some(link_action(
            "NVIDIA App",
            "应用数据",
            "NVIDIA App 组件与已安装客户端",
            true,
        ));
    }
    None
}

/// 匹配联想 `Lenovo` 设备中心：父目录为公共或本地 AppData 且含 `ImController`、`devicecenter`；
/// 入参 `f` 为只读事实。
fn is_lenovo_device_center(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("Lenovo")
        && (paths::same(f.parent_path, &f.areas.common)
            || paths::same(f.parent_path, &f.areas.local))
        && f.folder("ImController")
        && f.folder("devicecenter")
    {
        return Some(link_action(
            "Lenovo 设备服务",
            "设备组件",
            "联想设备中心及硬件管理组件",
            false,
        ));
    }
    None
}

/// 匹配 Chrome 的 `User Data`：父目录 `Google`、位于 Local；入参 `f` 为只读事实。
fn is_google_chrome(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("Chrome")
        && f.parent_is("Google")
        && f.within("\\AppData\\Local\\Google\\")
        && f.folder("User Data")
    {
        return Some(link_action(
            "Google Chrome",
            "用户资料",
            "Chrome 专属配置、资料与浏览器状态",
            false,
        ));
    }
    None
}

/// 匹配 Edge 的 `User Data`：父目录 `Microsoft`、位于 Local；入参 `f` 为只读事实。
fn is_microsoft_edge(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("Edge")
        && f.parent_is("Microsoft")
        && f.within("\\AppData\\Local\\Microsoft\\")
        && f.folder("User Data")
    {
        return Some(link_action(
            "Microsoft Edge",
            "用户资料",
            "Edge 专属配置、资料与浏览器状态",
            false,
        ));
    }
    None
}

/// 匹配 `GoogleUpdater`：父目录 `Google`、位于 Local 或 Program Files (x86) 且含版本号子目录；
/// 入参 `f` 为只读事实。
fn is_google_updater(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("GoogleUpdater")
        && f.parent_is("Google")
        && (f.within("\\AppData\\Local\\Google\\") || f.within("\\Program Files (x86)\\Google\\"))
        && f.rows
            .iter()
            .any(|c| c.folder && version_try_parse(&c.name))
    {
        return Some(link_action(
            "Google 更新服务",
            "更新组件",
            "Google 版本化更新服务",
            false,
        ));
    }
    None
}

/// 匹配 NVIDIA 着色器/图形缓存目录（`DXCache`/`GLCache`/`ComputeCache`/`OptixCache`）：父目录 `NVIDIA`、
/// 位于本地 AppData/LocalLow 且含驱动缓存扩展名文件；入参 `f` 为只读事实。
fn is_nvidia_shader_cache(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if (f.is("DXCache") || f.is("GLCache") || f.is("ComputeCache") || f.is("OptixCache"))
        && f.parent_is("NVIDIA")
        && (paths::under(f.path, &f.areas.local)
            || f.within("\\AppData\\LocalLow\\NVIDIA\\")
            || f.within("\\AppData\\Local\\NVIDIA\\"))
        && f.rows.iter().any(|x| {
            !x.folder
                && matches!(
                    paths::extension(&x.name).to_ascii_lowercase().as_str(),
                    ".nvph" | ".bin" | ".toc" | ".nvgl" | ".nvcache" | ".nvdrs"
                )
        })
    {
        return Some(link_action(
            "NVIDIA 图形驱动程序",
            "着色器缓存（只读）",
            "NVIDIA 本地驱动目录与图形缓存文件结构吻合",
            false,
        ));
    }
    None
}

/// 匹配 `NVIDIA App` 更新框架：父目录 `NVIDIA Corporation`、含 `UpdateFramework` 且位于公共 AppData；
/// 入参 `f` 为只读事实。
fn is_nvidia_app_update_framework(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("NVIDIA App")
        && f.parent_is("NVIDIA Corporation")
        && f.folder("UpdateFramework")
        && paths::under(f.path, &f.areas.common)
    {
        return Some(link_action(
            "NVIDIA App",
            "驱动更新组件",
            "NVIDIA 官方更新框架及安装登记",
            true,
        ));
    }
    None
}

/// 匹配 `NGX` 下的 `models`：父目录 `NGX`、路径位于 ProgramData NVIDIA NGX；入参 `f` 为只读事实。
fn is_nvidia_ngx_models(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("models") && f.parent_is("NGX") && f.within("\\ProgramData\\NVIDIA\\NGX\\") {
        return Some(link_action(
            "NVIDIA 图形驱动程序",
            "模型资源",
            "NVIDIA NGX 专用模型目录",
            true,
        ));
    }
    None
}

/// 匹配 `DoubaoWork`：含 `Application` 与 `User Data` 目录；入参 `f` 为只读事实。
fn is_doubao_work(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("DoubaoWork") && f.folder("Application") && f.folder("User Data") {
        return Some(link_action(
            "豆包工作",
            "应用数据",
            "豆包工作客户端与独立用户数据",
            true,
        ));
    }
    None
}

/// 匹配 `Antigravity` 的 `antigravity` 目录：父目录 `.gemini` 且含 `brain`、`conversations`；
/// 入参 `f` 为只读事实。
fn is_antigravity_data(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("antigravity")
        && f.parent_is(".gemini")
        && f.folder("brain")
        && f.folder("conversations")
    {
        return Some(link_action(
            "Antigravity",
            "本机工作数据",
            "Antigravity 会话与工作目录，个人资料只读保护",
            false,
        ));
    }
    None
}

/// 匹配 Whisper 的 `whisper`：父目录 `.cache` 且含 `models--` 前缀目录；入参 `f` 为只读事实。
fn is_whisper_models(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("whisper")
        && f.parent_is(".cache")
        && f.rows
            .iter()
            .any(|x| x.folder && starts_with_ci(&x.name, "models--"))
    {
        return Some(link_action(
            "Whisper",
            "模型资源",
            "语音识别的本机模型缓存",
            false,
        ));
    }
    None
}

/// 匹配 .NET 运行时目录（`dotnet`/`.dotnet`）：含 `dotnet.exe`、`host`、`shared`；入参 `f` 为只读事实。
fn is_dotnet_runtime(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if (f.is("dotnet") || f.is(".dotnet"))
        && f.file("dotnet.exe")
        && f.folder("host")
        && f.folder("shared")
    {
        return Some(link_action(
            "Microsoft .NET",
            "开发运行环境",
            ".NET 主程序、宿主及共享运行库",
            false,
        ));
    }
    None
}

/// 匹配 WSL 组件目录：父目录为 `Program Files`/`Program Files (x86)`，含 `wsl.exe` 与
/// `wslservice.exe` 或 `wslg.exe`；入参 `f` 为只读事实。
fn is_wsl_components(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("WSL")
        && (f.parent_is("Program Files") || f.parent_is("Program Files (x86)"))
        && f.file("wsl.exe")
        && (f.file("wslservice.exe") || f.file("wslg.exe"))
    {
        return Some(link_action(
            "Windows Subsystem for Linux",
            "系统组件",
            "WSL 程序与服务组件",
            false,
        ));
    }
    None
}

/// 匹配 Windows `Package Cache`：父目录为公共 AppData 且含 `{` 开头的子目录；入参 `f` 为只读事实。
fn is_windows_package_cache(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("Package Cache")
        && paths::same(f.parent_path, &f.areas.common)
        && f.rows.iter().any(|x| x.folder && x.name.starts_with('{'))
    {
        return Some(CompanionAction::PackageCache);
    }
    None
}

/// 匹配 `WeGame`：父目录 `Tencent`、含 `config` 与 `CloudGame` 或 `login_pic`；入参 `f` 为只读事实。
fn is_wegame_data(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("WeGame")
        && f.parent_is("Tencent")
        && f.folder("config")
        && (f.folder("CloudGame") || f.folder("login_pic"))
    {
        return Some(link_action(
            "WeGame",
            "应用数据",
            "游戏平台配置与运行组件",
            true,
        ));
    }
    None
}

/// 匹配 QQ 音乐安装数据 `QQMusic`：父目录 `Tencent`、含 `mmkv` 与 `Pic` 或 `log`；入参 `f` 为只读事实。
fn is_qqmusic_app_data(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("QQMusic")
        && f.parent_is("Tencent")
        && f.folder("mmkv")
        && (f.folder("Pic") || f.folder("log"))
    {
        return Some(link_action(
            "QQ音乐",
            "应用数据",
            "腾讯音乐本机配置与组件",
            true,
        ));
    }
    None
}

/// 匹配 `wps`：父目录 `Kingsoft` 且含 `addons`、`startup`；入参 `f` 为只读事实。
fn is_wps_office_components(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("wps") && f.parent_is("Kingsoft") && f.folder("addons") && f.folder("startup") {
        return Some(link_action(
            "WPS Office",
            "扩展组件",
            "金山办公启动与插件结构",
            true,
        ));
    }
    None
}

/// 匹配粉笔 `fenbi-student`：含 `fenbi-student.exe` 文件与 `resources` 目录；入参 `f` 为只读事实。
fn is_fenbi_student(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("fenbi-student") && f.file("fenbi-student.exe") && f.folder("resources") {
        return Some(link_action(
            "粉笔",
            "应用本体",
            "粉笔主程序与配套资源",
            false,
        ));
    }
    None
}

/// 匹配 MTool 的 `Tool`：父目录 `MTool`、含 `MTool.exe` 文件与 `loaders` 目录；入参 `f` 为只读事实。
fn is_mtool(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("Tool") && f.parent_is("MTool") && f.file("MTool.exe") && f.folder("loaders") {
        return Some(link_action(
            "MTool",
            "应用本体",
            "独立工具及其运行环境",
            false,
        ));
    }
    None
}

/// 匹配 `MaaNTE-` 前缀目录且含 `MaaNTE.exe` 与 `maafw`；入参 `f` 为只读事实。
fn is_maante_portable(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if starts_with_ci(f.name, "MaaNTE-") && f.file("MaaNTE.exe") && f.folder("maafw") {
        return Some(link_action(
            "MaaNTE",
            "便携应用",
            "压缩包解出的独立主程序和配套运行环境",
            false,
        ));
    }
    None
}

/// 匹配微信自定义存储目录 `WeChat Files`（固定目录名，忽略大小写，父目录不限）；
/// 仅在目录判定时调用，文件条目不进入规则表；入参 `f` 为只读事实。
fn is_wechat_files(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("WeChat Files") {
        return Some(link_action(
            "微信",
            "聊天与用户资料",
            "微信自定义存储目录，聊天与用户资料只读保护",
            true,
        ));
    }
    None
}

/// 匹配微信账户目录 `xwechat_files`：含 `all_users` 与 `wxid_` 前缀目录；入参 `f` 为只读事实。
fn is_xwechat_files(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("xwechat_files")
        && f.folder("all_users")
        && f.rows
            .iter()
            .any(|x| x.folder && starts_with_ci(&x.name, "wxid_"))
    {
        return Some(link_action(
            "微信",
            "聊天与用户资料",
            "微信账户数据结构，个人资料只读保护",
            true,
        ));
    }
    None
}

/// 匹配 QQ 自定义存储目录 `Tencent Files`（固定目录名，忽略大小写，父目录不限，
/// 不再依赖子目录结构；既有 `QQ Files\Tencent Files` 同样命中）；
/// 仅在目录判定时调用，文件条目不进入规则表；入参 `f` 为只读事实。
fn is_tencent_files(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("Tencent Files") {
        return Some(link_action(
            "QQ",
            "聊天与用户资料",
            "QQ 自定义存储目录，聊天与用户资料只读保护",
            true,
        ));
    }
    None
}

/// 匹配 QQNT 版本目录：父目录 `versions` 且含 `QQNT.dll` 文件与 `resources` 目录；入参 `f` 为只读事实。
fn is_qqnt_version(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.parent_is("versions") && f.file("QQNT.dll") && f.folder("resources") {
        return Some(link_action("QQ", "版本组件", "QQNT 主组件和配套资源", true));
    }
    None
}

/// 匹配 QQ 音乐缓存 `QQMusicCache`：含 `downloadproxyNew` 与 `QQMusicPicture`/`WebkitCache`/`VideoCache`；
/// 入参 `f` 为只读事实。
fn is_qqmusic_cache(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("QQMusicCache")
        && f.folder("downloadproxyNew")
        && (f.folder("QQMusicPicture") || f.folder("WebkitCache") || f.folder("VideoCache"))
    {
        return Some(link_action(
            "QQ音乐",
            "音乐缓存候选",
            "QQ 音乐专用组件与目录结构。歌曲、离线媒体和未知内容分别核对。",
            true,
        ));
    }
    None
}

/// 匹配 DaVinci 共享支持目录：父目录 `DaVinci-Shared`、名 `Support` 且含 `plugins`、`Extras`；
/// 入参 `f` 为只读事实。
fn is_davinci_shared_support(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.parent_is("DaVinci-Shared") && f.is("Support") && f.folder("plugins") && f.folder("Extras")
    {
        return Some(link_action(
            "DaVinci Resolve",
            "共享支持组件",
            "DaVinci 专用支持目录与插件、附加组件",
            true,
        ));
    }
    None
}

/// 匹配 DaVinci Resolve 应用本体：含 `Resolve.exe` 与 `Plugins`，并有 `Electron` 目录或
/// `libaf.dll` 文件；入参 `f` 为只读事实。
fn is_davinci_app(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.file("Resolve.exe") && f.folder("Plugins") && (f.folder("Electron") || f.file("libaf.dll"))
    {
        return Some(link_action(
            "DaVinci Resolve",
            "应用本体",
            "Resolve 主程序及配套插件、运行库",
            false,
        ));
    }
    None
}

/// 匹配 Node.js 目录 `nodejs`：含 `node.exe`、`node_modules` 与 `npm.cmd` 或 `npx.cmd`；
/// 入参 `f` 为只读事实。
fn is_nodejs_runtime(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("nodejs")
        && f.file("node.exe")
        && f.folder("node_modules")
        && (f.file("npm.cmd") || f.file("npx.cmd"))
    {
        return Some(link_action(
            "Node.js",
            "开发运行环境",
            "Node.js 可执行文件、包管理器和依赖目录",
            false,
        ));
    }
    None
}

/// 匹配 pnpm 版本化存储：父目录 `.pnpm-store`、名以 `v` 开头且其余为数字，并有 `files` 或 `index`；
/// 入参 `f` 为只读事实。
fn is_pnpm_store(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.parent_is(".pnpm-store")
        && f.name.len() >= 2
        && f.name.starts_with('v')
        && f.name[1..].bytes().all(|b| b.is_ascii_digit())
        && (f.folder("files") || f.folder("index"))
    {
        return Some(link_action(
            "pnpm",
            "依赖包存储",
            "pnpm 版本化公共依赖目录",
            false,
        ));
    }
    None
}

/// 匹配 Gradle 目录 `.gradle`：含 `caches` 与 `wrapper` 或 `daemon`；入参 `f` 为只读事实。
fn is_gradle_data(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is(".gradle") && f.folder("caches") && (f.folder("wrapper") || f.folder("daemon")) {
        return Some(link_action(
            "Gradle",
            "开发运行环境",
            "Gradle 版本管理和本地依赖结构",
            false,
        ));
    }
    None
}

/// 匹配 Hugging Face 缓存 `huggingface`：父目录 `.cache` 且含 `hub` 或 `xet`；入参 `f` 为只读事实。
fn is_huggingface_cache(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("huggingface") && f.parent_is(".cache") && (f.folder("hub") || f.folder("xet")) {
        return Some(link_action(
            "Hugging Face",
            "模型资源",
            "专用模型仓库目录，可能含本机唯一的模型数据",
            false,
        ));
    }
    None
}

/// 匹配 `.workbuddy` 本机工作目录：含 `sessions` 与 `app` 或 `skills`；入参 `f` 为只读事实。
fn is_workbuddy_data(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is(".workbuddy") && f.folder("sessions") && (f.folder("app") || f.folder("skills")) {
        return Some(link_action(
            "WorkBuddy",
            "本机工作数据",
            "WorkBuddy 本机工作目录和会话，个人资料只读保护",
            false,
        ));
    }
    None
}

/// 匹配 `.dsh`（DeepSeek Harness）本机工作目录：含 `profiles`、`sessions`、`plugins` 三个子目录；
/// 入参 `f` 为只读事实。
fn is_deepseek_harness_data(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is(".dsh") && f.folder("profiles") && f.folder("sessions") && f.folder("plugins") {
        return Some(link_action(
            "DeepSeek Harness",
            "本机工作数据",
            "DeepSeek Harness 账户与扩展位置，个人资料只读保护",
            true,
        ));
    }
    None
}

/// 匹配 `WorkBuddy` 前缀的模型目录：含 `llm-models` 与 `whisper-models` 或 `mt-models`；
/// 入参 `f` 为只读事实。
fn is_workbuddy_models(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if starts_with_ci(f.name, "WorkBuddy")
        && f.folder("llm-models")
        && (f.folder("whisper-models") || f.folder("mt-models"))
    {
        return Some(link_action(
            "WorkBuddy",
            "模型资源",
            "WorkBuddy 语言与转录模型目录",
            true,
        ));
    }
    None
}

/// 匹配 `WorkBuddy Files` 下的 `.workbuddy` 工作区（目录或文件标记）；入参 `f` 为只读事实。
fn is_workbuddy_workspace(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.parent_is("WorkBuddy Files") && (f.folder(".workbuddy") || f.file(".workbuddy")) {
        return Some(CompanionAction::WorkbuddyWorkspace);
    }
    None
}

/// 匹配 JetBrains `PyCharm` 数据目录：父目录 `JetBrains`、名以 `PyCharm` 开头，并有 `system`
/// 或 `extensions` + `plugins`；入参 `f` 为只读事实。
fn is_pycharm_data(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.parent_is("JetBrains")
        && starts_with_ci(f.name, "PyCharm")
        && (f.folder("system") || (f.folder("extensions") && f.folder("plugins")))
    {
        return Some(link_action(
            "PyCharm",
            "开发工具数据",
            "JetBrains 版本目录及系统或扩展组件",
            false,
        ));
    }
    None
}

/// 匹配 Blender 应用本体：含 `blender.exe` 文件，并有 `blender-launcher.exe` 或版本号子目录；
/// 入参 `f` 为只读事实。
fn is_blender_app(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.file("blender.exe")
        && (f.file("blender-launcher.exe")
            || f.rows
                .iter()
                .any(|x| x.folder && version_try_parse(&x.name)))
    {
        return Some(link_action(
            "Blender",
            "应用本体",
            "Blender 主程序与配套版本目录",
            false,
        ));
    }
    None
}

/// 匹配华硕奥创组件目录 `ASUS`：父目录恰为 `areas.common`（ProgramData）、`areas.programs`
/// （Program Files）、`Program Files (x86)` 或 `areas.local`（`AppData\Local\ASUS`，奥创诊断与服务
/// 缓存）；其它位置或更深层同名目录不命中。
fn is_asus_armoury_crate(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if !f.is("ASUS") {
        return None;
    }
    let parent_ok = paths::same(f.parent_path, &f.areas.common)
        || paths::same(f.parent_path, &f.areas.programs)
        || paths::same(f.parent_path, &f.areas.local)
        || f.parent_is("Program Files (x86)");
    if !parent_ok {
        return None;
    }
    Some(link_action(
        "Armoury Crate",
        "奥创组件",
        "华硕奥创（Armoury Crate）硬件控制、灯效与系统组件目录，只读保护",
        true,
    ))
}

/// 匹配 Rockstar Games 客户端组件目录 `Rockstar Games`：父目录恰为 `areas.programs`
/// （Program Files）；其它位置同名目录不命中。
fn is_rockstar_games_client(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("Rockstar Games") && paths::same(f.parent_path, &f.areas.programs) {
        return Some(link_action(
            "Rockstar Games Launcher",
            "客户端组件",
            "Rockstar Games 启动器与 Social Club 客户端组件目录，只读保护",
            true,
        ));
    }
    None
}

/// 匹配 EA 客户端组件目录 `Electronic Arts`：父目录恰为 `areas.programs`（Program Files）、
/// `Program Files (x86)`；其它位置同名目录不命中。已登记的 `EA Desktop\EA Desktop` 应用根
/// 仍按已登记根保持应用本体。
fn is_ea_client_components(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("Electronic Arts")
        && (paths::same(f.parent_path, &f.areas.programs) || f.parent_is("Program Files (x86)"))
    {
        return Some(link_action(
            "EA app",
            "客户端组件",
            "EA 客户端（EA app）启动器组件与更新暂存目录，只读保护",
            true,
        ));
    }
    None
}

/// 匹配网易 UU 加速器应用数据目录 `UU`：父目录恰为 `Roaming\Netease` 或 `Local\Netease`
/// （真实位置为 `AppData\Roaming\Netease\UU`）；其它位置的同名目录不命中。
fn is_netease_uu_data(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if !f.is("UU") {
        return None;
    }
    let parent_ok = paths::same(f.parent_path, &paths::combine(&f.areas.roaming, "Netease"))
        || paths::same(f.parent_path, &paths::combine(&f.areas.local, "Netease"));
    if !parent_ok {
        return None;
    }
    Some(link_action(
        "UU加速器",
        "应用数据",
        "网易 UU 加速器应用数据与运行缓存目录，只读保护",
        true,
    ))
}

/// 匹配 Hikari Field 客户端游戏库目录 `HikariFieldGames`（任意父目录；真机位于 F 盘根）：
/// 整树为客户端下载的视觉小说游戏资源，归 `Kind::GAME`，需要已安装 `HIKARI FIELD CLIENT`。
fn is_hikari_field_games(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if f.is("HikariFieldGames") {
        return Some(game_action(
            "HIKARI FIELD CLIENT",
            "游戏库",
            "Hikari Field 客户端游戏库目录（视觉小说游戏资源），只读保护",
            true,
        ));
    }
    None
}

/// 匹配 QMT 量化交易终端目录：目录名含 `QMT`（不区分大小写）且直接子目录同时存在
/// `bin.x64`、`datadir`、`userdata`（QMT 程序、行情数据与用户配置的固定布局）；
/// 名称不含 QMT 或缺任一结构目录的普通目录不命中。
fn is_qmt_trading_terminal(f: &CompanionFacts<'_>) -> Option<CompanionAction> {
    if contains_ci(f.name, "QMT")
        && f.folder("bin.x64")
        && f.folder("datadir")
        && f.folder("userdata")
    {
        return Some(link_action(
            "QMT 量化交易终端",
            "应用本体",
            "QMT 量化交易终端程序、公式、行情数据与用户配置目录，只读保护",
            false,
        ));
    }
    None
}
