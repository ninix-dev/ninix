//! 资源清理、卸载和迁移共用的目录边界、占用检查与文件快照。
use super::{check_installation, path_key, process};
use crate::{catalog::install_root, game_files, install_state};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::*;

pub(super) fn file_info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    ensure!(
        unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0,
        "无法核对磁盘文件身份"
    );
    Ok(info)
}

#[derive(serde::Serialize, serde::Deserialize, PartialEq, Eq, Clone, Copy)]
pub(super) struct Id(u32, u64);

impl Id {
    pub(super) fn read(info: &BY_HANDLE_FILE_INFORMATION) -> Result<Self> {
        let index = ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64;
        ensure!(index != 0, "磁盘不支持核对文件身份");
        Ok(Self(info.dwVolumeSerialNumber, index))
    }
}

pub(crate) struct Target {
    pub exe: PathBuf,
    pub profile: PathBuf,
    pub others: Vec<PathBuf>,
}

#[derive(PartialEq, Eq)]
pub(super) struct Stamp {
    pub(super) size: u64,
    created: u64,
    written: u64,
}

impl Stamp {
    pub(super) fn read(meta: fs::Metadata) -> Result<Self> {
        ensure!(
            meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "游戏文件包含链接或类型异常"
        );
        Ok(Self {
            size: meta.len(),
            created: meta.creation_time(),
            written: meta.last_write_time(),
        })
    }
}

pub(super) fn other_install(path: &Path) -> bool {
    super::is_exe(path)
        && (super::recognized(path).is_some()
            || path
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("Ninix.exe")))
}

pub(super) fn lock(root: &Path) -> Result<File> {
    File::options()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(root.join(install_state::LOCK))
        .context("游戏目录正在使用或不可写")
}

impl Target {
    pub(super) fn root(&self) -> Result<&Path> {
        install_root(&self.exe).context("无效的安装位置")
    }

    pub(super) fn pin_paths(&self) -> Result<Vec<File>> {
        let root = self.root()?;
        ensure!(
            root.parent().is_some() && !root.components().any(|c| c == Component::ParentDir),
            "请选择独立的游戏安装目录"
        );
        let pins = game_files::pin_installation(&root.join(install_state::LOCK))?;
        let key = path_key(&root.canonicalize()?);
        let original = path_key(root);
        let program = std::env::current_exe()?;
        for protected in [&self.profile, &program] {
            ensure!(
                !path_key(&protected.canonicalize()?).starts_with(&key),
                "安装目录包含 Ninix 程序或数据，无法操作"
            );
        }
        for other in &self.others {
            if let Some(dir) = install_root(other) {
                // 暂时离线的安装无法解析为带扩展前缀的路径，仍需按登记路径比较。
                let overlaps = |a: &Path, b: &Path| a.starts_with(b) || b.starts_with(a);
                ensure!(
                    !overlaps(&original, &path_key(dir))
                        && !dir
                            .canonicalize()
                            .is_ok_and(|p| overlaps(&key, &path_key(&p))),
                    "安装目录与游戏库中的其他游戏重叠"
                );
            }
        }
        Ok(pins)
    }

    pub(super) fn check_idle(&self) -> Result<()> {
        check_installation(&self.exe)?;
        ensure!(
            !process::running_at(&self.exe, &self.exe)?,
            "请先退出正在运行的游戏"
        );
        Ok(())
    }
}
