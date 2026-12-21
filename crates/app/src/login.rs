//! 每个官方窗口使用独立的 STA。登录使用 InPrivate，战绩页按账号和游戏复用 WebView2 配置。
mod bridge;
mod device;
pub(crate) use device::get as record_device;
pub(crate) use window::WarmWindow;
mod frame;
mod records;
mod share;
mod window;
use anyhow::{Context as _, Result, ensure};
use ninix_core::GameId;
pub(crate) use records::{has_device, open_records, retain_device};
use std::{
    fs::File,
    hash::{DefaultHasher, Hash, Hasher},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    sync::{Mutex, Weak, mpsc},
    time::Duration,
};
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

/// 只查询本机加载器，不创建浏览器、配置目录或联网会话。
pub(crate) fn webview_version() -> Option<String> {
    let mut version = PWSTR::null();
    // 加载器返回由 COM 分配的字符串，take_pwstr 负责复制和释放。
    let result =
        unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version) };
    let version = take_pwstr(version);
    (result.is_ok() && !version.is_empty()).then_some(version)
}

const AUTHORIZE: u32 = WM_APP + 11;
const CANCEL: u32 = WM_APP + 12;
const GO_BACK: u32 = WM_APP + 13;
const SC_RECORD_BACK: usize = 0x1000;

// 窗口线程只持有弱引用。连点时仅处理最后一次选择，避免重复加载正在验证的页面。
#[derive(Default)]
pub(crate) struct WindowSignal(Mutex<Option<Activation>>);

struct Activation {
    role: Option<(String, String)>,
}

impl Activation {
    fn user(&self) -> serde_json::Value {
        bridge::user_info(
            self.role
                .as_ref()
                .map(|(uid, name)| (uid.as_str(), name.as_str())),
        )
    }
}

impl WindowSignal {
    pub(crate) fn activate(&self, role: Option<(&str, &str)>) {
        let role = role.map(|(uid, name)| (uid.to_owned(), name.to_owned()));
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Activation { role });
    }

    fn take(&self) -> Option<Activation> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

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
        return match game {
            GameId::Genshin => "https://www.miyoushe.com/ys",
            GameId::StarRail => "https://www.miyoushe.com/sr",
            GameId::Zenless => "https://www.miyoushe.com/zzz",
        };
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
            WM_SYSCOMMAND if wp.0 & 0xfff0 == SC_RECORD_BACK => {
                let _ = PostMessageW(Some(hwnd), GO_BACK, WPARAM(0), LPARAM(0));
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
enum Cleanup {
    Private(Option<ICoreWebView2Profile8>),
    Records {
        cookies: ICoreWebView2CookieManager,
        _lock: File,
    },
}

struct Controller(ICoreWebView2Controller, Cleanup);
impl Drop for Controller {
    fn drop(&mut self) {
        unsafe {
            match &self.1 {
                Cleanup::Private(Some(temporary)) => {
                    let _ = temporary.Delete();
                }
                Cleanup::Private(None) => {}
                Cleanup::Records { cookies, .. } => {
                    let _ = cookies.DeleteAllCookies();
                }
            }
            let _ = self.0.Close();
        }
    }
}

fn record_profile(game: GameId, account: &str) -> String {
    let mut key = DefaultHasher::new();
    account.hash(&mut key);
    format!("Records-{game:?}-{:016x}", key.finish())
}

// 只把本地定义的提示交给界面，避免将会话、网页内容和本机路径带进错误消息。
#[derive(Debug)]
struct WindowHint(&'static str);

impl std::fmt::Display for WindowHint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

pub(crate) fn records_error(error: &anyhow::Error) -> &'static str {
    if let Some(hint) = error.downcast_ref::<WindowHint>() {
        hint.0
    } else if error.is::<webview2_com::Error>() {
        "无法初始化米游社窗口，请检查 Microsoft Edge WebView2 运行时。"
    } else {
        "无法打开米游社官方窗口，请稍后重试。"
    }
}

fn lock_profile(dir: &Path, name: &str) -> Result<File> {
    // 首次打开或缓存被清理后，必须先创建父目录，才能在 WebView2 启动前取得独占锁。
    std::fs::create_dir_all(dir).context(WindowHint(
        "无法创建战绩缓存目录，请检查数据目录的写入权限和可用空间。",
    ))?;
    File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .share_mode(0)
        .open(dir.join(format!("{name}.lock")))
        .map_err(|e| {
            let error = anyhow::Error::new(e);
            let hint = if busy(&error) {
                "该账号的战绩窗口正在使用中，请关闭后重试。"
            } else {
                "无法写入战绩缓存，请检查数据目录的写入权限和可用空间。"
            };
            error.context(WindowHint(hint))
        })
}

fn create_controller(
    dir: &Path,
    hwnd: HWND,
    records: Option<(GameId, &str)>,
) -> Result<Controller> {
    let name = if let Some((game, session)) = records {
        record_profile(game, &ninix_hoyo_sdk::records::Session::parse(session)?.id)
    } else {
        format!("Ninix-{:?}", windows::core::GUID::new()?)
    };
    // 最后一个控制器退出期间 WebView2 可能报告 ERROR_BUSY。仅重试初始化，不重发网页请求。
    for attempt in 0..=3 {
        match open_controller(dir, hwnd, &name, records.is_none()) {
            Err(error) if attempt < 3 && busy(&error) => {
                std::thread::sleep(Duration::from_millis(300 * (attempt + 1)));
            }
            result => return result,
        }
    }
    unreachable!()
}

fn busy(error: &anyhow::Error) -> bool {
    if let Some(webview2_com::Error::WindowsError(err)) = error.downcast_ref() {
        return [ERROR_BUSY, ERROR_INVALID_STATE]
            .into_iter()
            .any(|e| err.code() == windows::core::HRESULT::from_win32(e.0));
    }
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32))
}

fn open_controller(dir: &Path, hwnd: HWND, name: &str, in_private: bool) -> Result<Controller> {
    // 切换角色时旧窗口可能还在清理。同一个战绩配置的 Cookie 只能由一个窗口管理。
    let lock = if in_private {
        None
    } else {
        Some(lock_profile(dir, name)?)
    };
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
        options.SetProfileName(&HSTRING::from(name))?;
        options.SetIsInPrivateModeEnabled(in_private)?;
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
    let mut controller = Controller(
        receiver.recv()?.context("无法创建官方窗口")?,
        Cleanup::Private(None),
    );
    unsafe {
        let profile = controller
            .0
            .CoreWebView2()?
            .cast::<ICoreWebView2_13>()?
            .Profile()?;
        let mut actual = PWSTR::null();
        let mut private = Default::default();
        profile.IsInPrivateModeEnabled(&mut private)?;
        profile.ProfileName(&mut actual)?;
        ensure!(
            take_pwstr(actual).eq_ignore_ascii_case(name) && private.as_bool() == in_private,
            "官方窗口的独立会话初始化失败"
        );
        controller.1 = if let Some(lock) = lock {
            let cookies = controller
                .0
                .CoreWebView2()?
                .cast::<ICoreWebView2_2>()?
                .CookieManager()?;
            // 仅清本战绩配置的 Cookie。保留网站本地存储，等待浏览器处理完删除再写入当前登录态。
            cookies.DeleteAllCookies()?;
            let barrier = cookies.clone();
            GetCookiesCompletedHandler::wait_for_async_operation(
                Box::new(move |callback| barrier.GetCookies(w!(""), &callback).map_err(Into::into)),
                Box::new(|hr, _| hr),
            )?;
            Cleanup::Records {
                cookies,
                _lock: lock,
            }
        } else {
            Cleanup::Private(profile.cast().ok())
        };
    }
    Ok(controller)
}

fn navigate(web: &ICoreWebView2, target: &str) -> windows::core::Result<()> {
    unsafe {
        web.Navigate(&HSTRING::from(target))?;
    }
    Ok(())
}

// 与 Starward 一样等待官网挂载头像入口，只展开登录框。登录、验证和提交均由用户操作。
const OPEN_LOGIN: &str = r#"(() => {
    if (window !== top || location.origin !== 'https://www.miyoushe.com') return;
    let attempts = 0;
    const timer = setInterval(() => {
        const avatar = document.querySelector('.header__avatarwrp');
        if (avatar || ++attempts >= 150) clearInterval(timer);
        avatar?.click();
    }, 100);
})()"#;

fn open_login_dialog(web: &ICoreWebView2) -> Result<()> {
    let opened = std::cell::Cell::new(false);
    let mut token = 0;
    unsafe {
        web.add_NavigationCompleted(
            &webview2_com::NavigationCompletedEventHandler::create(Box::new(move |web, args| {
                let (Some(web), Some(args)) = (web, args) else {
                    return Ok(());
                };
                let mut success = Default::default();
                args.IsSuccess(&mut success)?;
                if opened.get() || !success.as_bool() {
                    return Ok(());
                }
                let mut source = PWSTR::null();
                web.Source(&mut source)?;
                if take_pwstr(source).starts_with("https://www.miyoushe.com/") {
                    web.ExecuteScript(&HSTRING::from(OPEN_LOGIN), None)?;
                    // 官网登录完成后可能重定向回社区，避免再次点击已登录的头像。
                    opened.set(true);
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

fn configure(
    web: &ICoreWebView2,
    hwnd: HWND,
    game: Option<GameId>,
    session: Option<&ninix_hoyo_sdk::records::Session>,
    state: Option<&std::rc::Rc<bridge::State>>,
) -> Result<()> {
    unsafe {
        let settings: ICoreWebView2Settings4 = web.Settings()?.cast()?;
        if let Some(game) = game {
            // 战绩与验证共用国服战绩 UA，米游社登录保留 WebView2 默认值。
            settings.SetUserAgent(&HSTRING::from(ninix_hoyo_sdk::records::user_agent()))?;
            if let Some(parsed) = session {
                records::prepare(web, game, parsed)?;
            }
            bridge::install(web, hwnd, game, session, state.cloned().unwrap_or_default())?;
        } else {
            open_login_dialog(web)?;
        }
        settings.SetIsPasswordAutosaveEnabled(false)?;
        settings.SetIsGeneralAutofillEnabled(false)?;
        settings.SetIsWebMessageEnabled(game.is_some())?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        let mut token = 0;
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut uri = PWSTR::null();
                    args.Uri(&mut uri)?;
                    let uri = take_pwstr(uri);
                    let allowed = match game {
                        Some(game) => records::allowed_page(game, &uri),
                        None => official_site(&uri),
                    };
                    if !allowed {
                        args.SetCancel(true)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |web, args| {
                if let Some(args) = args {
                    args.SetHandled(true)?;
                    if let (Some(game), Some(web)) = (game, web)
                        && bridge::on_record_page(&web, game)
                        && let Some(target) = records::subpage(game, &args)?
                    {
                        navigate(&web, &target)?;
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

// 仅在点击「完成」后检查当前隔离窗口。两个站点各自独立校验，不能拼接不同来源的字段。
fn authorize(web: &ICoreWebView2, game: GameId) -> Result<Option<String>> {
    use ninix_hoyo_sdk::records::{BINDING, Session};
    let Some(community) = read_session(web, start_url(game, false))? else {
        return read_session(web, BINDING);
    };
    let current = Session::parse(&community)?;
    // 战绩网页和游戏登录是两项独立授权。社区能打开战绩时，通行证仍可能多授予游戏登录。
    let missing_web = !records::has_web_grant(&current);
    let missing_launch = current.launch.is_empty();
    if (missing_web || missing_launch)
        && let Some(raw) = read_session(web, BINDING)?
    {
        let passport = Session::parse(&raw)?;
        let adds_launch = missing_launch && !passport.launch.is_empty();
        if passport.id == current.id
            && records::has_web_grant(&passport)
            && (missing_web || adds_launch)
            && (!has_device(&current.records) || has_device(&passport.records))
            && (missing_launch || !passport.launch.is_empty())
        {
            return Ok(Some(raw));
        }
    }
    Ok(Some(community))
}

fn read_session(web: &ICoreWebView2, url: &str) -> Result<Option<String>> {
    let value = read_fields(web, url, ninix_hoyo_sdk::records::is_session_field)?;
    Ok(ninix_hoyo_sdk::records::Session::parse(&value)
        .is_ok()
        .then_some(value))
}

fn read_fields(web: &ICoreWebView2, url: &str, include: fn(&str) -> bool) -> Result<String> {
    let manager = unsafe { web.cast::<ICoreWebView2_2>()?.CookieManager()? };
    let url = HSTRING::from(url);
    let (sender, receiver) = mpsc::channel();
    GetCookiesCompletedHandler::wait_for_async_operation(
        Box::new(move |callback| unsafe {
            manager.GetCookies(&url, &callback).map_err(Into::into)
        }),
        Box::new(move |hr, list| {
            hr?;
            let _ = sender.send(list);
            Ok(())
        }),
    )?;
    let Some(list) = receiver.recv()? else {
        return Ok(String::new());
    };
    let mut values = Vec::new();
    unsafe {
        let mut count = 0;
        list.Count(&mut count)?;
        for idx in 0..count {
            let item = list.GetValueAtIndex(idx)?;
            let mut name = PWSTR::null();
            item.Name(&mut name)?;
            let key = take_pwstr(name);
            if !include(&key) {
                continue;
            }
            let mut raw = PWSTR::null();
            item.Value(&mut raw)?;
            let value = take_pwstr(raw);
            if value.is_empty() || value.bytes().any(|b| !b.is_ascii_graphic() || b == b';') {
                continue;
            }
            values.push(format!("{key}={value}"));
        }
    }
    Ok(values.join("; "))
}

fn create_host(title: PCWSTR, width: i32, height: i32) -> Result<Host> {
    let (screen_width, screen_height) =
        unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let width = width.min(screen_width - 40);
    let height = height.min(screen_height - 90);
    let left = (screen_width - width) / 2;
    let top = (screen_height - height) / 2;
    create_host_at(
        title,
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        },
    )
}

fn create_host_at(title: PCWSTR, bounds: RECT) -> Result<Host> {
    create_window(
        title,
        bounds,
        w!("NinixOfficialWindow"),
        Some(handle_window),
    )
}

fn create_window(title: PCWSTR, bounds: RECT, name: PCWSTR, procedure: WNDPROC) -> Result<Host> {
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = WNDCLASSW {
            hInstance: instance,
            lpszClassName: name,
            lpfnWndProc: procedure,
            // ninix.rc 中的首个图标，Win32 MAKEINTRESOURCEW(1)。
            hIcon: LoadIconW(Some(instance), PCWSTR(std::ptr::without_provenance(1)))
                .unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        Ok(Host(CreateWindowExW(
            WS_EX_APPWINDOW,
            name,
            title,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            None,
            None,
            Some(instance),
            None,
        )?))
    }
}

pub(crate) fn open(dir: &Path, game: GameId) -> Result<Option<String>> {
    std::fs::create_dir_all(dir)?;
    show_login(dir, game, None)
}

fn show_login(
    dir: &Path,
    game: GameId,
    active: Option<&Weak<WindowSignal>>,
) -> Result<Option<String>> {
    let cancelled = || active.is_some_and(|a| a.strong_count() == 0);
    if cancelled() {
        return Ok(None);
    }
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _apartment = Com;
        let host = create_host(
            w!("米游社  ·  www.miyoushe.com  ·  登录后点击下方「完成」"),
            1030,
            790,
        )?;
        let hwnd = host.0;
        let _ = ShowWindow(hwnd, SW_SHOW);
        let controller = create_controller(dir, hwnd, None)?;
        let web = controller.0.CoreWebView2()?;
        configure(&web, hwnd, None, None, None)?;
        let button = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("BUTTON"),
            w!("完成"),
            WS_VISIBLE | WS_CHILD,
            0,
            0,
            10,
            10,
            Some(hwnd),
            Some(HMENU(101usize as *mut _)),
            Some(HINSTANCE(GetModuleHandleW(None)?.0)),
            None,
        )?;
        let mut previous = RECT::default();
        let mut resize = || -> Result<()> {
            let mut rect = RECT::default();
            GetClientRect(hwnd, &mut rect)?;
            if rect == previous || rect.right < 1 || rect.bottom < 48 {
                return Ok(());
            }
            previous = rect;
            rect.bottom -= 46;
            MoveWindow(button, 0, rect.bottom, rect.right, 46, true)?;
            controller.0.SetBounds(rect)?;
            Ok(())
        };
        resize()?;
        controller.0.SetIsVisible(true)?;
        if active.is_some() {
            ensure!(
                SetTimer(Some(hwnd), 1, 150, None) != 0,
                "官方窗口计时器不可用"
            );
        }
        if cancelled() {
            return Ok(None);
        }
        navigate(&web, start_url(game, false))?;
        let mut msg = MSG::default();
        loop {
            let result = GetMessageW(&mut msg, None, 0, 0).0;
            ensure!(result >= 0, "官方窗口响应失败");
            if result == 0 || cancelled() {
                return Ok(None);
            }
            if msg.hwnd == hwnd && msg.message == CANCEL {
                return Ok(None);
            }
            if msg.hwnd == hwnd
                && msg.message == WM_TIMER
                && let Some(live) = active.and_then(Weak::upgrade)
                && live.take().is_some()
            {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
            if msg.hwnd == hwnd && msg.message == AUTHORIZE {
                let session = authorize(&web, game)?;
                if cancelled() {
                    return Ok(None);
                }
                if let Some(session) = session {
                    return Ok(Some(session));
                }
                MessageBoxW(
                    Some(hwnd),
                    w!("请先在米游社官网登录，再点击「完成」。"),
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
    fn first_records_open_creates_profile_and_keeps_exclusive_lock() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path().join("cache/webview2/records");
        let name = record_profile(GameId::Genshin, "123");
        assert!(!dir.exists());
        let first = lock_profile(&dir, &name)?;
        let conflict = lock_profile(&dir, &name).unwrap_err();
        assert!(busy(&conflict));
        assert!(records_error(&conflict).contains("正在使用中"));
        drop(first);
        let _reopened = lock_profile(&dir, &name)?;
        Ok(())
    }

    #[test]
    fn records_directory_failure_is_not_a_busy_window_or_runtime_error() -> Result<()> {
        let root = tempfile::tempdir()?;
        let blocked = root.path().join("webview2");
        std::fs::write(&blocked, "keep")?;
        let error = lock_profile(&blocked.join("records"), "test").unwrap_err();
        assert!(!busy(&error));
        assert!(records_error(&error).contains("缓存目录"));
        assert_eq!(std::fs::read_to_string(&blocked)?, "keep");
        assert!(!records_error(&anyhow::anyhow!("private")).contains("private"));
        Ok(())
    }

    // HTTP 200 和 NavigationCompleted 仅代表壳页下载完成。缺少客户端回调时，
    // 原神会永久停在带有占位文本「11」和 rotate-img-loading 的页面。
    fn wait_for_guest_view(web: &ICoreWebView2, game: GameId) -> Result<()> {
        let start = std::time::Instant::now();
        let mut msg = MSG::default();
        loop {
            let (send, recv) = mpsc::channel();
            let view = web.clone();
            webview2_com::ExecuteScriptCompletedHandler::wait_for_async_operation(
                Box::new(move |handler| unsafe {
                    view.ExecuteScript(w!(r#"(() => {
                        const text = document.body?.innerText || '';
                        const spinning = document.getAnimations().some(a => a.animationName === 'rotate-img-loading');
                        return typeof window.MiHoYoJSInterface?.postMessage === 'function'
                            && typeof window.mhyWebBridge === 'function' && !spinning
                            && /登录|绑定角色|未绑定|暂无角色|未找到角色/.test(text);
                    })()"#), &handler).map_err(Into::into)
                }),
                Box::new(move |hr, result| {
                    hr?;
                    let _ = send.send(result == "true");
                    Ok(())
                }),
            )?;
            if recv.recv()? {
                return Ok(());
            }
            ensure!(
                start.elapsed().as_secs() < 15,
                "{game:?} 战绩网页未完成初始化，未见登录或绑定提示"
            );
            unsafe {
                loop {
                    ensure!(GetMessageW(&mut msg, None, 0, 0).0 > 0, "window closed");
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    if msg.message == WM_TIMER {
                        break;
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "通过空白 WebView2 验证战绩页加载到登录或绑定界面，需要联网，不使用本机账号"]
    fn empty_webview_reaches_official_pages() -> Result<()> {
        let dir =
            std::env::temp_dir().join(format!("ninix-anonymous-{:?}", windows::core::GUID::new()?));
        std::fs::create_dir(&dir)?;
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        let _com = Com;
        for (game, records) in [
            (GameId::Genshin, false),
            (GameId::Genshin, true),
            (GameId::StarRail, true),
            (GameId::Zenless, true),
        ] {
            let host = create_host(w!("Ninix anonymous test"), 780, 800)?;
            let ctrl = create_controller(&dir, host.0, None)?;
            let url = start_url(game, records);
            let web = unsafe { ctrl.0.CoreWebView2()? };
            configure(&web, host.0, records.then_some(game), None, None)?;
            let (tx, rx) = mpsc::channel();
            let (ua_tx, ua_rx) = mpsc::channel();
            unsafe {
                let mut token = 0;
                ctrl.0.SetBounds(RECT {
                    left: 0,
                    top: 0,
                    right: 480,
                    bottom: 850,
                })?;
                ctrl.0.SetIsVisible(true)?;
                web.AddWebResourceRequestedFilter(
                    w!("*"),
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
                )?;
                web.add_WebResourceRequested(
                    &webview2_com::WebResourceRequestedEventHandler::create(Box::new(
                        move |_, args| {
                            if let Some(args) = args {
                                let request = args.Request()?;
                                let mut uri = PWSTR::null();
                                request.Uri(&mut uri)?;
                                if take_pwstr(uri) == url {
                                    let mut value = PWSTR::null();
                                    request.Headers()?.GetHeader(w!("User-Agent"), &mut value)?;
                                    let _ = ua_tx.send(take_pwstr(value));
                                }
                            }
                            Ok(())
                        },
                    )),
                    &mut token,
                )?;
                web.add_NavigationCompleted(
                    &webview2_com::NavigationCompletedEventHandler::create(Box::new(
                        move |_, args| {
                            if let Some(args) = args {
                                let mut status = 0;
                                args.cast::<ICoreWebView2NavigationCompletedEventArgs2>()?
                                    .HttpStatusCode(&mut status)?;
                                let _ = tx.send(status);
                            }
                            Ok(())
                        },
                    )),
                    &mut token,
                )?;
                ensure!(SetTimer(Some(host.0), 1, 150, None) != 0, "timer");
                web.Navigate(&HSTRING::from(url))?;
                let mut msg = MSG::default();
                let start = std::time::Instant::now();
                loop {
                    ensure!(GetMessageW(&mut msg, None, 0, 0).0 > 0, "window closed");
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    if let Ok(status) = rx.try_recv() {
                        let mut uri = PWSTR::null();
                        web.Source(&mut uri)?;
                        let source = take_pwstr(uri);
                        assert!(
                            official_site(&source)
                                && (!records || records::allowed_page(game, &source))
                        );
                        assert_eq!(status, 200, "{url}");
                        let agent = ua_rx.try_recv().context("未捕获首个文档请求的 UA")?;
                        if records {
                            assert_eq!(agent, ninix_hoyo_sdk::records::user_agent());
                            wait_for_guest_view(&web, game)?;
                        } else {
                            assert!(!agent.is_empty() && !agent.contains("miHoYoBBS/"));
                        }
                        break;
                    }
                    ensure!(start.elapsed().as_secs() < 35, "navigation timeout {url}");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn battle_sign_in_starts_in_the_selected_community() {
        assert_eq!(
            start_url(GameId::Genshin, false),
            "https://www.miyoushe.com/ys"
        );
        assert_eq!(
            start_url(GameId::StarRail, false),
            "https://www.miyoushe.com/sr"
        );
        assert_eq!(
            start_url(GameId::Zenless, false),
            "https://www.miyoushe.com/zzz"
        );
    }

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
