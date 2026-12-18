use crate::analysis::analyze_account;
use crate::rules::{GameId, featured_rule_label, hard_pity};
use crate::toolbox::{PityInput, plan};
use crate::uigf::{GachaAccount, export_v4, merge_accounts, parse_str};
use serde_json::{Value, json};

fn account(key: &str, list: Value) -> GachaAccount {
    let document = json!({(key): [{"uid": "demo", "timezone": 8, "list": list}]});
    parse_str(&document.to_string()).unwrap().remove(0)
}

fn pull(id: &str, pool: &str, rank: &str) -> Value {
    json!({"id": id, "time": "2024-02-29 21:10:03", "gacha_type": pool,
        "rank_type": rank, "item_id": "0101"})
}

#[test]
fn zenless_uses_native_s_a_b_ranks_and_numeric_id_order() {
    let account = account(
        "nap",
        json!([
            pull("11", "2", "2"),
            pull("10", "2", "4"),
            pull("9", "2", "3")
        ]),
    );
    let analysis = analyze_account(&account);
    assert_eq!((analysis.five_stars, analysis.four_stars), (1, 1));
    assert_eq!(analysis.pools[0].current_pity, 1);
    assert_eq!(analysis.pools[0].five_history[0].pity_used, 2);
    assert_eq!(account.records[2].rank, 3);
}

#[test]
fn genshin_character_wishes_share_a_counter_and_one_planner_rule() {
    let mut data = account(
        "hk4e",
        json!([
            pull("13", "400", "5"),
            pull("11", "301", "4"),
            pull("12", "302", "4"),
            pull("14", "301", "3"),
            pull("15", "301", "5"),
            pull("16", "400", "3")
        ]),
    );
    // 模拟保存时尚未统一卡池编号的旧记录。
    data.records.last_mut().unwrap().pool = "400".into();
    let analysis = analyze_account(&data);
    assert_eq!(analysis.pools.len(), 2);
    assert_eq!(analysis.pools[0].pool, "301");
    assert_eq!(analysis.pools[0].current_pity, 1);
    assert_eq!(analysis.pools[0].five_history[0].pull_number, 4);
    assert_eq!(analysis.average_five, Some(2.0));
    assert_eq!(analysis.pools[1].average_five, None);
    assert_eq!(analysis.pools[1].current_pity, 1);
    assert_eq!(
        plan(&PityInput {
            game: GameId::Genshin,
            pool_code: "400".into(),
            current_pity: 7,
            pulls_available: 0,
            guaranteed: false,
            target_copies: 1,
        })
        .unwrap()
        .first_copy_cost,
        173
    );
}

#[test]
fn merging_counts_duplicates_inside_a_batch_and_between_imports() {
    let row = pull("1", "301", "5");
    let text = json!({"hk4e":[{"uid":"demo","timezone":8,"list":[row, row]}]}).to_string();
    assert_eq!(parse_str(&text).unwrap()[0].records.len(), 1);
    let imported = crate::uigf::parse_batch(&text).unwrap();
    let mut accounts = Vec::new();
    let first = merge_accounts(&mut accounts, imported.clone());
    assert_eq!((first.new_records, first.duplicate_records), (1, 1));
    let next = merge_accounts(&mut accounts, imported);
    assert_eq!((next.new_records, next.duplicate_records), (0, 2));
    assert_eq!(next.updated_accounts, 0);
    assert_eq!(accounts[0].records.len(), 1);
}

#[test]
fn incomplete_data_does_not_inflate_the_last_normal_bucket() {
    let mut rows = (1..=125)
        .map(|n| pull(&n.to_string(), "302", "3"))
        .collect::<Vec<_>>();
    rows.push(pull("126", "302", "5"));
    let summary = analyze_account(&account("hk4e", Value::Array(rows)));
    let buckets = &summary.pools[0].buckets;
    assert_eq!(buckets.len(), 9);
    assert_eq!(buckets[7].count, 0);
    assert_eq!(buckets[8].label, "81+");
    assert_eq!(buckets[8].count, 1);
}

#[test]
fn file_import_merges_all_demo_accounts_once() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/demo.json");
    let mut accounts = Vec::new();
    let imported = crate::uigf::parse_file_for_merge(&path).unwrap();
    let stats = merge_accounts(&mut accounts, imported);
    assert_eq!(
        (
            stats.new_accounts,
            stats.new_records,
            stats.duplicate_records
        ),
        (3, 882, 0)
    );
    let reimport = crate::uigf::parse_file_for_merge(&path).unwrap();
    let stats = merge_accounts(&mut accounts, reimport);
    assert_eq!(
        (
            stats.updated_accounts,
            stats.new_records,
            stats.duplicate_records
        ),
        (0, 0, 882)
    );
}

#[test]
fn novice_wish_has_a_pull_limit_but_no_five_star_guarantee() {
    assert_eq!(hard_pity(GameId::Genshin, "100"), 0);
    let data = account("hk4e", json!([pull("1", "100", "5")]));
    assert_eq!(analyze_account(&data).pools[0].buckets[0].label, "1-10");
}

#[test]
fn planner_rejects_cost_overflow() {
    assert!(
        plan(&PityInput {
            game: GameId::StarRail,
            pool_code: "11".into(),
            current_pity: 0,
            pulls_available: u32::MAX,
            guaranteed: true,
            target_copies: u32::MAX,
        })
        .is_err()
    );
}

#[test]
fn demo_round_trips_each_account_including_all_standard_fields() {
    let text = include_str!("../../../samples/demo.json");
    let expected: Value = serde_json::from_str(text).unwrap();
    let accounts = parse_str(text).unwrap();
    assert_eq!(accounts.len(), 3);
    for (account, (key, count, highest)) in
        accounts
            .iter()
            .zip([("hk4e", 471, 8), ("hkrpg", 166, 3), ("nap", 245, 4)])
    {
        let analysis = analyze_account(account);
        assert_eq!(analysis.total_pulls, count);
        assert_eq!(analysis.five_stars, highest);
        assert_eq!(analysis.unknown_ranks, 0);
        assert!(analysis.pools.len() >= 2);
        let json = export_v4(account).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 2);
        assert_eq!(json["info"]["version"], "v4.2");
        assert_eq!(json["info"]["export_app"], "Ninix");
        assert_eq!(
            json["info"]["export_app_version"],
            env!("CARGO_PKG_VERSION")
        );
        assert!(json["info"]["export_timestamp"].is_u64());
        assert_eq!(json[key], expected[key]);
        let restored = parse_str(&json.to_string()).unwrap();
        assert_eq!(restored[0].records, account.records);
        assert_eq!(restored[0].id, account.id);
    }
    let summary = analyze_account(&accounts[0]);
    let pool = &summary.pools[0];
    assert_eq!(pool.current_pity, 33);
    assert_eq!(
        pool.five_history
            .iter()
            .map(|row| row.pity_used)
            .collect::<Vec<_>>(),
        [31, 79, 62, 14, 75, 40]
    );
    assert_eq!(pool.buckets[7].count, 2);
    assert_eq!(summary.average_five, Some((301.0 + 52.0 + 70.0) / 8.0));
}

#[test]
fn identifiers_are_lossless_and_optional_display_fallbacks_do_not_leak() {
    let doc = json!({"hk4e":[{"uid":"000042","timezone":0,"list":[{
        "id":9999999999999999999_u64,"time":"2025-12-31 23:59:59","item_id":"0007",
        "gacha_type":400,"uigf_gacha_type":301
    }]}]});
    let rows = parse_str(&format!("\u{feff}{doc}")).unwrap();
    let data = &rows[0];
    assert_eq!(data.records[0].name, "0007");
    assert_eq!(analyze_account(data).unknown_ranks, 1);
    let saved = serde_json::to_string(data).unwrap();
    let document = export_v4(&serde_json::from_str(&saved).unwrap()).unwrap();
    let entry = &document["hk4e"][0];
    assert_eq!(entry["uid"], "000042");
    assert_eq!(entry["timezone"], 0);
    assert!(entry.get("lang").is_none());
    assert_eq!(
        entry["list"][0],
        json!({
            "id":"9999999999999999999", "time":"2025-12-31 23:59:59", "item_id":"0007",
            "gacha_type":"400", "uigf_gacha_type":"301"
        })
    );
}

#[test]
fn legacy_srgf_needs_a_real_banner_id_and_normalizes_wire_types() {
    let mut source = json!({
        "info":{"srgf_version":"v1.0","uid":42,"region_time_zone":"-5","lang":"en-us"},
        "list":[pull("123", "21", "5")]
    });
    let first = parse_str(&source.to_string()).unwrap();
    assert!(
        export_v4(&first[0])
            .unwrap_err()
            .to_string()
            .contains("gacha_id")
    );
    source["list"][0]["gacha_id"] = json!(710);
    source["list"][0]["count"] = json!(1);
    let valid = parse_str(&source.to_string()).unwrap();
    let json = export_v4(&valid[0]).unwrap();
    let entry = &json["hkrpg"][0];
    assert_eq!(entry["uid"], 42);
    assert_eq!(entry["timezone"], -5);
    assert_eq!(entry["list"][0]["gacha_id"], "710");
    assert_eq!(entry["list"][0]["count"], "1");
    assert!(entry["list"][0].get("uigf_gacha_type").is_none());
}

#[test]
fn reimport_repairs_an_incomplete_legacy_record_without_a_new_pull() {
    let source = json!({"info":{"uigf_version":"v3.0","uid":"demo"},
        "list":[{"id":"1","uigf_gacha_type":"301","time":"2024-02-29 21:10:03"}]
    });
    let mut data = parse_str(&source.to_string()).unwrap();
    assert!(
        export_v4(&data[0])
            .unwrap_err()
            .to_string()
            .contains("timezone")
    );
    let mut row = pull("1", "400", "5");
    row["name"] = json!("星桥信使");
    let complete = account("hk4e", json!([row]));
    let stats = merge_accounts(&mut data, vec![complete]);
    assert_eq!(
        (
            stats.new_records,
            stats.duplicate_records,
            stats.updated_accounts
        ),
        (0, 1, 1)
    );
    assert_eq!(data[0].records[0].rank, 5);
    let exported = export_v4(&data[0]).unwrap();
    assert_eq!(exported["hk4e"][0]["list"][0], {
        row["uigf_gacha_type"] = json!("301");
        row
    });
}

#[test]
fn old_local_snapshots_can_be_analyzed_but_do_not_invent_export_fields() {
    let snapshot = json!({"id":"zenless:demo", "game":"zenless", "uid":"demo", "timezone":8,
        "records":[{"id":"1","name":"深蓝电台","pool":"2","rank":4,"time":"2025-05-01 00:00:00"}]
    });
    let data: GachaAccount = serde_json::from_value(snapshot).unwrap();
    assert_eq!(analyze_account(&data).five_stars, 1);
    assert!(
        export_v4(&data)
            .unwrap_err()
            .to_string()
            .contains("gacha_type")
    );
}

#[test]
fn exporter_rejects_invalid_or_unsupported_rows_without_partial_output() {
    for (field, value) in [
        ("time", "2025-02-29 10:00:00"),
        ("time", "2024-02-29T10:00:00"),
        ("time", "2024-02-29 24:00:00"),
        ("id", "00000000000000000001"),
        ("id", "-42"),
        ("item_id", ""),
        ("gacha_type", "102"),
    ] {
        let mut row = pull("2", "2", "3");
        row[field] = json!(value);
        let data = account("nap", json!([pull("1", "2", "4"), row]));
        let error = export_v4(&data).unwrap_err().to_string();
        assert!(error.contains(field), "{error}");
    }
}

#[test]
fn conflicting_row_uid_is_rejected_in_standard_and_legacy_imports() {
    let mut row = pull("1", "301", "5");
    row["uid"] = json!(202);
    for source in [
        json!({"hk4e":[{"uid":"101","list":[row]}]}),
        json!({"info":{"uid":"101","uigf_version":"v3.0"},"list":[row]}),
    ] {
        assert!(parse_str(&source.to_string()).is_err());
    }
    row["uid"] = json!(101);
    assert!(parse_str(&json!({"hk4e":[{"uid":"101","list":[row]}]}).to_string()).is_ok());
}

#[test]
fn stale_local_id_cannot_merge_another_game_or_uid() {
    let mut existing = vec![account("nap", json!([pull("1", "2", "4")]))];
    let incoming = account("hk4e", json!([pull("2", "301", "5")]));
    existing[0].id.clone_from(&incoming.id);
    let result = merge_accounts(&mut existing, vec![incoming]);
    assert_eq!(result.new_accounts, 1);
    assert!(existing.iter().all(|a| a.records.len() == 1));
}

#[test]
fn merge_uses_game_and_uid_for_identity_and_rebases_with_the_calendar() {
    let source = json!({
        "nap":[{"uid":"demo","timezone":8,"list":[pull("1","2","3")]}],
        "hk4e":[
            {"uid":"demo","timezone":8,"list":[pull("1","301","5")]},
            {"uid":"demo","timezone":0,"list":[pull("2","400","3")]},
            {"uid":"other","timezone":8,"list":[pull("1","301","5")]}
        ]
    });
    let accounts = parse_str(&source.to_string()).unwrap();
    assert_eq!(accounts.len(), 3);
    assert_eq!(accounts[0].records.len(), 2);
    assert_eq!(accounts[0].records[1].time, "2024-03-01 05:10:03");
    assert_eq!(accounts[0].timezone, Some(8));
    assert_eq!(accounts[1].uid, "other");
    assert_eq!(accounts[2].game, GameId::Zenless);
}

#[test]
fn weapon_planning_targets_one_selected_item_for_the_whole_banner() {
    let mut input = PityInput {
        game: GameId::Genshin,
        pool_code: "302".into(),
        current_pity: 79,
        pulls_available: 160,
        guaranteed: true,
        target_copies: 2,
    };
    let result = plan(&input).unwrap();
    assert_eq!(
        featured_rule_label(result.featured_chance.unwrap()),
        "37.5%"
    );
    assert_eq!(
        (
            result.target_cost,
            result.guaranteed_copies,
            result.shortfall
        ),
        (161, 1, 1)
    );
    input.guaranteed = false;
    assert_eq!(plan(&input).unwrap().first_copy_cost, 81);
    input.current_pity = 80;
    assert!(plan(&input).is_err());
    input.current_pity = 0;
    input.target_copies = 0;
    assert!(plan(&input).is_err());
}
