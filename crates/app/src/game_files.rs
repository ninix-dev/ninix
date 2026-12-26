//! 游戏目录的 Windows 句柄保护。沿路径逐层打开，不跟随联接点或符号链接。
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, Prefix},
};
use windows_sys::Win32::Storage::FileSystem::*;

pub(crate) fn pin_installation(exe: &Path) -> Result<Vec<File>> {
    let drive = match exe.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
            _ => anyhow::bail!("仅支持本机磁盘上的游戏"),
        },
        _ => anyhow::bail!("无法确认游戏安装位置"),
    };
    let root = [drive as u16, b':' as u16, b'\\' as u16, 0];
    // 映射的网络驱动器也有盘符，因此只接受 DRIVE_REMOVABLE 和 DRIVE_FIXED。
    ensure!(
        exe.is_absolute() && matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3),
        "仅支持本机磁盘上的游戏"
    );
    let dir = exe.parent().context("无法确认游戏目录")?;
    dir.ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .skip(1)
        .map(pin_dir)
        .collect()
}

pub(crate) fn pin_dir(path: &Path) -> Result<File> {
    let folder = File::options()
        .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .context("无法锁定游戏目录，请确认游戏安装位置")?;
    let meta = folder.metadata().context("无法确认游戏目录")?;
    ensure!(
        meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "游戏目录包含链接或联接点，已停止操作"
    );
    Ok(folder)
}

/// 只删除刚校验过的同一个打开句柄，不按路径重新查找目标。
pub(crate) fn delete(file: &File) -> Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const info).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as _,
        )
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}
