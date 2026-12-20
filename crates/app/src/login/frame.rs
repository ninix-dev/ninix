//! 原战绩窗口的 32 DIP 标题栏、加载提示和分享预览。每个 STA 只承载一个窗口。
use super::{GO_BACK, Host, SC_RECORD_BACK, create_window, share::Bitmap};
use anyhow::{Result, ensure};
use std::{
    cell::RefCell,
    ptr::{null, null_mut},
    rc::Rc,
    time::Instant,
};
use windows::{
    Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    core::w,
};
use windows_sys::Win32::{
    Foundation::{HWND as Handle, POINT, RECT as Rect},
    Graphics::{Dwm::*, Gdi::*},
    System::Registry::*,
    UI::{
        Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Minimize,
    Maximize,
    Close,
    Save,
    Copy,
    Dismiss,
}

#[derive(Default)]
struct Frame {
    dark: bool,
    closed: bool,
    loading: Option<Instant>,
    preview: Option<Rc<Bitmap>>,
    scroll: i32,
    hover: Option<Button>,
    pressed: Option<Button>,
    action: Option<Button>,
}
thread_local! { static UI: RefCell<Frame> = RefCell::new(Frame::default()); }

fn invalidate(hwnd: Handle) {
    unsafe {
        InvalidateRect(hwnd, null(), 0);
    }
}

fn dark_mode() -> bool {
    let mut light = 1u32;
    let mut size = 4;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            windows_sys::w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            windows_sys::w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut light).cast(),
            &mut size,
        );
    }
    light == 0
}

pub(super) fn create(bounds: RECT) -> Result<Host> {
    let dark = dark_mode();
    UI.set(Frame {
        dark,
        ..Default::default()
    });
    let host = create_window(w!("战绩"), bounds, w!("NinixRecords"), Some(procedure))?;
    let hwnd = host.0.0;
    let flag = i32::from(dark);
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const flag).cast(),
            4,
        );
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
        );
    }
    Ok(host)
}

pub(super) fn present(hwnd: HWND) -> Result<()> {
    UI.with_borrow_mut(|f| f.loading = Some(Instant::now()));
    unsafe {
        ensure!(SetTimer(hwnd.0, 1, 32, None) != 0, "战绩窗口计时器不可用");
        ShowWindow(hwnd.0, SW_SHOW);
        UpdateWindow(hwnd.0);
    }
    Ok(())
}

pub(super) fn loaded(hwnd: HWND) {
    if UI.with_borrow_mut(|f| f.loading.take().is_some()) {
        unsafe {
            SetTimer(hwnd.0, 1, 120, None);
        }
        invalidate(hwnd.0);
    }
}

pub(super) fn closed() -> bool {
    UI.with_borrow(|f| f.closed)
}

pub(super) fn show_browser() -> bool {
    UI.with_borrow(|f| f.loading.is_none() && f.preview.is_none())
}

pub(super) fn preview(hwnd: HWND, bitmap: Bitmap) {
    UI.with_borrow_mut(|f| {
        f.preview = Some(Rc::new(bitmap));
        f.scroll = 0;
    });
    invalidate(hwnd.0);
}

pub(super) fn dismiss(hwnd: HWND) -> bool {
    let dismissed = UI.with_borrow_mut(|f| f.preview.take().is_some());
    if dismissed {
        invalidate(hwnd.0);
    }
    dismissed
}

pub(super) fn handle_action(hwnd: HWND) {
    // 文件选择器会运行嵌套消息泵。先释放 STA 状态的借用，再打开对话框。
    let (action, image) = UI.with_borrow_mut(|f| (f.action.take(), f.preview.clone()));
    let Some(image) = image else {
        return;
    };
    let result = match action {
        Some(Button::Save) => image.save(hwnd),
        Some(Button::Copy) => image.copy(hwnd),
        Some(Button::Dismiss) => Ok(true),
        _ => return,
    };
    match result {
        Ok(true) => {
            dismiss(hwnd);
        }
        Ok(false) => {}
        Err(_) => unsafe {
            MessageBoxW(
                hwnd.0,
                windows_sys::w!("无法保存或复制图片，请重试。"),
                windows_sys::w!("战绩"),
                MB_ICONWARNING,
            );
        },
    }
}

struct Layout {
    width: i32,
    height: i32,
    dpi: i32,
}

impl Layout {
    fn get(hwnd: Handle) -> Self {
        let mut rect = Rect::default();
        unsafe {
            GetClientRect(hwnd, &mut rect);
            Self {
                width: rect.right,
                height: rect.bottom,
                dpi: GetDpiForWindow(hwnd).max(96) as i32,
            }
        }
    }
    fn px(&self, n: i32) -> i32 {
        (n * self.dpi + 48) / 96
    }
    fn top(&self) -> i32 {
        self.px(32)
    }
    fn buttons(&self) -> [(Button, Rect); 6] {
        let w = self.width;
        let h = self.height;
        let title = |n| {
            rect(
                w - self.px(46 * n),
                0,
                w - self.px(46 * (n - 1)),
                self.top(),
            )
        };
        let bottom = |x, y| rect(x, h - self.px(46), y, h - self.px(12));
        [
            (Button::Minimize, title(3)),
            (Button::Maximize, title(2)),
            (Button::Close, title(1)),
            (Button::Save, bottom(self.px(12), self.px(88))),
            (Button::Copy, bottom(self.px(100), self.px(176))),
            (Button::Dismiss, bottom(w - self.px(52), w - self.px(12))),
        ]
    }
    fn hit(&self, x: i32, y: i32, preview: bool) -> Option<Button> {
        self.buttons()
            .into_iter()
            .take(if preview { 6 } else { 3 })
            .find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|e| e.0)
    }
    fn image_height(&self, bmp: &Bitmap) -> i32 {
        let header = &bmp.info.bmiHeader;
        (self.width as i64 * -i64::from(header.biHeight) / i64::from(header.biWidth))
            .clamp(1, i32::MAX.into()) as i32
    }
    fn max_scroll(&self, bmp: &Bitmap) -> i32 {
        self.image_height(bmp)
            .saturating_sub((self.height - self.top() - self.px(58)).max(0))
            .max(0)
    }
}

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect {
        left,
        top,
        right,
        bottom,
    }
}

pub(super) fn web_bounds(hwnd: HWND) -> RECT {
    let l = Layout::get(hwnd.0);
    RECT {
        left: 0,
        top: l.top(),
        right: l.width,
        bottom: l.height,
    }
}

fn coords(lp: isize) -> (i32, i32) {
    (lp as i16 as i32, (lp >> 16) as i16 as i32)
}

unsafe extern "system" fn procedure(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let hwnd = window.0;
    unsafe {
        let default = || DefWindowProcW(hwnd, msg, wp.0, lp.0);
        match msg {
            WM_NCCALCSIZE if wp.0 != 0 => {
                // 自绘标题栏，最大化时保留系统为屏幕边界预留的尺寸。
                let area = lp.0 as *mut NCCALCSIZE_PARAMS;
                let before = (*area).rgrc[0];
                default();
                let border = if IsZoomed(hwnd) != 0 {
                    (*area).rgrc[0].left - before.left
                } else {
                    0
                };
                (*area).rgrc[0].top = before.top + border;
                LRESULT(0)
            }
            WM_NCHITTEST => {
                let (x, y) = coords(lp.0);
                let mut p = POINT { x, y };
                ScreenToClient(hwnd, &mut p);
                let l = Layout::get(hwnd);
                if p.x < 0 || p.x >= l.width || p.y >= l.height {
                    return LRESULT(default());
                }
                let hit = if p.y < l.px(5) && IsZoomed(hwnd) == 0 {
                    HTTOP
                } else if p.y < l.top() && l.hit(p.x, p.y, false).is_none() {
                    HTCAPTION
                } else {
                    HTCLIENT
                };
                LRESULT(hit as isize)
            }
            WM_PAINT => {
                paint(hwnd);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_CLOSE => {
                UI.with_borrow_mut(|f| f.closed = true);
                LRESULT(0)
            }
            WM_SETTEXT | WM_SIZE | WM_ACTIVATE => {
                let result = default();
                invalidate(hwnd);
                LRESULT(result)
            }
            WM_GETMINMAXINFO => {
                let result = default();
                let l = Layout::get(hwnd);
                let sizes = &mut *(lp.0 as *mut MINMAXINFO);
                sizes.ptMinTrackSize.x = sizes.ptMinTrackSize.x.max(l.px(284));
                sizes.ptMinTrackSize.y = sizes.ptMinTrackSize.y.max(l.px(180));
                LRESULT(result)
            }
            WM_DPICHANGED => {
                let area = *(lp.0 as *const Rect);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    area.left,
                    area.top,
                    area.right - area.left,
                    area.bottom - area.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                LRESULT(0)
            }
            WM_TIMER if wp.0 == 1 => {
                if UI.with_borrow(|f| f.loading.is_some() && f.preview.is_none()) {
                    let l = Layout::get(hwnd);
                    let cx = l.width / 2;
                    let cy = (l.height + l.top()) / 2 - l.px(16);
                    let r = l.px(17);
                    InvalidateRect(hwnd, &rect(cx - r, cy - r, cx + r, cy + r), 0);
                }
                LRESULT(0)
            }
            WM_SYSCOMMAND if wp.0 & 0xfff0 == SC_RECORD_BACK => {
                PostMessageW(hwnd, GO_BACK, 0, 0);
                LRESULT(0)
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
                let (x, y) = coords(lp.0);
                let l = Layout::get(hwnd);
                let hit = l.hit(x, y, UI.with_borrow(|f| f.preview.is_some()));
                if msg == WM_MOUSEMOVE {
                    if UI.with_borrow_mut(|f| std::mem::replace(&mut f.hover, hit) != hit) {
                        let mut track = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        TrackMouseEvent(&mut track);
                        invalidate(hwnd);
                    }
                } else if msg == WM_LBUTTONDOWN {
                    SetCapture(hwnd);
                    UI.with_borrow_mut(|f| f.pressed = hit);
                    invalidate(hwnd);
                } else {
                    let down = UI.with_borrow_mut(|f| f.pressed.take());
                    ReleaseCapture();
                    if down == hit
                        && let Some(button) = hit
                    {
                        let cmd = match button {
                            Button::Close => SC_CLOSE,
                            Button::Minimize => SC_MINIMIZE,
                            Button::Maximize if IsZoomed(hwnd) != 0 => SC_RESTORE,
                            Button::Maximize => SC_MAXIMIZE,
                            _ => {
                                UI.with_borrow_mut(|f| f.action = Some(button));
                                0
                            }
                        };
                        if cmd != 0 {
                            PostMessageW(hwnd, WM_SYSCOMMAND, cmd as usize, 0);
                        }
                    }
                    invalidate(hwnd);
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                UI.with_borrow_mut(|f| f.hover = None);
                invalidate(hwnd);
                LRESULT(0)
            }
            WM_MOUSEWHEEL if UI.with_borrow(|f| f.preview.is_some()) => {
                let l = Layout::get(hwnd);
                let delta = (wp.0 >> 16) as i16 as i32;
                UI.with_borrow_mut(|f| {
                    if let Some(img) = &f.preview {
                        f.scroll = (f.scroll - delta * l.px(72) / 120).clamp(0, l.max_scroll(img));
                    }
                });
                invalidate(hwnd);
                LRESULT(0)
            }
            WM_KEYDOWN if wp.0 == 27 && dismiss(window) => LRESULT(0),
            _ => LRESULT(default()),
        }
    }
}

fn fill(dc: HDC, r: Rect, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &r, brush);
        DeleteObject(brush);
    }
}

fn text(dc: HDC, mut r: Rect, value: &str, size: i32, color: u32, icon: bool, center: bool) {
    let name = if icon {
        windows_sys::w!("Segoe MDL2 Assets")
    } else {
        windows_sys::w!("Microsoft YaHei UI")
    };
    let content: Vec<u16> = value.encode_utf16().collect();
    unsafe {
        let font = CreateFontW(
            -size,
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            ANTIALIASED_QUALITY as u32,
            0,
            name,
        );
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            content.as_ptr(),
            content.len() as i32,
            &mut r,
            DT_NOPREFIX
                | DT_SINGLELINE
                | DT_VCENTER
                | DT_END_ELLIPSIS
                | if center { DT_CENTER } else { 0 },
        );
        SelectObject(dc, old);
        DeleteObject(font);
    }
}

fn paint(hwnd: Handle) {
    let l = Layout::get(hwnd);
    let (w, h) = (l.width, l.height);
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let target = BeginPaint(hwnd, &mut ps);
        let area = ps.rcPaint;
        if target.is_null() || area.right <= area.left || area.bottom <= area.top {
            EndPaint(hwnd, &ps);
            return;
        }
        let height = h;
        let dc = CreateCompatibleDC(target);
        let paint_width = area.right - area.left;
        let paint_height = area.bottom - area.top;
        let buffer = CreateCompatibleBitmap(target, paint_width, paint_height);
        SetViewportOrgEx(dc, -area.left, -area.top, null_mut());
        let prev = SelectObject(dc, buffer);
        let mut title = [0u16; 514];
        let len = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
        let title = String::from_utf16_lossy(&title[..len.max(0) as usize]);
        UI.with_borrow(|f| {
            let fg = if f.dark { 0xffffff } else { 0x1b1b1b };
            let bg = if f.dark { 0x202020 } else { 0xf3f3f3 };
            let hover = if f.dark { 0x3c3c3c } else { 0xd8d8d8 };
            fill(dc, rect(0, 0, w, height), bg);
            if let Some(bmp) = &f.preview {
                let head = &bmp.info.bmiHeader;
                let off = f.scroll.min(l.max_scroll(bmp));
                SetStretchBltMode(dc, HALFTONE);
                SetBrushOrgEx(dc, 0, 0, null_mut());
                StretchDIBits(
                    dc,
                    0,
                    l.top() - off,
                    w,
                    l.image_height(bmp),
                    0,
                    0,
                    head.biWidth,
                    -head.biHeight,
                    bmp.bgra.as_ptr().cast(),
                    &bmp.info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
                fill(
                    dc,
                    rect(0, h - l.px(58), w, h),
                    if f.dark { 0x2c2c2c } else { 0xf9f9f9 },
                );
                fill(dc, rect(0, 0, w, l.top()), bg);
            } else if let Some(time) = f.loading {
                let cx = w / 2;
                let cy = (h + l.top()) / 2 - l.px(16);
                let radius = l.px(13);
                let angle = time.elapsed().as_secs_f64() * 5.0;
                let start = angle + 3.15 + 2.55 * (angle * 0.7).sin();
                let x = |a: f64| cx + (a.cos() * radius as f64) as i32;
                let y = |a: f64| cy + (a.sin() * radius as f64) as i32;
                let pen = CreatePen(PS_SOLID, l.px(3), if f.dark { 0xffc743 } else { 0x9e6700 });
                let old = SelectObject(dc, pen);
                Arc(
                    dc,
                    cx - radius,
                    cy - radius,
                    cx + radius,
                    cy + radius,
                    x(start),
                    y(start),
                    x(angle),
                    y(angle),
                );
                SelectObject(dc, old);
                DeleteObject(pen);
                text(
                    dc,
                    rect(0, cy + l.px(27), w, cy + l.px(47)),
                    "正在加载米游社战绩…",
                    l.px(14),
                    fg,
                    false,
                    true,
                );
            }
            text(
                dc,
                rect(l.px(24), 0, w - l.px(144), l.top()),
                &title,
                l.px(14),
                fg,
                false,
                false,
            );
            for (b, r) in l
                .buttons()
                .into_iter()
                .take(if f.preview.is_some() { 6 } else { 3 })
            {
                let over = f.hover == Some(b);
                let mut color = fg;
                if over {
                    let bg = if b == Button::Close {
                        color = 0xffffff;
                        0x2311c4
                    } else {
                        hover
                    };
                    fill(dc, r, bg);
                }
                let icon = match b {
                    Button::Close => "\u{e8bb}",
                    Button::Minimize => "\u{e921}",
                    Button::Maximize if IsZoomed(hwnd) != 0 => "\u{e923}",
                    Button::Maximize => "\u{e922}",
                    Button::Save => "\u{e74e}",
                    Button::Copy => "\u{e8c8}",
                    Button::Dismiss => "\u{e711}",
                };
                if matches!(b, Button::Save | Button::Copy) {
                    text(
                        dc,
                        rect(r.left, r.top, r.left + l.px(32), r.bottom),
                        icon,
                        l.px(16),
                        color,
                        true,
                        true,
                    );
                    text(
                        dc,
                        rect(r.left + l.px(32), r.top, r.right, r.bottom),
                        if b == Button::Save {
                            "保存"
                        } else {
                            "复制"
                        },
                        l.px(14),
                        color,
                        false,
                        false,
                    );
                } else {
                    text(
                        dc,
                        r,
                        icon,
                        l.px(if b == Button::Dismiss { 16 } else { 10 }),
                        color,
                        true,
                        true,
                    );
                }
            }
        });
        BitBlt(
            target,
            area.left,
            area.top,
            paint_width,
            paint_height,
            dc,
            area.left,
            area.top,
            SRCCOPY,
        );
        SelectObject(dc, prev);
        DeleteObject(buffer);
        DeleteDC(dc);
        EndPaint(hwnd, &ps);
    }
}
