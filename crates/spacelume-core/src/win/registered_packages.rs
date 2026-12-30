//! AppData `Packages` 包名来源：WinRT `PackageManager` 只读枚举。
//!
//! 通过 `windows` crate 的 WinRT 投影调用 `Windows.Management.Deployment.PackageManager`
//! （不是 `windows-sys`），只读查询当前用户已注册的 Main/Framework/Resource 包；不安装、不删除、不启动包。

use super::cancel::CancelToken;
use super::ntfs::{self, FileFact, VolumeInfo};
use super::util::{ci_eq, clean_text, file_name, io_other};
use crate::error::Result;

use windows::ApplicationModel::Package;
use windows::Management::Deployment::{PackageManager, PackageTypes};
use windows::core::{Error as WinError, HSTRING};

/// 一个已注册的 Windows 应用包。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredPackage {
    /// 安装位置（`Ntfs.Normalize(InstalledLocation.Path)`）。
    pub location: String,
    /// 包族名（`Package.Id.FamilyName`）。
    pub family: String,
    /// 包全名（`Package.Id.FullName`）。
    pub full_name: String,
    /// 显示名（`Info.Clean(DisplayName)` 或回退 `Package.Id.Name`）。
    pub title: String,
    /// 角色：`应用包` / `应用框架` / `应用资源包`。
    pub role: String,
}

impl Default for RegisteredPackage {
    fn default() -> Self {
        Self {
            location: String::new(),
            family: String::new(),
            full_name: String::new(),
            title: String::new(),
            role: "应用包".to_owned(),
        }
    }
}

impl RegisteredPackage {
    /// 角色是否为"应用框架"（`role == "应用框架"`）。
    pub fn is_framework(&self) -> bool {
        self.role == "应用框架"
    }

    /// 位置在 scope 之下、包族/全名非空、目录名等于全名且父目录为 `WindowsApps`。
    pub fn belongs_to(&self, scope: &str) -> bool {
        if !ntfs::under(&self.location, scope)
            || self.family.trim().is_empty()
            || self.full_name.is_empty()
        {
            return false;
        }
        if !ci_eq(file_name(&self.location), &self.full_name) {
            return false;
        }
        match std::path::Path::new(&self.location)
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
        {
            Some(parent) => ci_eq(parent, "WindowsApps"),
            None => false,
        }
    }

    /// 确认登记位置仍是该卷 `WindowsApps` 下的普通目录并读事实。
    ///
    /// 位置/卷/属性不符返回 `Io`（"登记位置所在卷、路径或属性不符。"）；
    /// 最终路径变化返回 `Io`（"应用包实际位置已变化。"）。
    pub fn inspect(&self, volume: &VolumeInfo, scope: &str) -> Result<FileFact> {
        if !self.belongs_to(scope)
            || !ntfs::same(&self.location, &ntfs::normalize(&self.location))
            || ntfs::safe_parents(&self.location, true).is_err()
            || ntfs::volume_at(&self.location)?.id != volume.id
        {
            return Err(io_other("登记位置所在卷、路径或属性不符。"));
        }
        let handle = ntfs::open(&self.location)?;
        let fact = ntfs::fact_handle(&handle, &self.location)?;
        if !fact.folder() || !ntfs::same(&ntfs::final_name(&handle)?, &self.location) {
            return Err(io_other("应用包实际位置已变化。"));
        }
        Ok(fact)
    }
}

/// 一次包枚举的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageCatalog {
    /// 成功读取的包（顺序与 WinRT 枚举一致）。
    pub entries: Vec<RegisteredPackage>,
    /// 未能完整读取的包/条目数量。
    pub unavailable: usize,
    /// 是否所有枚举项都已核对；任一条目失败或整个枚举失败为 false。
    pub complete: bool,
}

impl Default for PackageCatalog {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            unavailable: 0,
            complete: true,
        }
    }
}

/// 标记单个包的读取失败：计入 `unavailable` 并使 `complete = false`。
struct Unavailable;

impl From<WinError> for Unavailable {
    fn from(_: WinError) -> Self {
        Self
    }
}

/// 判断 WinRT 错误是否属于可跳过的可选字段错误。
///
/// WinRT 调用统一返回 `windows::core::Error`（本质 HRESULT），
/// 因此负 HRESULT 错误码即视为可跳过的可选字段错误。
pub fn optional_field(err: &WinError) -> bool {
    err.code().0 < 0
}

impl PackageCatalog {
    /// 只读枚举当前用户已注册的 Main/Framework/Resource 包。
    ///
    /// 取消时返回 `Err`（见 [`CancelToken::check`]），未取消时恒为 `Ok`
    /// （枚举失败只记入 `complete=false` / `unavailable`）。
    pub fn current(token: &CancelToken, family: Option<&str>) -> Result<Self> {
        let mut result = Self::default();
        // 任何 WinRT 失败都标记不可用并结束枚举。
        let manager = match PackageManager::new() {
            Ok(m) => m,
            Err(_) => {
                result.complete = false;
                result.unavailable += 1;
                return Ok(result);
            }
        };
        let types = PackageTypes(
            PackageTypes::Main.0 | PackageTypes::Framework.0 | PackageTypes::Resource.0,
        );
        let registered = match family {
            None => manager.FindPackagesByUserSecurityIdWithPackageTypes(&HSTRING::from(""), types),
            Some(name) => manager.FindPackagesByUserSecurityIdPackageFamilyNameWithPackageTypes(
                &HSTRING::from(""),
                &HSTRING::from(name),
                types,
            ),
        };
        let registered = match registered {
            Ok(list) => list,
            Err(_) => {
                result.complete = false;
                result.unavailable += 1;
                return Ok(result);
            }
        };
        let iterator = match registered.First() {
            Ok(it) => it,
            Err(_) => {
                result.complete = false;
                result.unavailable += 1;
                return Ok(result);
            }
        };
        loop {
            // 每处理一项前检查取消。
            token.check()?;
            let has_current = match iterator.HasCurrent() {
                Ok(b) => b,
                Err(_) => {
                    result.complete = false;
                    result.unavailable += 1;
                    return Ok(result);
                }
            };
            if !has_current {
                break;
            }
            let package = match iterator.Current() {
                Ok(p) => p,
                Err(_) => {
                    result.complete = false;
                    result.unavailable += 1;
                    return Ok(result);
                }
            };
            match Self::inspect_package(&package, family) {
                Ok(Some(row)) => result.entries.push(row),
                Ok(None) => {}
                Err(Unavailable) => {
                    result.unavailable += 1;
                    result.complete = false;
                }
            }
            match iterator.MoveNext() {
                Ok(more) => {
                    if !more {
                        break;
                    }
                }
                Err(_) => {
                    result.complete = false;
                    result.unavailable += 1;
                    return Ok(result);
                }
            }
        }
        Ok(result)
    }

    /// 处理单个包。
    ///
    /// 返回 `Ok(None)` 表示跳过该包（不计数）；`Err(Unavailable)` 表示该项计入
    /// `unavailable` 且置 `complete=false`。
    fn inspect_package(
        package: &Package,
        family: Option<&str>,
    ) -> std::result::Result<Option<RegisteredPackage>, Unavailable> {
        if package.IsBundle()? {
            return Ok(None);
        }
        let location = ntfs::normalize(&installed_location(package)?);
        if location.is_empty() {
            // location == "" → unavailable++、complete=false、continue。
            return Err(Unavailable);
        }
        // 父目录名必须是 WindowsApps。
        let parent_name = std::path::Path::new(&location)
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if !ci_eq(parent_name, "WindowsApps") {
            return Ok(None);
        }
        let id = package.Id()?;
        let id_family = id.FamilyName()?.to_string_lossy();
        if let Some(wanted) = family
            && !ci_eq(wanted, &id_family)
        {
            return Ok(None);
        }
        // 部分资源包没有可本地化的显示名称；WinRT 会把 ERROR_NOT_FOUND 投影为普通异常，
        // 这里把可选字段错误按不可用处理，并回退到包名。
        let mut label = String::new();
        if let (Ok(is_resource), Ok(is_framework)) =
            (package.IsResourcePackage(), package.IsFramework())
            && !is_resource
            && !is_framework
            && let Ok(display) = package.DisplayName()
        {
            label = clean_text(&display.to_string_lossy());
        }
        if label.is_empty() || starts_with_ignore_ascii_case(&label, "ms-resource:") {
            label = id.Name()?.to_string_lossy();
        }
        let full_name = id.FullName()?.to_string_lossy();
        let role = if package.IsFramework()? {
            "应用框架"
        } else if package.IsResourcePackage()? {
            "应用资源包"
        } else {
            "应用包"
        };
        let row = RegisteredPackage {
            location: location.clone(),
            family: id_family,
            full_name,
            title: label,
            role: role.to_owned(),
        };
        if row.belongs_to(&ntfs::root(&location)) {
            Ok(Some(row))
        } else {
            Err(Unavailable)
        }
    }
}

/// 取包的安装位置（`InstalledLocation.Path`）。
///
/// `InstalledLocation()` 或 `Path()` 失败时返回 `Err(Unavailable)`，计入 `unavailable`；
/// 成功但 `Path()` 为空串时返回 `""`，调用方按不可用处理。
fn installed_location(package: &Package) -> std::result::Result<String, Unavailable> {
    let folder = package.InstalledLocation()?;
    let path = folder.Path()?;
    Ok(path.to_string_lossy())
}

fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

#[cfg(test)]
mod tests;
