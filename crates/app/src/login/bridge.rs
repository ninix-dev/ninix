//! 官方战绩页通过 WebMessageReceived 调用客户端，原生窗口异步回复 mhyWebBridge。
//! 令牌由 HttpOnly Cookie 管理，只有受信的战绩顶层页面能调用设备信息与签名回调。
use super::*;
use ninix_hoyo_sdk::records as api;
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, WebMessageReceivedEventHandler,
};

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

pub(super) fn on_record_page(web: &ICoreWebView2, game: GameId) -> bool {
    let mut raw = PWSTR::null();
    unsafe { web.Source(&mut raw).is_ok() && records::allowed_page(game, &take_pwstr(raw)) }
}

// 每个窗口只在其 STA 上读写这一份回调状态。角色变化时保留同一份 Cookie 和设备。
pub(super) struct State {
    pub user: RefCell<Value>,
    pub device: RefCell<Option<api::Device>>,
    pub sharing: share::Sharing,
}

impl Default for State {
    fn default() -> Self {
        Self {
            user: RefCell::new(user_info(None)),
            device: RefCell::default(),
            sharing: share::Sharing::default(),
        }
    }
}

impl State {
    pub fn select(&self, user: Value) -> bool {
        if *self.user.borrow() == user {
            return false;
        }
        self.sharing.cancel();
        self.user.replace(user);
        true
    }
}

pub(super) fn install(
    web: &ICoreWebView2,
    hwnd: HWND,
    game: GameId,
    session: Option<&api::Session>,
    state: Rc<State>,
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
    let account = session
        .map(|s| api::Session::parse(&s.records))
        .transpose()?;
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
                if value.encode_utf16().count() > 65536 {
                    return Ok(());
                }
                let Ok(call) = serde_json::from_str::<Call>(&value) else {
                    return Ok(());
                };
                let callback = call
                    .callback
                    .filter(|key| key.encode_utf16().count() <= 512);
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
                    "share" => {
                        let done = callback
                            .as_ref()
                            .map(|key| callback_script(game, key, None));
                        if state.sharing.request(&view, &call.payload, done) {
                            return Ok(());
                        }
                    }
                    _ => {}
                }
                if let Some(callback) = callback {
                    let response = reply(
                        &call.method,
                        account.as_ref(),
                        &state.user.borrow(),
                        state.device.borrow().as_ref(),
                        &call.payload,
                    );
                    let js = callback_script(game, &callback, response);
                    view.ExecuteScript(&HSTRING::from(js), None)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        // 与原发布版一致，只通过官网回调提供请求参数，不拦截或修改验证请求。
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
    fn activate_only_reloads_a_different_role() {
        let state = State::default();
        let first = user_info(Some(("100000001", "甲")));
        assert!(state.select(first.clone()));
        assert!(!state.select(first));
        let signal = WindowSignal::default();
        signal.activate(None);
        signal.activate(Some(("100000002", "乙")));
        assert!(state.select(signal.take().unwrap().user()));
        assert_eq!(state.user.borrow()["id"], 100000002);
        assert!(signal.take().is_none());
    }

    #[test]
    fn registered_device_precedes_the_paired_session_device() -> Result<()> {
        let session = api::Session::parse(
            "ltuid_v2=123; cookie_token_v2=example; _MHYUUID=paired-id; DEVICEFP=paired-fp",
        )?;
        let headers = |device| {
            reply(
                "getHTTPRequestHeaders",
                Some(&session),
                &Value::Null,
                device,
                &Value::Null,
            )
            .unwrap()["data"]
                .clone()
        };
        assert_eq!(headers(None)["x-rpc-device_id"], "paired-id");
        let device = api::Device {
            id: "app-id".into(),
            fp: "app-fp".into(),
            name: "Display name".into(),
            model: "Test1".into(),
            manufacturer: "Brand".into(),
            os: "16".into(),
            build: "Build".into(),
        };
        let h = headers(Some(&device));
        assert_eq!(h["x-rpc-device_id"], "app-id");
        assert_eq!(h["x-rpc-device_fp"], "app-fp");
        assert_eq!(h["x-rpc-device_name"], "Display name");
        assert_eq!(h["x-rpc-device_model"], "Test1");
        assert!(!h.to_string().contains("example"));
        Ok(())
    }
}
