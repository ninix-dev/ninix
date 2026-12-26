//! 只核对进程名、映像路径和计时所需的进程信息，不读取命令行。
use super::{Process, Session, executable, path_key};
use anyhow::{Context, Result};
use std::{
    collections::{HashMap, HashSet},
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, FILETIME, INVALID_HANDLE_VALUE},
    System::{Diagnostics::ToolHelp::*, RemoteDesktop::ProcessIdToSessionId, Threading::*},
};

fn desktop_session(pid: u32) -> Option<u32> {
    let mut id = 0;
    (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0).then_some(id)
}

pub(super) fn created(process: &impl AsRawHandle) -> Option<SystemTime> {
    let [mut start, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    if unsafe {
        GetProcessTimes(
            process.as_raw_handle(),
            &mut start,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return None;
    }
    // FILETIME 从 1601 年开始，以 100 纳秒为单位。
    let ticks = (u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime);
    let unix = ticks.checked_sub(116_444_736_000_000_000)?;
    UNIX_EPOCH.checked_add(Duration::from_nanos(unix.checked_mul(100)?))
}

// 鸣潮的启动外壳与实际游戏分离。只认同一安装内的客户端。
fn game_client(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    (name.eq_ignore_ascii_case("Wuthering Waves.exe")
        || name.eq_ignore_ascii_case("WutheringWaves.exe"))
    .then(|| path.with_file_name(r"Client\Binaries\Win64\Client-Win64-Shipping.exe"))
}

/// 一次快照覆盖所有待匹配的安装。保留核对路径时打开的句柄，避免 PID 被复用。
pub(super) fn find_games(paths: Vec<PathBuf>) -> Result<Vec<Session>> {
    let mut wanted = HashMap::new();
    let mut names = HashSet::new();
    for path in paths {
        // 用户显式登记的路径优先。
        if let Some(client) = game_client(&path) {
            wanted
                .entry(path_key(&client))
                .or_insert_with(|| (path.clone(), true));
        }
        wanted.insert(path_key(&path), (path, false));
    }
    for path in wanted.keys() {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            names.insert(name.to_owned());
        }
    }
    let mut found = HashMap::new();
    let me = std::process::id();
    let current = desktop_session(me).context("无法确定当前 Windows 会话")?;
    any_process(|pid, name| {
        if pid == me || !names.contains(&name.to_lowercase()) {
            return Ok(false);
        }
        // 进程可能刚好退出，或 Windows 不允许查询。跳过该进程，继续检查其他安装。
        let Ok(Some((handle, image))) =
            open_image(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)
        else {
            return Ok(false);
        };
        if desktop_session(pid) != Some(current) {
            return Ok(false);
        }
        let image = Path::new(&image);
        if let Some((path, client)) = wanted
            .remove(&path_key(image))
            .or_else(|| wanted.remove(&path_key(&executable(image).ok()?)))
        {
            let session = Session::new(&path, image, Process::Handle(handle));
            // 外壳和本体同时存在时，优先使用本体的句柄和创建时间。
            if client {
                found.insert(path, session);
            } else {
                found.entry(path).or_insert(session);
            }
        }
        Ok(wanted.is_empty())
    })?;
    Ok(found.into_values().collect())
}

pub(crate) fn running_named(exe: &Path) -> Result<bool> {
    matching(exe, |_| Ok(true))
}

/// 主程序名已核对相同。另一份同名安装运行时仍允许改绑。
pub(super) fn running_at(old: &Path, new: &Path) -> Result<bool> {
    if let (Some(a), Some(b)) = (game_client(old), game_client(new))
        && running_image(&a, &b)?
    {
        return Ok(true);
    }
    running_image(old, new)
}

fn running_image(old: &Path, new: &Path) -> Result<bool> {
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
    Ok(open_image(pid, PROCESS_QUERY_LIMITED_INFORMATION)?.map(|(_, image)| image))
}

fn open_image(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Result<Option<(OwnedHandle, String)>> {
    // 进程可能已在拍快照后退出。权限不足时不假定游戏已经退出。
    let raw = unsafe { OpenProcess(access, 0, pid) };
    if raw.is_null() {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            return Ok(None);
        }
        return Err(e.into());
    }
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut buffer = vec![0u16; 32768];
    let mut len = buffer.len() as u32;
    if unsafe { QueryFullProcessImageNameW(raw, 0, buffer.as_mut_ptr(), &mut len) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let image = String::from_utf16(&buffer[..len as usize])?;
    Ok(Some((process, image)))
}

// 不依赖 Ninix 的计时器，官方启动器或快捷方式启动的游戏同样需要拦截。
fn matching(exe: &Path, accept: impl Fn(u32) -> Result<bool>) -> Result<bool> {
    let name = exe.file_name().context("无主程序")?.to_string_lossy();
    any_process(|pid, image| Ok(image.eq_ignore_ascii_case(&name) && accept(pid)?))
}

fn any_process(mut accept: impl FnMut(u32, &str) -> Result<bool>) -> Result<bool> {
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
            if accept(
                entry.th32ProcessID,
                &String::from_utf16_lossy(&entry.szExeFile[..end]),
            )? {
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
    fn wuthering_waves_matches_the_client_in_its_own_directory() -> Result<()> {
        use std::process::{Command, Stdio};
        let root = tempfile::tempdir()?;
        let launcher = root.path().join("Wuthering Waves.exe");
        let other = root.path().join("另一份安装/Wuthering Waves.exe");
        let client = root
            .path()
            .join("Client/Binaries/Win64/Client-Win64-Shipping.exe");
        std::fs::create_dir_all(client.parent().unwrap())?;
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        std::fs::copy(system.join("System32/sort.exe"), &client)?;
        let mut child = Command::new(&client).stdin(Stdio::piped()).spawn()?;
        let matches = find_games(vec![other.clone(), launcher.clone()])?;
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].path, launcher);
        assert_eq!(matches[0].pid, Some(child.id()));
        assert!(running_at(&launcher, &launcher)?);
        assert!(find_games(vec![other])?.is_empty());
        let explicit = find_games(vec![launcher, client.clone()])?;
        assert_eq!(explicit.len(), 1);
        assert_eq!(explicit[0].path, client);
        child.wait()?;
        Ok(())
    }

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
