#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod art;
mod cutscenes;
mod download;
mod feed;
mod game_login;
mod hoyo;
mod login;
mod media;
mod net;
mod profile;
mod store;
mod theme;
mod ui;
mod vault;
mod video;

use crate::store::GameExt as _;
use anyhow::{Context as _, Result, ensure};
use art::Art;
use gpui::{
    App, Bounds, Context, PathPromptOptions, TitlebarOptions, WindowBounds, WindowOptions, div,
    prelude::*, px, rgb, size,
};
use media::{Media, Mode};
use ninix_core::{AccountAnalysis, GameId, PityInput, analysis, beyond, rules, uigf};
use std::{
    fs::{self, File},
    path::PathBuf,
    time::{Duration, Instant},
};
use store::Library;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    Home,
    Games,
    Background,
    Album,
    Battle,
    Ledger,
    Beyond,
    Gacha,
    Tools,
    Settings,
}

#[derive(Clone, Copy, Debug)]
enum Pick {
    Game,
    History(ninix_hoyo_sdk::gacha::History),
    Folder,
    Import,
    Beyond,
    Battle,
    Wallpaper,
}

enum Import {
    Battle(ui::battle::Backup),
    Wishes(ninix_storage::Updates),
}

impl Import {
    fn read(path: PathBuf, only_odes: bool, db: &ninix_storage::Database) -> Result<Self> {
        let text = fs::read_to_string(path).context("读取记录文件失败")?;
        let doc: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .context("文件不是有效的 JSON")?;
        if !only_odes && doc["roles"].is_array() {
            ensure!(text.len() <= 16 * 1024 * 1024, "战绩文件不能超过 16 MiB");
            return ui::battle::Backup::parse(&doc).map(Self::Battle);
        }
        let odes = if only_odes || beyond::has_beyond(&doc) {
            beyond::parse_document(&doc)?
        } else {
            Vec::new()
        };
        let accounts = if only_odes || beyond::only_beyond(&doc) {
            Vec::new()
        } else {
            uigf::parse_document_for_merge(&doc)?
        };
        ensure!(!accounts.is_empty() || !odes.is_empty(), "文件中没有账号");
        Ok(Self::Wishes(db.import(accounts, odes)?))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Connect {
    Battle,
    Ledger,
    Gacha,
    Beyond,
}

#[derive(Clone, Copy, Debug)]
enum Counter {
    Pity,
    Budget,
    Copies,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    App,
    Games,
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Download(ui::downloads::Event),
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

struct Ninix {
    downloads: ui::downloads::Downloads,
    lib: Library,
    storage: ui::storage::Storage,
    imports: std::collections::VecDeque<(PathBuf, bool)>,
    _lock: File,
    page: Page,
    menu: Option<Menu>,
    game_strip_start: Option<usize>,
    game_list_scroll: gpui::UniformListScrollHandle,
    hovered: Option<ui::motion::Hot>,
    theme_transition: Option<theme::Transition>,
    art: Art,
    art_version: u64,
    media: Media,
    album: ui::album::Album,
    gacha_view: ui::gacha::GachaView,
    battle: ui::battle::Battle,
    ledger: ui::ledger::Ledger,
    wish: ui::wish::Wish,
    game_settings: Option<ui::game_settings::Dialog>,
    prompt: Option<ui::connect::Prompt>,
    signing_in: bool,
    stats: Vec<AccountAnalysis>,
    account: usize,
    pool: usize,
    history: usize,
    plan: PityInput,
    plans: std::collections::HashMap<GameId, PityInput>,
    removing: Option<usize>,
    notice: Option<(String, bool)>,
    notice_id: u64,
}

fn fresh_plan(game: GameId) -> PityInput {
    PityInput {
        game,
        pool_code: rules::default_target_pool(game).code.into(),
        current_pity: 0,
        guaranteed: false,
        pulls_available: 0,
        target_copies: 1,
    }
}

impl Ninix {
    fn open(cx: &mut App) -> Result<Option<Self>> {
        let dir = if let Some(root) = profile::override_root() {
            std::path::absolute(root)?.join("data")
        } else {
            let locations = profile::Locations::detect()?;
            let Some(dir) = locations.configured()? else {
                ui::storage::Chooser::open(locations, cx)?;
                return Ok(None);
            };
            dir
        };
        Self::open_at(dir).map(Some)
    }

    fn open_at(dir: PathBuf) -> Result<Self> {
        profile::prepare(&dir)?;
        // 锁定数据目录，避免两个窗口各自保存游戏库时相互覆盖。
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("session.lock"))?;
        lock.try_lock()
            .context("数据目录已被占用，请检查 Ninix 是否正在运行")?;
        let mut lib = Library::open(dir)?;
        let downloads = ui::downloads::Downloads::open(&lib.db)?;
        if lib.data.games.is_empty() {
            lib.data.preview = Some(downloads.initial_game());
        }
        let stats = analysis::analyses(&lib.data.accounts);
        let initial = lib
            .data
            .selected_game()
            .or_else(|| stats.first().map(|a| a.game))
            .unwrap_or(GameId::Genshin);
        let gacha_view = ui::gacha::GachaView::open(&lib.dir);
        let (battle, notice) = match ui::battle::Battle::restore(&lib.dir) {
            Ok(state) => (state, None),
            Err(_) => (
                Default::default(),
                Some((
                    "没能还原米游社登录。请用原 Windows 账户打开或重新登录。".into(),
                    true,
                )),
            ),
        };
        let art = Art::builtin(lib.data.selected_game());
        let media = Media::open(&lib.dir);
        media.ui_theme().apply();
        let mut app = Self {
            downloads,
            storage: Default::default(),
            imports: Default::default(),
            lib,
            _lock: lock,
            page: Page::Home,
            menu: None,
            game_strip_start: None,
            game_list_scroll: gpui::UniformListScrollHandle::new(),
            hovered: None,
            theme_transition: None,
            art,
            art_version: 0,
            media,
            album: Default::default(),
            gacha_view,
            battle,
            ledger: Default::default(),
            wish: Default::default(),
            game_settings: None,
            prompt: None,
            signing_in: false,
            stats,
            account: usize::MAX,
            pool: 0,
            history: 0,
            plan: fresh_plan(initial),
            plans: Default::default(),
            removing: None,
            notice,
            notice_id: 0,
        };
        app.select_home_account();
        Ok(app)
    }

    fn switch_plan(&mut self, game: GameId) {
        if game != self.plan.game {
            if self.lib.data.selected_game().is_none() {
                self.battle.close_records();
            }
            let next = self.plans.remove(&game).unwrap_or_else(|| fresh_plan(game));
            self.plans
                .insert(self.plan.game, std::mem::replace(&mut self.plan, next));
        }
    }

    fn follow_game(&mut self, cx: &mut Context<Self>) {
        self.game_settings = None;
        self.game_strip_start = None;
        self.hovered = None;
        self.battle.close_records();
        self.wish.cancel();
        let current = self.lib.data.selected_game();
        if let Some(game) = current {
            self.switch_plan(game);
        }
        self.select_home_account();
        self.enter_game(cx);
    }

    fn enter_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.game_settings = None;
        self.menu = None;
        self.battle.close_profile();
        if self.page == Page::Battle && page != self.page {
            self.battle.leave_panel();
        } else if self.page != page {
            self.battle.clear_panel();
        }
        if self.page == Page::Gacha && page != Page::Gacha {
            self.gacha_leave(cx);
        }
        if self.page == Page::Beyond && page != Page::Beyond {
            self.wish.cancel();
        }
        if self.page == Page::Album && page != Page::Album {
            self.album_leave(cx);
        }
        if self.page != page {
            self.notice = None;
            self.hovered = self.hovered.filter(|hot| *hot == ui::motion::Hot::Sidebar);
        }
        // 返回首页后立即让出游戏竖栏的点击区域。
        if page == Page::Home {
            self.hovered = None;
        }
        self.page = page;
        self.game_strip_start = None;
        self.downloads.close_dialog();
        match page {
            Page::Settings => self.storage_enter(cx),
            Page::Album => self.album_refresh(cx),
            Page::Gacha => self.gacha_enter(cx),
            Page::Battle => self.battle_enter(cx),
            Page::Ledger => self.ledger_enter(cx),
            Page::Beyond => self.beyond_enter(cx),
            _ => (),
        }
    }

    fn message(&mut self, text: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.notice = Some((text.into(), error));
        self.notice_id += 1;
        let id = self.notice_id;
        cx.notify();
        if !error {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(4)).await;
                let _ = this.update(cx, |app, cx| {
                    if app.notice_id == id {
                        app.notice = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    fn dispatch(&mut self, action: Action, cx: &mut Context<Self>) {
        if let Err(error) = self.act(action, cx) {
            self.message(format!("{error:#}"), true, cx);
        }
        self.sync_playback(cx);
        cx.notify();
    }

    fn act(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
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
            Action::Download(event) => self.download_event(event, cx)?,
            Action::GameSettings(event) => self.game_settings_event(event, cx)?,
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
                    self.downloads.pause();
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
            Action::Launch(i) => {
                if let Some(game) = self.lib.data.games.get(i) {
                    ensure!(
                        !self.downloads.blocks(&game.path),
                        "请先完成当前游戏的下载任务"
                    );
                }
                let login = self.battle.game_login(
                    &self.lib.dir,
                    self.lib.data.games.get(i),
                    self.media.offline(),
                )?;
                let launch = match login {
                    Some(login) => self.lib.launch_with_login(i, login)?,
                    None => self.lib.launch(i)?,
                };
                self.hovered = None;
                self.notice = None;
                cx.spawn(async move |this, cx| {
                    let outcome = launch.wait().await;
                    let _ = this.update(cx, |app, cx| {
                        let tracking = app.lib.active();
                        match app.lib.finish_launch(outcome) {
                            Ok(save) => Self::watch_save(save, cx),
                            Err(e) => app.message(format!("{e:#}"), true, cx),
                        }
                        // 即使保存启动记录失败，已经启动的游戏仍需计时。
                        if !tracking && app.lib.active() {
                            app.track(cx);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Action::Reveal(i) => {
                if let Some(game) = self.lib.data.games.get(i) {
                    cx.reveal_path(&game.path);
                }
            }
            Action::Remove(i) => self.removing = Some(i),
            Action::Confirm(i) => {
                let changed = self.lib.data.preview.is_none() && self.lib.data.selected == i;
                self.lib.remove(i)?;
                if changed {
                    if self.lib.data.games.is_empty() {
                        self.lib.data.preview = Some(self.downloads.initial_game());
                    }
                    self.follow_game(cx);
                }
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

    fn watch_save(save: store::PendingSave, cx: &Context<Self>) {
        cx.spawn(async move |this, cx| {
            if let Err(e) = save.wait().await {
                let _ = this.update(cx, |app, cx| {
                    app.message(format!("游玩记录保存失败 · {e:#}"), true, cx);
                });
            }
        })
        .detach();
    }

    fn track(&self, cx: &Context<Self>) {
        // 只跟踪已启动的子进程，无需扫描系统进程。最后一款游戏退出后停止计时和定期重绘。
        cx.spawn(async move |this, cx| {
            loop {
                // Windows 定时器可能略早唤醒，越过整秒边界再更新按秒取整的计时器。
                let due = Instant::now() + Duration::from_secs(1);
                while let Some(delay) = due.checked_duration_since(Instant::now()) {
                    cx.background_executor()
                        .timer(delay.max(Duration::from_millis(1)))
                        .await;
                }
                let active = this.update(cx, |app, cx| {
                    match app.lib.tick() {
                        Ok(Some(save)) => Self::watch_save(save, cx),
                        Err(e) => app.message(format!("{e:#}"), true, cx),
                        Ok(None) => (),
                    }
                    cx.notify();
                    app.lib.active()
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn pick(&self, kind: Pick, cx: &Context<Self>) {
        let folder = matches!(kind, Pick::Folder);
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: Some(
                match kind {
                    Pick::Game => "添加游戏",
                    Pick::History(_) => "选择游戏主程序",
                    Pick::Folder => "扫描游戏目录",
                    Pick::Import => "导入抽卡记录",
                    Pick::Battle => "导入战绩备份",
                    Pick::Beyond => "导入千星奇域颂愿",
                    Pick::Wallpaper => "选用图片或视频",
                }
                .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let answer = receiver.await;
            let _ = this.update(cx, |app, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        app.load(kind, path, cx);
                    }
                }
                Ok(Ok(None)) => (),
                Ok(Err(e)) => app.message(format!("{e:#}"), true, cx),
                Err(_) => app.message("文件选择窗口意外关闭", true, cx),
            });
        })
        .detach();
    }

    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.prompt.is_some() || self.game_settings.is_some() {
            return;
        }
        let kind = if path.is_dir() {
            if self.downloads.choosing_folder() {
                if let Err(e) = self.download_folder(&path, cx) {
                    self.message(format!("{e:#}"), true, cx);
                }
                cx.notify();
                return;
            }
            Pick::Folder
        } else {
            match path
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "exe" => Pick::Game,
                "json" => Pick::Import,
                "png" | "jpg" | "jpeg" | "webp" | "mp4" | "webm" => Pick::Wallpaper,
                _ => {
                    return self.message(
                        "支持游戏目录、EXE、抽卡 JSON、图片和 MP4 / WebM 视频",
                        true,
                        cx,
                    );
                }
            }
        };
        self.load(kind, path, cx);
    }

    fn load(&mut self, kind: Pick, path: PathBuf, cx: &mut Context<Self>) {
        match kind {
            Pick::History(history) => {
                if let Err(error) = self.add_history_game(history, path, cx) {
                    self.message(error.to_string(), true, cx);
                }
                self.sync_playback(cx);
                cx.notify();
            }
            Pick::Folder => {
                let scan = cx.background_spawn(async move { store::discover(&path) });
                cx.spawn(async move |this, cx| {
                    let paths = scan.await;
                    let _ = this.update(cx, |app, cx| {
                        let result = paths.and_then(|paths| {
                            let count = paths.len();
                            let was_empty = app.lib.data.games.is_empty();
                            let added = app.lib.add_folder(paths)?;
                            let preview = app.lib.data.preview;
                            if let Some(i) = app
                                .lib
                                .data
                                .games
                                .iter()
                                .position(|g| preview.is_some() && g.product() == preview)
                            {
                                app.act(Action::ChangeGame(i), cx)?;
                            } else if was_empty && added != 0 {
                                app.lib.data.preview = None;
                                app.follow_game(cx);
                            }
                            app.enter_page(Page::Games, cx);
                            app.sync_playback(cx);
                            Ok(format!("识别到 {count} 款游戏，新增 {added} 款"))
                        });
                        match result {
                            Ok(summary) => app.message(summary, false, cx),
                            Err(e) => app.message(format!("扫描失败 · {e:#}"), true, cx),
                        }
                    });
                })
                .detach();
            }
            Pick::Game => match self.lib.add(path) {
                Ok(_) => {
                    self.enter_page(Page::Home, cx);
                    self.follow_game(cx);
                    cx.notify();
                }
                Err(e) => self.message(format!("{e:#}"), true, cx),
            },
            Pick::Wallpaper => self.pick_wallpaper(path, cx),
            Pick::Battle => self.battle_import(path, cx),
            Pick::Import | Pick::Beyond => {
                self.imports.push_back((path, matches!(kind, Pick::Beyond)));
                if self.imports.len() == 1 {
                    self.next_import(cx);
                }
            }
        }
    }

    fn next_import(&mut self, cx: &mut Context<Self>) {
        let Some((path, only_odes)) = self.imports.front().cloned() else {
            return;
        };
        self.wish.cancel();
        let db = self.lib.db.clone();
        let work = cx.background_spawn(async move { Import::read(path, only_odes, &db) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                app.imports.pop_front();
                if let Err(e) = result.and_then(|import| app.apply_import(import, cx)) {
                    app.message(format!("导入失败 · {e:#}"), true, cx);
                }
                app.sync_playback(cx);
                app.next_import(cx);
            });
        })
        .detach();
    }

    fn apply_import(&mut self, import: Import, cx: &mut Context<Self>) -> Result<()> {
        let updates = match import {
            Import::Battle(backup) => {
                self.show_battle_backup(backup, cx);
                return Ok(());
            }
            Import::Wishes(updates) => updates,
        };
        let mut messages = Vec::new();
        let regular = updates.gacha.is_some();
        if let Some(update) = updates.gacha {
            messages.push(self.apply_gacha(update, false, cx)?);
        }
        if let Some(update) = updates.beyond {
            messages.push(self.apply_odes(update));
        }
        self.enter_page(if regular { Page::Gacha } else { Page::Beyond }, cx);
        self.message(messages.join(" · "), false, cx);
        Ok(())
    }

    fn export(&self, cx: &Context<Self>) -> Result<()> {
        self.gacha_analysis().context("请先读取抽卡记录")?;
        let account = self.gacha_account().context("请先导入记录")?;
        let json = serde_json::to_vec_pretty(&uigf::export_v4(account)?)?;
        let dir = dirs::document_dir().unwrap_or_else(|| self.lib.dir.clone());
        let name = format!(
            "UIGF-{}-{}.json",
            account.game.key(),
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let receiver = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(path))) => {
                    cx.background_spawn(async move { store::write_export(path, &json) })
                        .await
                }
                Ok(Ok(None)) => return,
                Ok(Err(e)) => Err(e),
                Err(e) => Err(e.into()),
            };
            let _ = this.update(cx, |app, cx| match result {
                Ok(()) => app.message("已导出当前账号的 UIGF 记录", false, cx),
                Err(e) => app.message(format!("导出失败 · {e:#}"), true, cx),
            });
        })
        .detach();
        Ok(())
    }
}

struct StartupError(String);
impl Render for StartupError {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .p_8()
            .bg(rgb(theme::colors().background))
            .text_color(rgb(theme::colors().text))
            .child(self.0.clone())
    }
}

fn main() {
    gpui_platform::application()
        .with_assets(art::Assets)
        .run(|cx: &mut App| {
            cx.set_reduce_motion(ui::motion::reduced());
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            match Ninix::open(cx) {
                Ok(Some(app)) => open_main(app, cx).detach_and_log_err(cx),
                Ok(None) => (),
                Err(e) => {
                    let bounds = Bounds::centered(None, size(px(540.), px(208.)), cx);
                    cx.open_window(
                        WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(bounds)),
                            ..Default::default()
                        },
                        move |_, cx| {
                            cx.new(|_| StartupError(format!("Ninix 无法打开本地数据。\n{e:#}")))
                        },
                    )
                    .detach_and_log_err(cx);
                }
            }
        });
}

fn open_main(
    mut app: Ninix,
    cx: &mut App,
) -> gpui::Task<Result<gpui::WindowHandle<ui::MainWindow>>> {
    let mut window_size = size(px(1184.), px(668.));
    if let Some(display) = cx.primary_display() {
        let screen = display.visible_bounds().size;
        window_size.width = window_size.width.min(screen.width - px(30.));
        window_size.height = window_size.height.min(screen.height - px(30.));
    }
    let bounds = Bounds::centered(None, window_size, cx);
    let task = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(960.), px(620.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Ninix".into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            app_owns_titlebar_drag: true,
            ..Default::default()
        },
        |window, cx| {
            let content = cx.new(|cx| {
                app.setup_media(window, cx);
                app.profile_avatar(cx);
                // 启动器未运行时，资源管理器会将拖入的文件路径作为启动参数传入。
                // 游戏路径仅用于添加游戏，仍需用户另行点击才能启动。
                for path in std::env::args_os().skip(1) {
                    if let Ok(absolute) = std::path::absolute(path) {
                        app.open_path(absolute, cx);
                    }
                }
                app
            });
            cx.new(|_| ui::MainWindow(content))
        },
    );
    cx.activate(true);
    task
}
