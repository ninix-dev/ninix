//! 国服签到按账号、角色和北京时间隔离。进入页面和刷新都只读，提交须由用户单独触发。
use super::{Battle, Cx, Event, GameId, Identity, Ninix, Page};
use crate::{feed::http::Client, hoyo::game};
use chrono::{Datelike, NaiveDate, Utc};
use gpui::AppContext as _;
use ninix_hoyo_sdk::checkin::{self, Calendar, CheckIn, Error, Request, Status};
use std::{
    io,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;
mod view;

fn today() -> NaiveDate {
    (Utc::now() + chrono::Duration::hours(8)).date_naive()
}

#[derive(Clone, PartialEq, Eq)]
struct Scope {
    epoch: u64,
    game: GameId,
    role: Option<Identity>,
    day: NaiveDate,
}

impl Scope {
    fn current(b: &Battle, game: GameId, day: NaiveDate) -> Self {
        Self {
            epoch: b.account_epoch(),
            game,
            role: b.role().filter(|r| r.id.game == game).map(|r| r.id.clone()),
            day,
        }
    }

    fn load(
        &self,
        cookie: Option<&str>,
        signing: bool,
        mut send: impl FnMut(Request<'_>) -> io::Result<Vec<u8>>,
    ) -> Response {
        let game = game(self.game);
        let status = self.role.as_ref().zip(cookie).map(|(role, cookie)| {
            let client = CheckIn::new(game, &role.uid, &role.region, cookie)?;
            let state = if signing {
                client.sign(self.day, &mut send)?
            } else {
                client.status(&mut send)?
            };
            if state.today.is_some_and(|day| day != self.day) {
                return Err(Error::DateChanged);
            }
            Ok(state)
        });
        let calendar = (!signing).then(|| {
            let rewards = checkin::calendar(game, send)?;
            if u32::from(rewards.month) != self.day.month() {
                return Err(Error::DateChanged);
            }
            Ok(rewards)
        });
        Response { calendar, status }
    }
}

#[derive(Default)]
struct Response {
    calendar: Option<Result<Calendar, Error>>,
    status: Option<Result<Status, Error>>,
}

pub(super) struct Panel {
    scope: Scope,
    // 页面被替换时立即使后台任务的弱引用失效，包括查询和提交之间的切换。
    pending: Option<Arc<Event>>,
    data: Response,
}

impl Panel {
    pub(super) fn cancel(&mut self) {
        self.pending = None;
        self.data.status = None;
    }

    fn can_sign(&self, current: &Scope) -> bool {
        self.pending.is_none()
            && self.scope == *current
            && current.role.is_some()
            && matches!(self.data.status, Some(Ok(s)) if !s.signed)
    }

    fn finish(&mut self, token: &Weak<Event>, result: Response) {
        if !self
            .pending
            .as_ref()
            .is_some_and(|p| token.ptr_eq(&Arc::downgrade(p)))
        {
            return;
        }
        self.pending = None;
        self.data.status = result.status;
        if result.calendar.is_some() {
            self.data.calendar = result.calendar;
        }
    }
}

fn send(req: Request<'_>) -> io::Result<Vec<u8>> {
    let failed = |_| io::Error::from(io::ErrorKind::Other);
    let client = Client::new(Instant::now() + Duration::from_secs(15)).map_err(failed)?;
    if let Some(body) = req.body {
        return client
            .post_json(req.host, req.path, req.headers, body)
            .map_err(failed);
    }
    let mut bytes = Vec::new();
    client
        .download(req.host, req.path, req.headers, 1024 * 1024, &mut bytes)
        .map_err(failed)?;
    Ok(bytes)
}

impl Ninix {
    pub(super) fn checkin_event(&mut self, event: Event, cx: &mut Cx) {
        let b = &mut self.battle;
        if self.page != Page::Battle || b.is_backup() {
            return;
        }
        let current = self.lib.data.selected_game().unwrap_or(self.plan.game);
        let offline = self.media.offline();
        if matches!(event, Event::CheckIn) {
            b.enter_game(current);
            if b.checkin.is_some() {
                return;
            }
            b.clear_panel();
            b.checkin = Some(Panel {
                scope: Scope::current(b, current, today()),
                pending: None,
                data: Response::default(),
            });
        }
        if offline || b.game != Some(current) {
            return;
        }
        let scope = Scope::current(b, current, today());
        let Some(panel) = &mut b.checkin else { return };
        if matches!(event, Event::OfficialCheckIn) {
            cx.open_url(&checkin::official_page(game(current)));
            return;
        }
        let signing = matches!(event, Event::SignToday);
        if panel.pending.is_some()
            || (signing && (!panel.can_sign(&scope) || self.signing_in || b.session.is_none()))
        {
            return;
        }
        if panel.scope != scope {
            panel.scope = scope.clone();
            panel.data = Response::default();
        }
        let token = Arc::downgrade(panel.pending.insert(Arc::new(event)));
        let active = token.clone();
        let session = b.session.as_ref().map(Arc::downgrade);
        let request = scope.clone();
        let work = cx.background_spawn(async move {
            let session = session.and_then(|s| s.upgrade());
            request.load(session.as_deref().map(String::as_str), signing, |req| {
                if active.strong_count() == 0 || today() != request.day {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                send(req)
            })
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                let game = app.lib.data.selected_game().unwrap_or(app.plan.game);
                let b = &mut app.battle;
                if app.page == Page::Battle
                    && !app.media.offline()
                    && !b.is_backup()
                    && b.game == Some(game)
                    && scope == Scope::current(b, game, scope.day)
                    && let Some(panel) = &mut b.checkin
                {
                    panel.finish(&token, result);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
