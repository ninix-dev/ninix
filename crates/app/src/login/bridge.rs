//! 官方战绩页通过 WebMessageReceived 调用客户端，原生窗口异步回复 mhyWebBridge。
//! 令牌由 HttpOnly Cookie 管理，只有受信的战绩顶层页面能调用设备信息与签名回调。
use super::*;
use ninix_hoyo_sdk::records as api;
use serde_json::{Value, json};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler,
};
use windows::Win32::System::Com::{IStream, STREAM_SEEK_SET};

#[derive(serde::Deserialize)]
struct Call {
    method: String,
    callback: Option<String>,
    #[serde(default)]
    payload: Value,
}

pub(super) fn user_info(role: Option<(&str, &str)>) -> Value {
    let (uid, nickname) = role
        .filter(|(uid, _)| (1..=20).contains(&uid.len()) && uid.bytes().all(|c| c.is_ascii_digit()))
        .unwrap_or(("0", ""));
    // Starward 的角色 UID 是数字。保留超出 JS 安全整数范围或带前导零的原始字符串。
    let id = match uid.parse::<u64>() {
        Ok(id) if id < (1 << 53) && (uid == "0" || !uid.starts_with('0')) => Value::from(id),
        _ => Value::from(uid),
    };
    json!({"id":id, "nickname":nickname,"gender":"", "introduce":"", "avatar_url":""})
}

fn script(game: GameId) -> String {
    let (host, path, _) = records::scope(game);
    include_str!("records.js")
        .replace("__SITE__", &format!("https://{host}"))
        .replace("__PATH__", path)
}

pub(super) fn reply(
    method: &str,
    session: Option<&api::Session>,
    user: &Value,
    device: Option<&api::Device>,
    payload: &Value,
) -> Option<Value> {
    let account = session.map(|s| s.id.as_str());
    let mut code = 0;
    let data = match method {
        "getUserInfo" => user.clone(),
        "getCurrentLocale" => {
            let hours = chrono::Local::now().offset().local_minus_utc() / 3600;
            let zone = if hours == 0 {
                "GMT".to_owned()
            } else {
                format!("GMT{hours:+}")
            };
            json!({"language":"zh-cn", "timeZone":zone})
        }
        "getStatusBarHeight" => json!({"statusBarHeight":0}),
        "getCookieInfo" => match account {
            Some(id) => json!({"ltuid_v2":id,"ltuid":id,"account_id_v2":id,"account_id":id}),
            None => {
                code = -100;
                json!({})
            }
        },
        "getCookieToken" => json!({"cookie_token":""}),
        // Starward 页面能直接检测登录 Cookie。这里的令牌是 HttpOnly，H5 会多询问
        // 一次票据。不给票据，让官网走相同的按 Cookie 读取角色分支，避免读空响应。
        "getActionTicket" => json!({}),
        "getHTTPRequestHeaders" => {
            let (id, fp) = device
                .map(|d| (d.id.as_str(), d.fp.as_str()))
                .or_else(|| session.and_then(|s| records::device_pair(&s.records)))
                .unwrap_or_default();
            json!({
                "x-rpc-client_type":"2", "x-rpc-app_version":api::VERSION,
                "x-rpc-sys_version":"17", "x-rpc-channel":api::CHANNEL,
                "x-rpc-device_id":id, "x-rpc-device_fp":fp,
                "x-rpc-device_name":device.map_or("", |d| d.name.as_str()),
                "x-rpc-device_model":device.map_or("", |d| d.model.as_str()),
                "Referer":"https://app.mihoyo.com"
            })
        }
        "getDS" | "getDS2" => json!({"DS":api::web_bridge_ds(method, payload)?}),
        _ => return None,
    };
    Some(json!({"retcode":code,"message":"","data":data}))
}

// 回调名和网页数据均作为 JSON 参数序列化。无结果的方法只传回调名。
fn callback_script(game: GameId, callback: &str, result: Option<Value>) -> String {
    let (host, path, _) = records::scope(game);
    let args = match result {
        Some(result) => json!([callback, result]),
        None => json!([callback]),
    }
    .to_string()
    .replace('<', "\\u003c")
    .replace('\u{2028}', "\\u2028")
    .replace('\u{2029}', "\\u2029");
    format!(
        "if (window === top && location.origin === 'https://{host}' && location.pathname.startsWith('{path}')) window.mhyWebBridge?.(...{args});"
    )
}

fn target_page(game: GameId, source: &str, page: &str) -> Option<url::Url> {
    let page = page.replace("rolePageAccessNotAllowed=&", "");
    if page.trim().is_empty() || !records::allowed_page(game, source) {
        return None;
    }
    let target = url::Url::parse(source).ok()?.join(&page).ok()?;
    records::allowed_page(game, target.as_str()).then_some(target)
}

fn on_record_page(web: &ICoreWebView2, game: GameId) -> bool {
    let mut raw = PWSTR::null();
    unsafe { web.Source(&mut raw).is_ok() && records::allowed_page(game, &take_pwstr(raw)) }
}

fn record_request(game: GameId, uri: &url::Url) -> bool {
    if &uri[..url::Position::BeforePath] != "https://api-takumi-record.mihoyo.com" {
        return false;
    }
    let path = uri.path();
    match game {
        GameId::Genshin | GameId::StarRail => {
            path == "/game_record/app/card/wapi/getGameRecordCard"
                || path.starts_with(if game == GameId::Genshin {
                    "/game_record/app/genshin/api/"
                } else {
                    "/game_record/app/hkrpg/api/"
                })
        }
        GameId::Zenless => {
            path == "/game_record/card/wapi/getGameRecordCard"
                || path.starts_with("/event/game_record_zzz/api/zzz/")
        }
    }
}

pub(super) fn verification_request(game: GameId, method: &str, uri: &url::Url) -> bool {
    let [create, submit] = match game {
        GameId::Genshin => api::GENSHIN_WEB_VERIFICATION,
        GameId::StarRail | GameId::Zenless => api::TOOL_WEB_VERIFICATION,
    };
    let endpoint = &uri[..url::Position::AfterPath];
    uri.fragment().is_none()
        && ((method == "GET" && endpoint == create) || (method == "POST" && endpoint == submit))
}

// 只读短 JSON。请求使用独立的流副本，避免移动 WebView 即将发送的请求体游标。
fn short_json(stream: &IStream, limit: usize) -> Option<String> {
    let mut bytes = vec![0u8; limit + 1];
    let mut n = 0;
    unsafe {
        stream
            .Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, Some(&mut n))
            .ok()
            .ok()?;
    }
    if n == 0 || n as usize >= bytes.len() {
        return None;
    }
    bytes.truncate(n as usize);
    String::from_utf8(bytes).ok()
}

pub(super) fn install(
    web: &ICoreWebView2,
    hwnd: HWND,
    game: GameId,
    session: Option<&api::Session>,
    role: Option<(&str, &str)>,
) -> Result<()> {
    let view = web.clone();
    let init = HSTRING::from(script(game));
    AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            view.AddScriptToExecuteOnDocumentCreated(&init, &handler)
                .map_err(Into::into)
        }),
        Box::new(|hr, _| hr),
    )?;
    let user = user_info(role);
    let account = session
        .map(|s| api::Session::parse(&s.records))
        .transpose()?;
    let device = session
        .and_then(|s| records::device_pair(&s.records))
        .map(|(id, fp)| (HSTRING::from(id), HSTRING::from(fp)));
    let mut token = 0;
    unsafe {
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |view, args| {
                let (Some(view), Some(args)) = (view, args) else {
                    return Ok(());
                };
                let mut raw = PWSTR::null();
                args.Source(&mut raw)?;
                let source = take_pwstr(raw);
                if !records::allowed_page(game, &source) || !on_record_page(&view, game) {
                    return Ok(());
                }
                let mut value = PWSTR::null();
                if args.TryGetWebMessageAsString(&mut value).is_err() {
                    return Ok(());
                }
                let value = take_pwstr(value);
                if value.len() > 65536 {
                    return Ok(());
                }
                let Ok(call) = serde_json::from_str::<Call>(&value) else {
                    return Ok(());
                };
                match call.method.as_str() {
                    "closePage" => {
                        // 交由消息循环判断是否有浏览历史，首页不强制关窗。
                        PostMessageW(Some(hwnd), GO_BACK, WPARAM(0), LPARAM(0))?;
                    }
                    "pushPage" => {
                        if let Some(page) = call.payload["page"].as_str()
                            && let Some(url) = target_page(game, &source, page)
                        {
                            navigate(&view, url.as_str())?;
                        }
                    }
                    _ => {}
                }
                if let Some(callback) = call.callback.filter(|key| key.len() <= 512) {
                    let response =
                        reply(&call.method, account.as_ref(), &user, None, &call.payload);
                    let js = callback_script(game, &callback, response);
                    view.ExecuteScript(&HSTRING::from(js), None)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        for filter in [
            w!("https://api-takumi.mihoyo.com/binding/api/getUserGameRolesByCookie?*"),
            w!("https://api-takumi.mihoyo.com/event/toolcomsrv/risk/*"),
            w!("https://api-takumi.mihoyo.com/event/nap_ledger/*"),
            w!("https://api-takumi-record.mihoyo.com/*"),
        ] {
            web.AddWebResourceRequestedFilter(filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        }
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |view, args| {
                let (Some(view), Some(args)) = (view, args) else {
                    return Ok(());
                };
                if !on_record_page(&view, game) {
                    return Ok(());
                }
                let request = args.Request()?;
                let mut raw = PWSTR::null();
                request.Method(&mut raw)?;
                let method = take_pwstr(raw);
                request.Uri(&mut raw)?;
                let Ok(uri) = url::Url::parse(&take_pwstr(raw)) else {
                    return Ok(());
                };
                let record = record_request(game, &uri);
                let verification = verification_request(game, &method, &uri);
                let endpoint = &uri[..url::Position::AfterPath];
                let ledger =
                    game == GameId::Zenless && api::ZZZ_LEDGER_ENDPOINTS.contains(&endpoint);
                // 绝区零的绑定查询不调用 getDS2，也没有客户端请求头。
                let binding = game != GameId::Zenless
                    && endpoint
                        == "https://api-takumi.mihoyo.com/binding/api/getUserGameRolesByCookie";
                if !(record || verification || ledger || binding) || uri.fragment().is_some() {
                    return Ok(());
                }
                let calendar = record && uri.path() == "/game_record/app/genshin/api/act_calendar";
                let body = match method.as_str() {
                    "GET" => None,
                    "POST" if verification || calendar => {
                        let Ok(stream) = request.Content().and_then(|s| s.Clone()) else {
                            return Ok(());
                        };
                        stream.Seek(0, STREAM_SEEK_SET, None)?;
                        let Some(text) = short_json(&stream, 16384) else {
                            return Ok(());
                        };
                        Some(text)
                    }
                    _ => return Ok(()),
                };
                let headers = request.Headers()?;
                // 未部署 WinUI 时也优先保留官网根据回调生成的签名和成对设备信息。
                let has = |key: PCWSTR| -> windows::core::Result<bool> {
                    let mut present = windows::core::BOOL::default();
                    headers.Contains(key, &mut present)?;
                    Ok(present.as_bool())
                };
                if game != GameId::Zenless
                    && !has(w!("DS"))?
                    && let Some(ds) = api::web_record_ds(&uri, body.as_deref())
                {
                    headers.SetHeader(w!("DS"), &HSTRING::from(ds))?;
                }
                if !has(w!("x-rpc-app_version"))? {
                    headers.SetHeader(w!("x-rpc-app_version"), &HSTRING::from(api::VERSION))?;
                }
                if !binding
                    && let Some((id, fp)) = &device
                    && !has(w!("x-rpc-device_id"))?
                    && !has(w!("x-rpc-device_fp"))?
                {
                    headers.SetHeader(w!("x-rpc-device_id"), id)?;
                    headers.SetHeader(w!("x-rpc-device_fp"), fp)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_role_is_only_json_data() -> Result<()> {
        let nickname = "\"};alert(1);//</script>\n\\\u{2028}\u{2029}__SITE____VERSION____ROLE__";
        let user = user_info(Some(("100000001", nickname)));
        let result = reply("getUserInfo", None, &user, None, &Value::Null);
        for game in GameId::ALL {
            assert!(!script(game).contains("100000001"));
            let js = callback_script(game, nickname, result.clone());
            assert!(!js.contains(['<', '\n', '\u{2028}', '\u{2029}']));
            let (_, tail) = js.split_once("mhyWebBridge?.(...").unwrap();
            let args: Value = serde_json::from_str(tail.strip_suffix(");").unwrap())?;
            assert_eq!(args[0], nickname);
            assert_eq!(args[1]["data"]["nickname"], nickname);
            assert_eq!(args[1]["data"]["id"], 100000001);
        }
        Ok(())
    }

    #[test]
    fn missing_role_uses_zero_and_uids_are_not_rounded() {
        assert_eq!(user_info(None)["id"], 0);
        assert_eq!(user_info(Some(("1);alert(1)", "无效"))), user_info(None));
        for uid in ["012345678", "9007199254740993"] {
            assert_eq!(user_info(Some((uid, "测试")))["id"], uid);
        }
    }

    #[test]
    fn callbacks_match_the_webview_contract_and_keep_credentials_native() {
        let user = user_info(Some(("100000001", "角色")));
        let session = api::Session::parse("ltuid=101; cookie_token=sample").unwrap();
        let result = |name| reply(name, Some(&session), &user, None, &Value::Null).unwrap();
        assert_eq!(
            result("getCookieInfo")["data"],
            json!({"ltuid":"101","ltuid_v2":"101","account_id":"101","account_id_v2":"101"})
        );
        assert_eq!(result("getCookieToken")["data"]["cookie_token"], "");
        let action = result("getActionTicket");
        assert_eq!(action["retcode"], 0);
        assert_eq!(action["data"], json!({}));
        assert_eq!(
            reply("getCookieInfo", None, &user, None, &Value::Null).unwrap()["retcode"],
            -100
        );
        let headers = &result("getHTTPRequestHeaders")["data"];
        assert_eq!(headers["x-rpc-client_type"], "2");
        assert_eq!(headers["x-rpc-sys_version"], "17");
        assert_eq!(headers["x-rpc-app_version"], "2.119.2");
        assert_eq!(headers["x-rpc-channel"], "miyousheluodi");
        for name in ["x-rpc-device_id", "x-rpc-device_fp"] {
            assert_eq!(headers[name], "");
        }
        for action in ["closePage", "showLoading", "login", "unknown"] {
            assert!(reply(action, Some(&session), &user, None, &Value::Null).is_none());
        }
    }

    #[test]
    fn push_page_cannot_escape_the_official_records_site() {
        let game = GameId::StarRail;
        let source = start_url(game, true);
        let to = target_page(
            game,
            source,
            "index.html?rolePageAccessNotAllowed=&game_id=6",
        )
        .unwrap();
        assert_eq!(to.query(), Some("game_id=6"));
        for dest in [
            "",
            "../other",
            "//invalid.example/",
            "javascript:void(0)",
            "https://abc@webstatic.mihoyo.com/app/community-game-records/",
        ] {
            assert!(target_page(game, source, dest).is_none());
        }
        assert!(target_page(game, "https://invalid.example/", source).is_none());
    }

    #[test]
    #[ignore = "需要 Windows WebView2。用本地空白页和虚构数据检查官网脚本，不联网"]
    fn login_click_and_record_callbacks_are_scoped() -> Result<()> {
        let dir =
            std::env::temp_dir().join(format!("ninix-bridge-{:?}", windows::core::GUID::new()?));
        std::fs::create_dir(&dir)?;
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let _com = Com;
        let host = create_host(w!("Ninix local script test"), 480, 800)?;
        let ctrl = create_controller(&dir, host.0, None)?;
        // 在本地脚本作用域模拟延迟出现的头像、社区账号和 H5 回调，不向官网发送测试值。
        let html = r#"<!doctype html><title>failed</title><script>
            (() => {
                let clicks = 0, tick, ready = false;
                const messages = [];
                const window = {chrome: {webview: {postMessage(value){messages.push(JSON.parse(value))}}}}, top = window;
                const location = {origin: 'https://www.miyoushe.com.invalid'};
                const document = {addEventListener(){}, querySelector: key => ready && key === '.header__avatarwrp' ? {click(){clicks++}} : null};
                const setInterval = fn => tick = fn, clearInterval = () => tick = null;
                const login = () => { __LOGIN__ };
                login();
                if (tick) return;
                location.origin = 'https://www.miyoushe.com';
                login(); tick(); ready = true; tick();
                if (clicks !== 1 || tick) return;
                location.origin = 'https://webstatic.mihoyo.com';
                location.pathname = '/app/community-game-records/';
                const replies = [];
                window.mhyWebBridge = (...args) => replies.push(args);
                __BRIDGE__
                window.MiHoYoJSInterface.postMessage({method:'getUserInfo', callback:'a'});
                window.MiHoYoJSInterface.postMessage('{"method":"hideLoading","callback":"b"}');
                window.MiHoYoJSInterface.closePage();
                if (messages.map(m=>m.method).join(',') !== 'getUserInfo,hideLoading,closePage' || replies.length) return;
                __CALLBACK__
                __EMPTY__
                if (replies[0][0] !== 'a' || replies[0][1].data.nickname !== '测试"角色' || replies[1].length !== 1 || replies[1][0] !== 'b') return;
                location.pathname = '/another-site/';
                window.MiHoYoJSInterface.closePage();
                __CALLBACK__
                if (messages.length === 3 && replies.length === 2) globalThis.document.title = 'ok';
            })();
        </script>"#
            .replace("__LOGIN__", OPEN_LOGIN)
            .replace("__BRIDGE__", &script(GameId::Genshin))
            .replace("__EMPTY__", &callback_script(GameId::Genshin,"b",None))
            .replace("__CALLBACK__", &callback_script(GameId::Genshin,"a",reply("getUserInfo",None,&user_info(Some(("100000001","测试\"角色"))),None,&Value::Null)));
        let (tx, rx) = mpsc::channel();
        unsafe {
            let web = ctrl.0.CoreWebView2()?;
            let mut token = 0;
            web.add_NavigationCompleted(
                &webview2_com::NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                    let _ = tx.send(());
                    Ok(())
                })),
                &mut token,
            )?;
            web.NavigateToString(&HSTRING::from(html))?;
            webview2_com::wait_with_pump(rx)?;
            let mut title = PWSTR::null();
            web.DocumentTitle(&mut title)?;
            assert_eq!(take_pwstr(title), "ok");
        }
        Ok(())
    }

    #[test]
    fn verification_routes_match_the_game_origin_and_method() {
        for game in GameId::ALL {
            for routes in [api::GENSHIN_WEB_VERIFICATION, api::TOOL_WEB_VERIFICATION] {
                let expected =
                    (game == GameId::Genshin) == (routes == api::GENSHIN_WEB_VERIFICATION);
                for (endpoint, method, other) in
                    [(routes[0], "GET", "POST"), (routes[1], "POST", "GET")]
                {
                    let check = |s: &str, m: &str| {
                        verification_request(game, m, &url::Url::parse(s).unwrap())
                    };
                    assert_eq!(check(endpoint, method), expected);
                    assert!(!check(endpoint, other));
                    assert!(!check(&format!("{endpoint}Extra"), method));
                    assert!(!check(&endpoint.replace(".com/", ".com.invalid/"), method));
                }
            }
        }
    }

    #[test]
    fn record_headers_do_not_follow_unrelated_urls() {
        let allowed = |s| record_request(GameId::Genshin, &url::Url::parse(s).unwrap());
        assert!(allowed(
            "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/index"
        ));
        assert!(allowed(
            "https://api-takumi-record.mihoyo.com/game_record/app/card/wapi/getGameRecordCard?uid=1"
        ));
        for s in [
            "http://api-takumi-record.mihoyo.com/game_record/app/genshin/api/index",
            "https://api-takumi-record.mihoyo.com.invalid/game_record/app/genshin/api/index",
            "https://api-takumi-record.mihoyo.com/game_record/app/hkrpg/api/index",
            "https://api-takumi-record.mihoyo.com/game_record/app/card/wapi/getGameRecordCardMore",
            "https://api-takumi.mihoyo.com/binding/api/getUserGameRolesByCookie",
        ] {
            assert!(!allowed(s));
        }
    }
}
