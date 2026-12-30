//! Unity 应用/游戏识别用的美术资源过滤规则（被 `launcher_libraries` 与 `verified_companions`
//! 当规则用：排除卸载器、更新器、安装器等辅助可执行文件）。图标候选/评分/匹配逻辑不在本模块范围。

use crate::model::paths;

/// 取文件名去扩展名、转小写后判断：
/// - 以 `unins`/`uninstall`/`setup` 开头；
/// - 含 `crash`/`updater`/`uninst`/`reporter`/`redist`/`installer`/`repair`/`diagnostic`/`anticheat`/
///   `bootstrapper`/`webview`/`squirrel`/`cefsub`；
/// - 以 `helper`/`service` 结尾；
/// - 恰为 `gameoverlayui`/`steamwebhelper`/`dllhost`/`applicationframehost`/`update`/`cmd`/
///   `powershell`/`rundll32`/`msiexec`。
///
/// `file` 可以是完整路径或直接子项名（任意路径都只取文件名判断）。
pub fn ignore(file: &str) -> bool {
    let s = paths::file_name_without_extension(file).to_lowercase();
    s.starts_with("unins")
        || s.starts_with("uninstall")
        || s.starts_with("setup")
        || s.contains("crash")
        || s.contains("updater")
        || s == "gameoverlayui"
        || s == "steamwebhelper"
        || s == "dllhost"
        || s == "applicationframehost"
        || s.contains("uninst")
        || s.contains("reporter")
        || s.contains("redist")
        || s.ends_with("helper")
        || s.ends_with("service")
        || s.contains("installer")
        || s.contains("repair")
        || s.contains("diagnostic")
        || s.contains("anticheat")
        || s.contains("bootstrapper")
        || s.contains("webview")
        || s.contains("squirrel")
        || s.contains("cefsub")
        || s == "update"
        || s == "cmd"
        || s == "powershell"
        || s == "rundll32"
        || s == "msiexec"
}

#[cfg(test)]
mod tests;
