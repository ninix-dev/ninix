use super::*;
use std::time::Instant;

#[test]
fn scaled_login_keeps_the_form_in_view() {
    for (width, height, dpi) in [(520, 720, 96), (780, 920, 144), (1040, 900, 192)] {
        let zoom = form_zoom(width, height, dpi);
        let factor = zoom * f64::from(dpi) / 96.;
        assert!(f64::from(width) / factor >= 480. && f64::from(height) / factor >= 640.);
        assert!(zoom <= 1.);
    }
}

#[test]
fn only_the_login_document_is_allowed() {
    assert!(login_page(&entry("fixture", "test")));
    for url in [
        "http://hyp-api.mihoyo.com/index.html",
        "https://hyp-api.mihoyo.com.invalid/index.html",
        "https://hyp-api.mihoyo.com/index.html/other",
        "https://hyp-api.mihoyo.com@invalid.test/index.html",
        "https://www.miyoushe.com/ys",
    ] {
        assert!(!login_page(url));
    }
}

// 只返回页面是否出现登录控件，不读取表单值或二维码内容。
fn ready(web: &ICoreWebView2) -> Result<bool> {
    let (tx, rx) = mpsc::channel();
    let view = web.clone();
    webview2_com::ExecuteScriptCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            view.ExecuteScript(
                w!(r#"(() => {
                const popup = document.querySelector('#hyp-account-popup');
                const root = document.querySelector('#root');
                return !!root && getComputedStyle(root).visibility === 'hidden'
                    && !!popup && /验证码|密码登录|账号登录|扫码登录/.test(popup.innerText)
                    && [...popup.querySelectorAll('input,canvas')].some(el => {
                        const r = el.getBoundingClientRect();
                        return r.width > 0 && r.height > 0 && r.left >= 0 && r.top >= 0
                            && r.right <= innerWidth && r.bottom <= innerHeight
                            && getComputedStyle(el).visibility === 'visible';
                    });
            })()"#),
                &handler,
            )
            .map_err(Into::into)
        }),
        Box::new(move |hr, value| {
            hr?;
            let _ = tx.send(value == "true");
            Ok(())
        }),
    )?;
    Ok(rx.recv()?)
}

fn exercise(files: assets::Assets, local: bool) -> Result<()> {
    let root = tempfile::tempdir()?;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _com = Com;
        let host = create_host(w!("Ninix 登录组件测试"), 540, 760)?;
        let ctrl = create_controller(root.path(), host.0, None)?;
        let web = ctrl.0.CoreWebView2()?;
        configure(&web, host.0, None, None, None)?;
        let page = entry("00000000-0000-4000-8000-000000000000", "fixture");
        let result = install(&web, files, &page)?;
        ctrl.0.SetBounds(RECT {
            left: 0,
            top: 0,
            right: 480,
            bottom: 640,
        })?;
        ctrl.0.SetIsVisible(true)?;
        ensure!(SetTimer(Some(host.0), 1, 250, None) != 0, "timer");
        navigate(&web, &page)?;
        let mut msg = MSG::default();
        let start = Instant::now();
        while start.elapsed().as_secs() < 25 {
            ensure!(GetMessageW(&mut msg, None, 0, 0).0 > 0, "测试窗口意外关闭");
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if let Ok(login) = result.try_recv() {
                ensure!(local && login.is_some(), "未收到预期的虚构登录回调");
                return Ok(());
            }
            if !local && msg.message == WM_TIMER && ready(&web)? {
                return Ok(());
            }
        }
    }
    anyhow::bail!("通行证组件未在规定时间内就绪")
}

#[test]
#[ignore = "只在本地 InPrivate 页面验证虚构登录回调，不使用账号"]
fn local_login_callback() -> Result<()> {
    let html = br#"<!doctype html><script>
        HYPClient.invokeMethod('sendBetaLoginCredential', {});
        HYPClient.invokeMethod('sendBetaLoginCredential', {aid:'101',mid:'fixture',cookie:'sample'});
        HYPClient.invokeMethod('exitApp');
    </script>"#;
    exercise(assets::Assets::from([("index.html", html.to_vec())]), true)
}

#[test]
#[ignore = "联网加载固定版本的登录组件，只检查访客页面是否显示登录表单"]
fn anonymous_login_form() -> Result<()> {
    let cache = tempfile::tempdir()?;
    let files = assets::load(cache.path())?;
    exercise(files, false)
}
