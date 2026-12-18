//! 按需打开官方账号的 InPrivate 窗口，使用独立的 STA 和配置目录，
//! 不读取用户的浏览器配置，不注入 JavaScript，也不开放网页与本地程序的通信接口。
use anyhow::{Context as _, Result, ensure};
use ninix_core::GameId;
use std::{path::Path, sync::mpsc};
use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    GetCookiesCompletedHandler, Microsoft::Web::WebView2::Win32::*, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, take_pwstr,
};
use windows::{
    Win32::{
        Foundation::*,
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::GetModuleHandleW,
        },
        UI::WindowsAndMessaging::*,
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR, w},
};

const AUTHORIZE: u32 = WM_APP + 11;
const CANCEL: u32 = WM_APP + 12;

fn official_site(uri: &str) -> bool {
    url::Url::parse(uri).is_ok_and(|url| {
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
            && matches!(
                url.host_str(),
                Some(
                    "user.mihoyo.com"
                        | "account.mihoyo.com"
                        | "passport.mihoyo.com"
                        | "webstatic.mihoyo.com"
                        | "act.mihoyo.com"
                        | "www.miyoushe.com"
                        | "bbs.mihoyo.com"
                )
            )
    })
}

fn start_url(game: GameId, view_only: bool) -> &'static str {
    if !view_only {
        return "https://user.mihoyo.com/";
    }
    match game {
        GameId::Genshin => "https://webstatic.mihoyo.com/app/community-game-records/?game_id=2",
        GameId::StarRail => "https://webstatic.mihoyo.com/app/community-game-records/?game_id=6",
        GameId::Zenless => "https://act.mihoyo.com/app/mihoyo-zzz-game-record/m.html?game_id=8",
    }
}

unsafe extern "system" fn handle_window(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // 将操作交给 STA 消息循环处理，避免在回调中嵌套调用 WebView。
    unsafe {
        match msg {
            WM_CLOSE => {
                let _ = PostMessageW(Some(hwnd), CANCEL, WPARAM(0), LPARAM(0));
                LRESULT(0)
            }
            WM_COMMAND if wp.0 == 101 && lp.0 != 0 => {
                let _ = PostMessageW(Some(hwnd), AUTHORIZE, WPARAM(0), LPARAM(0));
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Host(HWND);
impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
struct Controller(ICoreWebView2Controller);
impl Drop for Controller {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Close();
        }
    }
}

fn create_controller(dir: &Path, hwnd: HWND) -> Result<Controller> {
    let folder = HSTRING::from(dir.as_os_str());
    let (sender, receiver) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |callback| unsafe {
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, None, &callback)
                .map_err(Into::into)
        }),
        Box::new(move |hr, env| {
            hr?;
            let _ = sender.send(env);
            Ok(())
        }),
    )?;
    let env: ICoreWebView2Environment10 =
        receiver.recv()?.context("WebView2 初始化失败")?.cast()?;
    let options = unsafe { env.CreateCoreWebView2ControllerOptions()? };
    unsafe {
        options.SetIsInPrivateModeEnabled(true)?;
    }
    let (sender, receiver) = mpsc::channel();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |callback| unsafe {
            env.CreateCoreWebView2ControllerWithOptions(hwnd, &options, &callback)
                .map_err(Into::into)
        }),
        Box::new(move |hr, control| {
            hr?;
            let _ = sender.send(control);
            Ok(())
        }),
    )?;
    Ok(Controller(
        receiver.recv()?.context("无法创建独立登录窗口")?,
    ))
}

fn configure(web: &ICoreWebView2, view_only: bool) -> Result<()> {
    unsafe {
        let settings: ICoreWebView2Settings4 = web.Settings()?.cast()?;
        if view_only {
            // 战绩页面根据 User-Agent 切换桌面和竖屏布局，调整窗口宽度无效。
            settings.SetUserAgent(w!("Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/132.0.0.0 Mobile Safari/537.36"))?;
        }
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        let mut token = 0;
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    if !official_site(&take_pwstr(uri)) {
                        args.SetCancel(true)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

// 用户点击原生的“连接账号”按钮后，才读取当前 InPrivate 会话中适用于官方角色接口的 Cookie。
// 账号管理将可选的通行证授权与战绩查询分开处理。游戏登录开关默认关闭。
fn authorize(web: &ICoreWebView2) -> Result<Option<String>> {
    let manager = unsafe { web.cast::<ICoreWebView2_2>()?.CookieManager()? };
    let (sender, receiver) = mpsc::channel();
    GetCookiesCompletedHandler::wait_for_async_operation(
        Box::new(move |callback| unsafe {
            manager
                .GetCookies(&HSTRING::from(ninix_hoyo_sdk::records::BINDING), &callback)
                .map_err(Into::into)
        }),
        Box::new(move |hr, list| {
            hr?;
            let _ = sender.send(list);
            Ok(())
        }),
    )?;
    let Some(list) = receiver.recv()? else {
        return Ok(None);
    };
    let mut values = Vec::new();
    let mut authorized = false;
    unsafe {
        let mut count = 0;
        list.Count(&mut count)?;
        for idx in 0..count {
            let item = list.GetValueAtIndex(idx)?;
            let mut name = PWSTR::null();
            item.Name(&mut name)?;
            let key = take_pwstr(name);
            if !ninix_hoyo_sdk::records::is_session_field(&key) {
                continue;
            }
            let mut raw = PWSTR::null();
            item.Value(&mut raw)?;
            let value = take_pwstr(raw);
            if value.is_empty() || value.bytes().any(|b| !b.is_ascii_graphic() || b == b';') {
                continue;
            }
            authorized |= matches!(key.as_str(), "cookie_token" | "cookie_token_v2");
            values.push(format!("{key}={value}"));
        }
    }
    Ok(authorized.then(|| values.join("; ")))
}

pub(crate) fn open(dir: &Path, game: GameId, view_only: bool) -> Result<Option<String>> {
    std::fs::create_dir_all(dir)?;
    // 所有 HWND、回调和 WebView COM 接口都仅在此 STA 线程上使用。
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Com;
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let name = w!("NinixOfficialWindow");
        let class = WNDCLASSW {
            hInstance: instance,
            lpszClassName: name,
            lpfnWndProc: Some(handle_window),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        let title = if view_only {
            w!("官方战绩  ·  Ninix")
        } else {
            w!("米哈游通行证  ·  user.mihoyo.com  ·  登录后点击下方「连接账号」")
        };
        let width = if view_only { 590 } else { 968 }.min(GetSystemMetrics(SM_CXSCREEN) - 40);
        let height = if view_only { 990 } else { 790 }.min(GetSystemMetrics(SM_CYSCREEN) - 90);
        let host = Host(CreateWindowExW(
            WS_EX_APPWINDOW,
            name,
            title,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        )?);
        let hwnd = host.0;
        let controller = create_controller(dir, hwnd)?;
        let web = controller.0.CoreWebView2()?;
        configure(&web, view_only)?;
        let button = if view_only {
            None
        } else {
            Some(CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("BUTTON"),
                w!("连接账号  ·  加密保存战绩与可用的游戏登录授权，启动登录默认关闭"),
                WS_VISIBLE | WS_CHILD,
                0,
                0,
                10,
                10,
                Some(hwnd),
                Some(HMENU(101usize as *mut _)),
                Some(instance),
                None,
            )?)
        };
        let mut previous = RECT::default();
        let mut resize = || -> Result<()> {
            let mut rect = RECT::default();
            GetClientRect(hwnd, &mut rect)?;
            if rect == previous || rect.right < 1 || rect.bottom < 48 {
                return Ok(());
            }
            previous = rect;
            if let Some(button) = button {
                rect.bottom -= 46;
                MoveWindow(button, 0, rect.bottom, rect.right, 46, true)?;
            }
            controller.0.SetBounds(rect)?;
            Ok(())
        };
        resize()?;
        controller.0.SetIsVisible(true)?;
        web.Navigate(&HSTRING::from(start_url(game, view_only)))?;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let mut msg = MSG::default();
        loop {
            let result = GetMessageW(&mut msg, None, 0, 0).0;
            ensure!(result >= 0, "官方窗口响应失败");
            if result == 0 || (msg.hwnd == hwnd && msg.message == CANCEL) {
                return Ok(None);
            }
            if msg.hwnd == hwnd && msg.message == AUTHORIZE && !view_only {
                if let Some(session) = authorize(&web)? {
                    return Ok(Some(session));
                }
                MessageBoxW(
                    Some(hwnd),
                    w!("还没有可用的登录会话。请完成官网登录后再连接，或关闭窗口并选择手动连接。"),
                    w!("Ninix"),
                    MB_OK | MB_ICONINFORMATION,
                );
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            resize()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn webview_accepts_only_official_origins() {
        for game in GameId::ALL {
            for viewer in [true, false] {
                assert!(official_site(start_url(game, viewer)));
            }
        }
        for url in [
            "file:///invalid",
            "https://user.mihoyo.com.example.org/",
            "http://user.mihoyo.com/",
            "https://user.mihoyo.com@invalid.test/",
        ] {
            assert!(!official_site(url));
        }
    }
}
