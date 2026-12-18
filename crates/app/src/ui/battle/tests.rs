use super::super::Battle;
use super::*;
use serde_json::json;

fn genshin() -> Identity {
    Identity {
        game: GameId::Genshin,
        uid: "123".into(),
        region: "cn_gf01".into(),
    }
}

fn sample(tab: Tab, data: Value) -> Snapshot {
    parse::snapshot(&genshin(), Query::new(tab), &data, &HashMap::new()).unwrap()
}

#[test]
fn avatar_download_requires_a_trusted_host_and_strips_private_parameters() {
    assert!(avatar_url("http://webstatic.mihoyo.com/icon.png").is_none());
    assert!(avatar_url("https://webstatic.mihoyo.com.invalid/icon.png").is_none());
    assert!(avatar_url("https://user@webstatic.mihoyo.com/icon.png").is_none());
    assert_eq!(
        avatar_url("https://webstatic.mihoyo.com/a.png?private=1#fragment").as_deref(),
        Some("https://webstatic.mihoyo.com/a.png")
    );
}

#[test]
fn login_only_expires_for_typed_sdk_session_errors() {
    for code in [
        -100, -101, 10001, 10002, -110, 10101, 10102, 1034, 10035, 10041, 503,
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
fn backup_keys_map_to_the_same_queries_as_live_requests() {
    for game in GameId::ALL {
        for &tab in Tab::for_game(game) {
            let mut key = Query::new(tab);
            if tab == Tab::Diary {
                key.period = 9;
            }
            let api = key.request().api(hoyo::game(game)).unwrap();
            assert_eq!(
                import_query(game, &json!({"api":api,"month":9})).unwrap(),
                key
            );
        }
    }
    let item = json!({"api":"monthDetail","month":9,"type":2,"page":3});
    let key = import_query(GameId::Genshin, &item).unwrap();
    assert_eq!(
        key.request(),
        records::Query::MonthDetail {
            month: 9,
            currency: 2,
            page: 3
        }
    );
    assert!(import_query(GameId::StarRail, &item).is_err());
}

#[test]
fn online_role_list_cannot_inject_queries_or_supply_fake_records() {
    let mut list = [
        json!({"game_biz":"hk4e_cn","game_uid":123,"region":"cn_gf01","nickname":"甲","level":55,"records":[{"api":"index","data":{}}]}),
    ];
    let selected = Some(hoyo::game(GameId::Genshin));
    let role = Role::from(records::parse_roles(&list, selected).unwrap().remove(0));
    assert!(role.id == genshin());
    assert!(role.records.is_empty());
    assert!(records::parse_roles(&list, Some(hoyo::game(GameId::Zenless))).is_err());
    list[0]["region"] = json!("cn_gf01&role_id=456");
    assert!(records::parse_roles(&list, selected).is_err());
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
fn backup_rejects_duplicate_mismatched_or_invalid_keys() {
    let mut records =
        json!([{"game_biz":"hk4e_cn","game_uid":"123","region":"cn_gf01","records":[]}]);
    for invalid in [
        json!([{"api":"spiralAbyss","schedule":3,"data":{}}]),
        json!([{"api":"monthInfo","month":13,"data":{}}]),
        json!([{"api":"monthDetail","month":1,"type":2,"page":0,"data":{}}]),
        json!([{"api":"index","data":{"uid":456}}]),
        json!([{"api":"index","data":{}},{"api":"index","data":{}}]),
        json!([{"api":"dailyNote","retcode":1034,"data":{}}]),
        json!([{"api":"note","data":{}}]),
        json!([{"api":"monthInfo","month":3,"data":{"data_month":4}}]),
    ] {
        records[0]["records"] = invalid;
        assert!(read_roles(&records).is_err());
    }
}

#[test]
fn notes_preserve_zero_values_new_task_shape_and_expeditions() {
    let notes = sample(
        Tab::Notes,
        json!({
            "current_resin":0,"max_resin":200,"resin_recovery_time":"3601",
            "finished_task_num":1,"daily_task":{"finished_num":3,"total_num":4,"stored_attendance":"2.5","is_extra_task_reward_received":false},
            "expeditions":[{"status":"Finished","remained_time":"0"},{"status":"Ongoing","remained_time":"60"}]
        }),
    );
    let r = &notes.reports[0];
    assert_eq!(r.metrics[0].progress, Some((0, 200)));
    assert_eq!(r.metrics[1].value, "3 / 4");
    assert_eq!(r.metrics.len(), 2);
    assert_eq!(r.groups[0].rows[0].value, "1 小时 0 分");
    assert_eq!(r.groups[0].rows[2].value, "2.5");
    assert_eq!(r.groups[1].rows[0].value, "可领取");
    assert_eq!(r.groups[1].rows[1].value, "1 分 0 秒");
}

#[test]
fn ledger_uses_server_months_currency_and_page_boundaries() {
    let summary = sample(
        Tab::Diary,
        json!({"data_month":1,"month":1,"optional_month":[11,12,1],"month_data":{"current_primogems":2080,"group_by":[{"action":"活动","percent":50,"num":1040}]}}),
    );
    assert_eq!(summary.months, vec![1, 12, 11]);
    assert_eq!(summary.reports[0].groups[0].rows[0].percent, Some(50));
    let key = Query {
        tab: Tab::Diary,
        period: 12,
        currency: 1,
        page: 2,
    };
    let entries = vec![json!({"time":"12-02","action":"委托","num":10}); 100];
    let page = parse::snapshot(
        &genshin(),
        key,
        &json!({"data_month":12,"list":entries}),
        &Default::default(),
    )
    .unwrap();
    assert!(page.more);
    assert_eq!(page.reports[0].groups[0].rows.len(), 100);
    let last = parse::snapshot(&genshin(), key, &json!({"list":[]}), &Default::default()).unwrap();
    assert!(!last.more && last.reports[0].empty.is_some());
}

#[test]
fn backup_resolves_abyss_characters_even_when_overview_comes_last() {
    let roles = read_roles(&json!([{"game_biz":"hk4e_cn","game_uid":"123","region":"cn_gf01","records":[
        {"api":"spiralAbyss","schedule":2,"data":{"total_star":33,"damage_rank":[{"avatar_id":7,"value":51880}],"floors":[{"index":12,"star":6,"max_star":9,"levels":[{"index":1,"star":2,"max_star":3,"battles":[{"index":1,"avatars":[{"id":7,"level":90}]}]}]}]}},
        {"api":"index","data":{"avatars":[{"id":7,"name":"测试角色"}],"world_explorations":[{"name":"测试区域","exploration_percentage":535}]}}
    ]}])).unwrap();
    let key = roles[0].preferred(Tab::Abyss);
    assert_eq!(key.period, 2);
    let r = &roles[0].records[&key].reports[0];
    assert_eq!(r.groups[0].rows[0].note, "测试角色");
    assert_eq!(r.detail[0].rows[0].note, "测试角色 Lv.90");
    assert_eq!(
        roles[0].records[&Query::default()].reports[0].groups[0].rows[0].value,
        "53.5%"
    );
}

#[test]
fn theater_orders_schedules_and_includes_tarot_and_medals() {
    let data = sample(
        Tab::Theater,
        json!({"data":[
            {"schedule":{"schedule_id":"9"},"has_data":false},
            {"schedule":{"schedule_id":"10"},"stat":{"difficulty_id":5,"max_round_id":10,"tarot_finished_cnt":2,"get_medal_round_list":[1,1,0]},
             "detail":{"rounds_data":[{"round_id":1,"avatars":[{"name":"甲"}],"is_get_medal":true}]}}
        ]}),
    );
    assert_eq!(data.reports[0].metrics[1].progress, Some((12, 12)));
    assert_eq!(data.reports[0].metrics[2].value, "2 / 12");
    assert_eq!(data.reports[0].detail[0].rows[0].note, "甲");
    assert!(data.reports[1].empty.is_some());
}

#[test]
fn onslaught_keeps_multiplayer_without_a_best_and_distinguishes_no_runs() {
    let data = sample(
        Tab::Onslaught,
        json!({"data":[{
            "single":{"best":{"difficulty":5,"second":188},"has_data":true},
            "mp":{"has_data":true,"best":null,"challenge":[{"name":"目标","second":79,"teams":[{"avatar_id":4,"name":"乙"}],"best_avatar":[{"avatar_id":4,"type":2,"dps":"60000"}]}]}
        }]}),
    );
    assert_eq!(data.reports[0].metrics[1].value, "188 秒");
    let multi = data.reports[0].multiplayer.as_ref().unwrap();
    assert_eq!(multi.detail[0].rows[1].note, "乙");
    assert_eq!(multi.detail[0].rows[1].value, "60000");
    assert!(
        sample(Tab::Onslaught, json!({"is_unlock":false,"data":[]})).reports[0]
            .empty
            .is_some()
    );
}

#[test]
fn star_rail_and_zenless_read_different_official_shapes() {
    let mut id = genshin();
    id.game = GameId::StarRail;
    let raw = json!({"star_num":11,"all_floor_detail":[{"name":"关卡","node_1":{"score":3000,"avatars":[{"id":9,"level":80}]}}]});
    let report = parse::snapshot(&id, Query::new(Tab::Fiction), &raw, &Default::default()).unwrap();
    assert_eq!(report.reports[0].groups[0].rows[0].value, "3000 分");
    id.game = GameId::Zenless;
    let raw = json!({"energy":{"progress":{"current":70,"max":240}},"card_sign":"CardSignDone"});
    let report = parse::snapshot(&id, Query::new(Tab::Notes), &raw, &Default::default()).unwrap();
    assert_eq!(report.reports[0].metrics[0].value, "70 / 240");
    assert_eq!(report.reports[0].groups[0].rows[0].value, "已领取");
    let raw = json!({"hadal_info_v2":{"brief":{"score":61000},"fitfh_layer_detail":{"layer_challenge_info_list":[{"rating":"S","battle_time":88}]}}});
    let report = parse::snapshot(&id, Query::new(Tab::Shiyu), &raw, &Default::default()).unwrap();
    assert_eq!(report.reports[0].groups[0].rows[0].label, "S");
}
