use super::*;
use crate::hoyo::{self, HistoryView};
use anyhow::{Context as _, Result, ensure};
use api::Batch;
use archive::{Archive, Store};
use ninix_hoyo_sdk::gacha::{Error as HistoryError, Grant, History, cache};
use std::{path::PathBuf, time::Duration};

mod api;
mod archive;
mod authorization;
#[cfg(test)]
mod tests;
mod view;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Beyond,
    Game(History),
    Saved,
    CurrentUid,
    NewUid,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Accounts,
    UpdateBeyond,
    Select(usize),
    Rank(usize, usize),
    History(usize, usize),
    Export,
    Reload,
    Cancel,
}

#[derive(Default)]
pub(crate) struct Wish {
    store: Option<Store>,
    load_failed: bool,
    loading: bool,
    selected: usize,
    menu: bool,
    ranks: [usize; 2],
    pages: [usize; 2],
    request_id: u64,
    progress: Option<(bool, String)>,
    target: Option<(GameId, Option<String>)>,
    new_uid: bool,
    permitted_installs: std::collections::HashMap<History, PathBuf>,
}

impl Wish {
    pub(in crate::ui) fn reset_access(&mut self) {
        self.cancel();
        self.permitted_installs.clear();
    }

    pub(crate) fn cancel(&mut self) {
        self.new_uid = false;
        self.target = None;
        if self.progress.take().is_some() {
            self.request_id += 1;
        }
    }

    pub(in crate::ui) fn cancel_regular(&mut self) {
        if !matches!(self.progress, Some((true, _))) {
            self.cancel();
        }
    }

    fn matches_target(&self, game: GameId, uid: Option<&str>) -> bool {
        self.target
            .as_ref()
            .is_some_and(|(target, account)| *target == game && account.as_deref() == uid)
    }

    pub(crate) fn gacha_progress(&self) -> Option<&str> {
        match &self.progress {
            Some((false, text)) => Some(text),
            _ => None,
        }
    }

    fn accounts(&self) -> &[Archive] {
        self.store.as_ref().map_or(&[], |store| &store.accounts)
    }

    fn select(&mut self, index: usize) {
        self.selected = index;
        self.menu = false;
        self.ranks = [0; 2];
        self.pages = [0; 2];
    }
}

impl Ninix {
    pub(crate) fn beyond_enter(&mut self, cx: &mut Cx) {
        self.wish.menu = false;
        if self.wish.store.is_some() || self.wish.loading {
            return;
        }
        self.wish.loading = true;
        let db = self.lib.db.clone();
        let task = cx.background_spawn(async move { Store::load(&db) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                app.wish.loading = false;
                if app.wish.store.is_some() {
                    return;
                }
                app.wish.load_failed = result.is_err();
                match result {
                    Ok(store) => {
                        app.wish.store = Some(store);
                        cx.notify();
                    }
                    Err(error) => app.message(format!("{error:#}"), true, cx),
                }
            });
        })
        .detach();
    }

    pub(crate) fn apply_odes(&mut self, update: ninix_storage::BeyondUpdate) -> String {
        let ninix_storage::BeyondUpdate {
            accounts,
            selected,
            added,
            total,
        } = update;
        self.wish.store = Some(Store { accounts });
        self.wish.load_failed = false;
        self.wish.select(selected);
        format!("颂愿新增 {added} 抽，跳过 {} 条重复记录", total - added)
    }

    fn export_odes(&self, cx: &Cx) -> Result<()> {
        let account = self
            .wish
            .accounts()
            .get(self.wish.selected)
            .context("请先导入颂愿记录")?
            .clone();
        let dir = dirs::document_dir().unwrap_or_else(|| self.lib.dir.clone());
        let name = format!(
            "UIGF-Beyond-{}.json",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let receiver = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(path))) => {
                    cx.background_spawn(async move {
                        let bytes = archive::export(&[account])?;
                        crate::store::write_export(path, &bytes)
                    })
                    .await
                }
                Ok(Ok(None)) => return,
                Ok(Err(e)) => Err(e),
                Err(e) => Err(e.into()),
            };
            let _ = this.update(cx, |app, cx| match result {
                Ok(()) => app.message("已导出所选账号的 UIGF v4.2 颂愿记录", false, cx),
                Err(error) => app.message(format!("颂愿导出失败 · {error:#}"), true, cx),
            });
        })
        .detach();
        Ok(())
    }

    pub(crate) fn wish_event(&mut self, event: Event, cx: &mut Cx) -> Result<()> {
        match event {
            Event::Accounts => self.wish.menu = !self.wish.menu,
            Event::UpdateBeyond => self.history_refresh(History::Beyond, cx)?,
            Event::Select(i) => {
                ensure!(i < self.wish.accounts().len(), "请重新选择账号");
                self.wish.cancel();
                self.wish.select(i);
            }
            Event::Rank(pool, rank) => {
                self.wish.ranks[pool] = rank;
                self.wish.pages[pool] = 0;
            }
            Event::History(pool, index) => self.wish.pages[pool] = index,
            Event::Export => self.export_odes(cx)?,
            Event::Reload => self.beyond_enter(cx),
            Event::Cancel => {
                self.wish.cancel();
                self.message("已取消更新，本地记录未改变", false, cx);
            }
        }
        Ok(())
    }

    fn wish_active(&mut self, id: u64, cx: &mut Cx) -> bool {
        if self.wish.request_id != id || self.wish.progress.is_none() {
            return false;
        }
        if self.wish.gacha_progress().is_some()
            && (self.page != Page::Gacha
                || !self.gacha_game().is_some_and(|game| {
                    self.wish
                        .matches_target(game, self.gacha_account().map(|a| a.uid.as_str()))
                }))
        {
            self.wish.cancel_regular();
            cx.notify();
            return false;
        }
        if self.media.offline() {
            self.wish.progress = None;
            self.wish.target = None;
            self.message("已切换为离线模式，停止更新抽卡记录", false, cx);
            return false;
        }
        true
    }

    pub(crate) fn wish_connect(&mut self, url: String, beyond: bool, cx: &mut Cx) -> Result<()> {
        let source = if beyond {
            Source::Beyond
        } else if self.wish.new_uid || self.gacha_account().is_none() {
            Source::NewUid
        } else {
            Source::CurrentUid
        };
        self.begin_sync(Grant::parse(&url)?, source, cx)
    }

    fn begin_request(&mut self, beyond: bool, progress: String) -> u64 {
        self.wish.request_id += 1;
        self.wish.progress = Some((beyond, progress));
        self.wish.target = self
            .gacha_game()
            .filter(|_| !beyond)
            .map(|game| (game, self.gacha_account().map(|a| a.uid.clone())));
        self.wish.new_uid = false;
        self.wish.request_id
    }

    fn begin_sync(&mut self, grant: Grant, source: Source, cx: &mut Cx) -> Result<()> {
        ensure!(
            !self.media.offline(),
            "当前为离线模式，请先在设置中开启联网更新"
        );
        ensure!(self.imports.is_empty(), "正在导入记录，请稍候");
        ensure!(self.wish.progress.is_none(), "已有抽卡记录正在更新");
        let beyond = matches!(source, Source::Beyond | Source::Game(History::Beyond));
        let mut lookup = None;
        let mut pager = if beyond {
            api::prepare(grant, History::Beyond, None, &[])?
        } else {
            ensure!(self.page == Page::Gacha, "请打开抽卡记录页");
            let game = self.gacha_game().context("请先选择支持抽卡的游戏")?;
            let uid = match source {
                Source::Saved | Source::CurrentUid => {
                    Some(self.gacha_account().context("请先选择 UID")?.uid.as_str())
                }
                _ => None,
            };
            let accounts = if uid.is_none() {
                lookup = Some(self.lib.db.clone());
                &[][..]
            } else {
                &self.lib.data.accounts[..]
            };
            api::prepare(grant, hoyo::draws(game), uid, accounts)?
        };
        let grant = pager.grant().clone();
        let id = self.begin_request(beyond, api::progress(&pager));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = loop {
                if !pager.delay().is_zero() {
                    cx.background_executor().timer(pager.delay()).await;
                }
                // 每次请求分页数据前都要确认任务仍有效，重试时也一样。取消后返回的记录不得合并入库。
                let active = this.update(cx, |app, cx| app.wish_active(id, cx));
                if !matches!(active, Ok(true)) {
                    return;
                }
                if let Some(db) = lookup.take() {
                    let (next, result) = cx
                        .background_spawn(async move {
                            let result = api::remember_game(&mut pager, &db);
                            (pager, result)
                        })
                        .await;
                    pager = next;
                    if let Err(e) = result {
                        break Err(e);
                    }
                    continue;
                }
                let (next, accepted) = cx
                    .background_spawn(async move {
                        let accepted = pager.fetch_next(&crate::net::Official);
                        (pager, accepted)
                    })
                    .await;
                pager = next;
                match accepted {
                    Ok(true) => break cx.background_spawn(async move { api::finish(pager) }).await,
                    Err(error) => break Err(error.into()),
                    Ok(false) => {
                        let active = this.update(cx, |app, cx| {
                            if !app.wish_active(id, cx) {
                                return false;
                            }
                            app.wish.progress = Some((beyond, api::progress(&pager)));
                            cx.notify();
                            true
                        });
                        if !matches!(active, Ok(true)) {
                            return;
                        }
                    }
                }
            };
            let _ = this.update(cx, |app, cx| {
                if !app.wish_active(id, cx) {
                    return;
                }
                app.wish.progress = None;
                app.wish.target = None;
                if result.as_ref().is_err_and(|e| {
                    e.downcast_ref::<HistoryError>() == Some(&HistoryError::Expired)
                }) {
                    if source == Source::Saved && app.remove_expired_grant().is_err() {
                        app.message("授权已失效，无法清除本地授权，请重新连接", true, cx);
                        return;
                    }
                    if app.retry_history(source, &grant, cx) {
                        return;
                    }
                }
                let grant = (!beyond && source != Source::Saved).then_some(grant);
                let result = result.and_then(|batch| match batch {
                    Batch::Regular(accounts) => app.finish_regular(accounts, grant, cx),
                    Batch::Beyond(accounts) => app
                        .lib
                        .db
                        .merge_beyond(accounts)
                        .map(|update| app.apply_odes(update)),
                });
                app.sync_playback(cx);
                match result {
                    Ok(summary) => app.message(summary, false, cx),
                    Err(error) => app.message(format!("更新失败 · {error:#}"), true, cx),
                }
            });
        })
        .detach();
        Ok(())
    }
}
