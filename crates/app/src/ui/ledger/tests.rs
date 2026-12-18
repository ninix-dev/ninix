use super::*;
use ninix_hoyo_sdk::ledger::BATCH;

fn batch(first: u64, count: usize, month: u32) -> Vec<Entry> {
    (0..count)
        .map(|n| Entry {
            id: first - n as u64,
            time: chrono::NaiveDate::from_ymd_opt(2026, month, 5)
                .unwrap()
                .and_hms_opt(12, 0, 0)
                .unwrap(),
            description: String::new(),
            amount: Some(1),
        })
        .collect()
}

#[test]
fn pages_filter_by_month_stop_on_partial_batches_and_reset_on_refresh() {
    let mut history = History::default();
    history.update(0, batch(100, BATCH, 12)).unwrap();
    assert_eq!(history.pages(), 2);
    assert_eq!(history.next, Some(81));
    history.page = 1;
    history.finish(81, (None, 1), Ok(batch(81, 5, 11)));
    assert_eq!(history.records.len(), 24);
    assert_eq!(history.page, 2);
    assert_eq!(history.pages(), 3);
    assert_eq!(history.next, None);
    history.month = Some((2026, 11));
    assert_eq!(history.filtered().count(), 4);
    history.update(0, Vec::new()).unwrap();
    assert!(history.records.is_empty() && history.loaded);
    assert_eq!(history.page, 0);
    assert_eq!(history.month, None);
}

#[test]
fn delayed_responses_respect_navigation_and_failed_refresh_keeps_data() {
    let mut history = History::default();
    history.update(0, batch(100, BATCH, 12)).unwrap();
    history.loading = true;
    history.finish(81, (None, 1), Ok(batch(80, BATCH, 12)));
    assert_eq!(history.records.len(), 40);
    assert_eq!(history.page, 0);
    assert!(!history.loading);
    history.finish(0, (None, 0), Err(anyhow::anyhow!("unavailable")));
    assert!(history.error.is_some());
    assert_eq!(history.next, Some(61));
    assert_eq!(history.records.len(), 40);
}

#[test]
fn repeated_cursor_does_not_advance_or_erase_records() {
    let mut history = History::default();
    history.update(0, batch(100, BATCH, 12)).unwrap();
    assert!(history.update(81, batch(100, BATCH, 12)).is_err());
    assert_eq!(history.next, Some(81));
    assert_eq!(history.records.len(), BATCH);
    assert_eq!(history.page, 0);
}

#[test]
fn same_uid_different_realms_are_separate_and_reconnecting_invalidates_old_requests() {
    let session = |server| {
        let page = "https://webstatic.mihoyo.com/event/user-game-search/hk4e/index.html";
        let url = format!("{page}?game_biz=hk4e_{server}&authkey=synthetic");
        Arc::new(Session::parse(crate::hoyo::game(GameId::Genshin), &url).unwrap())
    };
    let mut book = Book::default();
    let previous = session("cn");
    book.connect(previous.clone(), 123);
    book.accounts[0].history.entry(0).or_default().loading = true;
    book.connect(session("bilibili"), 123);
    assert_eq!(book.selected, 1);
    assert!(book.history().is_none());
    book.connect(session("cn"), 123);
    assert_eq!(book.selected, 0);
    assert_eq!(book.accounts.len(), 2);
    assert!(!book.history().unwrap().loading);
    assert!(!Arc::ptr_eq(&book.accounts[0].session, &previous));
}
