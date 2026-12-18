//! 账本的账号和记录仅在当前进程内保存，独立于本地游戏库、导入的抽卡账号及其选择状态。
use super::*;
use anyhow::{Result, ensure};
use chrono::Datelike;
use ninix_hoyo_sdk::ledger::{self as api, Category, Entry, Session};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[cfg(test)]
mod tests;
mod view;

const PAGE_SIZE: usize = 10;
const OFFLINE: &str = "当前处于离线模式，请在设置中开启联网更新";
type Month = (i32, u32);

fn categories(game: GameId) -> &'static [Category] {
    api::categories(crate::hoyo::game(game))
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Accounts,
    Select(usize),
    Disconnect,
    Category(usize),
    Months,
    Month(Option<Month>),
    Previous,
    Next,
    More,
    Refresh,
}

#[derive(Default)]
pub(crate) struct Ledger {
    games: HashMap<GameId, Book>,
    lifetime: Arc<()>,
}

#[derive(Default)]
struct Book {
    accounts: Vec<Account>,
    selected: usize,
    category: usize,
    show_accounts: bool,
    show_months: bool,
    connecting: bool,
    connection_error: Option<String>,
}

struct Account {
    session: Arc<Session>,
    uid: u64,
    history: HashMap<usize, History>,
}

impl Book {
    fn connect(&mut self, session: Arc<Session>, uid: u64) {
        if let Some(index) = self
            .accounts
            .iter()
            .position(|a| a.uid == uid && a.session.server == session.server)
        {
            self.selected = index;
            let account = &mut self.accounts[index];
            account.session = session;
            for history in account.history.values_mut() {
                history.loading = false;
                history.error = None;
            }
        } else {
            self.selected = self.accounts.len();
            self.accounts.push(Account {
                session,
                uid,
                history: HashMap::new(),
            });
        }
    }

    fn history(&self) -> Option<&History> {
        self.accounts
            .get(self.selected)?
            .history
            .get(&self.category)
    }

    fn close_menus(&mut self) {
        self.show_accounts = false;
        self.show_months = false;
    }
}

#[derive(Default)]
struct History {
    records: Vec<Entry>,
    next: Option<u64>,
    month: Option<Month>,
    page: usize,
    loaded: bool,
    loading: bool,
    error: Option<String>,
}

fn month(e: &Entry) -> Month {
    (e.time.year(), e.time.month())
}

impl History {
    fn filtered(&self) -> impl Iterator<Item = &Entry> {
        self.records
            .iter()
            .filter(|row| self.month.is_none_or(|m| month(row) == m))
    }

    fn pages(&self) -> usize {
        self.filtered().count().div_ceil(PAGE_SIZE)
    }

    fn finish(&mut self, end: u64, view: (Option<Month>, usize), result: Result<Vec<Entry>>) {
        self.loading = false;
        self.error = result
            .and_then(|batch| self.update(end, batch))
            .err()
            .map(|e| e.to_string());
        // 等待响应时用户仍可浏览已加载的页面，只有月份和页码都没变时才自动翻页。
        if end != 0
            && self.error.is_none()
            && view == (self.month, self.page)
            && self.page + 1 < self.pages()
        {
            self.page += 1;
        }
    }

    fn update(&mut self, end: u64, batch: Vec<Entry>) -> Result<()> {
        let next = api::next_cursor(&batch);
        if end == 0 {
            self.records.clear();
            self.page = 0;
            self.month = None;
        }
        let mut seen: HashSet<_> = self.records.iter().map(|e| e.id).collect();
        ensure!(
            next.is_none_or(|id| !seen.contains(&id)),
            "未取得更早的记录，请刷新后重试"
        );
        self.records
            .extend(batch.into_iter().filter(|e| seen.insert(e.id)));
        self.next = next;
        self.loaded = true;
        Ok(())
    }
}

impl Ninix {
    fn ledger_game(&self) -> GameId {
        self.lib.data.selected_game().unwrap_or(self.plan.game)
    }

    pub(crate) fn ledger_enter(&mut self, cx: &mut Cx) {
        let game = self.ledger_game();
        self.ledger.games.entry(game).or_default().close_menus();
        cx.notify();
    }

    pub(crate) fn ledger_connect(&mut self, url: String, cx: &mut Cx) -> Result<()> {
        ensure!(!self.media.offline(), OFFLINE);
        let lifetime = self.ledger.lifetime.clone();
        let game = self.ledger_game();
        let book = self.ledger.games.entry(game).or_default();
        ensure!(!book.connecting, "正在验证查询链接");
        let session = Arc::new(Session::parse(crate::hoyo::game(game), &url)?);
        book.close_menus();
        book.connection_error = None;
        book.connecting = true;
        let work =
            cx.background_spawn(async move { (session.uid(&crate::net::Official), session) });
        cx.spawn(async move |this, cx| {
            let (result, session) = work.await;
            let _ = this.update(cx, |app, cx| {
                if !Arc::ptr_eq(&app.ledger.lifetime, &lifetime) {
                    return;
                }
                let book = app.ledger.games.entry(game).or_default();
                book.connecting = false;
                match result {
                    Ok(uid) => {
                        book.connect(session, uid);
                        // 等待 UID 验证期间若已切换游戏、离开账本或进入离线模式，就不再发起后续请求。
                        if app.page == Page::Ledger
                            && game == app.ledger_game()
                            && !app.media.offline()
                        {
                            app.ledger_load(false, cx);
                        }
                    }
                    Err(error) => book.connection_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        Ok(())
    }

    pub(crate) fn ledger_event(&mut self, event: Event, cx: &mut Cx) -> Result<()> {
        let game = self.ledger_game();
        let book = self.ledger.games.entry(game).or_default();
        match event {
            Event::Accounts => {
                book.show_accounts = !book.show_accounts;
                book.show_months = false;
                return Ok(());
            }
            Event::Months => {
                book.show_months = !book.show_months;
                book.show_accounts = false;
                return Ok(());
            }
            Event::Select(i) if i < book.accounts.len() => book.selected = i,
            Event::Category(i) if i < categories(game).len() => book.category = i,
            Event::Disconnect if book.selected < book.accounts.len() => {
                book.accounts.remove(book.selected);
                book.selected = book.selected.min(book.accounts.len().saturating_sub(1));
            }
            _ => (),
        }
        book.close_menus();
        book.connection_error = None;
        let Some(account) = book.accounts.get_mut(book.selected) else {
            return Ok(());
        };
        let history = account.history.entry(book.category).or_default();
        match event {
            Event::Month(filter) => {
                history.month = filter;
                history.page = 0;
            }
            Event::Previous => history.page = history.page.saturating_sub(1),
            Event::Next if history.page + 1 < history.pages() => history.page += 1,
            Event::More | Event::Refresh => {
                ensure!(!self.media.offline(), OFFLINE);
                self.ledger_load(matches!(event, Event::More), cx);
            }
            Event::Select(_) | Event::Category(_) if !history.loaded => self.ledger_load(false, cx),
            _ => (),
        }
        Ok(())
    }

    fn ledger_load(&mut self, more: bool, cx: &mut Cx) {
        if self.media.offline() {
            return;
        }
        let game = self.ledger_game();
        let book = self.ledger.games.entry(game).or_default();
        let kind = book.category;
        let Some(account) = book.accounts.get_mut(book.selected) else {
            return;
        };
        let history = account.history.entry(kind).or_default();
        if history.loading {
            return;
        }
        let end = if more {
            let Some(end) = history.next else { return };
            end
        } else {
            0
        };
        history.loading = true;
        history.error = None;
        let view = (history.month, history.page);
        let session = account.session.clone();
        let uid = account.uid;
        let work = cx.background_spawn(async move {
            (session.load(&crate::net::Official, uid, kind, end), session)
        });
        cx.spawn(async move |this, cx| {
            let (result, session) = work.await;
            let _ = this.update(cx, |app, cx| {
                // 会话断开或被替换后，丢弃旧请求的响应，避免写回过期数据。
                let Some(history) = app
                    .ledger
                    .games
                    .get_mut(&game)
                    .and_then(|b| {
                        b.accounts
                            .iter_mut()
                            .find(|a| Arc::ptr_eq(&a.session, &session))
                    })
                    .and_then(|a| a.history.get_mut(&kind))
                else {
                    return;
                };
                history.finish(end, view, result.map_err(Into::into));
                cx.notify();
            });
        })
        .detach();
    }
}
