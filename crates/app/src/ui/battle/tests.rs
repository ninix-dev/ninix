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
fn team_portraits_use_the_games_own_image_fields_and_ignore_url_secrets() {
    let raw = json!({"rounds_data":[{"avatars":[
        {"avatar_id":10000046,"name":"胡桃","level":90,"image":"https://act-webstatic.mihoyo.com/hu.png?token=test"},
        {"avatar_id":10000025,"name":"行秋","image":"https://invalid.example/other.png"},
        {"id":1001,"icon":"https://act-webstatic.mihoyo.com/march.webp"},
        {"id":1011,"role_square_url":"https://act-webstatic.mihoyo.com/anby.png"},
        {"avatar_id":5,"name":"乙","avatar_icon":"https://webstatic.mihoyo.com/page.html","image":"https://webstatic.mihoyo.com/valid.png"}
    ]}]});
    let icons = parse::battle_icons(GameId::Genshin, &raw, &HashMap::new());
    assert_eq!(
        icons.get("胡桃").map(String::as_str),
        Some("https://act-webstatic.mihoyo.com/hu.png")
    );
    assert!(!icons.contains_key("行秋"));
    assert_eq!(
        icons["#1001"],
        "https://act-webstatic.mihoyo.com/march.webp"
    );
    assert_eq!(icons["#1011"], "https://act-webstatic.mihoyo.com/anby.png");
    assert_eq!(icons["乙"], "https://webstatic.mihoyo.com/valid.png");
}

#[test]
fn theater_prefers_team_portraits_across_rounds_and_rankings() {
    let raw = json!({"data":[{"detail":{"rounds_data":[
        {"avatars":[
            {"avatar_id":10000046,"name":"胡桃","image":"https://act-webstatic.mihoyo.com/hu.PNG?size=100"},
            {"avatar_type":3,"name":"行秋","image":"https://act-webstatic.mihoyo.com/xingqiu.webp"}
        ]},
        {"avatars":[
            {"avatar_id":10000046,"avatar_side_icon":"https://webstatic.mihoyo.com/side.png"},
            {"avatar_id":10000025,"name":"行秋","image":"https://invalid.example/test.png"}
        ]}
    ]}}]});
    let names = HashMap::from([("10000046".to_owned(), "胡桃".to_owned())]);
    let icons = parse::battle_icons(GameId::Genshin, &raw, &names);
    assert_eq!(icons.len(), 2);
    assert_eq!(icons["胡桃"], "https://act-webstatic.mihoyo.com/hu.PNG");
    assert_eq!(
        icons["行秋"],
        "https://act-webstatic.mihoyo.com/xingqiu.webp"
    );
}

#[test]
fn challenge_icons_are_public_and_scoped_to_this_response() {
    let data = json!({"floors":[{"avatars":[
        {"id":1, "name":"甲", "icon":"https://webstatic.mihoyo.com/role.png?tmp=private#extra"},
        {"id":2, "name":"乙", "icon":"https://example.org/role.png"},
        {"avatar_id":3, "avatar_icon":"https://upload-bbs.mihoyo.com/avatar.webp"},
        {"avatar_id":4, "avatar_icon":"https://webstatic.mihoyo.com/page.html"}
    ]}]});
    let urls = parse::battle_icons(GameId::Genshin, &data, &HashMap::new());
    assert_eq!(urls.len(), 2);
    assert_eq!(urls["甲"], "https://webstatic.mihoyo.com/role.png");
    assert_eq!(urls["#3"], "https://upload-bbs.mihoyo.com/avatar.webp");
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
fn backup_keys_map_to_the_same_queries_as_live_requests() {
    for game in GameId::ALL {
        for &tab in Tab::for_game(game) {
            let mut key = Query::new(tab);
            if tab.monthly() {
                key.period = if tab == Tab::Diary { 9 } else { 202609 };
            }
            let api = key.request().api(hoyo::game(game)).unwrap();
            assert_eq!(
                import_query(game, &json!({"api":api,"month":key.period})).unwrap(),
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
fn recovery_time_uses_the_sample_time_and_local_calendar() {
    use chrono::{Local, TimeZone};
    let fetched = Local.with_ymd_and_hms(2026, 12, 31, 23, 45, 30).unwrap();
    let later = Local.with_ymd_and_hms(2027, 1, 1, 0, 5, 0).unwrap();
    for (game, data) in [
        (
            GameId::Genshin,
            json!({"current_resin":120, "max_resin":200, "resin_recovery_time":"3601"}),
        ),
        (
            GameId::StarRail,
            json!({"current_stamina":218, "max_stamina":300, "stamina_recover_time":3601}),
        ),
        (
            GameId::Zenless,
            json!({"energy":{"progress":{"current":0,"max":240}, "restore":3601}}),
        ),
    ] {
        let mut s = parse::snapshot(
            &Identity { game, ..genshin() },
            Query::new(Tab::Notes),
            &data,
            &HashMap::new(),
        )
        .unwrap();
        assert_eq!(s.energy_time(game, fetched).as_deref(), Some("还需 1 小时"));
        s.fetched = Some(fetched);
        assert_eq!(
            s.energy_time(game, fetched).as_deref(),
            Some("明天 00:45 回满")
        );
        assert_eq!(
            s.energy_time(game, later).as_deref(),
            Some("今天 00:45 回满")
        );
        assert_eq!(
            s.energy_time(game, later + chrono::TimeDelta::hours(1))
                .as_deref(),
            Some("预计已满")
        );
    }
}

#[test]
fn missing_or_full_energy_never_invents_a_clock_time() {
    let time = |data| sample(Tab::Notes, data).energy_time(GameId::Genshin, chrono::Local::now());
    assert_eq!(
        time(json!({"current_resin":200, "max_resin":200})).as_deref(),
        Some("已满")
    );
    assert_eq!(
        time(json!({"current_resin":200, "resin_recovery_time":"0"})).as_deref(),
        Some("已满")
    );
    assert_eq!(time(json!({"current_resin":15})), None);
    assert_eq!(
        time(json!({"finished_task_num":3, "resin_recovery_time":0})),
        None
    );
    assert_eq!(note_duration(59), "不足 1 分");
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
    assert_eq!(r.groups[0].rows[0].value, "1 小时");
    assert_eq!(r.groups[0].rows[2].value, "2.5");
    assert_eq!(r.groups[1].rows[0].value, "可领取");
    assert_eq!(r.groups[1].rows[1].value, "1 分");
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
fn abyss_resolves_rankings_and_both_teams_without_an_overview() {
    let raw = json!({
        "reveal_rank":[
            {"avatar_id":10000030,"value":10,"avatar_icon":"https://act-webstatic.mihoyo.com/30.png"},
            {"avatar_id":"10000127","value":10},
            {"avatar_id":10000035,"value":10},
            {"avatar_id":10000149,"value":10}
        ],
        "defeat_rank":[{"avatar_id":10000126,"value":24}],
        "damage_rank":[{"avatar_id":10000126,"value":582281}],
        "take_damage_rank":[{"avatar_id":10000058,"value":40927}],
        "normal_skill_rank":[{"avatar_id":10000058,"value":81}],
        "floors":[{"index":12,"levels":[{"index":3,"battles":[
            {"index":1,"avatars":[{"id":10000030,"level":90},{"id":"10000149","level":90}]},
            {"index":2,"avatars":[{"id":10000058,"level":90,"icon":"https://act-webstatic.mihoyo.com/UI_AvatarIcon_Yae.png"}]}
        ]}]}]
    });
    let data = sample(Tab::Abyss, raw.clone());
    let report = &data.reports[0];
    let ranks = &report.groups[0].rows;
    assert_eq!(
        ranks
            .iter()
            .map(|row| row.note.as_str())
            .collect::<Vec<_>>(),
        [
            "钟离",
            "叶洛亚",
            "七七",
            "安娜丝塔夏",
            "兹白",
            "兹白",
            "八重神子",
            "八重神子"
        ]
    );
    assert_eq!(ranks[5].value, "582281");
    assert_eq!(
        report.detail[0].rows[0].note,
        "钟离 Lv.90   ·   安娜丝塔夏 Lv.90"
    );
    assert_eq!(report.detail[0].rows[1].note, "八重神子 Lv.90");
    let icons = parse::battle_icons(GameId::Genshin, &raw, &HashMap::new());
    assert_eq!(icons["钟离"], "https://act-webstatic.mihoyo.com/30.png");
    assert!(icons["八重神子"].ends_with("/UI_AvatarIcon_Yae.png"));
    let other = parse::battle_icons(GameId::StarRail, &raw, &HashMap::new());
    assert_eq!(other["#10000030"], icons["钟离"]);
}

#[test]
fn abyss_prefers_supplied_names_and_preserves_unknown_ids() {
    let roles = read_roles(
        &json!([{"game_biz":"hk4e_cn","game_uid":"123","region":"cn_gf01","records":[
            {"api":"spiralAbyss","data":{"reveal_rank":[
                {"avatar_id":10000075,"value":5},
                {"avatar_id":10000005,"name":"玩家昵称","value":4},
                {"avatar_id":10009999,"value":3}
            ]}},
            {"api":"index","data":{"avatars":[{"id":10000075,"name":"角色自定义名"}]}}
        ]}]),
    )
    .unwrap();
    let rows = &roles[0].records[&roles[0].preferred(Tab::Abyss)].reports[0].groups[0].rows;
    assert_eq!(rows[0].note, "角色自定义名");
    assert_eq!(rows[1].note, "玩家昵称");
    assert_eq!(rows[2].note, "#10009999");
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

#[test]
fn trailblaze_calendar_keeps_years_and_sparse_pages_separate() {
    let entries = vec![
        json!({"uid":"123","time":"2026-01-03 10:00:00","action":"daily_reward","action_name":"每日实训","num":5});
        100
    ];
    let roles = read_roles(&json!([{
        "game_biz":"hkrpg_cn", "game_uid":123, "region":"prod_gf_cn", "records":[
            {"api":"month_info","data":{"uid":123,"region":"prod_gf_cn","data_month":"202601","optional_month":["202511","202512","202601"],
                "month_data":{"current_hcoin":1100,"last_hcoin":1000,"current_rails_pass":2,"last_rails_pass":0,
                    "group_by":[{"action_name":"活动奖励","num":550,"percent":50}]},
                "day_data":{"current_hcoin":65,"last_hcoin":60}}},
            {"api":"month_detail","type":1,"data":{"data_month":"202601","current_page":1,"total":400,"list":entries}},
            {"api":"month_detail","type":1,"month":202601,"page":4,"data":{"total":400,"list":entries}},
            {"api":"month_detail","type":2,"month":202601,"page":2,"data":{"list":[]}},
            {"api":"month_detail","type":1,"month":202501,"page":3,"data":{"list":[]}}
        ]
    }])).unwrap();
    let role = &roles[0];
    assert_eq!(role.months(), [202601, 202501]);
    let key = role.preferred(Tab::Calendar);
    assert_eq!(key.request(), records::Query::Calendar { month: 202601 });
    let summary = &role.records[&key];
    assert_eq!(summary.months, [202601, 202512, 202511]);
    let report = &summary.reports[0];
    assert_eq!(report.metrics[0].value, "1100");
    assert_eq!(report.metrics[3].value, "0");
    assert_eq!(report.groups[0].rows[0].percent, Some(50));
    assert_eq!(report.groups[1].rows[0].note, "昨日 60");
    let first = Query { currency: 1, ..key };
    let last = Query { page: 4, ..first };
    assert_eq!(role.adjacent_pages(first), (None, Some(4)));
    assert_eq!(role.adjacent_pages(last), (Some(1), None));
    assert!(role.records[&first].more && !role.records[&last].more);
    let groups = &role.records[&first].reports[0].groups;
    assert_eq!(groups[0].rows[0].label, "每日实训");
    assert_eq!(groups[1].rows[0].value, "500");
    let mut offline = Battle {
        roles,
        selected: Some(0),
        query: key,
        ..Default::default()
    };
    offline.switch_ledger(202601, 2);
    assert_eq!(offline.query.page, 2);
    offline.switch_ledger(202501, 1);
    assert_eq!(offline.query.page, 3);
    offline.switch_ledger(202601, 1);
    assert_eq!(offline.query.page, 1);
}

#[test]
fn inter_knot_report_maps_named_currencies_and_converts_seconds_to_china_time() {
    let roles = read_roles(&json!([{
        "game_biz":"nap_cn","game_uid":123,"region":"prod_gf_cn","records":[
            {"api":"month_info","data":{"data_month":"202401","month_data":{
                "list":[{"data_type":"BooponsData","count":1},{"data_type":"PolychromesData","count":640},{"data_type":"MatserTapeData","count":8}],
                "income_components":[{"action":"shiyu_rewards","num":640,"percent":100}]
            }}},
            {"api":"month_detail","data":{"data_month":"202401","current_page":2,"data_type":"BooponsData","list":[{"time":"1704038400","action":"event_rewards","num":1}]}}
        ]
    }])).unwrap();
    let role = &roles[0];
    let key = role.preferred(Tab::Monthly);
    let report = &role.records[&key].reports[0];
    assert_eq!(report.metrics[0].label, "菲林");
    assert_eq!(report.metrics[1].value, "8");
    assert_eq!(report.groups[0].rows[0].label, "式舆防卫战奖励");
    let detail = Query {
        currency: 3,
        page: 2,
        ..key
    };
    assert_eq!(
        detail.request(),
        records::Query::MonthlyDetail {
            month: 202401,
            currency: 3,
            page: 2
        }
    );
    let group = &role.records[&detail].reports[0].groups[0];
    assert_eq!(group.title, "邦布券收入明细");
    assert_eq!(group.rows[0].note, "2024-01-01 00:00:00");
}

#[test]
fn new_backup_keys_and_returned_identity_must_agree() {
    for invalid in [
        json!({"api":"month_info","month":202600,"data":{}}),
        json!({"api":"month_info","month":202602,"data":{"data_month":"202603"}}),
        json!({"api":"month_detail","month":202602,"type":2,"data":{"data_type":"BooponsData"}}),
        json!({"api":"month_detail","month":202602,"type":1,"page":2,"data":{"current_page":3}}),
        json!({"api":"month_detail","month":202602,"type":"unknown","data":{}}),
        json!({"api":"month_detail","month":202602,"type":1,"data":{"list":[{"uid":"456"}]}}),
        json!({"api":"hadal_mem_detail_v2","schedule":0,"data":{}}),
        json!({"api":"challenge_peak","data":{}}),
    ] {
        assert!(
            read_roles(
                &json!([{"game_biz":"nap_cn","game_uid":"123","region":"cn","records":[invalid]}])
            )
            .is_err()
        );
    }
    for invalid in [
        json!({"api":"month_detail","month":202602,"type":3,"data":{}}),
        json!({"api":"month_info","month":202602,"data":{"region":"other"}}),
        json!({"api":"challenge_peak","data":{"role":{"role_id":456}}}),
        json!({"api":"rogue","data":{"role":{"server":"other"}}}),
    ] {
        assert!(
            read_roles(
                &json!([{"game_biz":"hkrpg_cn","game_uid":"123","region":"cn","records":[invalid]}])
            )
            .is_err()
        );
    }
}

#[test]
fn universe_and_peak_preserve_periods_teams_blessings_and_stage_identity() {
    let roles = read_roles(&json!([{
        "game_biz":"hkrpg_cn","game_uid":123,"region":"prod_gf_cn","records":[
            {"api":"rogue","data":{
                "basic_info":{"unlocked_buff_num":50,"unlocked_miracle_num":32,"unlocked_skill_points":10},
                "current_record":{"basic":{"finish_cnt":2,"schedule_begin":{"year":2026,"month":1,"day":2},"schedule_end":{"year":2026,"month":1,"day":9}},
                    "records":[{"name":"第三世界","difficulty":2,"score":5000,"final_lineup":[{"id":7,"level":80}],"cached_avatars":[{"id":8}],
                        "buffs":[{"base_type":{"name":"存护"},"items":[{"name":"祝福甲","is_evoluted":true}]}],"miracles":[{"name":"奇物甲"}]}]},
                "last_record":{"has_data":false}
            }},
            {"api":"challenge_peak","data":{"challenge_peak_records":[
                {"group":{"group_id":9},"has_challenge_record":false},
                {"group":{"group_id":11,"game_version":"4.0"},"boss_stars":3,"mob_stars":6,"battle_num":4,
                    "boss_info":{"name_mi18n":"首领甲"},"boss_record":{"avatars":[{"id":7}],"round_num":3,"star_num":3,"buff":{"name_mi18n":"增益甲"}},
                    "mob_infos":[{"maze_id":22,"name":"骑士二"},{"maze_id":21,"name":"骑士一"}],
                    "mob_records":[{"maze_id":21,"is_fast":true,"star_num":3},{"maze_id":22,"avatars":[{"id":8}]}]},
                {"group":{"group_id":10},"has_challenge_record":false}
            ]}},
            {"api":"index","data":{"avatar_list":[{"id":7,"name":"甲"},{"id":8,"name":"乙"}]}}
        ]
    }])).unwrap();
    let records = &roles[0].records;
    let universe = &records[&Query::new(Tab::Universe)].reports;
    assert_eq!(universe.len(), 2);
    assert!(universe[0].caption.contains("2026.01.02"));
    assert_eq!(universe[0].groups[0].rows[0].note, "甲 Lv.80");
    assert_eq!(universe[0].groups[0].rows[1].note, "乙");
    assert_eq!(universe[0].detail[0].rows[0].value, "已强化");
    assert_eq!(universe[0].detail[0].rows[1].note, "奇物甲");
    assert!(universe[1].empty.is_some());
    let peak = &records[&Query::new(Tab::Peak)].reports;
    assert_eq!(peak.len(), 3);
    assert_eq!(peak[0].caption, "4.0");
    assert_eq!(peak[0].groups[0].rows[1].note, "增益甲");
    assert_eq!(peak[0].groups[1].rows[0].note, "乙");
    assert_eq!(peak[0].groups[2].rows[0].label, "快速通关");
    assert!(peak[1].empty.is_some());
    let single = parse::snapshot(
        &roles[0].id,
        Query::new(Tab::Peak),
        &json!({"challenge_peak_records":[{"mob_stars":0}], "challenge_peak_best_record_brief":{"total_battle_num":7,"mob_stars":9}}),
        &roles[0].names,
    ).unwrap();
    assert_eq!(single.reports[0].metrics[0].value, "0");
    assert_eq!(single.reports[0].metrics[1].value, "7");
}

#[test]
fn assault_keeps_trial_and_adversity_scores_and_ranks_distinct() {
    let roles = read_roles(&json!([{
        "game_biz":"nap_cn","game_uid":123,"region":"prod_gf_cn","records":[
            {"api":"hadal_mem_detail_v2","schedule":2,"data":{
                "has_data":true,"total_score":20000,"total_star":3,"rank_percent":105,
                "list":[{"score":20000,"star":3,"total_star":3,"boss":[{"name":"首领甲"}],"avatar_list":[{"id":7,"level":60}],"buddy":{"id":42,"level":50},"buffer":[{"name":"增益甲"}]}],
                "has_hard":true,"hard_rank_percent":8,"hard_list":[{"score":1234,"star":2},{"score":2000,"star":1}]
            }}
        ]
    }])).unwrap();
    let role = &roles[0];
    let key = role.preferred(Tab::Assault);
    assert_eq!(key.request(), records::Query::Assault { schedule: 2 });
    let report = &role.records[&key].reports[0];
    assert_eq!(report.metrics[2].value, "前 1.05%");
    assert_eq!(report.metrics[3].value, "3234");
    assert_eq!(report.metrics[4].value, "3");
    assert_eq!(report.metrics[5].value, "前 0.08%");
    assert_eq!(report.groups.len(), 3);
    assert!(report.groups[0].title.contains("首领甲"));
    assert_eq!(report.groups[0].rows[0].note, "#7 Lv.60");
    assert_eq!(report.groups[0].rows[1].note, "#42");
    assert_eq!(report.groups[0].rows[2].note, "增益甲");
}
