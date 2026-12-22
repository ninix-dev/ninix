//! 启动器和首次设置页用固定的逻辑尺寸。GPUI 负责布局、文字和鼠标坐标换算。
use gpui::{App, Bounds, TitlebarOptions, Window, WindowBounds, WindowOptions, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
};

pub(crate) static MAIN: Design = Design(1184, 668);
pub(crate) static WELCOME: Design = Design(1000, 600);
pub(crate) struct Design(i32, i32);

const SUBCLASS: usize = 0x4e59;
const FIT: u32 = WM_APP + 0x370;

pub(crate) fn enable_dpi() {
    // 在创建任何 HWND 之前设置。若宿主已通过清单声明，Windows 会保留其设置。
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

impl Design {
    pub(crate) fn options(&self, cx: &App) -> WindowOptions {
        let bounds = Bounds::centered(None, size(px(self.0 as f32), px(self.1 as f32)), cx);
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            is_resizable: false,
            titlebar: Some(TitlebarOptions {
                title: Some("Ninix".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            app_owns_titlebar_drag: true,
            ..Default::default()
        }
    }

    pub(crate) fn attach(&'static self, window: &Window) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(raw) = handle.as_raw() else {
            return;
        };
        let hwnd = raw.hwnd.get() as HWND;
        // 只传入静态常量的地址，不持有窗口或实体的引用。首次适配等创建完成后再执行。
        unsafe {
            if SetWindowSubclass(
                hwnd,
                Some(handle_message),
                SUBCLASS,
                self as *const _ as usize,
            ) != 0
            {
                PostMessageW(hwnd, FIT, 0, 0);
            }
        }
    }

    fn fit(&self, dpi: i32, width: i32, height: i32) -> (i32, i32, i32) {
        // 仅在工作区不足时限制有效 DPI。渲染和输入共用一个比例，且每次都从原尺寸计算。
        let effective = dpi
            .min(width * 96 / self.0)
            .min(height * 96 / self.1)
            .max(1);
        let scale = |v: i32| (v * effective + 48) / 96;
        (effective, scale(self.0), scale(self.1))
    }
}

unsafe extern "system" fn handle_message(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_SYSCOMMAND if matches!(wp as u32 & 0xfff0, SC_MAXIMIZE | SC_SIZE) => return 0,
            WM_NCLBUTTONDBLCLK if wp as u32 == HTCAPTION => return 0,
            WM_DISPLAYCHANGE | WM_EXITSIZEMOVE => {
                PostMessageW(hwnd, FIT, 0, 0);
            }
            WM_SETTINGCHANGE if wp as u32 == SPI_SETWORKAREA => {
                PostMessageW(hwnd, FIT, 0, 0);
            }
            WM_DPICHANGED | FIT => {
                let design = &*(data as *const Design);
                let mut outer = RECT::default();
                let mut client = RECT::default();
                if IsIconic(hwnd) == 0
                    && GetWindowRect(hwnd, &mut outer) != 0
                    && GetClientRect(hwnd, &mut client) != 0
                {
                    let (dpi, target) = if msg == WM_DPICHANGED && lp != 0 {
                        // 系统提供新显示器上的建议矩形，生命周期限于本次消息。
                        ((wp & 0xffff) as i32, *(lp as *const RECT))
                    } else {
                        (GetDpiForWindow(hwnd) as i32, outer)
                    };
                    let monitor = MonitorFromRect(&target, MONITOR_DEFAULTTONEAREST);
                    let mut info = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if dpi > 0 && GetMonitorInfoW(monitor, &mut info) != 0 {
                        let work = info.rcWork;
                        let dx = outer.right - outer.left - client.right;
                        let dy = outer.bottom - outer.top - client.bottom;
                        let (effective, width, height) = design.fit(
                            dpi,
                            work.right - work.left - dx,
                            work.bottom - work.top - dy,
                        );
                        if msg == FIT && (width, height) == (client.right, client.bottom) {
                            return 0;
                        }
                        let (w, h) = (width + dx, height + dy);
                        let left = target.left.min(work.right - w).max(work.left);
                        let top = target.top.min(work.bottom - h).max(work.top);
                        let rect = RECT {
                            left,
                            top,
                            right: left + w,
                            bottom: top + h,
                        };
                        // 使用 GPUI 原有的 DPI 处理更新渲染器、命中测试和窗口尺寸，避免二次缩放。
                        let scale = effective as usize;
                        return DefSubclassProc(
                            hwnd,
                            WM_DPICHANGED,
                            scale | scale << 16,
                            (&raw const rect) as LPARAM,
                        );
                    }
                }
                if msg == FIT {
                    return 0;
                }
            }
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(handle_message), id);
            }
            _ => (),
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "需要 Windows 桌面，在独立 GPUI 窗口中模拟 DPI 切换"]
    fn dpi_changes_keep_the_same_viewport() {
        use gpui::AppContext as _;
        use std::time::Duration;
        // 缩小测试窗口，确保 200% 在普通测试桌面也放得下。只通知本进程的窗口。
        static SAMPLE: Design = Design(480, 280);
        let (send, results) = std::sync::mpsc::channel();
        enable_dpi();
        gpui_platform::application().run(move |cx| {
            let options = WindowOptions {
                show: false,
                focus: false,
                ..SAMPLE.options(cx)
            };
            let opened = cx.open_window(options, |window, cx| {
                SAMPLE.attach(window);
                cx.new(|_| gpui::EmptyView)
            });
            cx.spawn(async move |cx| {
                let window = opened.await.unwrap();
                let hwnd = window
                    .update(cx, |_, window, _| {
                        let raw = HasWindowHandle::window_handle(window).unwrap();
                        let RawWindowHandle::Win32(raw) = raw.as_raw() else {
                            unreachable!()
                        };
                        raw.hwnd.get()
                    })
                    .unwrap();
                for dpi in [120usize, 144, 192, 96] {
                    cx.background_executor()
                        .timer(Duration::from_millis(80))
                        .await;
                    let mut rect = RECT::default();
                    unsafe {
                        GetWindowRect(hwnd as HWND, &mut rect);
                        SendMessageW(
                            hwnd as HWND,
                            WM_DPICHANGED,
                            dpi | dpi << 16,
                            (&raw const rect) as LPARAM,
                        );
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let sample = window
                        .update(cx, |_, window, _| {
                            (dpi, window.scale_factor(), window.viewport_size())
                        })
                        .unwrap();
                    send.send(sample).unwrap();
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        let samples: Vec<_> = results.try_iter().collect();
        assert_eq!(samples.len(), 4);
        for (dpi, factor, logical) in samples {
            assert_eq!(factor, dpi as f32 / 96.);
            assert_eq!(logical, size(px(480.), px(280.)));
        }
    }

    #[test]
    fn normal_work_area_preserves_logical_dimensions_at_each_dpi() {
        assert_eq!(MAIN.fit(96, 1920, 1040), (96, 1184, 668));
        assert_eq!(MAIN.fit(120, 1920, 1040), (120, 1480, 835));
        assert_eq!(MAIN.fit(144, 1920, 1040), (144, 1776, 1002));
        assert_eq!(MAIN.fit(192, 3840, 2080), (192, 2368, 1336));
        assert_eq!(WELCOME.fit(144, 1920, 1040), (144, 1500, 900));
    }

    #[test]
    fn high_scale_fits_both_axes_without_distorting_the_design() {
        for design in [&MAIN, &WELCOME] {
            for (w, h) in [(1920, 1000), (1280, 660), (900, 1280), (1024, 600)] {
                let (dpi, width, height) = design.fit(240, w, h);
                assert!(width <= w && height <= h);
                assert!((width * 96 - design.0 * dpi).abs() <= 48);
                assert!((height * 96 - design.1 * dpi).abs() <= 48);
                assert!((dpi + 1) * design.0 > w * 96 || (dpi + 1) * design.1 > h * 96);
            }
        }
    }
}
