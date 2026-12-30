//! 外部文件管理器入口：只打开目录，或打开文件所在目录并定位文件。
//!
//! 约束：
//! - 只接受已经规范化的本机盘符绝对路径；逐段核对属性，拒绝相对段、ADS、链接/云占位等
//!   重解析点；目标必须存在且是普通文件或目录。
//! - 不经过 `cmd`/PowerShell/字符串拼接，直接把路径作为参数传给 `%WINDIR%\explorer.exe`：
//!   目录打开自身；文件使用 `/select,` 打开所在目录并选中该文件。
//! - 若系统已由第三方文件管理器（例如 Arke）接管文件夹打开/定位，则系统会交给它处理；
//!   本产品不硬编码该程序、不改注册表、不执行目标文件。
//! - 失败只返回中文错误，不记录路径；不删除、移动、重命名或写入任何用户文件。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::error::{Result, SpacelumeError};

use super::ntfs;

/// 打开目标类型（由只读文件属性判定）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TargetKind {
    /// 普通文件：打开所在目录并选中它。
    File,
    /// 目录：直接打开该目录。
    Directory,
}

/// 传给 `explorer.exe` 的参数计划；与进程启动分离，便于单测核对参数构造。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LaunchPlan {
    /// 打开目录：参数只有目录路径。
    OpenDirectory(String),
    /// 定位文件：`/select,` 后跟文件路径。
    SelectFile(String),
}

/// 用户主动打开所在位置：校验后启动系统文件管理器，不等待子进程退出。
pub fn open_in_file_manager(path: &str) -> Result<()> {
    let kind = validate_target(path)?;
    launch(&explorer_executable(), path, kind)
}

/// 校验并返回目标类型；所有失败都映射为不含路径的中文 `InvalidData`。
pub(crate) fn validate_target(path: &str) -> Result<TargetKind> {
    if path.is_empty() || path.chars().count() > 32767 {
        return Err(SpacelumeError::InvalidData(
            "位置无效，无法打开文件管理器".into(),
        ));
    }
    if path.chars().any(char::is_control) || path.contains('/') {
        return Err(SpacelumeError::InvalidData(
            "位置无效，无法打开文件管理器".into(),
        ));
    }
    if !ntfs::is_drive_path(path) || !ntfs::local_drive(path) {
        return Err(SpacelumeError::InvalidData(
            "仅支持打开本机磁盘上的位置".into(),
        ));
    }
    if ntfs::normalize(path) != path {
        return Err(SpacelumeError::InvalidData(
            "该位置格式不受支持，请刷新后重试".into(),
        ));
    }
    ntfs::safe_parents(path, true)
        .map_err(|_| SpacelumeError::InvalidData("该位置已变化或无法访问，请刷新后重试".into()))?;
    let flags = ntfs::file_attributes(path)
        .map_err(|_| SpacelumeError::InvalidData("该位置已变化或无法访问，请刷新后重试".into()))?;
    if ntfs::indirect(flags) {
        return Err(SpacelumeError::InvalidData(
            "该位置已变化或无法访问，请刷新后重试".into(),
        ));
    }
    if flags & ntfs::DIRECTORY_FLAG != 0 {
        Ok(TargetKind::Directory)
    } else {
        Ok(TargetKind::File)
    }
}

/// 按目标类型构造参数计划。
pub(crate) fn plan_for(path: &str, kind: TargetKind) -> LaunchPlan {
    match kind {
        TargetKind::File => LaunchPlan::SelectFile(path.to_owned()),
        TargetKind::Directory => LaunchPlan::OpenDirectory(path.to_owned()),
    }
}

/// 把参数计划应用到 `Command`（不启动进程）。
fn apply_plan(command: &mut Command, plan: &LaunchPlan) {
    match plan {
        LaunchPlan::OpenDirectory(path) => {
            command.arg(path);
        }
        LaunchPlan::SelectFile(path) => {
            command.arg("/select,").arg(path);
        }
    }
}

/// 系统文件管理器可执行文件：优先 `%WINDIR%`，其次 `%SystemRoot%`，最后 `C:\Windows`。
fn explorer_executable() -> PathBuf {
    let from_env = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let directory = from_env("WINDIR")
        .or_else(|| from_env("SystemRoot"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    directory.join("explorer.exe")
}

/// 启动文件管理器：参数直接传递（无 shell），不等待、不继承标准流。
fn launch(explorer: &Path, path: &str, kind: TargetKind) -> Result<()> {
    let plan = plan_for(path, kind);
    let mut command = Command::new(explorer);
    apply_plan(&mut command, &plan);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.spawn().map(|_| ()).map_err(|_| {
        SpacelumeError::Launch("无法启动系统文件管理器，请确认文件管理器可用。".into())
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;

    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn validates_existing_file_and_directory_and_rejects_bad_paths() {
        let temp = TempDir::new("file-manager-validate");
        let dir = temp.child("folder with space");
        fs::create_dir(&dir).expect("创建测试目录");
        let file = temp.child("folder with space\\note.txt");
        fs::write(&file, b"probe").expect("写入测试文件");

        assert_eq!(
            validate_target(&dir).expect("目录应通过校验"),
            TargetKind::Directory
        );
        assert_eq!(
            validate_target(&file).expect("文件应通过校验"),
            TargetKind::File
        );

        let missing = temp.child("missing.txt");
        let ads = format!("{file}:stream");
        let relative = "folder\\note.txt";
        let dotdot = format!("{}\\..\\note.txt", temp.norm);
        let forward = file.replace('\\', "/");
        let normalized = format!("{}://note.txt", temp.norm);
        for bad in [
            missing.as_str(),
            ads.as_str(),
            relative,
            dotdot.as_str(),
            forward.as_str(),
            normalized.as_str(),
        ] {
            assert!(
                validate_target(bad).is_err(),
                "非法或不存在的位置应被拒绝：{bad:?}"
            );
        }
        assert!(validate_target("").is_err(), "空路径应被拒绝");
    }

    #[test]
    fn plan_for_file_selects_and_directory_opens_without_shell() {
        let path = r"C:\temp folder\note.txt";
        let plan = plan_for(path, TargetKind::File);
        assert_eq!(plan, LaunchPlan::SelectFile(path.to_owned()));
        let mut command = Command::new("explorer.exe");
        apply_plan(&mut command, &plan);
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, vec![OsStr::new("/select,"), OsStr::new(path)]);

        let dir = r"C:\temp folder";
        let plan = plan_for(dir, TargetKind::Directory);
        assert_eq!(plan, LaunchPlan::OpenDirectory(dir.to_owned()));
        let mut command = Command::new("explorer.exe");
        apply_plan(&mut command, &plan);
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, vec![OsStr::new(dir)]);
    }

    #[test]
    fn launch_plan_arguments_do_not_use_shell_metachar_command() {
        // 参数只是普通数据：带 `&`、引号和空格的路径仍作为完整路径参数传入。
        let path = r"C:\temp & dir\a b.txt";
        let mut command = Command::new("explorer.exe");
        apply_plan(&mut command, &plan_for(path, TargetKind::File));
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args.len(), 2);
        assert_eq!(args[0], OsStr::new("/select,"));
        assert_eq!(args[1], OsStr::new(path));
    }
}
