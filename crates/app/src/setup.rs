//! 仅由 NSIS 的临时程序调用。目录归属、写入清单和卸载登记仍由安装包统一管理。
use crate::{store::process::image_path, tray::SETUP_CLOSE};
use anyhow::{Context as _, Result, bail, ensure};
use ninix_storage::path_key;
use std::{
    env, fs,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{Storage::FileSystem::GetDiskFreeSpaceExW, UI::WindowsAndMessaging::*},
    w,
};

#[derive(Clone)]
pub(crate) struct Package {
    pub dir: PathBuf,
    pub installed: Option<String>,
    pub size_kib: u64,
    installer: PathBuf,
}

pub(crate) enum Outcome {
    Running,
    Installed,
}

impl Package {
    pub fn from_args() -> Option<Self> {
        let mut args = env::args_os().skip(1);
        if args.next()? != "--ninix-setup" {
            return None;
        }
        let exe = env::current_exe().ok()?;
        if exe.file_name()? != "NinixSetup.exe" {
            return None;
        }
        let dir = PathBuf::from(args.next()?).components().collect();
        let version = args.next()?.into_string().ok()?;
        Some(Self {
            dir,
            installed: (!version.is_empty()).then_some(version),
            size_kib: u64::from(args.next()?.to_str()?.parse::<u32>().ok()?),
            installer: exe.with_file_name("install.exe"),
        })
    }

    pub fn install(&self, approved: bool) -> Result<Outcome> {
        ensure!(
            self.dir.is_absolute() && self.dir.parent().is_some(),
            "请选择磁盘下的文件夹"
        );
        ensure!(
            crate::self_update::FILES.iter().all(|file| {
                self.dir.join(file).as_os_str().encode_wide().count()
                    < windows_sys::Win32::Foundation::MAX_PATH as usize
            }),
            "安装路径太长，请选择更短的路径"
        );
        if let Some(free) = available(&self.dir) {
            ensure!(free >= self.size_kib * 1024, "磁盘可用空间不足");
        }
        let exe = self.dir.join("Ninix.exe");
        if self.installed.is_some() && launcher_windows(&exe, approved) {
            if !approved {
                return Ok(Outcome::Running);
            }
            // 只等待文件释放，不终止进程。旧版可能把普通关闭请求转成收进托盘。
            let deadline = Instant::now() + Duration::from_secs(6);
            while !unlocked(&exe) || !unlocked(&self.dir.join("ninix-install.exe")) {
                ensure!(
                    Instant::now() < deadline,
                    "启动器或下载组件仍在运行。请等任务结束，从托盘退出 Ninix 后重试。"
                );
                thread::sleep(Duration::from_millis(100));
            }
        }
        // NSIS 要求 /D= 位于最后，路径即使含空格也不能另加引号。
        let mut target = std::ffi::OsString::from("/D=");
        target.push(&self.dir);
        let status = Command::new(&self.installer)
            .arg("/S")
            .raw_arg(target)
            .status()
            .context("无法启动安装程序")?;
        match status.code() {
            Some(0) if exe.is_file() && self.dir.join("Uninstall.exe").is_file() => {
                Ok(Outcome::Installed)
            }
            Some(3) => bail!("此目录已有其他文件，请选择空目录。便携版请解压 ZIP 更新。"),
            Some(4) => bail!("程序文件仍被占用，请退出 Ninix 和下载组件后重试。"),
            _ => bail!("安装未完成，请检查安装目录、磁盘空间和写入权限后重试。"),
        }
    }
}

pub(crate) fn available(path: &Path) -> Option<u64> {
    capacity(path).map(|(free, _)| free)
}

pub(crate) fn capacity(path: &Path) -> Option<(u64, u64)> {
    let parent = path.ancestors().find(|p| p.is_dir())?;
    let wide: Vec<_> = parent.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total) = (0, 0);
    (unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, null_mut()) } != 0)
        .then_some((free, total))
}

fn unlocked(file: &Path) -> bool {
    match fs::OpenOptions::new().write(true).open(file) {
        Ok(_) => true,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

// 仅检查名为 Ninix 的顶层窗口，包含隐藏到托盘的窗口。发送前再次核对进程和完整映像路径。
fn launcher_windows(exe: &Path, close: bool) -> bool {
    let Ok(target) = exe.canonicalize() else {
        return false;
    };
    let mut hwnd = null_mut();
    let mut matches = Vec::new();
    unsafe {
        loop {
            hwnd = FindWindowExW(null_mut(), hwnd, std::ptr::null(), w!("Ninix"));
            if hwnd.is_null() {
                break;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if let Ok(Some(image)) = image_path(pid)
                && let Ok(path) = Path::new(&image).canonicalize()
                && path_key(&path) == path_key(&target)
            {
                matches.push((hwnd, pid));
            }
        }
        if close {
            for &(window, pid) in &matches {
                let mut owner = 0;
                GetWindowThreadProcessId(window, &mut owner);
                if owner == pid {
                    SendMessageTimeoutW(
                        window,
                        WM_CLOSE,
                        SETUP_CLOSE,
                        0,
                        SMTO_BLOCK | SMTO_ABORTIFHUNG,
                        1000,
                        null_mut(),
                    );
                }
            }
        }
    }
    !matches.is_empty()
}
