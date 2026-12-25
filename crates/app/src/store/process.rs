//! 检查同名进程。重新定位游戏和更新启动器时核对映像路径，不读取命令行。
use super::{executable, path_key};
use anyhow::{Context, Result};
use std::{
    io,
    os::windows::io::{FromRawHandle, OwnedHandle},
    path::Path,
};
use windows_sys::Win32::{
    Foundation::{ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE},
    System::{Diagnostics::ToolHelp::*, Threading::*},
};

pub(crate) fn running_named(exe: &Path) -> Result<bool> {
    matching(exe, |_| Ok(true))
}

/// 主程序名已核对相同。另一份同名安装运行时仍允许改绑。
pub(super) fn running_at(old: &Path, new: &Path) -> Result<bool> {
    let paths = [path_key(old), path_key(new)];
    matching(new, |pid| {
        let Some(image) = image_path(pid)? else {
            return Ok(false);
        };
        let path = Path::new(&image);
        Ok(paths.contains(&path_key(path)) || paths.contains(&path_key(&executable(path)?)))
    })
    .context("无法核对同名运行程序的路径，请先退出游戏")
}

pub(crate) fn image_path(pid: u32) -> Result<Option<String>> {
    // 进程可能已在拍快照后退出。权限不足时不假定游戏已经退出。
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(None);
        }
        return Err(e.into());
    }
    let _process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut buffer = vec![0u16; 32768];
    let mut len = buffer.len() as u32;
    if unsafe { QueryFullProcessImageNameW(raw, 0, buffer.as_mut_ptr(), &mut len) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let image = String::from_utf16(&buffer[..len as usize])?;
    Ok(Some(image))
}

// 不依赖 Ninix 的计时器，官方启动器或快捷方式启动的游戏同样需要拦截。
fn matching(exe: &Path, accept: impl Fn(u32) -> Result<bool>) -> Result<bool> {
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
            if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(&name)
                && accept(entry.th32ProcessID)?
            {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_process_matches_only_its_own_installation() -> Result<()> {
        let exe = executable(&std::env::current_exe()?)?;
        let root = tempfile::tempdir()?;
        let name = exe.file_name().unwrap();
        let a = root.path().join("A").join(name);
        let b = root.path().join("B").join(name);
        assert!(running_named(&a)?);
        assert!(running_at(&exe, &a)?);
        assert!(running_at(&a, &exe)?);
        assert!(!running_at(&a, &b)?);
        Ok(())
    }
}
