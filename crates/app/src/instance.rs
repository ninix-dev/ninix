//! 同一 Windows 桌面上的实例按数据目录寻找主窗口。窗口消息交给 GPUI 主线程处理。
use anyhow::{Context as _, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    path::Path,
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*, System::DataExchange::COPYDATASTRUCT, UI::WindowsAndMessaging::*,
};

const TAG: usize = 0x4e495801;
static INBOX: OnceLock<async_channel::Sender<Request>> = OnceLock::new();

pub(crate) enum Request {
    Activate(u128),
    GameUpdates,
    ExitForUpdate,
}

/// 0 表示仅显示窗口。普通文件仍由启动时的导入流程处理。
pub(crate) fn request(args: &[OsString]) -> Result<Option<u128>> {
    if args.is_empty() {
        return Ok(Some(0));
    }
    if !args.iter().any(|s| s == "--launch") {
        return Ok(None);
    }
    ensure!(
        args.len() == 2 && args[0] == "--launch",
        "快捷方式仅接受一个安装标识"
    );
    let raw = args[1].to_str().context("安装标识无效")?;
    ensure!(
        raw.len() == 32 && raw.bytes().all(|b| b.is_ascii_hexdigit()),
        "安装标识无效"
    );
    let id = u128::from_str_radix(raw, 16)?;
    ensure!(id != 0, "安装标识无效");
    Ok(Some(id))
}

fn property(dir: &Path) -> Result<Vec<u16>> {
    let path = ninix_storage::path_key(&dir.canonicalize()?);
    let hash = Sha256::digest(path.as_os_str().as_encoded_bytes());
    let key: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("Ninix.Session.{key}\0").encode_utf16().collect())
}

pub(crate) fn attach(hwnd: HWND, dir: &Path) -> Result<async_channel::Receiver<Request>> {
    let (tx, rx) = async_channel::bounded(32);
    let key = property(dir)?;
    ensure!(
        !hwnd.is_null() && unsafe { SetPropW(hwnd, key.as_ptr(), hwnd) } != 0,
        "无法登记启动器窗口"
    );
    ensure!(INBOX.set(tx).is_ok(), "启动器窗口已登记");
    Ok(rx)
}

/// 仅由主窗口 WM_COPYDATA 回调调用。系统封送的数据只在同步消息期间有效。
pub(crate) unsafe fn receive(lp: LPARAM) -> LRESULT {
    let Some(data) = (unsafe { (lp as *const COPYDATASTRUCT).as_ref() }) else {
        return 0;
    };
    if data.dwData != TAG || data.cbData != 16 || data.lpData.is_null() {
        return 0;
    }
    let id = unsafe { data.lpData.cast::<u128>().read_unaligned() };
    enqueue(Request::Activate(id))
}

pub(crate) fn enqueue(request: Request) -> LRESULT {
    INBOX.get().is_some_and(|tx| tx.try_send(request).is_ok()) as LRESULT
}

struct Search {
    key: Vec<u16>,
    found: HWND,
}
unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> i32 {
    // EnumWindows 在当前线程同步枚举，也能找到隐藏到托盘的顶层窗口。
    let search = unsafe { &mut *(param as *mut Search) };
    if unsafe { GetPropW(hwnd, search.key.as_ptr()) } == hwnd {
        search.found = hwnd;
        return 0;
    }
    1
}

pub(crate) fn forward(dir: &Path, mut id: u128) -> Result<()> {
    let mut search = Search {
        key: property(dir)?,
        found: std::ptr::null_mut(),
    };
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        unsafe { EnumWindows(Some(visit), (&raw mut search) as LPARAM) };
        if !search.found.is_null() {
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "数据目录已被占用，无法联系正在运行的 Ninix"
        );
        std::thread::sleep(Duration::from_millis(60));
    }
    let data = COPYDATASTRUCT {
        dwData: TAG,
        cbData: 16,
        lpData: (&raw mut id).cast(),
    };
    let mut result = 0;
    // 仅在尚未找到窗口时等待。发送之后即使超时也不重发，避免游戏重复启动。
    let ok = unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(search.found, &mut pid);
        if pid != 0 {
            AllowSetForegroundWindow(pid);
        }
        SendMessageTimeoutW(
            search.found,
            WM_COPYDATA,
            0,
            (&raw const data) as LPARAM,
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            3000,
            &mut result,
        )
    };
    ensure!(
        ok != 0 && result == 1,
        "未能确认转交结果，请检查已打开的 Ninix 窗口"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_one_registered_id_can_be_requested() -> Result<()> {
        let parse = |args: &[&str]| request(&args.iter().map(OsString::from).collect::<Vec<_>>());
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(parse(&[])?, Some(0));
        assert_eq!(parse(&["a.exe", "b.json"])?, None);
        assert_eq!(
            parse(&["--launch", id])?,
            Some(u128::from_str_radix(id, 16)?)
        );
        for args in [
            vec!["--launch"],
            vec!["--launch", "a.exe"],
            vec!["--launch", id, "extra"],
            vec!["a.exe", "--launch", id],
            vec!["--launch", "00000000000000000000000000000000"],
        ] {
            assert!(parse(&args).is_err());
        }
        Ok(())
    }
}
