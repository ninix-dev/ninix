use super::*;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use windows_sys::Win32::Storage::FileSystem::*;

pub(super) fn regular(meta: &fs::Metadata) -> bool {
    meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
}

// 固定从安装根目录到动画目录的每一层。拒绝链接、联接点和目录在操作途中被替换。
pub(super) fn pin(install: &Install) -> Result<Vec<File>> {
    let mut directory = install.exe.parent().context("安装目录无效")?.to_owned();
    let mut handles = vec![];
    for part in std::iter::once("").chain(install.prefix().trim_end_matches('/').split('/')) {
        directory.push(part);
        handles.push(crate::game_files::pin_dir(&directory)?);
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
    crate::game_files::delete(&file)
}
