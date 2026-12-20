//! 离线验证隐藏预热、窗口显示、整页截图及预览关闭，不接触玩家账号。
use super::*;
use std::time::Instant;

fn pump(until: impl Fn() -> bool) -> Result<()> {
    let start = Instant::now();
    let mut msg = MSG::default();
    while !until() {
        ensure!(
            start.elapsed() < Duration::from_secs(10),
            "等待战绩窗口超时"
        );
        unsafe {
            ensure!(GetMessageW(&mut msg, None, 0, 0).0 > 0, "窗口提前退出");
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

#[test]
#[ignore = "需要 Windows 桌面和 WebView2，仅加载本地测试页"]
fn records_window_offline() -> Result<()> {
    let warm = WarmWindow::prepare().context("无法预热")?;
    drop(warm.send);
    warm.worker.join().unwrap()?;
    let _com = apartment()?;
    let folder = tempfile::tempdir()?;
    let host = records::host()?;
    let hwnd = host.0;
    assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
    frame::present(hwnd)?;
    assert!(unsafe { IsWindowVisible(hwnd) }.as_bool());
    assert!(!frame::show_browser());
    let start = Instant::now();
    let visual = std::env::var_os("NINIX_RECORD_PREVIEW_TEST").is_some();
    if visual {
        pump(|| start.elapsed() > Duration::from_millis(950))?;
    }
    // 仅向全新的 InPrivate 配置挂载本地测试页面，不发送任何网络请求或登录态。
    let ctrl = create_controller(folder.path(), hwnd, None)?;
    let web = unsafe { ctrl.0.CoreWebView2()? };
    let site = tempfile::tempdir()?;
    let files = site.path().join("app/community-game-records");
    std::fs::create_dir_all(&files)?;
    std::fs::write(
        files.join("test.html"),
        r#"<meta charset="utf-8">
        <body style="margin:0;height:2400px;background:linear-gradient(#198fb9,#182944);color:white">
        <h1>战绩截图测试</h1><script>
        window.mhyWebBridge = (key, res) => {
            document.title = key === "shared" ? "分享完成" : res.data.nickname;
        };
        MiHoYoJSInterface.postMessage({method:"getUserInfo",callback:"user"});
        </script>"#,
    )?;
    let game = GameId::Genshin;
    let state = Rc::new(bridge::State::default());
    state.select(bridge::user_info(Some(("101", "甲"))));
    configure(&web, hwnd, Some(game), None, Some(&state))?;
    records::follow_title(&web, hwnd, game)?;
    let url = "https://webstatic.mihoyo.com/app/community-game-records/test.html";
    let title = || {
        let mut buf = [0u16; 16];
        let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
        String::from_utf16_lossy(&buf[..len as usize])
    };
    let ready = Rc::new(std::cell::Cell::new(false));
    let done = ready.clone();
    unsafe {
        web.cast::<ICoreWebView2_3>()?
            .SetVirtualHostNameToFolderMapping(
                w!("webstatic.mihoyo.com"),
                &HSTRING::from(site.path().as_os_str()),
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY,
            )?;
        ctrl.0.SetBounds(frame::web_bounds(hwnd))?;
        ctrl.0.SetIsVisible(false)?;
        let mut token = 0;
        web.add_NavigationCompleted(
            &webview2_com::NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                done.set(true);
                frame::loaded(hwnd);
                Ok(())
            })),
            &mut token,
        )?;
        navigate(&web, url)?;
    }
    pump(|| ready.get())?;
    assert!(frame::show_browser());
    unsafe {
        ctrl.0.SetIsVisible(true)?;
    }
    pump(|| title() == "甲").context("首次角色回调")?;
    assert!(state.select(bridge::user_info(Some(("102", "乙")))));
    ready.set(false);
    navigate(&web, url)?;
    pump(|| ready.get() && title() == "乙")
        .with_context(|| format!("切换角色回调，标题 {}", title()))?;
    unsafe {
        web.ExecuteScript(
            w!(r#"MiHoYoJSInterface.postMessage({method:"share",callback:"shared",payload:{type:"screenshot"}})"#),
            None,
        )?;
    }
    pump(|| {
        if let Some(image) = state.sharing.take(&web) {
            assert!(-image.info.bmiHeader.biHeight >= 2400);
            unsafe {
                ctrl.0.SetIsVisible(false).unwrap();
            }
            frame::preview(hwnd, image);
            true
        } else {
            false
        }
    })
    .context("分享图片回调")?;
    assert!(!frame::show_browser());
    if visual {
        let start = Instant::now();
        pump(|| start.elapsed() >= Duration::from_secs(4))?;
    }
    pump(|| title() == "分享完成").context("截图完成后通知官网")?;
    assert!(frame::dismiss(hwnd));
    assert!(frame::show_browser());
    unsafe {
        PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))?;
    }
    pump(frame::closed)?;
    Ok(())
}
