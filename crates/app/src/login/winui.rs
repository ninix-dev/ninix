//! 用独立 WinUI 进程承载三款游戏的官方战绩。启动参数和日志不含会话，父进程退出即关闭窗口。
use super::*;
use ninix_hoyo_sdk::records::{self as api, Session};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    process::{Child, Command, Stdio},
};

fn initial(
    game: GameId,
    session: &Session,
    role: Option<(&str, &str)>,
    profile: &str,
    device: Option<&api::Device>,
) -> Value {
    let user = bridge::user_info(role);
    let replies = [
        "getUserInfo",
        "getCurrentLocale",
        "getStatusBarHeight",
        "getCookieInfo",
        "getCookieToken",
        "getActionTicket",
        "getHTTPRequestHeaders",
    ]
    .into_iter()
    .filter_map(|name| {
        bridge::reply(name, Some(session), &user, device, &Value::Null).map(|reply| (name, reply))
    })
    .collect::<BTreeMap<_, _>>();
    json!({
        "Profile": profile, "Url": start_url(game, true), "Agent": api::user_agent(),
        "Cookies": records::web_fields(session).collect::<BTreeMap<_, _>>(), "Replies": replies,
    })
}

// 只接收当前战绩顶层页的动态回调，不把会话或设备资料送回管道。
fn signature(line: &str) -> Option<Value> {
    let call: Value = serde_json::from_str(line).ok()?;
    let ds = api::web_bridge_ds(call["method"].as_str()?, &call["payload"])?;
    Some(json!({"retcode":0, "message":"", "data":{"DS":ds}}))
}

pub(super) fn command() -> Result<Command> {
    let base = std::env::current_exe()?
        .parent()
        .context("无法定位战绩组件")?
        .join("records");
    let mut command = Command::new(base.join("Ninix.Records.exe"));
    command
        .current_dir(&base)
        .env_remove("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS")
        .env_remove("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER")
        .env_remove("WEBVIEW2_PIPE_FOR_SCRIPT_DEBUGGER")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Ok(command)
}

fn spawn(dir: &Path) -> Result<Child> {
    command()?
        .env("WEBVIEW2_USER_DATA_FOLDER", std::path::absolute(dir)?)
        .spawn()
        .context("战绩窗口启动失败，请确认已完整解压 records 目录")
}

// 预热不创建 WebView、不传会话、不联网。离开页面时关闭管道，空闲组件随之退出。
pub(crate) struct WarmWindow(mpsc::Receiver<Result<Child>>);

impl WarmWindow {
    pub(crate) fn prepare(dir: std::path::PathBuf) -> Option<Self> {
        let (send, recv) = mpsc::channel();
        std::thread::Builder::new()
            .name("prepare-records".into())
            .spawn(move || {
                let _ = send.send(spawn(&dir));
            })
            .ok()?;
        Some(Self(recv))
    }

    fn take(self) -> Option<Child> {
        let mut child = self.0.recv().ok()?.ok()?;
        if child.try_wait().ok()?.is_none() {
            Some(child)
        } else {
            None
        }
    }
}

fn activate(input: &mut impl Write, shown: &mut Value, event: Activation) -> std::io::Result<()> {
    let role = event
        .role
        .as_ref()
        .map(|(uid, name)| (uid.as_str(), name.as_str()));
    let user = bridge::user_info(role);
    if *shown == user {
        return writeln!(input, "activate");
    }
    // 同一账号下只更新网页角色，无需重发授权或更改浏览器配置。
    writeln!(input, "role {user}")?;
    *shown = user;
    Ok(())
}

pub(super) fn open(
    dir: &Path,
    game: GameId,
    session: Session,
    role: Option<(&str, &str)>,
    active: Weak<WindowSignal>,
    warm: Option<WarmWindow>,
) -> Result<()> {
    let profile = record_profile(game, &session.id);
    let mut attempts = 0;
    let _guard = loop {
        if active.strong_count() == 0 {
            return Ok(());
        }
        match lock_profile(dir, &profile) {
            Err(e) if busy(&e) && attempts < 3 => {
                attempts += 1;
                std::thread::sleep(Duration::from_millis(300 * attempts));
            }
            result => break result?,
        }
    };
    let mut child = match warm.and_then(WarmWindow::take) {
        Some(child) => child,
        None => spawn(dir)?,
    };
    let mut input = child.stdin.take().context("战绩窗口通道不可用")?;
    writeln!(input, "open")?;
    let mut output = BufReader::new(child.stdout.take().context("战绩窗口通道不可用")?);
    let device = device::get_or_create(dir, || {
        writeln!(input, "profile")?;
        let mut profile = String::new();
        output.by_ref().take(64 * 1024).read_line(&mut profile)?;
        Ok(serde_json::from_str(&profile)?)
    })
    .ok();
    let (send, requests) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("record-requests".into())
        .spawn(move || {
            loop {
                let mut line = String::new();
                if !matches!(output.by_ref().take(128 * 1024).read_line(&mut line), Ok(n) if n > 0)
                    || !line.ends_with('\n')
                    || send.send(line).is_err()
                {
                    break;
                }
            }
        })?;
    if active.strong_count() > 0
        && writeln!(
            input,
            "{}",
            initial(game, &session, role, &profile, device.as_ref())
        )
        .is_ok()
    {
        let mut shown = bridge::user_info(role);
        while active.strong_count() > 0 && child.try_wait()?.is_none() {
            if let Some(event) = active.upgrade().and_then(|signal| signal.take())
                && activate(&mut input, &mut shown, event).is_err()
            {
                break;
            }
            match requests.recv_timeout(Duration::from_millis(120)) {
                Ok(line) => {
                    let reply = signature(&line).unwrap_or_else(|| json!({"retcode":-1,"data":{}}));
                    if writeln!(input, "{reply}").is_err() {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => (),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }
    drop(input);
    drop(requests);
    let status = child.wait()?;
    ensure!(
        active.strong_count() == 0 || status.success(),
        "战绩窗口加载失败，请检查 WebView2 和战绩组件是否完整"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_reloads_only_a_changed_role_in_the_same_account() -> Result<()> {
        let first = Some(("100000001", "甲"));
        let second = Some(("100000002", "乙\n测试"));
        let mut shown = bridge::user_info(first);
        let signal = WindowSignal::default();
        let mut output = Vec::new();
        for role in [first, second, second] {
            signal.activate(first);
            signal.activate(role);
            activate(&mut output, &mut shown, signal.take().unwrap())?;
            assert!(signal.take().is_none());
        }
        let commands = std::str::from_utf8(&output)?.lines().collect::<Vec<_>>();
        assert_eq!(commands.len(), 3);
        assert!(commands[0] == "activate" && commands[2] == "activate");
        let update: Value = serde_json::from_str(commands[1].strip_prefix("role ").unwrap())?;
        assert_eq!(update, bridge::user_info(second));
        Ok(())
    }

    #[test]
    fn official_page_gets_the_device_before_its_first_record_request() -> Result<()> {
        let session = Session::parse(
            "ltuid_v2=123; cookie_token_v2=example; _MHYUUID=paired-id; DEVICEFP=paired-fp",
        )?;
        let init = initial(GameId::Genshin, &session, None, "test", None);
        let headers = &init["Replies"]["getHTTPRequestHeaders"]["data"];
        assert_eq!(headers["x-rpc-device_id"], "paired-id");
        assert_eq!(headers["x-rpc-device_fp"], "paired-fp");
        assert!(!init["Replies"].to_string().contains("example"));
        let device = api::Device {
            id: "app-id".into(),
            fp: "app-fp".into(),
            name: "Display name".into(),
            model: "Test1".into(),
            manufacturer: "Brand".into(),
            os: "16".into(),
            build: "Build".into(),
        };
        for game in GameId::ALL {
            let data = initial(game, &session, None, "test", Some(&device));
            let headers = &data["Replies"]["getHTTPRequestHeaders"]["data"];
            assert_eq!(headers["x-rpc-device_id"], "app-id");
            assert_eq!(headers["x-rpc-device_fp"], "app-fp");
            assert_eq!(headers["x-rpc-device_name"], "Display name");
            assert_eq!(headers["x-rpc-device_model"], "Test1");
            assert_eq!(headers["x-rpc-client_type"], "2");
            assert!(!data.to_string().contains("paired-"));
        }
        Ok(())
    }

    #[test]
    fn winui_only_receives_record_fields_for_the_current_account() -> Result<()> {
        let session = Session::parse(
            "account_id_v2=123; cookie_token_v2=example; _MHYUUID=local; DEVICEFP=paired; stoken=launch; mid=mock",
        )?;
        let game = GameId::Genshin;
        let value = initial(game, &session, Some(("12345", "名字")), "test", None);
        assert_eq!(value["Url"], start_url(game, true));
        assert_eq!(value["Replies"]["getUserInfo"]["data"]["id"], 12345);
        assert_eq!(
            value["Replies"]["getCookieToken"]["data"]["cookie_token"],
            ""
        );
        assert!(!value["Replies"].to_string().contains("example"));
        assert!(value["Cookies"]["cookie_token_v2"].is_string());
        for key in ["_MHYUUID", "DEVICEFP", "stoken", "mid"] {
            assert!(value["Cookies"].get(key).is_none());
        }
        for game in GameId::ALL {
            let profile = record_profile(game, &session.id);
            let data = initial(game, &session, None, &profile, None);
            assert_eq!(data["Url"], start_url(game, true));
            assert!(data["Replies"].get("getDS2").is_none());
        }
        Ok(())
    }

    #[test]
    fn dynamic_replies_are_generated_for_each_web_call() {
        assert!(signature(r#"{"method":"getCookieToken"}"#).is_none());
        for method in ["getDS", "getDS2"] {
            let data = json!({"method":method, "payload":{"query":{"is_high":true}, "body":""}});
            let response = signature(&data.to_string()).unwrap();
            assert_eq!(
                response["data"]["DS"].as_str().unwrap().split(',').count(),
                3
            );
        }
    }
}
