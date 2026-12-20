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
mod portraits;
mod profile;
mod profile_view;
mod reports;
mod toolbox;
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
    TogglePane,
    Daily,
    Dismiss,
    WebLogin,
    AddRole,
    RefreshRoles,
    HideRole(usize),
    More(usize),
    SelectTab(Tab),
    ToggleRoles,
    Role(usize),
    Period(u32),
    Currency(u8),
    Page(u16),
    Detail(bool),
    Multi(bool),
    Refresh,
    Verify,
    Clear,
}

#[derive(Default)]
enum Recovery {
    #[default]
    None,
    Official,
    Login,
}

const NOTE_TTL_SECONDS: i64 = 5 * 60;

#[derive(Clone, Copy, PartialEq)]
enum Load {
    Normal,
    Refresh,
    Roles,
}

#[derive(Default)]
pub(crate) struct Battle {
    profile: profile::Profile,
    // 会话凭据不得写入游戏库、角色缓存或调试输出。
    session: Option<Arc<String>>,
    generation: u64,
    loading: bool,
    error: Option<String>,
    recovery: Recovery,
    // 普通战绩与「验证账号」共用窗口，原生查询的选择和加载状态相互独立。
    official: Option<Arc<crate::login::WindowSignal>>,
    warm: Option<crate::login::WarmWindow>,
    panel: bool,
    daily: bool,
    more_role: Option<usize>,
    game: Option<GameId>,
    roles: Vec<Role>,
    portraits: HashMap<usize, Arc<RenderImage>>,
    selected: Option<usize>,
    picking: bool,
    adding: bool,
    query: Query,
    bundled_index: usize,
    multi: bool,
    detail: bool,
}

impl Battle {
    pub(crate) fn close_records(&mut self) {
        self.official = None;
    }

    pub(crate) fn is_backup(&self) -> bool {
        self.session.is_none() && !self.roles.is_empty()
    }

    pub(crate) fn daily_open(&self) -> bool {
        self.daily
    }

    pub(crate) fn dismiss_flyouts(&mut self) {
        self.daily = false;
        self.picking = false;
        self.adding = false;
        self.more_role = None;
    }

    pub(crate) fn leave_panel(&mut self) {
        self.warm = None;
        self.clear_panel();
    }

    pub(crate) fn clear_panel(&mut self) {
        self.dismiss_flyouts();
        self.panel = false;
        self.error = None;
        self.recovery = Recovery::None;
    }

    // 首页只读便笺，保留工具箱上次选择的标签、月份和页码。
    fn active_query(&self, page: Page, game: Option<GameId>) -> Option<Query> {
        match page {
            Page::Battle if self.panel => Some(self.query),
            Page::Home
                if self.game == game
                    && game.is_some()
                    && (self.daily || self.selected.is_some()) =>
            {
                Some(Query::new(Tab::Notes))
            }
            _ => None,
        }
    }

    pub(crate) fn has_timed_note(&self) -> bool {
        self.game
            .and_then(|game| self.daily_note(game))
            .is_some_and(|s| s.fetched.is_some() && s.energy_recovery.is_some())
    }

    fn daily_note(&self, game: GameId) -> Option<&Snapshot> {
        let role = self.role().filter(|r| r.id.game == game)?;
        role.records.get(&Query::new(Tab::Notes))
    }

    fn record_error(&mut self, e: &anyhow::Error) {
        let (message, recovery) =
            api::verification_hint(e).unwrap_or_else(|| (e.to_string(), Recovery::None));
        self.error = Some(message);
        self.recovery = recovery;
    }

    fn dismiss_verification(&mut self) {
        if matches!(self.recovery, Recovery::Official) {
            self.error = None;
            self.recovery = Recovery::None;
        }
    }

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
        self.recovery = Recovery::None;
        self.multi = false;
        self.detail = false;
        self.bundled_index = 0;
        self.query = self
            .role()
            .map_or_else(|| Query::new(tab), |role| role.preferred(tab));
        self.error = None;
        self.picking = false;
        self.more_role = None;
    }

    fn select_role(&mut self, index: usize) {
        let Some(role) = self.roles.get(index) else {
            return;
        };
        // 和 Starward 一样，同账号下仅在下次主动打开战绩时才切换网页角色。
        let keep_window = self.game == Some(role.id.game) && self.session.is_some();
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
        if self.selected != Some(index) && !keep_window {
            self.close_records();
        }
        self.selected = Some(index);
        self.select_tab(tab);
    }

    fn enter_game(&mut self, game: GameId) {
        if self.game == Some(game) {
            return;
        }
        self.clear_panel();
        self.close_records();
        self.game = Some(game);
        self.selected = self.preferred_role(game);
        self.select_tab(Tab::Overview);
        if let Some(i) = self.selected {
            self.select_role(i);
        }
    }

    fn reset_portraits(&mut self, cx: &mut Cx) {
        self.generation = self.generation.wrapping_add(1);
        for (_, image) in self.portraits.drain() {
            cx.drop_image(image, None);
        }
    }

    fn reset(&mut self, cx: &mut Cx) {
        self.reset_portraits(cx);
        *self = Self {
            profile: std::mem::take(&mut self.profile),
            generation: self.generation,
            ..Default::default()
        };
    }

    // 接口用 month=0 查询当月汇总。按月份重新选中当月时也应复用同一缓存键。
    fn current_ledger_month(&self) -> Option<u32> {
        let latest = self.role()?.records.get(&Query::new(self.query.tab))?;
        latest.months.first().copied()
    }

    fn ledger_month(&self) -> u32 {
        if self.query.period != 0 {
            return self.query.period;
        }
        self.current_ledger_month().unwrap_or(0)
    }

    fn switch_ledger(&mut self, month: u32, currency: u8) {
        self.query = Query {
            tab: self.query.tab,
            period: if self.session.is_some()
                && currency == 0
                && self.current_ledger_month() == Some(month)
            {
                0
            } else {
                month
            },
            currency,
            page: 1,
        };
        if self.is_backup()
            && let Some(role) = self.role()
            && !role.records.contains_key(&self.query)
            && let (_, Some(page)) = role.adjacent_pages(self.query)
        {
            self.query.page = page;
        }
    }
}

impl Ninix {
    // 仅在指向战绩入口时预热。点击后由 official_records 接管进程，移开则关闭管道。
    fn hover_records(&mut self, over: bool) {
        let b = &mut self.battle;
        if !over {
            b.warm = None;
        } else if self.page == Page::Battle
            && !self.media.offline()
            && b.session.is_some()
            && b.official.is_none()
            && b.warm.is_none()
        {
            b.warm = crate::login::WarmWindow::prepare();
        }
    }

    pub(crate) fn battle_enter(&mut self, cx: &mut Cx) {
        let game = self.lib.data.selected_game();
        if self.page == Page::Home && game.is_none() {
            return;
        }
        self.battle.enter_game(game.unwrap_or(self.plan.game));
        if self.battle.error.is_none() {
            self.battle_load(Load::Normal, cx);
        }
    }

    pub(crate) fn battle_event(&mut self, event: Event, cx: &mut Cx) -> Result<()> {
        let b = &mut self.battle;
        match event {
            Event::TogglePane => {
                b.dismiss_flyouts();
                return self.media.toggle_records_pane(&self.lib.dir);
            }
            Event::Daily => {
                if b.daily {
                    b.dismiss_flyouts();
                    return Ok(());
                }
                b.enter_game(self.lib.data.selected_game().unwrap_or(self.plan.game));
                b.daily = true;
                // 自动查询出错时显示原因，等用户主动刷新或验证账号。
                if b.error.is_some() {
                    return Ok(());
                }
            }
            Event::WebLogin => {
                b.dismiss_flyouts();
                return self.web_login(cx);
            }
            Event::AddRole => {
                b.adding = !b.adding;
                b.more_role = None;
                return Ok(());
            }
            Event::Dismiss => {
                b.error = None;
                b.recovery = Recovery::None;
                return Ok(());
            }
            Event::More(i) => {
                b.more_role = (b.more_role != Some(i)).then_some(i);
                return Ok(());
            }
            Event::HideRole(i) => {
                b.hide_role(&self.lib.dir, i, cx)?;
                self.message("已从本机角色列表移除，刷新信息可恢复", false, cx);
                if self.battle.selected.is_some() {
                    self.battle_load(Load::Normal, cx);
                }
                return Ok(());
            }
            Event::RefreshRoles => {
                ensure!(!self.media.offline(), "请先在设置中开启联网更新");
                ensure!(!b.loading, "正在请求数据，请稍候");
                b.dismiss_flyouts();
                self.battle_load(Load::Roles, cx);
                return Ok(());
            }
            Event::Chronicle => {
                b.dismiss_flyouts();
                if !self.media.offline() && b.session.is_some() {
                    return self.official_records(cx);
                }
                if let Some(index) = b.selected {
                    chronicle::open(index, b.generation, cx);
                }
                return Ok(());
            }
            Event::Clear => {
                ensure!(b.is_backup(), "未打开备份");
                b.reset(cx);
                b.resume_account();
                self.battle_enter(cx);
                self.message("已关闭本地战绩备份", false, cx);
                return Ok(());
            }
            Event::ToggleRoles => {
                b.picking = !b.picking;
                b.adding = false;
                b.more_role = None;
                return Ok(());
            }
            Event::Role(i) => {
                b.remember_role(&self.lib.dir, i)?;
                b.select_role(i);
            }
            Event::SelectTab(tab) => {
                if b.panel && b.query.tab == tab && !b.picking {
                    return Ok(());
                }
                b.panel = true;
                b.select_tab(tab);
            }
            Event::Period(period) if b.query.tab.monthly() => {
                b.switch_ledger(period, b.query.currency)
            }
            Event::Period(period) if b.query.tab.bundled() => {
                b.bundled_index = period.saturating_sub(1) as usize;
                b.multi = false;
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
                ensure!(!b.loading, "正在请求战绩，请稍候");
            }
            Event::Verify => {
                b.picking = false;
                return self.official_records(cx);
            }
        }
        b.recovery = Recovery::None;
        b.error = None;
        self.battle_load(
            if matches!(event, Event::Refresh) {
                Load::Refresh
            } else {
                Load::Normal
            },
            cx,
        );
        Ok(())
    }

    fn official_records(&mut self, cx: &mut Cx) -> Result<()> {
        let b = &mut self.battle;
        ensure!(!self.media.offline(), "请先在设置中开启联网更新");
        ensure!(!self.signing_in, "请先完成米游社登录");
        ensure!(!b.is_backup(), "关闭备份后可查看在线战绩");
        let game = self.lib.data.selected_game().unwrap_or(self.plan.game);
        let selected = b.role().filter(|r| r.id.game == game);
        if let Some(window) = &b.official
            && b.game == Some(game)
        {
            window.activate(selected.map(|r| (r.id.uid.as_str(), r.name.as_str())));
            b.dismiss_verification();
            cx.notify();
            return Ok(());
        }
        let selected = selected.map(|r| (r.id.uid.clone(), r.name.clone()));
        let warm = b.warm.take();
        b.close_records();
        let session = b.session.clone();
        let dir = self.lib.dir.clone();
        let marker = Arc::new(crate::login::WindowSignal::default());
        let active = Arc::downgrade(&marker);
        let pending = active.clone();
        let (done, finished) = async_channel::bounded(1);
        std::thread::Builder::new()
            .name("official-records".into())
            .spawn(move || {
                let session = session.as_deref().map(String::as_str);
                let role = selected
                    .as_ref()
                    .map(|(id, name)| (id.as_str(), name.as_str()));
                let _ = done.try_send(crate::login::open_records(
                    &dir, game, session, role, pending, warm,
                ));
            })?;
        b.official = Some(marker);
        b.dismiss_verification();
        self.notice = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = finished.recv().await;
            let _ = this.update(cx, |app, cx| {
                let b = &mut app.battle;
                if active.strong_count() == 0 {
                    return;
                }
                b.close_records();
                if app.media.offline()
                    || app.lib.data.selected_game().unwrap_or(app.plan.game) != game
                {
                    return;
                }
                match result {
                    Ok(Ok(Some(value))) => {
                        if let Err(e) = app.battle_connect(value, true, cx) {
                            app.message(e.to_string(), true, cx);
                        }
                    }
                    Ok(Ok(None)) => (),
                    Ok(Err(error)) => app.message(crate::login::records_error(&error), true, cx),
                    Err(_) => app.message("米游社官方窗口异常退出，请重试。", true, cx),
                }
                cx.notify();
            });
        })
        .detach();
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
        b.close_records();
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

    fn battle_load(&mut self, load: Load, cx: &mut Cx) {
        let b = &mut self.battle;
        if b.loading || self.media.offline() || self.signing_in {
            return;
        }
        let (Some(session), Some(game)) = (&b.session, b.game) else {
            return;
        };
        // 进入工具箱直接使用登录时保存的角色。仅在主动刷新角色时重新请求绑定。
        let key = if load == Load::Roles {
            if self.page != Page::Battle {
                return;
            }
            b.query
        } else {
            let Some(key) = b.active_query(self.page, self.lib.data.selected_game()) else {
                return;
            };
            if b.selected.is_none() {
                b.error = Some(format!(
                    "没有可用的{}国服角色，可在角色菜单中刷新信息。",
                    game.title()
                ));
                return;
            }
            key
        };
        let ttl = if key.tab == Tab::Notes {
            NOTE_TTL_SECONDS
        } else {
            900
        };
        if load == Load::Normal
            && b.role()
                .and_then(|role| role.records.get(&key))
                .and_then(|c| c.fetched)
                .is_some_and(|time| (Local::now() - time).num_seconds() < ttl)
        {
            return;
        }
        let generation = b.generation;
        let weak = Arc::downgrade(session);
        b.loading = true;
        b.recovery = Recovery::None;
        b.error = None;
        cx.notify();
        if load == Load::Roles {
            let work = cx.background_spawn(async move {
                weak.upgrade().map(|session| api::all_roles(&session))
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
                    if b.game == Some(game) {
                        match result {
                            Some(Ok(roles)) => {
                                if let Err(e) = b.replace_roles(&app.lib.dir, game, roles, cx) {
                                    b.error = Some(e.to_string());
                                }
                            }
                            Some(Err(e)) => b.record_error(&e),
                            None => return,
                        }
                    }
                    if b.error.is_none() {
                        app.battle_load(Load::Normal, cx);
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        };
        let Some(index) = b.selected else { return };
        let role = &b.roles[index];
        let id = role.id.clone();
        let names = role.names.clone();
        let dir = self.lib.dir.join("credentials");
        let work = cx.background_spawn(async move {
            let device = crate::login::record_device(&dir).ok();
            weak.upgrade().map(|session| {
                api::record(
                    &crate::net::Official,
                    device.as_ref(),
                    &session,
                    &id,
                    key,
                    &names,
                )
            })
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                let b = &mut app.battle;
                if generation != b.generation {
                    return;
                }
                b.loading = false;
                let current = b.selected == Some(index)
                    && b.active_query(app.page, app.lib.data.selected_game()) == Some(key);
                if current && matches!(&result, Some(Err(e)) if api::is_expired(e)) {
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
                    Some(Err(e)) if current => b.record_error(&e),
                    _ => (),
                }
                // 切换标签页时串行加载。响应只写入原角色和查询对应的缓存，再加载最后选中的标签页。
                if !current {
                    app.battle_load(Load::Normal, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn battle_portrait(&self, index: usize, generation: u64, url: String, cx: &mut Cx) {
        let dir = self.lib.cache.clone();
        let work = cx.background_spawn(async move { portraits::load(&dir, &url) });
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
