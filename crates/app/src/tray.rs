//! 托盘图标依附主窗口，沿用 GPUI 的消息循环与退出路径。
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::OnceLock;
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    w,
};

const ICON: u32 = WM_APP + 0x361;
const HIDE: u32 = ICON + 1;
// 旧版启动器按普通关闭处理，新版检查任务后再退出。
pub(crate) const SETUP_CLOSE: usize = 0x4e495855;
const SUBCLASS: usize = 0x4e58;
static TASKBAR: OnceLock<u32> = OnceLock::new();

#[derive(Default)]
pub(crate) struct Tray(usize);

impl Tray {
    pub fn attach(window: &gpui::Window, close_to_tray: bool) -> Self {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return Self::default();
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return Self::default();
        };
        let tray = Self(handle.hwnd.get() as usize);
        TASKBAR.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
        if !tray.configure(close_to_tray) {
            return Self::default();
        }
        show_icon(tray.0 as HWND);
        tray
    }
    pub(crate) fn inbox(
        &self,
        dir: &std::path::Path,
    ) -> anyhow::Result<async_channel::Receiver<crate::instance::Request>> {
        crate::instance::attach(self.0 as HWND, dir)
    }
    pub(crate) fn show(&self) {
        if self.0 != 0 {
            restore(self.0 as HWND)
        }
    }
    pub(crate) fn notify_updates(&self, unread: usize) {
        if self.0 == 0 || unread == 0 {
            return;
        }
        let mut data = icon(self.0 as HWND);
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        let title = "Ninix · 游戏更新";
        let body = format!("有 {unread} 条未读的更新或预下载通知，点击查看游戏更新中心。");
        for (slot, ch) in data.szInfoTitle.iter_mut().zip(title.encode_utf16()) {
            *slot = ch;
        }
        for (slot, ch) in data.szInfo.iter_mut().zip(body.encode_utf16()) {
            *slot = ch;
        }
        // 即便系统未展示横幅，站内通知也已独立保存。
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    pub fn configure(&self, enabled: bool) -> bool {
        self.0 != 0
            && unsafe {
                SetWindowSubclass(self.0 as HWND, Some(handle), SUBCLASS, enabled as usize) != 0
            }
    }
    pub fn minimize(&self, to_tray: bool) {
        if self.0 != 0 {
            unsafe {
                if to_tray {
                    PostMessageW(self.0 as HWND, HIDE, 0, 0);
                } else {
                    PostMessageW(self.0 as HWND, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0);
                }
            }
        }
    }
}

fn icon(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}
fn show_icon(hwnd: HWND) -> bool {
    let mut data = icon(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = ICON;
    for (slot, ch) in data.szTip.iter_mut().zip("Ninix".encode_utf16()) {
        *slot = ch;
    }
    unsafe {
        data.hIcon = LoadIconW(GetModuleHandleW(std::ptr::null()), 1usize as _);
        if data.hIcon.is_null() {
            data.hIcon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
        }
        Shell_NotifyIconW(NIM_MODIFY, &data) != 0 || Shell_NotifyIconW(NIM_ADD, &data) != 0
    }
}
fn restore(hwnd: HWND) {
    unsafe {
        ShowWindow(
            hwnd,
            if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        SetForegroundWindow(hwnd);
    }
}
fn menu(hwnd: HWND) {
    unsafe {
        let mut point = POINT::default();
        if GetCursorPos(&mut point) == 0 {
            return;
        }
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, 1, w!("打开 Ninix"));
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, 2, w!("退出 Ninix"));
        SetForegroundWindow(hwnd);
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        match selected {
            1 => restore(hwnd),
            2 => {
                SetWindowSubclass(hwnd, Some(handle), SUBCLASS, 0);
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            _ => (),
        }
    }
}

// 回调只保存是否拦截关闭的数值，不持有 GPUI 对象或可失效的 Rust 指针。
unsafe extern "system" fn handle(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    enabled: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_COPYDATA {
            return crate::instance::receive(lp);
        }
        if msg == WM_CLOSE && wp == SETUP_CLOSE {
            return crate::instance::enqueue(crate::instance::Request::ExitForUpdate);
        }
        if msg == ICON && wp == 1 {
            match lp as u32 {
                WM_LBUTTONUP => restore(hwnd),
                WM_RBUTTONUP => menu(hwnd),
                NIN_BALLOONUSERCLICK => {
                    crate::instance::enqueue(crate::instance::Request::GameUpdates);
                }
                _ => (),
            }
            return 0;
        }
        if msg == HIDE || (msg == WM_CLOSE && enabled != 0) {
            // Explorer 暂不可用时必须留一个能找回窗口的入口。
            ShowWindow(
                hwnd,
                if show_icon(hwnd) {
                    SW_HIDE
                } else {
                    SW_MINIMIZE
                },
            );
            return 0;
        }
        if msg != 0 && TASKBAR.get() == Some(&msg) && !show_icon(hwnd) && IsWindowVisible(hwnd) == 0
        {
            restore(hwnd);
        }
        if msg == WM_NCDESTROY {
            Shell_NotifyIconW(NIM_DELETE, &icon(hwnd));
            RemoveWindowSubclass(hwnd, Some(handle), SUBCLASS);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
