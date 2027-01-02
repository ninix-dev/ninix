//! 国服通行证网页登录。仅接受当前 InPrivate 窗口中已校验的 HYP 登录页发来的宿主回调。
use super::*;
use ninix_hoyo_sdk::{launch::PassportLogin, records::Session};
use std::{cell::Cell, rc::Rc};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::Win32::UI::{
    HiDpi::{GetDpiForSystem, GetDpiForWindow},
    Shell::SHCreateMemStream,
};

mod assets;
#[cfg(test)]
mod tests;

const ORIGIN: &str = "https://hyp-api.mihoyo.com/";
const INDEX: &str = "https://hyp-api.mihoyo.com/index.html";

pub(super) fn login_page(uri: &str) -> bool {
    uri.split(['?', '#']).next() == Some(INDEX)
}

fn entry(id: &str, fp: &str) -> String {
    let mut url = url::Url::parse(INDEX).expect("固定的通行证地址");
    url.query_pairs_mut().extend_pairs([
        ("channel", "1"),
        ("subChannel", "1"),
        ("clientEnv", "production"),
        ("cps", "hyp_mihoyo"),
        ("launcherId", "jGHBHlcOq1"),
        ("primaryGame", "hyp_cn"),
        ("version", "1.20.1.392"),
        ("language", "zh-cn"),
        ("deviceId", id),
        ("deviceFp", fp),
        ("deviceName", "Ninix"),
        ("deviceModel", "x86_64"),
        ("osSystem", "Windows"),
        ("useLogin", "true"),
        ("forceLogin", "true"),
        ("useMultiAccount", "false"),
        ("enableBetaLogin", "false"),
        ("enablePay", "false"),
        ("standalone", "false"),
        ("clientPreview", "false"),
        ("uploadLog", "false"),
        ("showUpdateToast", "false"),
    ]);
    url.into()
}

// 只为五个固定静态资源提供内存响应。账号请求直接由登录组件和官网处理。
fn serve(web: &ICoreWebView2, files: assets::Assets, ready: Rc<Cell<bool>>) -> Result<()> {
    let mut token = 0;
    unsafe {
        let env = web.cast::<ICoreWebView2_2>()?.Environment()?;
        for name in files.keys() {
            web.AddWebResourceRequestedFilter(
                &HSTRING::from(format!("{ORIGIN}{name}*")),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            )?;
        }
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut uri = PWSTR::null();
                args.Request()?.Uri(&mut uri)?;
                let uri = take_pwstr(uri);
                let Some(name) = uri.split(['?', '#']).next().and_then(|s| s.strip_prefix(ORIGIN)) else {
                    return Ok(());
                };
                let Some(bytes) = files.get(name) else { return Ok(()) };
                let mime = if name == "index.html" {
                    "text/html"
                } else if name.ends_with(".css") {
                    "text/css"
                } else {
                    "application/javascript"
                };
                let stream = SHCreateMemStream(Some(bytes)).ok_or_else(windows::core::Error::from_thread)?;
                let headers = HSTRING::from(format!("Content-Type: {mime}; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer"));
                let response = env.CreateWebResourceResponse(&stream, 200, w!("OK"), &headers)?;
                args.SetResponse(&response)?;
                if name == "index.html" {
                    ready.set(true);
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

fn install(
    web: &ICoreWebView2,
    files: assets::Assets,
    page: &str,
) -> Result<mpsc::Receiver<Option<PassportLogin>>> {
    let ready = Rc::new(Cell::new(false));
    serve(web, files, ready.clone())?;
    let view = web.clone();
    AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            view.AddScriptToExecuteOnDocumentCreated(
                &HSTRING::from(include_str!("passport.js")),
                &handler,
            )
            .map_err(Into::into)
        }),
        Box::new(|hr, _| hr),
    )?;
    let (tx, rx) = mpsc::sync_channel(1);
    let page = page.to_owned();
    let mut token = 0;
    unsafe {
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |view, args| {
                let (Some(view), Some(args)) = (view, args) else {
                    return Ok(());
                };
                if !ready.get() {
                    return Ok(());
                }
                let mut raw = PWSTR::null();
                args.Source(&mut raw)?;
                let source = take_pwstr(raw);
                view.Source(&mut raw)?;
                let current = take_pwstr(raw);
                if source != current || source.split('#').next() != Some(page.as_str()) {
                    return Ok(());
                }
                args.WebMessageAsJson(&mut raw)?;
                let value = take_pwstr(raw);
                if value.len() > 16384 {
                    return Ok(());
                }
                let Ok(data) = serde_json::from_str::<serde_json::Value>(&value) else {
                    return Ok(());
                };
                let reply = match data["name"].as_str() {
                    Some("exitApp") => None,
                    Some("sendBetaLoginCredential") => {
                        let Ok(login) = PassportLogin::from_callback(&data) else {
                            return Ok(());
                        };
                        Some(login)
                    }
                    _ => return Ok(()),
                };
                ready.set(false);
                let _ = tx.try_send(reply);
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(rx)
}

// 按系统缩放显示通行证。窗口受屏幕高度限制时，保留完整表单所需的逻辑尺寸。
fn form_zoom(width: i32, height: i32, dpi: u32) -> f64 {
    let scale = f64::from(dpi.max(96)) / 96.;
    let fit = (f64::from(width) / 480.).min(f64::from(height) / 640.);
    (fit / scale).clamp(0.25, 1.)
}

fn show(
    dir: &Path,
    files: assets::Assets,
    page: &str,
    active: &Weak<WindowSignal>,
) -> Result<Option<PassportLogin>> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Com;
        let dpi = GetDpiForSystem().max(96) as i32;
        let host = create_host(
            w!("Ninix · 米哈游通行证 · 登录后授权战绩和游戏登录"),
            540 * dpi / 96,
            760 * dpi / 96,
        )?;
        let hwnd = host.0;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let controller = create_controller(dir, hwnd, None)?;
        let web = controller.0.CoreWebView2()?;
        configure(&web, hwnd, None, None, None)?;
        let result = install(&web, files, page)?;
        let mut previous = (RECT::default(), 0);
        let mut resize = || -> Result<()> {
            let mut rect = RECT::default();
            GetClientRect(hwnd, &mut rect)?;
            let dpi = GetDpiForWindow(hwnd);
            if (rect, dpi) != previous && rect.right > 0 && rect.bottom > 0 {
                controller.0.SetBounds(rect)?;
                controller
                    .0
                    .SetZoomFactor(form_zoom(rect.right, rect.bottom, dpi))?;
                previous = (rect, dpi);
            }
            Ok(())
        };
        resize()?;
        controller.0.SetIsVisible(true)?;
        ensure!(
            SetTimer(Some(hwnd), 1, 150, None) != 0,
            "官方窗口计时器不可用"
        );
        if active.strong_count() == 0 {
            return Ok(None);
        }
        navigate(&web, page)?;
        let mut msg = MSG::default();
        loop {
            let status = GetMessageW(&mut msg, None, 0, 0).0;
            ensure!(status >= 0, "官方窗口响应失败");
            if status == 0
                || active.strong_count() == 0
                || (msg.hwnd == hwnd && msg.message == CANCEL)
            {
                return Ok(None);
            }
            if let Ok(login) = result.try_recv() {
                return Ok(login);
            }
            if msg.hwnd == hwnd
                && msg.message == WM_TIMER
                && let Some(live) = active.upgrade()
                && live.take().is_some()
            {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            resize()?;
        }
    }
}

pub(crate) fn open(dir: &Path, active: Weak<WindowSignal>) -> Result<Option<Session>> {
    let cache = crate::profile::cache(dir);
    let files = assets::load(&cache).context(WindowHint(
        "无法加载米哈游通行证组件，请检查与 NuGet 的连接后重试。",
    ))?;
    if active.strong_count() == 0 {
        return Ok(None);
    }
    let device = record_device(&dir.join("credentials"))
        .context(WindowHint("无法注册登录设备，请检查网络后重试。"))?;
    let folder = cache.join("webview2/login");
    std::fs::create_dir_all(&folder)?;
    let page = entry(&device.id, &device.fp);
    let Some(login) = show(&folder, files, &page, &active)? else {
        return Ok(None);
    };
    let session = login.complete(
        &device.id,
        &device.fp,
        crate::game_login::transport()?,
        || active.strong_count() > 0,
    )?;
    Ok(Some(session))
}
