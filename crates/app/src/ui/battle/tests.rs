//! 只测试桌面端的会话恢复、角色切换和首页选择。响应解析在 ninix-records 里测试。
use super::api::{is_expired, verification_hint};
use super::*;
use anyhow::anyhow;
use ninix_hoyo_sdk::records;
use serde_json::{Value, json};

fn read_roles(roles: &Value) -> Result<Vec<Role>> {
    Backup::parse(&json!({"roles": roles})).map(Backup::into_roles)
}

#[test]
fn login_only_expires_for_typed_sdk_session_errors() {
    for code in [
        -100, -101, 10001, 10002, -110, 10101, 10102, 1034, 5003, 10035, 10041, 10053, 503,
    ] {
        let err = records::check_response(&json!({"retcode":code})).unwrap_err();
        assert_eq!(
            is_expired(&err.into()),
            matches!(code, -100 | -101 | 10001 | 10002)
        );
    }
    assert!(!is_expired(&anyhow!(records::Error::Expired.to_string())));
}

#[test]
fn verification_uses_only_typed_sdk_errors_for_all_games() {
    for code in [5003, 1034, 10035, 10041, 10053] {
        let err = records::check_response(&json!({"retcode":code}))
            .unwrap_err()
            .into();
        let (message, recovery) = verification_hint(&err).unwrap();
        assert!(message.contains("验证账号") && matches!(recovery, Recovery::Official));
    }
    let (hint, action) = verification_hint(&records::Error::MissingDevice.into()).unwrap();
    assert!(hint.contains("稍后刷新") && matches!(action, Recovery::Official));
    let (hint, _) = verification_hint(&records::Error::Restricted.into()).unwrap();
    assert!(!hint.contains("设备信息"));
    for err in [
        anyhow!("5003"),
        records::Error::Expired.into(),
        records::Error::Private.into(),
    ] {
        assert!(verification_hint(&err).is_none());
    }
}

#[test]
fn rejected_submission_does_not_request_verification_or_expire_the_session() {
    let error = records::check_response(&json!({"retcode":10306}))
        .unwrap_err()
        .into();
    assert!(verification_hint(&error).is_none());
    assert!(error.to_string().contains("10306"));
    assert!(!is_expired(&error));
}

#[test]
fn opening_records_dismisses_only_the_previous_verification_prompt() {
    let mut b = Battle::default();
    b.record_error(&records::Error::MissingDevice.into());
    b.dismiss_verification();
    assert!(b.error.is_none() && matches!(b.recovery, Recovery::None));
    assert!(!b.loading && b.cached().is_none());
    b.record_error(&records::Error::Network.into());
    b.dismiss_verification();
    assert!(b.error.is_some());
}

#[test]
fn official_window_survives_tab_changes_until_the_session_is_cancelled() {
    use std::sync::Arc;
    let mut b = Battle {
        loading: true,
        official: Some(Arc::default()),
        recovery: Recovery::Official,
        ..Default::default()
    };
    let original = Arc::downgrade(b.official.as_ref().unwrap());
    b.select_tab(Tab::Notes);
    assert!(original.upgrade().is_some() && matches!(b.recovery, Recovery::None));
    b.cancel_pending();
    assert!(original.upgrade().is_none() && !b.loading);
}

#[test]
fn offline_uses_per_game_per_role_cache_and_survives_empty_game() {
    let roles = read_roles(&json!([
        {"game_biz":"hk4e_cn","game_uid":"123","region":"cn_gf01","records":[{"api":"dailyNote","data":{"current_resin":123,"max_resin":200}}]},
        {"game_biz":"hk4e_cn","game_uid":"456","region":"cn_gf01","records":[{"api":"dailyNote","data":{"current_resin":33,"max_resin":200}}]},
        {"game_biz":"hkrpg_cn","game_uid":"123","region":"prod_gf_cn","records":[{"api":"note","data":{"current_stamina":11,"max_stamina":300}}]}
    ])).unwrap();
    let mut b = Battle {
        roles,
        ..Default::default()
    };
    b.enter_game(GameId::Genshin);
    assert_eq!(b.report().unwrap().metrics[0].value, "123 / 200");
    b.select_role(1);
    assert_eq!(b.report().unwrap().metrics[0].value, "33 / 200");
    b.enter_game(GameId::Zenless);
    assert!(b.role().is_none() && b.cached().is_none());
    b.enter_game(GameId::StarRail);
    assert_eq!(b.report().unwrap().metrics[0].value, "11 / 300");
    b.enter_game(GameId::Genshin);
    assert_eq!(b.report().unwrap().metrics[0].value, "123 / 200");
    assert!(b.session.is_none());
}

#[test]
fn home_note_tracks_game_and_role_independently_of_the_toolbox_tab() {
    let roles = read_roles(&json!([
        {"game_biz":"hk4e_cn","game_uid":"123","region":"cn_gf01","records":[
            {"api":"index","data":{"stats":{"active_day_number":99}}},
            {"api":"dailyNote","data":{"current_resin":0,"max_resin":200}}]},
        {"game_biz":"hk4e_cn","game_uid":"456","region":"cn_gf01","records":[
            {"api":"dailyNote","data":{"finished_task_num":3,"total_task_num":4}}]},
        {"game_biz":"hkrpg_cn","game_uid":"123","region":"prod_gf_cn","records":[
            {"api":"note","data":{"current_stamina":300,"max_stamina":300}}]},
        {"game_biz":"nap_cn","game_uid":"123","region":"prod_gf_cn","records":[
            {"api":"note","data":{"energy":{"progress":{"current":96,"max":240}}}}]}
    ]))
    .unwrap();
    let mut b = Battle {
        roles,
        ..Default::default()
    };
    let energy = |b: &Battle, game| b.daily_note(game)?.energy(game)?.progress;
    b.enter_game(GameId::Genshin);
    assert_eq!(b.query.tab, Tab::Overview);
    assert_eq!(energy(&b, GameId::Genshin), Some((0, 200)));
    assert_eq!(energy(&b, GameId::StarRail), None);
    b.select_role(1);
    assert_eq!(energy(&b, GameId::Genshin), None);
    b.enter_game(GameId::StarRail);
    assert_eq!(energy(&b, GameId::StarRail), Some((300, 300)));
    b.enter_game(GameId::Zenless);
    assert_eq!(energy(&b, GameId::Zenless), Some((96, 240)));
}
