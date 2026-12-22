//! 窗口动作入口。先关闭与本次操作互斥的弹层，再交给对应功能处理。
use crate::{
    GameId, Ninix, Page, Pick, PityInput, fresh_plan, media::Mode, rules, store::GameExt as _,
    theme, ui,
};
use anyhow::{Context as _, Result, ensure};
use gpui::Context;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Connect {
    Battle,
    Ledger,
    Gacha,
    Beyond,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Counter {
    Pity,
    Budget,
    Copies,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    App,
    Games,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Action {
    Discover(ui::discovery::Event),
    Library(ui::library::Event),
    Playtime(ui::playtime::Event),
    Download(ui::downloads::Event),
    Update(ui::updates::Event),
    GameSettings(ui::game_settings::Event),
    Menu(Menu),
    Profile(ui::battle::ProfileEvent),
    Go(Page),
    Album(ui::album::Event),
    Gacha(ui::gacha::Event),
    Battle(ui::battle::Event),
    Ledger(ui::ledger::Event),
    Wish(ui::wish::Event),
    Connect(Connect),
    Prompt(ui::connect::Event),
    ChangeGame(usize),
    Preview(ninix_hoyo_sdk::catalog::LauncherGame),
    BrowseGames(usize),
    Mode(Mode),
    Background(usize),
    Theme(theme::Theme),
    News(&'static str),
    Slide(usize),
    OpenSlide(usize),
    OpenPost(usize),
    Shortcut(usize),
    Refresh,
    Offline,
    CloseToTray(bool),
    HideToTray,
    ExpandNews,
    ToggleNews,
    Pick(Pick),
    ResetArt,
    Select(usize),
    Launch(usize),
    Reveal(usize),
    Remove(usize),
    Confirm(usize),
    Cancel,
    Dismiss,
    DataDir,
    Storage(ui::storage::Event),
    Standard,
    Account(usize),
    Pool(usize),
    History(usize),
    Export,
    PlanFromPool,
    Game(GameId),
    Banner(&'static str),
    Guarantee,
    Adjust(Counter, i32),
    ResetPlan,
}

impl Ninix {
    pub(super) fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        if let Err(error) = self.act(action, cx) {
            self.message(format!("{error:#}"), true, cx);
        }
        self.sync_playback(cx);
        cx.notify();
    }

    pub(super) fn act(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
        if !matches!(action, Action::Menu(_)) {
            self.menu = None;
        }
        if !matches!(action, Action::Profile(_)) {
            self.battle.close_profile();
        }
        if !matches!(action, Action::Battle(_) | Action::Dismiss) {
            self.battle.dismiss_flyouts();
        }
        if !matches!(action, Action::Remove(_)) {
            self.removing = None;
        }
        match action {
            Action::Menu(menu) => {
                self.menu = (self.menu != Some(menu)).then_some(menu);
                if self.menu == Some(Menu::Games) {
                    self.reveal_selected_game();
                }
            }
            Action::Profile(event) => self.profile_event(event, cx)?,
            Action::Library(event) => self.library_event(event, cx)?,
            Action::Playtime(event) => self.playtime_event(event, cx)?,
            Action::Discover(event) => self.discovery_event(event, cx),
            Action::Download(event) => self.download_event(event, cx)?,
            Action::Update(event) => self.update_event(event, cx)?,
            Action::GameSettings(event) => self.game_settings_event(event, cx)?,
            Action::HideToTray => self.tray.minimize(true),
            Action::CloseToTray(enabled) => {
                ensure!(self.tray.configure(enabled), "系统托盘暂不可用");
                if let Err(e) = self.media.set_close_to_tray(&self.lib.dir, enabled) {
                    self.tray.configure(self.media.close_to_tray());
                    return Err(e);
                }
            }
            Action::Go(page) => self.enter_page(page, cx),
            Action::Album(event) => self.album_event(event, cx)?,
            Action::Gacha(event) => self.gacha_event(event, cx)?,
            Action::Battle(event) => self.battle_event(event, cx)?,
            Action::Ledger(event) => self.ledger_event(event, cx)?,
            Action::Wish(event) => self.wish_event(event, cx)?,
            Action::Connect(kind) => self.start_prompt(kind, cx),
            Action::Prompt(event) => self.prompt_event(event, cx)?,
            Action::Pick(kind) => self.pick(kind, cx),
            Action::Mode(mode) => self.choose_mode(mode, cx)?,
            Action::Background(index) => self.choose_background(index, cx)?,
            Action::Theme(theme) => {
                if theme == self.media.ui_theme() {
                    return Ok(());
                }
                self.media
                    .set_ui_theme(&self.lib.dir, theme)
                    .context("无法保存主题")?;
                if cx.reduce_motion() {
                    self.theme_transition = None;
                    theme.apply();
                    cx.refresh_windows();
                } else {
                    self.theme_transition = Some(theme::Transition::begin());
                }
            }
            Action::News(category) => self.media.category = category,
            Action::Slide(index) => self.select_slide(index),
            Action::OpenSlide(_) | Action::OpenPost(_) | Action::Shortcut(_) => {
                self.open_news_link(action, cx)?
            }
            Action::Refresh => self.refresh_feed(true, cx),
            Action::Offline => {
                self.toggle_offline(cx)?;
                if self.media.offline() {
                    self.downloads.pause_offline();
                    self.updates.offline();
                }
                self.wish.cancel();
                self.battle.cancel_pending();
                if !self.media.offline() {
                    self.profile_avatar(cx);
                    if self.page == Page::Gacha {
                        self.gacha_enter(cx);
                    }
                }
            }
            Action::ExpandNews => self.media.expanded = !self.media.expanded,
            Action::ToggleNews => self.media.toggle_news(&self.lib.dir)?,
            Action::ResetArt => {
                self.lib.set_cover(None)?;
                self.choose_mode(Mode::Video, cx)?;
                self.message("已恢复默认背景", false, cx);
            }
            Action::BrowseGames(first) => {
                self.game_strip_start = Some(first);
                self.hovered = None;
            }
            Action::Preview(game) => {
                if let Some(i) = self
                    .lib
                    .data
                    .games
                    .iter()
                    .position(|g| g.product() == Some(game))
                {
                    return self.act(Action::ChangeGame(i), cx);
                }
                if self.lib.data.preview != Some(game) {
                    self.lib.data.preview = Some(game);
                    self.gacha_preview();
                    self.follow_game(cx);
                    self.enter_page(self.page, cx);
                }
            }
            Action::Select(i) | Action::ChangeGame(i) => {
                self.game_strip_start = None;
                ensure!(i < self.lib.data.games.len(), "游戏已移除");
                let last = self.lib.data.selected;
                self.lib.data.selected = i;
                if let Err(e) = self.lib.save() {
                    self.lib.data.selected = last;
                    return Err(e);
                }
                let changed = self.lib.data.preview.take().is_some() || last != i;
                if changed {
                    self.follow_game(cx);
                }
                if matches!(action, Action::Select(_)) {
                    self.enter_page(Page::Home, cx);
                } else if changed {
                    self.enter_page(self.page, cx);
                }
            }
            Action::Launch(i) => self.launch_game(i, None, cx)?,
            Action::Reveal(i) => {
                if let Some(game) = self.lib.data.games.get(i) {
                    cx.reveal_path(&game.path);
                }
            }
            Action::Remove(i) => self.removing = Some(i),
            Action::Confirm(i) => {
                let changed = self.lib.data.preview.is_none() && self.lib.data.selected == i;
                let path = self
                    .lib
                    .data
                    .games
                    .get(i)
                    .context("游戏不存在")?
                    .path
                    .clone();
                self.lib.remove(i)?;
                self.refresh_installations(cx);
                if changed {
                    if self.lib.data.games.is_empty() {
                        self.lib.data.preview = Some(self.downloads.initial_game());
                    }
                    self.follow_game(cx);
                }
                crate::launch_options::Options::default()
                    .save(&self.lib.dir, &path)
                    .context("已从游戏库移除，但未能清除该安装的启动设置")?;
                self.message("已从游戏库移除，本地文件保留", false, cx);
            }
            Action::Cancel => (),
            Action::Dismiss => self.notice = None,
            Action::Storage(event) => self.storage_event(event, cx)?,
            Action::DataDir => cx.open_with_system(&self.lib.dir),
            Action::Standard => cx.open_url("https://uigf.org"),
            Action::Account(i) => self.gacha_select(i, cx)?,
            Action::Pool(i) => {
                self.pool = i;
                self.history = 0;
            }
            Action::History(i) => self.history = i,
            Action::Export => self.export(cx)?,
            Action::PlanFromPool => {
                let account = self.gacha_analysis().context("请先选择账号")?;
                let pool = account.pools.get(self.pool).context("请先选择卡池")?;
                ensure!(
                    rules::rule_for(account.game, &pool.pool).is_some_and(|r| r.targetable),
                    "该卡池不支持限定规划"
                );
                ensure!(
                    pool.unknown_ranks == 0 && pool.current_pity < pool.hard_pity as usize,
                    "垫抽数不可靠，请核对记录"
                );
                let (game, code, pity) =
                    (account.game, pool.pool.clone(), pool.current_pity as u32);
                self.switch_plan(game);
                self.plan = PityInput {
                    pool_code: code,
                    current_pity: pity,
                    pulls_available: self.plan.pulls_available,
                    ..fresh_plan(game)
                };
                self.enter_page(Page::Tools, cx);
                self.message(
                    "已带入当前卡池的垫抽数，请自行确认下次是否必出目标",
                    false,
                    cx,
                );
            }
            Action::Game(game) => self.switch_plan(game),
            Action::Banner(code) => {
                if self.plan.pool_code != code {
                    self.plan.pool_code = code.into();
                    self.plan.current_pity = 0;
                    self.plan.guaranteed = false;
                }
            }
            Action::Guarantee => self.plan.guaranteed = !self.plan.guaranteed,
            Action::Adjust(counter, by) => {
                let hard = rules::hard_pity(self.plan.game, &self.plan.pool_code);
                let (field, low, high) = match counter {
                    Counter::Pity => (&mut self.plan.current_pity, 0, hard.saturating_sub(1)),
                    Counter::Budget => (&mut self.plan.pulls_available, 0, 99_999),
                    Counter::Copies => (&mut self.plan.target_copies, 1, 99),
                };
                *field = field.saturating_add_signed(by).clamp(low, high);
            }
            Action::ResetPlan => self.plan = fresh_plan(self.plan.game),
        }
        Ok(())
    }
}
