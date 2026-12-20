//! 每个战绩窗口有独立的 STA。预热只创建空窗口，点击之后才交付会话。
use super::*;
use ninix_hoyo_sdk::records::Session;
use std::{path::PathBuf, rc::Rc, thread};

struct Launch {
    dir: PathBuf,
    game: GameId,
    session: Session,
    user: serde_json::Value,
    active: Weak<WindowSignal>,
}

pub(crate) struct WarmWindow {
    send: mpsc::Sender<Launch>,
    worker: thread::JoinHandle<Result<()>>,
}

impl WarmWindow {
    pub(crate) fn prepare() -> Option<Self> {
        let (send, recv) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("records-sta".into())
            .spawn(move || {
                let _com = apartment()?;
                let host = records::host()?;
                let mut msg = MSG::default();
                // 保持 HWND 所在线程的消息泵运转。移开鼠标时 sender 析构，立即释放窗口。
                loop {
                    match recv.recv_timeout(Duration::from_millis(32)) {
                        Ok(launch) => return run(host, launch),
                        Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                        Err(mpsc::RecvTimeoutError::Timeout) => unsafe {
                            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                                let _ = TranslateMessage(&msg);
                                DispatchMessageW(&msg);
                            }
                        },
                    }
                }
            })
            .ok()?;
        Some(Self { send, worker })
    }
}

fn apartment() -> Result<Com> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    Ok(Com)
}

pub(super) fn open(
    dir: &Path,
    game: GameId,
    session: Session,
    role: Option<(&str, &str)>,
    active: Weak<WindowSignal>,
    warm: Option<WarmWindow>,
) -> Result<()> {
    // 旧的子进程会剔除这些覆盖项。进程内不能修改其他线程共享的环境，
    // 避免把会话交给被重定向到其他目录或已开启调试的 WebView。
    ensure!(
        [
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
            "WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER",
            "WEBVIEW2_USER_DATA_FOLDER"
        ]
        .iter()
        .all(|key| std::env::var_os(key).is_none_or(|s| s.is_empty())),
        WindowHint("检测到 WebView2 环境覆盖设置，请关闭后再打开战绩。")
    );
    let user = bridge::user_info(role);
    let launch = Launch {
        dir: dir.to_owned(),
        game,
        session,
        user,
        active,
    };
    let launch = if let Some(warm) = warm {
        match warm.send.send(launch) {
            Ok(()) => {
                return warm
                    .worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("战绩窗口异常退出"))?;
            }
            Err(failed) => failed.0,
        }
    } else {
        launch
    };
    let _com = apartment()?;
    run(records::host()?, launch)
}

fn run(host: Host, launch: Launch) -> Result<()> {
    let Launch {
        dir,
        game,
        session,
        user,
        active,
    } = launch;
    let hwnd = host.0;
    let cancelled = || active.strong_count() == 0 || frame::closed();
    if cancelled() {
        return Ok(());
    }
    frame::present(hwnd)?;
    // 注册与浏览器初始化并行。第一条网页请求之前必须取得注册结果或回退到账号的设备。
    let (send, device) = mpsc::channel();
    let root = dir.join("credentials");
    thread::Builder::new()
        .name("records-device".into())
        .spawn(move || {
            let _ = send.send(device::get(&root).ok());
        })?;
    let controller = create_controller(
        &crate::profile::cache(&dir).join("webview2/records"),
        hwnd,
        Some((game, &session.records)),
    )?;
    if cancelled() {
        return Ok(());
    }
    unsafe {
        controller.0.SetIsVisible(false)?;
    }
    let web = unsafe { controller.0.CoreWebView2()? };
    let state = Rc::new(bridge::State::default());
    state.select(user);
    configure(&web, hwnd, Some(game), Some(&session), Some(&state))?;
    records::enable_back(&controller.0, hwnd)?;
    records::follow_title(&web, hwnd, game)?;
    let mut token = 0;
    unsafe {
        web.add_NavigationCompleted(
            &webview2_com::NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                frame::loaded(hwnd);
                Ok(())
            })),
            &mut token,
        )?;
    }
    let target = start_url(game, true);
    let mut navigated = false;
    let mut visible = false;
    let mut previous = RECT::default();
    let mut msg = MSG::default();
    while !cancelled() {
        if let Some(event) = active.upgrade().and_then(|live| live.take()) {
            if state.select(event.user()) && navigated {
                frame::dismiss(hwnd);
                navigate(&web, target)?;
            }
            unsafe {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
        }
        let bounds = frame::web_bounds(hwnd);
        if previous != bounds && bounds.bottom > bounds.top && bounds.right > 0 {
            unsafe {
                controller.0.SetBounds(bounds)?;
            }
            previous = bounds;
        }
        if !navigated {
            match device.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {}
                result => {
                    state.device.replace(result.ok().flatten());
                    if cancelled() {
                        break;
                    }
                    navigate(&web, target)?;
                    navigated = true;
                }
            }
        }
        if let Some(preview) = state.sharing.take(&web) {
            frame::preview(hwnd, preview);
        }
        frame::handle_action(hwnd);
        let show = frame::show_browser();
        if show != visible {
            unsafe {
                controller.0.SetIsVisible(show)?;
            }
            visible = show;
        }
        let result = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        ensure!(result >= 0, "战绩窗口响应失败");
        if result == 0 {
            break;
        }
        if msg.hwnd == hwnd && msg.message == GO_BACK {
            if !frame::dismiss(hwnd) {
                let mut back = Default::default();
                unsafe {
                    web.CanGoBack(&mut back)?;
                    if back.as_bool() {
                        web.GoBack()?;
                    }
                }
            }
        } else {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;
