use super::*;
use serde_json::json;

const COOKIE: &str = "account_id_v2=101; cookie_token_v2=fake";

fn scope() -> Scope {
    Scope {
        epoch: 8,
        game: GameId::StarRail,
        role: Some(Identity {
            game: GameId::StarRail,
            region: "prod_gf_cn".into(),
            uid: "123".into(),
        }),
        day: NaiveDate::from_ymd_opt(2026, 12, 22).unwrap(),
    }
}

fn status(signed: bool) -> Status {
    Status {
        signed,
        days: 2 + u8::from(signed),
        today: Some(scope().day),
    }
}

fn panel() -> Panel {
    Panel {
        scope: scope(),
        pending: None,
        data: Response {
            calendar: None,
            status: Some(Ok(status(false))),
        },
    }
}

#[test]
fn calendar_works_without_login_and_refresh_is_read_only() {
    for logged_in in [true, false] {
        let mut scope = scope();
        if !logged_in {
            scope.role = None;
        }
        let mut reads = 0;
        let response = scope.load(logged_in.then_some(COOKIE), false, |req| {
            assert!(req.body.is_none());
            let has_cookie = req
                .headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("cookie"));
            let data = if req.path.contains("/home?") {
                assert!(!has_cookie);
                json!({"month":12,"awards":[{"name":"模拟物品","cnt":5}]})
            } else {
                assert!(logged_in && has_cookie && req.path.contains("/info?"));
                json!({"is_sign":false,"total_sign_day":2,"today":"2026-12-22"})
            };
            reads += 1;
            Ok(json!({"retcode":0,"data":data}).to_string().into_bytes())
        });
        assert_eq!(reads, if logged_in { 2 } else { 1 });
        assert_eq!(response.status, logged_in.then(|| Ok(status(false))));
        assert_eq!(response.calendar.unwrap().unwrap().awards[0].count, 5);
    }
}

#[test]
fn only_current_unsigned_role_with_no_pending_request_can_sign() {
    let mut panel = panel();
    let key = scope();
    assert!(panel.can_sign(&key));
    let mut changed = key.clone();
    changed.epoch += 1;
    assert!(!panel.can_sign(&changed));
    let mut changed = key.clone();
    changed.role.as_mut().unwrap().uid = "456".into();
    assert!(!panel.can_sign(&changed));
    let mut changed = key.clone();
    changed.role.as_mut().unwrap().region = "prod_qd_cn".into();
    assert!(!panel.can_sign(&changed));
    let mut changed = key.clone();
    changed.game = GameId::Zenless;
    assert!(!panel.can_sign(&changed));
    let mut changed = key.clone();
    changed.day = key.day.succ_opt().unwrap();
    assert!(!panel.can_sign(&changed));

    let stale = Arc::downgrade(panel.pending.insert(Arc::new(Event::RefreshCheckIn)));
    assert!(!panel.can_sign(&key));
    panel.cancel();
    assert_eq!(stale.strong_count(), 0);
    assert!(!panel.can_sign(&key));
    let live = Arc::downgrade(panel.pending.insert(Arc::new(Event::RefreshCheckIn)));
    panel.finish(&stale, Response::default());
    assert!(panel.pending.is_some());
    panel.finish(
        &live,
        Response {
            status: Some(Ok(status(true))),
            calendar: None,
        },
    );
    assert!(!panel.can_sign(&key));
    assert!(panel.pending.is_none());
    assert_eq!(panel.data.status, Some(Ok(status(true))));
}

#[test]
fn changes_to_account_role_game_or_page_invalidate_the_pending_submission() {
    use ninix_records::{Role, Tab};
    let role = |uid: &str| Role {
        id: Identity {
            uid: uid.into(),
            ..scope().role.unwrap()
        },
        name: "测试开拓者".into(),
        server: "星穹列车".into(),
        level: "1".into(),
        records: Default::default(),
        names: Default::default(),
    };
    let changes: [fn(&mut Battle); 5] = [
        Battle::cancel_pending,
        |b| b.select_role(1),
        |b| b.enter_game(GameId::Zenless),
        |b| b.select_tab(Tab::Calendar),
        Battle::leave_panel,
    ];
    for change in changes {
        let mut page = panel();
        let job = Arc::downgrade(page.pending.insert(Arc::new(Event::SignToday)));
        let mut b = Battle {
            session: Some(Arc::new(COOKIE.into())),
            roles: vec![role("123"), role("456")],
            selected: Some(0),
            game: Some(GameId::StarRail),
            checkin: Some(page),
            ..Default::default()
        };
        change(&mut b);
        assert_eq!(job.strong_count(), 0);
        assert!(b.checkin.as_ref().is_none_or(|p| p.data.status.is_none()));
    }
}

#[test]
fn preflight_and_result_are_separate_from_public_rewards() {
    let mut panel = panel();
    panel.data.calendar = Some(Ok(Calendar {
        month: 12,
        awards: vec![],
    }));
    let key = scope();
    let mut writes = 0;
    let token = Arc::downgrade(panel.pending.insert(Arc::new(Event::SignToday)));
    let response = key.load(Some(COOKIE), true, |req| {
        if req.body.is_some() {
            writes += 1;
            return Ok(br#"{"retcode":0,"data":{"is_risk":true}}"#.to_vec());
        }
        assert!(req.path.contains("/info?"));
        Ok(br#"{"retcode":0,"data":{"is_sign":false,"total_sign_day":2}}"#.to_vec())
    });
    panel.finish(&token, response);
    assert_eq!(writes, 1);
    assert_eq!(panel.data.status, Some(Err(Error::Verification)));
    assert!(panel.data.calendar.unwrap().is_ok());
}

#[test]
fn mismatched_service_date_does_not_enable_signing() {
    let result = scope().load(Some(COOKIE), false, |req| {
        assert!(req.body.is_none());
        Ok(if req.path.contains("/info?") {
            br#"{"retcode":0,"data":{"is_sign":false,"total_sign_day":2,"today":"2026-12-21"}}"#
                .to_vec()
        } else {
            br#"{"retcode":0,"data":{"month":11,"awards":[{"name":"item","cnt":1}]}}"#.to_vec()
        })
    });
    assert_eq!(result.status, Some(Err(Error::DateChanged)));
    assert_eq!(result.calendar, Some(Err(Error::DateChanged)));
}

#[test]
#[ignore = "仅请求三款国服游戏的公开奖励日历，不读取账号或提交签到"]
fn public_calendars() {
    for id in GameId::ALL {
        let calendar = checkin::calendar(game(id), |request| {
            assert!(request.body.is_none());
            assert!(
                request
                    .headers
                    .iter()
                    .all(|(k, _)| !k.eq_ignore_ascii_case("cookie"))
            );
            send(request)
        })
        .unwrap();
        assert_eq!(u32::from(calendar.month), today().month());
        assert!(calendar.awards.len() >= 28);
        assert!(calendar.awards.iter().all(|a| {
            a.icon
                .as_ref()
                .is_some_and(|icon| ninix_hoyo_sdk::checked_get(icon, &[]).is_some())
        }));
    }
}
