use super::*;
use serde_json::{Value, json};

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
enum Api {
    Verify,
    Ticket,
}

impl Login {
    fn exchange_test(
        self,
        game: Game,
        mut respond: impl FnMut(Api, Option<&str>, Value) -> Result<Value>,
    ) -> Result<String> {
        self.exchange(game, None, |req| {
            assert_eq!(req.host, "passport-api.mihoyo.com");
            let api = match req.path {
                "/account/ma-cn-session/app/verify" => Api::Verify,
                "/account/ma-cn-verifier/app/createAuthTicketByGameBiz" => Api::Ticket,
                _ => panic!("unexpected endpoint"),
            };
            assert!(
                !req.headers
                    .iter()
                    .any(|(key, _)| key.eq_ignore_ascii_case("cookie"))
            );
            let fp = req
                .headers
                .iter()
                .find(|(key, _)| *key == "x-rpc-device_fp")
                .map(|(_, v)| *v);
            let data = respond(api, fp, serde_json::from_slice(req.body)?).unwrap();
            Ok(serde_json::to_vec(&json!({"retcode":0,"data":data}))?)
        })
    }
}

fn login() -> Login {
    Login::new(
        Arc::new("stoken=sample; stmid=example".into()),
        "42".into(),
        |_| panic!("unexpected session renewal"),
        Arc::new(AtomicBool::new(true)),
    )
}

#[test]
fn only_supported_game_executables_are_candidates() {
    for (file, biz) in [
        ("YuanShen.EXE", Game::Genshin),
        ("StarRail.exe", Game::StarRail),
        ("ZenlessZoneZero.exe", Game::Zenless),
    ] {
        assert_eq!(business(Path::new(file)), Some(biz));
    }
    for name in [
        "GenshinImpact.exe",
        "HonkaiStarRail.exe",
        "BH3.exe",
        "launcher.exe",
        "StarRail.exe.bat",
    ] {
        assert!(!supports(Path::new(name)));
    }
    assert!(
        login()
            .authorize(
                Path::new("StarRail.exe"),
                Path::new("YuanShen.exe"),
                Path::new(".")
            )
            .is_err()
    );
}

#[test]
fn registered_fingerprint_and_account_are_used_for_each_official_game() -> Result<()> {
    for (game, biz) in [
        (Game::Genshin, "1Z8W5NHUQb"),
        (Game::StarRail, "64kMb5iAWu"),
        (Game::Zenless, "x6znKlJ0xK"),
    ] {
        let mut calls = 0;
        let result = login().exchange(game, Some(("client", "registered")), |req| {
            calls += 1;
            assert!(req.headers.contains(&("x-rpc-device_id", "client")));
            assert!(req.headers.contains(&("x-rpc-device_fp", "registered")));
            let data = match calls {
                1 => {
                    assert!(req.path.ends_with("/verify"));
                    json!({"user_info":{"aid":42,"mid":"example"}})
                }
                2 => {
                    assert!(req.path.ends_with("/createAuthTicketByGameBiz"));
                    let body: Value = serde_json::from_slice(req.body)?;
                    assert!(body["uid"] == 42 && body["game_biz"] == biz);
                    json!({"ticket":"single-use"})
                }
                _ => panic!("重复请求"),
            };
            Ok(serde_json::to_vec(&json!({"retcode":0,"data":data}))?)
        })?;
        assert_eq!(calls, 2);
        assert!(result == "login_auth_ticket=single-use");
    }
    Ok(())
}

#[test]
fn only_the_renewed_session_is_sent_to_the_ticket_endpoint() -> Result<()> {
    let renewed = Arc::new(AtomicBool::new(false));
    let saved = renewed.clone();
    let login = Login::new(
        Arc::new("other=keep; stoken=before; account_mid_v2=example; DEVICEFP=official".into()),
        "42".into(),
        move |cookie| {
            assert_eq!(
                cookie,
                "other=keep; stoken=after; account_mid_v2=example; DEVICEFP=official"
            );
            saved.store(true, Ordering::Release);
            Ok(())
        },
        Arc::new(AtomicBool::new(true)),
    );
    let mut calls = Vec::new();
    let argument = login.exchange_test(Game::StarRail, |api, fp, body| {
        calls.push(api);
        assert_eq!(fp, Some("official"));
        match api {
            Api::Verify => {
                assert_eq!(body, json!({"token":{"token_type":1,"token":"before"},"mid":"example","refresh":true}));
                Ok(json!({"user_info":{"aid":"42","mid":"example"},"need_realperson":false,
                    "new_token":{"token_type":1,"token":"after"}}))
            }
            Api::Ticket => {
                assert!(renewed.load(Ordering::Acquire));
                assert_eq!(body, json!({"stoken":"after","mid":"example","uid":42,"game_biz":"64kMb5iAWu"}));
                Ok(json!({"ticket":"single-use_1.2="}))
            }
        }
    })?;
    assert_eq!(calls, [Api::Verify, Api::Ticket]);
    assert_eq!(argument, "login_auth_ticket=single-use_1.2=");
    Ok(())
}

#[test]
fn missing_or_ambiguous_fields_do_not_start_network_requests() {
    for cookie in [
        "",
        "mid=example",
        "stoken=sample",
        "stoken=a; stoken=b; mid=x",
        "stoken=a; stmid=x; mid=y",
        "stoken=a; mid=x; DEVICEFP=b\r\nBad: yes",
    ] {
        let mut auth = login();
        auth.cookie = Arc::new(cookie.to_owned());
        assert!(
            auth.exchange_test(Game::Genshin, |_, _, _| panic!("unexpected request"))
                .is_err()
        );
    }
}

#[test]
fn account_mismatch_and_additional_verification_stop_before_ticket_issue() {
    for data in [
        json!({"user_info":{"aid":41}}),
        json!({"user_info":{"aid":42,"mid":"other"}}),
        json!({"user_info":{"aid":42},"need_realperson":true}),
        json!({"user_info":{"aid":42},"new_token":{"token_type":2,"token":"unexpected"}}),
        json!({}),
    ] {
        assert!(
            login()
                .exchange_test(Game::Zenless, |api, fp, _| {
                    assert_eq!(api, Api::Verify);
                    assert_eq!(fp, None);
                    Ok(data.clone())
                })
                .is_err()
        );
    }
}

#[test]
fn cancellation_stops_pending_requests_and_prevents_handoff() {
    for cancel_after in [0, 1, 2] {
        let login = login();
        let active = login.active.clone();
        active.store(cancel_after > 0, Ordering::Release);
        let mut calls = 0;
        let result = login.exchange_test(Game::Zenless, |api, _, _| {
            calls += 1;
            active.store(calls != cancel_after, Ordering::Release);
            Ok(match api {
                Api::Verify => json!({"user_info":{"aid":42}}),
                Api::Ticket => json!({"ticket":"single-use"}),
            })
        });
        assert!(result.is_err());
        assert_eq!(calls, cancel_after);
    }
    let mut authorization = Authorization {
        local: true,
        argument: "login_auth_ticket=single-use".into(),
        active: Arc::new(AtomicBool::new(true)),
        _locks: Vec::new(),
    };
    assert_eq!(
        authorization
            .arguments("-popupwindow")
            .unwrap()
            .collect::<Vec<_>>(),
        ["login_auth_ticket=single-use", "login_storage_type=local"]
    );
    authorization.local = false;
    assert_eq!(
        authorization.arguments("").unwrap().nth(1),
        Some("login_storage_type=session")
    );
    assert_eq!(
        authorization
            .arguments("login_storage_type=session")
            .unwrap()
            .count(),
        1
    );
    authorization.active.store(false, Ordering::Release);
    assert!(authorization.arguments("").is_err());
}

#[test]
fn failed_session_update_stops_before_ticket_request_and_redacts_errors() {
    let mut login = login();
    login.refresh = Box::new(|updated| anyhow::bail!("{updated}"));
    let error = login
        .exchange_test(Game::Genshin, |api, _, _| {
            assert_eq!(api, Api::Verify);
            Ok(json!({"user_info":{"aid":42},"new_token":{"token_type":1,"token":"renewed"}}))
        })
        .unwrap_err();
    assert!(!format!("{error:#}").contains("renewed"));
}

#[test]
fn invalid_or_echoed_tickets_and_service_messages_never_escape() {
    for ticket in [
        "",
        "sample",
        "stoken=sample",
        "example",
        "bad arg",
        "bad\0",
        "bad\"",
        "%path%",
        "a&b",
    ] {
        let error = login()
            .exchange_test(Game::Genshin, |api, _, _| {
                Ok(match api {
                    Api::Verify => json!({"user_info":{"aid":42}}),
                    Api::Ticket => json!({"ticket":ticket}),
                })
            })
            .unwrap_err();
        assert!(!format!("{error:#}").contains("sample"));
    }
    for response in [
        r#"{"retcode":-100,"message":"sample"}"#,
        "sample",
        r#"{"message":"sample"}"#,
    ] {
        let err = login()
            .exchange(Game::Genshin, None, |_| Ok(response.as_bytes().to_vec()))
            .unwrap_err();
        assert!(!format!("{err:#}").contains("sample"));
    }
}
