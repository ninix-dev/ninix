use super::*;
use std::os::windows::{
    fs::{MetadataExt, OpenOptionsExt},
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE},
    Storage::FileSystem::*,
    System::Diagnostics::ToolHelp::*,
};

// 不依赖 Ninix 的计时器，官方启动器或快捷方式启动的游戏同样需要拦截。
pub(super) fn running(exe: &Path) -> Result<bool> {
    let name = exe.file_name().context("无主程序")?.to_string_lossy();
    // 快照由 OwnedHandle 释放。系统按 dwSize 填写进程名。
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error().into());
        }
        let _snapshot = OwnedHandle::from_raw_handle(raw);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as _,
            ..Default::default()
        };
        let mut ok = Process32FirstW(raw, &mut entry);
        while ok != 0 {
            let end = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(&name) {
                return Ok(true);
            }
            ok = Process32NextW(raw, &mut entry);
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(ERROR_NO_MORE_FILES as i32) {
            return Err(e.into());
        }
    }
    Ok(false)
}

pub(super) fn regular(meta: &fs::Metadata) -> bool {
    meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
}

// 固定从安装根目录到动画目录的每一层。拒绝链接、联接点和目录在操作途中被替换。
pub(super) fn pin(install: &Install) -> Result<Vec<File>> {
    let mut directory = install.exe.parent().context("安装目录无效")?.to_owned();
    let mut handles = vec![];
    for part in std::iter::once("").chain(install.prefix().trim_end_matches('/').split('/')) {
        directory.push(part);
        let handle = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(&directory)
            .context("无法打开游戏的过场动画目录")?;
        let meta = handle.metadata()?;
        ensure!(
            meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "资源目录包含链接或联接点，已停止操作"
        );
        handles.push(handle);
    }
    Ok(handles)
}

pub(super) fn lock(path: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .context("安装清单被占用或缺失")?;
    ensure!(regular(&file.metadata()?), "安装清单类型异常");
    Ok(file)
}

pub(super) fn remove(
    asset: &Asset,
    path: &Path,
    cancel: &AtomicBool,
    mut update: impl FnMut(u64),
    idle: impl Fn() -> Result<()>,
) -> Result<()> {
    let mut file = File::options()
        .access_mode(FILE_GENERIC_READ | DELETE)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_SEQUENTIAL_SCAN)
        .open(path)
        .context("游戏文件已被占用或无法写入")?;
    let meta = file.metadata()?;
    ensure!(
        regular(&meta) && meta.len() == asset.size,
        "文件类型或大小改变"
    );
    let mut digest = md5::Context::new();
    let mut buffer = vec![0; 256 * 1024];
    let mut bytes = 0;
    loop {
        check_cancel(cancel)?;
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        digest.consume(&buffer[..n]);
        bytes += n as u64;
        update(bytes);
    }
    ensure!(
        bytes == asset.size && format!("{:x}", digest.finalize()) == asset.md5,
        "文件校验不匹配，已保留原文件"
    );
    idle()?;
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // 只删除刚校验过的同一个打开句柄，不按路径重新查找目标。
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
