//! 加密账号列表会保留到下次启动。在线战绩和导入的备份仅存于内存，
//! 每次替换数据时递增请求代号，使旧请求的响应失效。
use super::{Cx, GameId, Ninix, Page};
use anyhow::{Result, ensure};
use chrono::Local;
use gpui::{AppContext as _, RenderImage};
use model::*;
use std::{collections::HashMap, path::PathBuf, sync::Arc};

mod api;
mod chronicle;
mod model;
mod parse;
mod profile;
mod profile_view;
mod view;
pub(crate) use profile::ProfileEvent;

pub(crate) struct Backup(Vec<Role>);
impl Backup {
    pub(crate) fn parse(doc: &serde_json::Value) -> Result<Self> {
        api::backup_document(doc).map(Self)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Chronicle,
    SelectTab(Tab),
    ToggleRoles,
    Role(usize),
    Period(u8),
    Currency(u8),
    Page(u16),
    Detail(bool),
    Multi(bool),
    Refresh,
    Clear,
}

#[derive(Default)]
pub(crate) struct Battle {
    profile: profile::Profile,
    // 会话凭据不得写入游戏库、角色缓存或调试输出。
    session: Option<Arc<String>>,
    generation: u64,
    loading: bool,
    error: Option<String>,
    game: Option<GameId>,
    roles: Vec<Role>,
    portraits: HashMap<usize, Arc<RenderImage>>,
    selected: Option<usize>,
    picking: bool,
    query: Query,
    bundled_index: usize,
    multi: bool,
    detail: bool,
}

impl Battle {
    pub(super) fn portrait(&self, game: Option<GameId>) -> Option<&Arc<RenderImage>> {
        let index = self.selected?;
        let id = self.roles.get(index)?.id.game;
        if game.is_some_and(|current| current != id) {
            return None;
        }
        self.portraits.get(&index)
    }

    fn role(&self) -> Option<&Role> {
        self.roles.get(self.selected?)
    }

    fn cached(&self) -> Option<&Snapshot> {
        self.role()?.records.get(&self.query)
    }

    fn report(&self) -> Option<&Report> {
        let report = self.cached()?.reports.get(self.bundled_index)?;
        if self.multi {
            report.multiplayer.as_deref()
        } else {
            Some(report)
        }
    }

    fn select_tab(&mut self, tab: Tab) {
        self.multi = false;
        self.detail = false;
        self.bundled_index = 0;
        self.query = self
            .role()
            .map_or_else(|| Query::new(tab), |role| role.preferred(tab));
        self.error = None;
        self.picking = false;
    }

    fn select_role(&mut self, index: usize) {
        let Some(role) = self.roles.get(index) else {
            return;
        };
        let tabs = Tab::for_game(role.id.game);
        let has_tab =
            |tab: Tab| self.session.is_some() || role.records.keys().any(|q| q.tab == tab);
        let tab = if tabs.contains(&self.query.tab) && has_tab(self.query.tab) {
            self.query.tab
        } else {
            tabs.iter()
                .copied()
                .find(|&t| has_tab(t))
                .unwrap_or_default()
        };
        self.game = Some(role.id.game);
        self.selected = Some(index);
        self.select_tab(tab);
    }

    fn enter_game(&mut self, game: GameId) {
        if self.game == Some(game) {
            return;
        }
        self.game = Some(game);
        self.selected = self.roles.iter().position(|r| r.id.game == game);
        self.select_tab(Tab::Overview);
        if let Some(i) = self.selected {
            self.select_role(i);
        }
    }

    fn reset(&mut self, cx: &mut Cx) {
        for (_, image) in self.portraits.drain() {
            cx.drop_image(image, None);
        }
        *self = Self {
            profile: std::mem::take(&mut self.profile),
            generation: self.generation.wrapping_add(1),
            ..Default::default()
        };
    }

    // 接口用 month=0 查询当月汇总。按月份重新选中当月时也应复用同一缓存键。
    fn current_ledger_month(&self) -> Option<u8> {
        let latest = self.role()?.records.get(&Query::new(Tab::Diary))?;
        latest.months.first().copied()
    }

    fn ledger_month(&self) -> u8 {
        if self.query.period != 0 {
            return self.query.period;
        }
        self.current_ledger_month().unwrap_or(0)
    }

    fn switch_ledger(&mut self, month: u8, currency: u8) {
        self.query = Query {
            tab: Tab::Diary,
            period: if currency == 0 && self.current_ledger_month() == Some(month) {
                0
            } else {
                month
            },
            currency,
            page: 1,
        };
    }
}

impl Ninix {
    pub(crate) fn battle_enter(&mut self, cx: &mut Cx) {
        let game = self.lib.data.selected_game().unwrap_or(self.plan.game);
        let b = &mut self.battle;
        b.enter_game(game);
        if b.error.is_none() {
            self.battle_load(false, cx);
        }
    }

    pub(crate) fn battle_event(&mut self, event: Event, cx: &mut Cx) -> Result<()> {
        let b = &mut self.battle;
        match event {
            Event::Chronicle => {
                if let Some(index) = b.selected {
                    chronicle::open(index, b.generation, cx);
                }
                return Ok(());
            }
            Event::Clear => {
                if b.session.is_some() {
                    return self.profile_event(ProfileEvent::Logout, cx);
                }
                b.reset(cx);
                b.game = Some(self.lib.data.selected_game().unwrap_or(self.plan.game));
                b.resume_account();
                self.battle_enter(cx);
                self.message("已关闭本地战绩备份", false, cx);
                return Ok(());
            }
            Event::ToggleRoles => {
                b.picking = !b.picking;
                return Ok(());
            }
            Event::Role(i) => b.select_role(i),
            Event::SelectTab(tab) => b.select_tab(tab),
            Event::Period(period) if b.query.tab == Tab::Diary => {
                b.switch_ledger(period, b.query.currency)
            }
            Event::Period(period) if b.query.tab.bundled() => {
                b.bundled_index = usize::from(period.saturating_sub(1));
                return Ok(());
            }
            Event::Period(period) => b.query.period = period,
            Event::Page(page) => b.query.page = page,
            Event::Currency(currency) => b.switch_ledger(b.ledger_month(), currency),
            Event::Detail(show) => {
                b.detail = show;
                return Ok(());
            }
            Event::Multi(multi) => {
                b.multi = multi;
                return Ok(());
            }
            Event::Refresh => {
                ensure!(!self.media.offline(), "离线模式下无法刷新战绩");
                ensure!(b.session.is_some(), "请先登录米游社");
            }
        }
        b.error = None;
        self.battle_load(matches!(event, Event::Refresh), cx);
        Ok(())
    }

    pub(crate) fn show_battle_backup(&mut self, backup: Backup, cx: &mut Cx) {
        let count = backup.0.len();
        self.battle.cancel_pending();
        self.battle.reset(cx);
        self.battle.roles = backup.0;
        self.enter_page(Page::Battle, cx);
        if self.battle.selected.is_none() {
            self.battle.select_role(0);
        }
        self.sync_playback(cx);
        self.message(format!("已载入 {count} 个角色的离线战绩"), false, cx);
    }

    pub(crate) fn battle_import(&mut self, path: PathBuf, cx: &mut Cx) {
        let b = &mut self.battle;
        b.generation = b.generation.wrapping_add(1);
        let generation = b.generation;
        b.loading = true;
        cx.notify();
        let work = cx.background_spawn(async move { api::backup(&path) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                let b = &mut app.battle;
                if generation != b.generation {
                    return;
                }
                b.loading = false;
                match result {
                    Ok(roles) => app.show_battle_backup(Backup(roles), cx),
                    Err(e) => app.message(format!("战绩导入失败 · {e}"), true, cx),
                }
            });
        })
        .detach();
    }

    fn battle_load(&mut self, refresh: bool, cx: &mut Cx) {
        let b = &mut self.battle;
        if b.loading || self.media.offline() || self.page != Page::Battle {
            return;
        }
        let (Some(session), Some(game)) = (&b.session, b.game) else {
            return;
        };
        let key = b.query;
        let ttl = if key.tab == Tab::Notes { 120 } else { 900 };
        if !refresh
            && b.cached()
                .and_then(|c| c.fetched)
                .is_some_and(|time| (Local::now() - time).num_seconds() < ttl)
        {
            return;
        }
        let generation = b.generation;
        let weak = Arc::downgrade(session);
        b.loading = true;
        b.error = None;
        cx.notify();
        let Some(index) = b.selected else {
            let work = cx.background_spawn(async move {
                weak.upgrade().map(|session| api::roles(&session, game))
            });
            cx.spawn(async move |this, cx| {
                let result = work.await;
                let _ = this.update(cx, |app, cx| {
                    let b = &mut app.battle;
                    if generation != b.generation {
                        return;
                    }
                    b.loading = false;
                    if matches!(&result, Some(Err(e)) if api::is_expired(e)) {
                        app.expire_account(cx);
                        return;
                    }
                    if b.game == Some(game) && b.selected.is_none() {
                        match result {
                            Some(Ok(roles)) if roles.is_empty() => {
                                b.error =
                                    Some(format!("这个米游社账号没有绑定{}国服角色", game.title()))
                            }
                            Some(Ok(roles)) => {
                                let start = b.roles.len();
                                b.roles.extend(roles);
                                b.select_role(start);
                            }
                            Some(Err(e)) => b.error = Some(e.to_string()),
                            None => return,
                        }
                    }
                    if b.error.is_none() {
                        app.battle_load(false, cx);
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        };
        let role = &b.roles[index];
        let id = role.id.clone();
        let names = role.names.clone();
        let work = cx.background_spawn(async move {
            weak.upgrade()
                .map(|session| api::record(&session, &id, key, &names))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                let b = &mut app.battle;
                if generation != b.generation {
                    return;
                }
                b.loading = false;
                let current = b.selected == Some(index) && b.query == key;
                if matches!(&result, Some(Err(e)) if api::is_expired(e)) {
                    app.expire_account(cx);
                    return;
                }
                match result {
                    Some(Ok(api::Record {
                        snapshot,
                        avatar,
                        names,
                    })) => {
                        let role = &mut b.roles[index];
                        if key.tab == Tab::Overview {
                            role.names = names;
                        }
                        role.records.insert(key, snapshot);
                        if let Some(url) = avatar
                            && current
                            && !app.media.offline()
                            && app.page == Page::Battle
                        {
                            app.battle_portrait(index, generation, url, cx);
                        }
                    }
                    Some(Err(e)) if current => b.error = Some(e.to_string()),
                    _ => (),
                }
                // 切换标签页时串行加载。响应只写入原角色和查询对应的缓存，再加载最后选中的标签页。
                if !current {
                    app.battle_load(false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn battle_portrait(&self, index: usize, generation: u64, url: String, cx: &mut Cx) {
        let work = cx.background_spawn(async move { crate::art::official_icon(&url, 96) });
        cx.spawn(async move |this, cx| {
            let Some(texture) = work.await else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                if app.battle.generation != generation {
                    return;
                }
                if let Some(old) = app.battle.portraits.insert(index, texture) {
                    cx.drop_image(old, None);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
