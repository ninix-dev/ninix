//! 登录态只用于当前游戏的官方战绩窗口。角色来自当前选择，安全验证交给官网。
use super::*;
use ninix_hoyo_sdk::records::Session;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};

const RECORD_API: &str = "api-takumi-record.mihoyo.com";
const ROLE_PATH: &str = "/binding/api/getUserGameRolesByCookie";
const ZZZ_CARD: &str = "/game_record/card/wapi/getGameRecordCard";

fn records_bounds(work: RECT) -> RECT {
    let width = work.right - work.left;
    let height = work.bottom - work.top;
    let mut h = height * 95 / 100;
    let mut w = h * 9 / 16;
    if w > width {
        w = width * 95 / 100;
        h = w * 16 / 9;
    }
    let left = work.left + (width - w) / 2;
    let top = work.top + (height - h) / 2;
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

pub(super) fn host() -> Result<Host> {
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let display = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(display, &mut monitor).ok()?;
    }
    frame::create(records_bounds(monitor.rcWork))
}

pub(super) fn follow_title(web: &ICoreWebView2, hwnd: HWND, game: GameId) -> Result<()> {
    let mut token = 0;
    unsafe {
        web.add_DocumentTitleChanged(
            &webview2_com::DocumentTitleChangedEventHandler::create(Box::new(move |web, _| {
                let Some(web) = web else { return Ok(()) };
                let mut source = PWSTR::null();
                web.Source(&mut source)?;
                if !allowed_page(game, &take_pwstr(source)) {
                    return Ok(());
                }
                let mut raw = PWSTR::null();
                web.DocumentTitle(&mut raw)?;
                let title = take_pwstr(raw);
                let title = title.trim();
                if !title.is_empty() && !title.contains("://") && !title.contains(char::is_control)
                {
                    let title: String = title.chars().take(512).collect();
                    let _ = SetWindowTextW(hwnd, &HSTRING::from(title));
                } else {
                    let _ = SetWindowTextW(hwnd, w!("战绩"));
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

pub(super) fn scope(game: GameId) -> (&'static str, &'static str, &'static str) {
    match game {
        GameId::Genshin | GameId::StarRail => (
            "webstatic.mihoyo.com",
            "/app/community-game-records/",
            "/game_record/",
        ),
        GameId::Zenless => (
            "act.mihoyo.com",
            "/app/mihoyo-zzz-game-record/",
            "/event/game_record_zzz/",
        ),
    }
}

pub(super) fn allowed_page(game: GameId, uri: &str) -> bool {
    let (host, path, _) = scope(game);
    official_site(uri)
        && url::Url::parse(uri)
            .is_ok_and(|url| url.host_str() == Some(host) && url.path().starts_with(path))
}

// 用户点击的站内新窗口链接在原窗口打开，保留 WebView 的后退历史。无法确认来源时保持拦截。
pub(super) fn subpage(
    game: GameId,
    args: &ICoreWebView2NewWindowRequestedEventArgs,
) -> windows::core::Result<Option<String>> {
    unsafe {
        let mut clicked = Default::default();
        args.IsUserInitiated(&mut clicked)?;
        if !clicked.as_bool() {
            return Ok(None);
        }
        let Ok(frame) = args
            .cast::<ICoreWebView2NewWindowRequestedEventArgs3>()
            .and_then(|request| request.OriginalSourceFrameInfo())
        else {
            return Ok(None);
        };
        let mut source = PWSTR::null();
        frame.Source(&mut source)?;
        if !allowed_page(game, &take_pwstr(source)) {
            return Ok(None);
        }
        let mut target = PWSTR::null();
        args.Uri(&mut target)?;
        let target = take_pwstr(target);
        Ok(allowed_page(game, &target).then_some(target))
    }
}

pub(super) fn enable_back(controller: &ICoreWebView2Controller, hwnd: HWND) -> Result<()> {
    const VK_LEFT: u32 = 0x25;
    unsafe {
        let menu = GetSystemMenu(hwnd, false);
        AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?;
        AppendMenuW(menu, MF_STRING, SC_RECORD_BACK, w!("返回上一页\tAlt+←"))?;
        let mut token = 0;
        controller.add_AcceleratorKeyPressed(
            &webview2_com::AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut key = 0;
                    args.VirtualKey(&mut key)?;
                    if key == VK_LEFT {
                        let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
                        args.PhysicalKeyStatus(&mut status)?;
                        if status.IsMenuKeyDown.as_bool() && !status.IsKeyReleased.as_bool() {
                            args.SetHandled(true)?;
                            if !status.WasKeyDown.as_bool() {
                                PostMessageW(Some(hwnd), GO_BACK, WPARAM(0), LPARAM(0))?;
                            }
                        }
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

// 对照 GetWebCookiesAsync，只有同一会话能提供全部十个字段时才替换社区授权。
pub(super) fn has_web_grant(session: &Session) -> bool {
    web_fields(session).count() == 10
}

// 对照 Starward PassportService.GetWebCookiesAsync，只在当前已验证的战绩会话中
// 补齐旧版字段名。已有的不同版本各自保留，设备信息和启动授权不进入 Cookie。
pub(super) fn web_fields(session: &Session) -> impl Iterator<Item = (&'static str, &str)> {
    let field = |name| {
        session
            .records
            .split("; ")
            .filter_map(|s| s.split_once('='))
            .find_map(|(k, v)| (k == name).then_some(v))
    };
    let id = Some(session.id.as_str());
    let mid = field("account_mid_v2");
    let token = field("cookie_token_v2");
    let login = field("ltoken_v2");
    [
        ("ltoken", field("ltoken").or(login)),
        ("ltuid", id),
        ("account_id", id),
        ("cookie_token", field("cookie_token").or(token)),
        ("account_mid_v2", mid),
        ("account_id_v2", id),
        ("cookie_token_v2", token),
        ("ltoken_v2", login),
        ("ltmid_v2", field("ltmid_v2").or(mid)),
        ("ltuid_v2", id),
    ]
    .into_iter()
    .filter_map(|(key, value)| value.map(|v| (key, v)))
}

pub(super) fn prepare(web: &ICoreWebView2, game: GameId, session: &Session) -> Result<()> {
    let (host, path, api_path) = scope(game);
    let cookies = unsafe { web.cast::<ICoreWebView2_2>()?.CookieManager()? };
    let set = |name: &str, value: &str, host: &str, path: &str, private: bool| -> Result<()> {
        unsafe {
            let cookie = cookies.CreateCookie(
                &HSTRING::from(name),
                &HSTRING::from(value),
                &HSTRING::from(host),
                &HSTRING::from(path),
            )?;
            cookie.SetIsSecure(true)?;
            cookie.SetIsHttpOnly(private)?;
            cookies.AddOrUpdateCookie(&cookie)?;
        }
        Ok(())
    };
    // 原神验证在战绩域内。跨域的验证与绳网月报只写入本游戏实际使用的路径。
    use ninix_hoyo_sdk::records::{TOOL_WEB_VERIFICATION, ZZZ_LEDGER_ENDPOINTS};
    let mut extra = Vec::new();
    if game != GameId::Genshin {
        extra.extend(TOOL_WEB_VERIFICATION);
    }
    if game == GameId::Zenless {
        extra.extend(ZZZ_LEDGER_ENDPOINTS);
    }
    let extra = extra
        .into_iter()
        .map(url::Url::parse)
        .collect::<Result<Vec<_>, _>>()?;
    set("ltuid_v2", &session.id, host, path, false)?;
    for (name, value) in web_fields(session) {
        set(name, value, RECORD_API, api_path, true)?;
        set(name, value, "api-takumi.mihoyo.com", ROLE_PATH, true)?;
        for check in &extra {
            set(
                name,
                value,
                check.host_str().context("战绩接口缺少主机名")?,
                check.path(),
                true,
            )?;
        }
        if game == GameId::Zenless {
            set(name, value, RECORD_API, ZZZ_CARD, true)?;
        }
    }
    Ok(())
}

pub(crate) fn open_records(
    dir: &Path,
    game: GameId,
    session: Option<&str>,
    role: Option<(&str, &str)>,
    active: Weak<WindowSignal>,
    warm: Option<WarmWindow>,
) -> Result<Option<String>> {
    if active.strong_count() == 0 {
        return Ok(None);
    }
    if let Some(value) = session {
        window::open(dir, game, Session::parse(value)?, role, active, warm)?;
        return Ok(None);
    }
    let login = crate::profile::cache(dir).join("webview2/login");
    std::fs::create_dir_all(&login)?;
    show_login(&login, game, Some(&active))
}

pub(super) fn device_pair(records: &str) -> Option<(&str, &str)> {
    let mut id = None;
    let mut fp = None;
    for (key, value) in records
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='))
    {
        let slot = match key {
            "_MHYUUID" => &mut id,
            "DEVICEFP" | "device_fp" => &mut fp,
            _ => continue,
        };
        if value.is_empty()
            || !value.bytes().all(|c| c.is_ascii_graphic())
            || slot.replace(value).is_some_and(|old| old != value)
        {
            return None;
        }
    }
    id.zip(fp)
}

pub(crate) fn has_device(records: &str) -> bool {
    device_pair(records).is_some()
}

// 重登若完全未提供设备信息，只沿用同账号的整对字段。新会话已提供单项时也不能混配。
pub(crate) fn retain_device(records: &mut String, previous: &str) -> Result<()> {
    if records.split(';').any(|item| {
        matches!(
            item.trim().split_once('='),
            Some(("_MHYUUID" | "DEVICEFP" | "device_fp", _))
        )
    }) || !has_device(previous)
    {
        return Ok(());
    }
    if let Some(value) = merge_device(&Session::parse(records)?, previous)? {
        *records = value;
    }
    Ok(())
}

fn merge_device(original: &Session, reported: &str) -> Result<Option<String>> {
    let current = Session::parse(reported)?;
    ensure!(
        current.id == original.id,
        "登录账号与当前账号不同，未更新设备信息。请登录原账号。"
    );
    let Some((id, fp)) = device_pair(&current.records) else {
        return Ok(None);
    };
    ensure!(
        device_pair(&original.records) != Some((id, fp)),
        "官网返回的设备信息与当前记录相同，无需更新。"
    );
    let auth = original
        .records
        .split("; ")
        .filter(|pair| !pair.starts_with("_MHYUUID=") && !pair.starts_with("DEVICEFP="))
        .collect::<Vec<_>>()
        .join("; ");
    Ok(Some(
        Session::parse(&format!("{auth}; _MHYUUID={id}; DEVICEFP={fp}"))?.records,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINAL: &str = "account_id_v2=123; cookie_token_v2=original; _MHYUUID=previous; DEVICEFP=old; ltoken_v2=keep";

    #[test]
    fn device_update_keeps_the_original_records_authorization() -> Result<()> {
        let original = Session::parse(ORIGINAL)?;
        let fresh = "ltuid_v2=123; cookie_token=other; device_fp=new; _MHYUUID=official; mid=other; stoken=other; ltoken_v2=other";
        let updated = merge_device(&original, fresh)?.context("未获得完整设备信息")?;
        let expected = ORIGINAL
            .replace("previous", "official")
            .replace("old", "new");
        assert!(updated == Session::parse(&expected)?.records);
        assert!(Session::parse(&updated)?.launch.is_empty());
        assert!(has_device(&updated));
        Ok(())
    }

    #[test]
    fn device_update_requires_a_complete_pair_from_one_account() -> Result<()> {
        let original = Session::parse(ORIGINAL)?;
        let base = "account_id=123; cookie_token=login";
        for partial in ["", "; _MHYUUID=fresh", "; DEVICEFP=fresh"] {
            let value = format!("{base}{partial}");
            assert!(!has_device(&value));
            assert!(merge_device(&original, &value)?.is_none());
        }
        let full = format!("{base}; _MHYUUID=from-web; device_fp=fixture");
        assert!(has_device(&full));
        for invalid in [
            full.replace("123", "456"),
            format!("{full}; ltuid_v2=456"),
            format!("{full}; DEVICEFP=conflicting"),
            format!("{full}\r\nother=invalid"),
            ORIGINAL.to_owned(),
        ] {
            assert!(merge_device(&original, &invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn records_window_fits_the_current_monitor_work_area() {
        for (left, top, w, h) in [
            (0, 0, 1920, 1040),
            (-1280, 40, 1280, 680),
            (0, -1920, 720, 1920),
        ] {
            let window = records_bounds(RECT {
                left,
                top,
                right: left + w,
                bottom: top + h,
            });
            let width = window.right - window.left;
            let height = window.bottom - window.top;
            assert!((width * 16 - height * 9).abs() < 16);
            assert!(height == h * 95 / 100 || width == w * 95 / 100);
            assert!(width <= w && height <= h);
            assert_eq!(window.left, left + (w - width) / 2);
            assert_eq!(window.top, top + (h - height) / 2);
        }
    }

    #[test]
    #[ignore = "仅在独立的 InPrivate WebView2 中检查登录确认时使用的战绩授权，不联网"]
    fn inprivate_records_login_uses_a_single_complete_web_session() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "ninix-record-login-{:?}",
            windows::core::GUID::new()?
        ));
        std::fs::create_dir(&dir)?;
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let _com = Com;
        let host = create_host(w!("Ninix local-only authorization"), 590, 780)?;
        let ctrl = create_controller(&dir, host.0, None)?;
        let web = unsafe { ctrl.0.CoreWebView2()? };
        let manager = unsafe { web.cast::<ICoreWebView2_2>()?.CookieManager()? };
        let set = |site: &str, key: &str, value: &str| -> Result<()> {
            unsafe {
                let item = manager.CreateCookie(
                    &HSTRING::from(key),
                    &HSTRING::from(value),
                    &HSTRING::from(site),
                    w!("/"),
                )?;
                item.SetIsSecure(true)?;
                manager.AddOrUpdateCookie(&item)?;
            }
            Ok(())
        };
        let community = "www.miyoushe.com";
        let binding = "passport-api.mihoyo.com";
        for (site, id, sample) in [
            (community, "101", "community"),
            (binding, "201", "passport"),
        ] {
            set(site, "account_id_v2", id)?;
            set(site, "cookie_token_v2", sample)?;
        }
        set(binding, "account_mid_v2", "local-mid")?;
        set(binding, "ltoken_v2", "local-lt")?;
        let selected = || -> Result<Session> {
            Ok(Session::parse(
                &authorize(&web, GameId::Genshin)?.context("缺少本地测试授权")?,
            )?)
        };
        assert!(selected()?.records.contains("cookie_token_v2=community"));
        set(binding, "account_id_v2", "101")?;
        let session = selected()?;
        assert!(session.records.contains("cookie_token_v2=passport"));
        assert_eq!(web_fields(&session).count(), 10);
        set(community, "_MHYUUID", "site-id")?;
        set(community, "DEVICEFP", "site-fp")?;
        let intact = selected()?;
        assert!(has_device(&intact.records));
        assert!(
            intact.records.contains("cookie_token_v2=community")
                && !intact.records.contains("local-lt")
        );
        set(binding, "_MHYUUID", "binding-id")?;
        set(binding, "DEVICEFP", "binding-fp")?;
        let whole = selected()?;
        assert!(device_pair(&whole.records) == Some(("binding-id", "binding-fp")));
        assert_eq!(web_fields(&whole).count(), 10);
        set(community, "ltoken_v2", "site-lt")?;
        set(community, "account_mid_v2", "site-mid")?;
        assert!(selected()?.records.contains("cookie_token_v2=community"));
        // 两边战绩授权均完整时，只有同一账号的通行证能补足游戏登录能力。
        set(binding, "stoken", "sample-launch")?;
        set(binding, "account_id_v2", "201")?;
        assert!(selected()?.launch.is_empty());
        set(binding, "account_id_v2", "101")?;
        let upgraded = selected()?;
        assert!(!upgraded.launch.is_empty());
        assert!(upgraded.records.contains("cookie_token_v2=passport"));
        assert!(!upgraded.records.contains("stoken"));
        set(community, "stoken", "community-launch")?;
        assert!(selected()?.records.contains("cookie_token_v2=community"));
        Ok(())
    }

    #[test]
    #[ignore = "需要 Windows WebView2。仅检查虚构授权的作用域，不导航、不联网"]
    fn records_profiles_isolate_accounts_and_clear_cookies_on_reopen() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path().join("cache/webview2/records");
        assert!(!dir.exists());
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        let _com = Com;
        let first = create_host(w!("Ninix local-only test"), 590, 780)?;
        let fixture = "account_id_v2=123; cookie_token_v2=example; stoken=sample; mid=sample; DEVICEFP=fixture; _MHYUUID=fixture";
        let ctrl = create_controller(&dir, first.0, Some((GameId::Genshin, fixture)))?;
        let web = unsafe { ctrl.0.CoreWebView2()? };
        configure(
            &web,
            first.0,
            Some(GameId::Genshin),
            Some(&Session::parse(fixture)?),
            None,
        )?;
        let binding =
            "https://api-takumi.mihoyo.com/binding/api/getUserGameRolesByCookie?game_biz=hk4e_cn";
        assert_eq!(
            Session::parse(&read_session(&web, binding)?.unwrap())?.id,
            "123"
        );
        let api = "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/index";
        let value = read_session(&web, api)?.context("战绩域未收到示例会话")?;
        assert!(Session::parse(&value)?.id == "123");
        assert!(!value.contains("stoken") && !value.contains("mid="));
        let has_device_cookie = |url: &str| -> Result<bool> {
            let fields = read_fields(&web, url, |key| {
                matches!(key, "_MHYUUID" | "DEVICEFP" | "device_fp")
            })?;
            Ok(!fields.is_empty())
        };
        assert!(!has_device_cookie(api)?);
        assert!(!has_device_cookie(
            "https://api-takumi-record.mihoyo.com/game_record/app/card/wapi/getGameRecordCard"
        )?);
        for url in ninix_hoyo_sdk::records::GENSHIN_WEB_VERIFICATION {
            assert!(read_session(&web, url)?.is_some());
            assert!(!has_device_cookie(url)?);
        }
        assert!(!has_device_cookie(binding)?);
        assert!(!has_device_cookie(
            "https://api-takumi-record.mihoyo.com/game_record/app/hkrpg/api/index"
        )?);
        for url in [
            start_url(GameId::Genshin, true),
            ninix_hoyo_sdk::records::BINDING,
            "https://api-takumi.mihoyo.com/binding/api/other",
            "https://api-takumi.mihoyo.com/binding/api/getUserGameRolesByCookieToken",
            "https://api-takumi.mihoyo.com/event/nap_ledger/month_info",
            "https://api-takumi-record.mihoyo.com/other",
            "http://api-takumi-record.mihoyo.com/game_record/",
            "https://unrelated.example/game_record/",
        ] {
            assert!(read_session(&web, url)?.is_none());
            assert!(!has_device_cookie(url)?);
        }
        let second = create_host(w!("Ninix second local-only test"), 590, 780)?;
        let other = fixture.replace("123", "456");
        let second_ctrl = create_controller(&dir, second.0, Some((GameId::Zenless, &other)))?;
        let second_web = unsafe { second_ctrl.0.CoreWebView2()? };
        assert!(read_session(&second_web, api)?.is_none());
        assert!(read_session(&second_web, binding)?.is_none());
        let zzz = "https://api-takumi-record.mihoyo.com/event/game_record_zzz/api/zzz/index";
        prepare(&second_web, GameId::Zenless, &Session::parse(&other)?)?;
        assert!(read_session(&second_web, api)?.is_none());
        assert!(read_session(&web, zzz)?.is_none());
        assert!(Session::parse(&read_session(&second_web, zzz)?.unwrap())?.id == "456");
        let card = format!("https://{RECORD_API}{ZZZ_CARD}?uid=456");
        assert_eq!(
            Session::parse(&read_session(&second_web, &card)?.unwrap())?.id,
            "456"
        );
        assert_eq!(
            Session::parse(&read_session(&second_web, binding)?.unwrap())?.id,
            "456"
        );
        assert!(read_session(&second_web, start_url(GameId::Zenless, true))?.is_none());
        for route in ["month_info", "month_detail"] {
            let url = format!("https://api-takumi.mihoyo.com/event/nap_ledger/{route}");
            assert!(read_session(&web, &url)?.is_none());
            let value = read_session(&second_web, &url)?.context("绳网月报缺少当前账号会话")?;
            assert_eq!(Session::parse(&value)?.id, "456");
            assert!(read_session(&second_web, &format!("{url}Extra"))?.is_none());
        }
        for route in ["createGeetest", "verifyGeetest"] {
            let url = format!("https://api-takumi.mihoyo.com/event/toolcomsrv/risk/{route}");
            assert!(read_session(&web, &url)?.is_none());
            let value = read_session(&second_web, &url)?.context("验证接口缺少当前账号会话")?;
            assert_eq!(Session::parse(&value)?.id, "456");
            assert!(!value.contains("stoken"));
            assert!(read_session(&second_web, &format!("{url}More"))?.is_none());
        }
        drop(web);
        drop(ctrl);
        let reopened = create_controller(&dir, first.0, Some((GameId::Genshin, fixture)))?;
        let web = unsafe { reopened.0.CoreWebView2()? };
        assert!(read_session(&web, api)?.is_none());
        assert!(read_session(&web, binding)?.is_none());
        assert!(read_session(&second_web, zzz)?.is_some());
        Ok(())
    }

    #[test]
    fn web_authorization_matches_the_passport_fields_without_launch_or_device_secrets() -> Result<()>
    {
        let saved = Session::parse(
            "ltuid_v2=123; cookie_token_v2=sample; ltoken_v2=test; account_mid_v2=mid-test; stoken=private; DEVICEFP=example; _MHYUUID=example",
        )?;
        let fields = web_fields(&saved).collect::<Vec<_>>();
        assert_eq!(fields.len(), 10);
        for key in ["account_id", "account_id_v2", "ltuid", "ltuid_v2"] {
            assert!(fields.contains(&(key, "123")));
        }
        for (key, val) in [
            ("cookie_token", "sample"),
            ("ltoken", "test"),
            ("account_mid_v2", "mid-test"),
            ("ltmid_v2", "mid-test"),
            ("cookie_token_v2", "sample"),
            ("ltoken_v2", "test"),
        ] {
            assert!(fields.contains(&(key, val)));
        }
        let independent = Session::parse("ltuid=123; cookie_token=older; cookie_token_v2=newer")?;
        let fields = web_fields(&independent).collect::<Vec<_>>();
        assert!(fields.contains(&("cookie_token", "older")));
        assert!(fields.contains(&("cookie_token_v2", "newer")));
        assert!(!fields.iter().any(|(name, _)| name.starts_with("ltoken")));
        Ok(())
    }

    #[test]
    fn only_the_official_records_app_can_be_the_top_level_page() {
        for game in GameId::ALL {
            assert!(allowed_page(game, start_url(game, true)));
            assert!(!allowed_page(game, start_url(game, false)));
        }
        assert!(!allowed_page(
            GameId::Genshin,
            start_url(GameId::Zenless, true)
        ));
        assert!(!allowed_page(
            GameId::Zenless,
            start_url(GameId::StarRail, true)
        ));
        for uri in [
            "http://webstatic.mihoyo.com/app/community-game-records/",
            "https://webstatic.mihoyo.com/app/community-game-records/../other",
            "https://webstatic.mihoyo.com/app/community-game-records-2/",
            "https://www.miyoushe.com/ys",
            "https://invalid.test/app/community-game-records/",
        ] {
            assert!(!allowed_page(GameId::Genshin, uri));
        }
    }
}
