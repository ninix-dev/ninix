use super::{
    api::{self, Batch},
    archive::{self, Store},
};
use anyhow::Result;
use ninix_core::GameId;
use ninix_hoyo_sdk::gacha::{Error, Grant, History, Pager};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use url::Url;

const KEY: &str = "hk4e\u{5f}ugc";
const GENSHIN: &str = "https://webstatic.mihoyo.com/hk4e/event/e20190909gacha/index.html";
const BEYOND: &str = "https://gs.hoyoverse.com/genshin/event/e20250716gacha/index.html";

fn parsed(input: &str, beyond: bool) -> Result<Pager> {
    let grant = Grant::parse(input)?;
    let kind = if beyond {
        History::Beyond
    } else {
        History::regular(grant.history().game())
    };
    api::prepare(grant, kind, None, &[])
}

fn regular(
    input: &str,
    game: GameId,
    uid: Option<&str>,
    accounts: &[ninix_core::GachaAccount],
) -> Result<Pager> {
    api::prepare(
        Grant::parse(input)?,
        crate::hoyo::draws(game),
        uid,
        accounts,
    )
}

fn request(pager: &Pager) -> String {
    pager
        .request()
        .expect("pending page")
        .expose_url()
        .to_owned()
}

fn start(page: &str, beyond: bool) -> Result<Pager> {
    parsed(
        &format!(
            "{page}?authkey=fixture%2B%2F%3D&page=12&size=10&end_id=99&gacha_type=400&real_gacha_type=21&redirect=unexpected#/log"
        ),
        beyond,
    )
}

fn response(rows: Vec<Value>) -> Result<Vec<u8>, Error> {
    Ok(serde_json::to_vec(&json!({"retcode":0,"data":{"list":rows}})).unwrap())
}

fn ode(id: u64, pool: u32, rank: u8) -> Value {
    json!({"id":id,"schedule_id":42,"item_id":"50001","item_name":"星光","item_type":"套装",
        "time":"2026-02-01 12:00:00","rank_type":rank,"op_gacha_type":pool})
}

#[test]
fn accepts_only_official_history_routes_and_rebuilds_query() -> Result<()> {
    for page in [
        GENSHIN.replace("https://", "http://"),
        GENSHIN.replace("mihoyo.com", "mihoyo.com.invalid"),
        GENSHIN.replace("mihoyo.com", "mihoyo.com:8443"),
        GENSHIN.replace("mihoyo.com", "mihoyo.com@invalid.test"),
        GENSHIN.replace("webstatic", "guest@webstatic"),
        GENSHIN.replace("gacha/index.html", "gacha/fake"),
        GENSHIN.replace("gacha/index.html", "gacha-v3-extra/nested/index.html"),
        "https://public-operation-hk4e.mihoyo.com/common/gacha_record/api/getGachaLog".into(),
    ] {
        let err = start(&page, false).err().expect("invalid source");
        assert!(!format!("{err:#}").contains("fixture"));
    }
    assert!(parsed(GENSHIN, false).is_err());
    assert!(parsed(&format!("{GENSHIN}?authkey=a&authkey=b"), false).is_err());
    assert!(parsed(&format!("{GENSHIN}?authkey=a&game_biz=nap_cn"), false).is_err());
    assert!(parsed(&format!("{GENSHIN}?authkey=a&game_biz=hk4e_global"), false).is_err());
    for label in ["-v3", "-v3-extra", "-df01aea2"] {
        assert!(start(&GENSHIN.replace("gacha/", &format!("gacha{label}/")), false).is_ok());
    }
    assert!(start(GENSHIN, true).is_err());
    assert!(start(BEYOND, false).is_err());
    let request = Url::parse(&request(&start(GENSHIN, false)?))?;
    assert_eq!(request.host_str(), Some("public-operation-hk4e.mihoyo.com"));
    assert_eq!(request.path(), "/gacha_info/api/getGachaLog");
    assert!(request.fragment().is_none());
    assert_eq!(request.query_pairs().count(), 9);
    assert!(
        request
            .query_pairs()
            .any(|(k, v)| k == "auth_appid" && v == "webview_gacha")
    );
    assert!(
        !request
            .query_pairs()
            .any(|(k, _)| k == "redirect" || k == "real_gacha_type")
    );
    assert!(
        request
            .query_pairs()
            .any(|(k, v)| k == "authkey" && v == "fixture+/=")
    );
    assert!(
        request
            .as_str()
            .ends_with("&gacha_type=100&page=1&size=20&end_id=0")
    );
    Ok(())
}

#[test]
fn regular_sync_maps_all_three_games_and_special_banners() -> Result<()> {
    for (page, game, pools) in [
        (GENSHIN, GameId::Genshin, vec![100, 200, 301, 302, 500]),
        (
            "https://public-operation-hkrpg-sg.hoyoverse.com/common/hkrpg_gacha_record/api/getLdGachaLog",
            GameId::StarRail,
            vec![1, 2, 11, 12, 21, 22],
        ),
        (
            "https://webstatic.mihoyo.com/nap/event/e20230424gacha/index.html",
            GameId::Zenless,
            vec![1, 2, 3, 5, 102, 103],
        ),
    ] {
        let mut sync = start(page, false)?;
        for (i, &pool) in pools.iter().enumerate() {
            let request = request(&sync);
            assert_eq!(request.contains("/getLdGachaLog?"), matches!(pool, 21 | 22));
            assert_eq!(
                request.contains("&real_gacha_type="),
                game == GameId::Zenless
            );
            assert!(request.ends_with(&format!("gacha_type={pool}&page=1&size=20&end_id=0")));
            let raw = if pool == 301 {
                400
            } else if pool > 100 && game == GameId::Zenless {
                pool - 100
            } else {
                pool
            };
            let item = json!({"uid":600000001,"id":i+1,"gacha_type":raw,"gacha_id":"123", "name":"普通物品",
                "item_id":"1234","rank_type":"4","lang":"ja-jp","time":"2026-02-01 12:00:00"});
            assert_eq!(
                sync.accept_result(response(vec![item]))?,
                i + 1 == pools.len()
            );
        }
        let Batch::Regular(accounts) = api::finish(sync)? else {
            panic!("expected ordinary draws")
        };
        assert_eq!(accounts.len(), 1);
        let account = &accounts[0];
        assert_eq!(account.game, game);
        assert_eq!(account.records.len(), pools.len());
        assert_eq!(account.timezone, Some(-5));
        assert_eq!(account.lang.as_deref(), Some("ja-jp"));
        for (record, pool) in account.records.iter().zip(pools) {
            assert_eq!(record.pool, pool.to_string());
            assert_eq!(record.rank, if game == GameId::Zenless { 5 } else { 4 });
            if pool == 301 {
                assert_eq!(record.raw_pool.as_deref(), Some("400"));
            }
        }
    }
    Ok(())
}

#[test]
fn beyond_uses_five_rows_and_resets_cursor_between_pools() -> Result<()> {
    let mut sync = start(BEYOND, true)?;
    assert!(request(&sync).starts_with(
        "https://public-operation-hk4e-sg.hoyoverse.com/gacha_info/api/getBeyondGachaLog?"
    ));
    let row = |id, pool| {
        let mut item = ode(id, pool, 4);
        item["uid"] = json!(700000001);
        item
    };
    assert!(!sync.accept_result(response((11..=15).rev().map(|i| row(i, 1000)).collect()))?);
    assert!(request(&sync).ends_with("gacha_type=1000&page=2&size=5&end_id=11"));
    assert!(!sync.accept_result(response(vec![row(10, 1000)]))?);
    assert!(request(&sync).ends_with("gacha_type=2000&page=1&size=5&end_id=0"));
    assert!(sync.accept_result(response(vec![row(9, 20022)]))?);
    let Batch::Beyond(accounts) = api::finish(sync)? else {
        panic!("expected beyond")
    };
    assert_eq!(accounts[0].list.len(), 7);
    assert_eq!(accounts[0].timezone, 1);
    assert_eq!(accounts[0].list[6].op_gacha_type, "20022");
    Ok(())
}

#[test]
fn retry_is_bounded_and_errors_never_echo_transport_or_server_text() -> Result<()> {
    let mut sync = start(GENSHIN, false)?;
    let original = request(&sync);
    assert!(!sync.accept_result(Err(Error::Network))?);
    assert!(!sync.accept_result(Ok(br#"{"retcode":-110}"#.to_vec()))?);
    assert!(request(&sync) == original);
    let err = sync.accept_result(Err(Error::Network)).unwrap_err();
    assert!(!format!("{err:#}").contains("fixture"));
    let mut sync = start(GENSHIN, false)?;
    let err = sync
        .accept_result(Ok(br#"{"retcode":-101,"message":"fixture"}"#.to_vec()))
        .unwrap_err();
    assert!(!format!("{err:#}").contains("fixture"));
    assert!(
        sync.accept_result(Ok(br#"{"retcode":0,"data":{}}"#.to_vec()))
            .is_err()
    );
    Ok(())
}

#[test]
fn link_uid_must_match_the_official_response() -> Result<()> {
    let mut sync = parsed(&format!("{GENSHIN}?authkey=fixture&uid=101"), false)?;
    let row = json!({"uid":202,"id":42,"gacha_type":100,"time":"2026-04-30 15:00:00"});
    assert!(sync.accept_result(response(vec![row])).is_err());
    Ok(())
}

#[test]
fn only_the_selected_game_and_uid_can_use_a_saved_link() -> Result<()> {
    use GameId::{Genshin, StarRail};
    let input = format!("{GENSHIN}?authkey=fixture&uid=101&extra=unrelated#/old");
    assert!(regular(&input, StarRail, Some("101"), &[]).is_err());
    assert!(regular(&input, Genshin, Some("202"), &[]).is_err());
    assert!(
        regular(
            &format!("{GENSHIN}?authkey=fixture&uid=101&uid=202"),
            Genshin,
            None,
            &[]
        )
        .is_err()
    );
    let mut sync = regular(&input, Genshin, Some("101"), &[])?;
    let saved = sync.grant().expose_for_storage();
    assert!(!saved.contains("unrelated") && !saved.contains('#'));
    assert!(
        sync.accept_result(response(vec![json!({
            "uid":202,"id":9,"gacha_type":100,"time":"2026-04-30 15:00:00"
        })]))
        .is_err()
    );
    let mut saved_sync = regular(&saved, Genshin, Some("101"), &[])?;
    assert!(
        saved_sync
            .accept_result(Ok(serde_json::to_vec(&json!({
                "retcode":0,"data":{"uid":"202","list":[]}
            }))?))
            .is_err()
    );
    Ok(())
}

#[test]
fn incremental_sync_stops_only_on_matching_game_uid_and_pool() -> Result<()> {
    let input = format!("{GENSHIN}?authkey=fixture");
    let accounts = ninix_core::uigf::parse_str(
        r#"{
        "hk4e":[{"uid":"101","list":[{"id":"33","time":"2026-04-30 15:00:00","gacha_type":200}]},
                {"uid":"202","list":[{"id":"33","time":"2026-04-30 15:00:00","gacha_type":100}]}],
        "hkrpg":[{"uid":"101","list":[{"id":"33","time":"2026-04-30 15:00:00","gacha_type":100}]}]
    }"#,
    )?;
    let batch = |uid: u32, pool: u32| {
        (20..40)
            .rev()
            .map(|id| {
                json!({
                    "uid": uid, "id": id, "gacha_type": pool, "time":"2026-04-30 15:00:00"
                })
            })
            .collect::<Vec<_>>()
    };
    let mut sync = regular(&input, GameId::Genshin, Some("101"), &accounts)?;
    assert!(!sync.accept_result(response(batch(101, 100)))?);
    assert!(request(&sync).ends_with("gacha_type=100&page=2&size=20&end_id=20"));
    assert!(!sync.accept_result(response(Vec::new()))?);
    assert!(!sync.accept_result(response(batch(101, 200)))?);
    assert!(request(&sync).ends_with("gacha_type=301&page=1&size=20&end_id=0"));

    // 即使请求开始时未选账号，新授权也要先绑定响应中的实际 UID，再判断何时停止翻页。
    let mut discovered = regular(&input, GameId::Genshin, None, &accounts)?;
    assert!(!discovered.accept_result(response(batch(202, 100)))?);
    assert!(request(&discovered).ends_with("gacha_type=200&page=1&size=20&end_id=0"));
    while !discovered.accept_result(response(Vec::new()))? {}
    let Batch::Regular(incoming) = api::finish(discovered)? else {
        panic!("expected regular draws")
    };
    assert_eq!(incoming[0].uid, "202");
    assert_eq!(incoming[0].records.len(), 19);
    assert!(incoming[0].records.iter().all(|r| r.id != "33"));
    Ok(())
}

#[test]
fn changing_scope_or_cancelling_invalidates_in_flight_results() {
    let mut wish = super::Wish {
        target: Some((GameId::Genshin, Some("101".into()))),
        progress: Some((false, String::new())),
        request_id: 42,
        ..Default::default()
    };
    assert!(wish.matches_target(GameId::Genshin, Some("101")));
    assert!(!wish.matches_target(GameId::StarRail, Some("101")));
    assert!(!wish.matches_target(GameId::Genshin, Some("202")));
    assert!(!wish.matches_target(GameId::Genshin, None));
    wish.cancel_regular();
    assert_ne!(wish.request_id, 42);
    assert!(wish.progress.is_none());
    assert!(!wish.matches_target(GameId::Genshin, Some("101")));
    wish.progress = Some((true, String::new()));
    wish.cancel_regular();
    assert!(wish.progress.is_some());
}

#[test]
fn repeated_page_and_cross_uid_response_abort_sync() -> Result<()> {
    let mut sync = start(GENSHIN, false)?;
    let rows: Vec<_> = (11..=30)
        .rev()
        .map(|id| json!({"id":id,"uid":"123","time":"2026-04-30 15:00:00"}))
        .collect();
    assert!(!sync.accept_result(response(rows.clone()))?);
    assert!(request(&sync).ends_with("page=2&size=20&end_id=11"));
    assert!(sync.accept_result(response(rows)).is_err());
    let mut sync = start(GENSHIN, false)?;
    assert!(
        sync.accept_result(response(vec![
            json!({"id":2,"uid":123,"time":"2026-04-30 15:00:00"}),
            json!({"id":1,"uid":234,"time":"2026-04-30 15:00:00"})
        ]))
        .is_err()
    );
    Ok(())
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn event_variants_share_pity_and_rank_filters_do_not_change_intervals() -> Result<()> {
    let account = archive::Archive::parse(&json!({"uid":123,"timezone":8,"list":[
        ode(1,1000,2), ode(2,20011,3), ode(3,1000,4), ode(4,20012,5),
        ode(5,20021,5), ode(6,20022,4), ode(7,2000,2), ode(8,1000,3)
    ]}))?;
    let regular = archive::Stats::new(&account, 0, 0);
    assert_eq!(regular.total, 3);
    assert_eq!(regular.pity[4], 1);
    assert_eq!(regular.average(4), Some(2.0));
    assert_eq!(regular.average(5), None);
    let event = archive::Stats::new(&account, 1, 5);
    assert_eq!(event.total, 5);
    assert_eq!(event.pity[5], 2);
    assert_eq!(event.pity[4], 1);
    assert_eq!(event.average(5), Some(1.5));
    assert_eq!(event.history.len(), 2);
    assert_eq!(event.history[0].1, 2);
    assert_eq!(event.history[1].1, 1);
    Ok(())
}

#[test]
fn mixed_uigf_roundtrip_dedup_timezone_and_external_edits() -> Result<()> {
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "ninix-odes-{}-{}.json",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap()
    )));
    let path = &scratch.0;
    let mut store = Store::load(path)?;
    let mut first = ode(9, 20011, 5);
    first["region"] = json!("cn_gf01");
    first["is_up"] = json!(1);
    let mut doc = json!({"info":{"version":"v4.2"},"hk4e":[{"uid":"123","list":[{}]}],(KEY):[
        {"uid":123,"timezone":8,"lang":"ZH-CN","list":[ode(10,20012,3),first.clone(),first.clone()]},
        {"uid":"123","timezone":-5,"list":[ode(11,1000,4)]},
        {"uid":"456","timezone":8,"list":[ode(9,20021,4)]}
    ]});
    fs::File::create_new(path)?;
    fs::write(path, format!("\u{feff}{doc}"))?;
    assert!(archive::has_beyond(&doc) && !archive::only_beyond(&doc));
    let batch = archive::parse(&fs::read(path)?)?;
    fs::remove_file(path)?;
    store.save(path, batch.clone())?;
    let saved = fs::read(path)?;
    assert!(archive::only_beyond(&serde_json::from_slice(&saved)?));
    store.save(path, batch.clone())?;
    assert_eq!(fs::read(path)?, saved);
    let reloaded = Store::load(path)?;
    assert!(reloaded.accounts == store.accounts);
    assert_eq!(reloaded.accounts.len(), 2);
    let rows = &reloaded.accounts[0].list;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].id, "9");
    assert_eq!(rows[2].time, "2026-02-02 01:00:00");
    let exported: Value = serde_json::from_slice(&archive::export(&reloaded.accounts[..1])?)?;
    assert!(exported.get("hk4e").is_none());
    assert_eq!(exported["info"]["version"], "v4.2");
    assert_eq!(exported[KEY].as_array().unwrap().len(), 1);
    assert_eq!(exported[KEY][0]["lang"], "zh-cn");
    let item = &exported[KEY][0]["list"][0];
    for key in [
        "schedule_id",
        "item_id",
        "rank_type",
        "op_gacha_type",
        "item_name",
        "item_type",
        "id",
        "time",
    ] {
        assert!(item[key].is_string());
    }
    assert_eq!(item["op_gacha_type"], "20011");
    assert_eq!(item["region"], "cn_gf01");
    assert_eq!(item["is_up"], "1");
    doc[KEY][0]["list"][0]["uid"] = json!(234);
    assert!(archive::parse(&serde_json::to_vec(&doc)?).is_err());
    fs::write(path, "{broken")?;
    assert!(Store::load(path).is_err());
    assert!(store.save(path, batch).is_err());
    assert_eq!(fs::read(path)?, b"{broken");
    Ok(())
}
