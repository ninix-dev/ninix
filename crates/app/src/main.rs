#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Ninix 桌面入口。主实体保存窗口状态，模块按用户操作、文件导入和游戏进程分工。

mod actions;
mod art;
mod cutscenes;
mod download;
mod feed;
mod files;
mod game_login;
mod hoyo;
#[path = "../../install_state.rs"]
mod install_state;
mod instance;
mod launch_options;
mod login;
mod media;
mod net;
mod play;
mod profile;
mod shortcut;
mod store;
mod theme;
mod tray;
mod ui;
mod vault;
mod video;

use actions::{Action, Connect, Counter, Menu};
use anyhow::{Context as _, Result};
use art::Art;
use files::Pick;
use gpui::{
    App, Bounds, Context, TitlebarOptions, WindowBounds, WindowOptions, div, prelude::*, px, rgb,
    size,
};
use media::Media;
use ninix_core::{AccountAnalysis, GameId, PityInput, analysis, rules};
use std::{fs::File, path::PathBuf, time::Duration};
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

struct Ninix {
    updates: ui::updates::Updates,
    downloads: ui::downloads::Downloads,
    tray: tray::Tray,
    discovery: Option<ui::discovery::Dialog>,
    installs: ui::library::State,
    lib: Library,
    storage: ui::storage::Storage,
    imports: std::collections::VecDeque<(PathBuf, bool)>,
    _lock: File,
    page: Page,
    menu: Option<Menu>,
    game_strip_start: Option<usize>,
    game_rail: ui::RailState,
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
    playtime: Option<ui::playtime::Dialog>,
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

/// 将锁、数据库读取和记录统计放在同一阶段，首次启动时可以在后台完成。
struct StartupLibrary {
    lib: Library,
    lock: File,
    stats: Vec<AccountAnalysis>,
}

impl StartupLibrary {
    fn load(dir: PathBuf) -> Result<Self> {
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
        let lib = Library::open(dir)?;
        let stats = analysis::analyses(&lib.data.accounts);
        Ok(Self { lib, lock, stats })
    }
}

impl Ninix {
    fn open(cx: &mut App) -> Result<Option<Self>> {
        let dir = if let Some(root) = profile::override_root() {
            std::path::absolute(root)?.join("data")
        } else {
            let locations = profile::Locations::detect()?;
            let Some(dir) = locations.configured()? else {
                ui::welcome::Welcome::open(locations, cx);
                return Ok(None);
            };
            dir
        };
        let args = std::env::args_os().skip(1).collect::<Vec<_>>();
        let request = instance::request(&args)?;
        match Self::open_at(dir.clone()) {
            Ok(app) => Ok(Some(app)),
            Err(e)
                if matches!(
                    e.downcast_ref::<std::fs::TryLockError>(),
                    Some(std::fs::TryLockError::WouldBlock)
                ) =>
            {
                let id = request.context("Ninix 已打开，请将文件拖入已有窗口导入")?;
                instance::forward(&dir, id)?;
                cx.quit();
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    fn open_at(dir: PathBuf) -> Result<Self> {
        Self::from_library(StartupLibrary::load(dir)?)
    }

    fn from_library(startup: StartupLibrary) -> Result<Self> {
        let StartupLibrary {
            mut lib,
            lock,
            stats,
        } = startup;
        let downloads = ui::downloads::Downloads::open(&lib.db)?;
        if lib.data.games.is_empty() {
            lib.data.preview = Some(downloads.initial_game());
        }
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
        downloads.bandwidth.set_limit(media.tuning().limit_kib);
        let mut app = Self {
            updates: Default::default(),
            downloads,
            tray: Default::default(),
            discovery: None,
            installs: ui::library::State::open(&lib.dir),
            storage: Default::default(),
            imports: Default::default(),
            lib,
            _lock: lock,
            page: Page::Home,
            menu: None,
            game_strip_start: None,
            game_rail: Default::default(),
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
            playtime: None,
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
        self.playtime = None;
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
        self.playtime = None;
        self.installs.dialog = None;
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
        self.page = page;
        self.game_strip_start = None;
        self.downloads.close_dialog();
        match page {
            Page::Games => self.refresh_installations(cx),
            Page::Settings => self.storage_enter(cx),
            Page::Album => self.album_refresh(cx),
            Page::Gacha => self.gacha_enter(cx),
            Page::Home | Page::Battle => self.battle_enter(cx),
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
                Ok(Some(app)) => open_main(app, false, cx).detach_and_log_err(cx),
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
    first_run: bool,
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
        move |window, cx| {
            let content = cx.new(|cx| {
                app.tray = tray::Tray::attach(window, app.media.close_to_tray());
                app.setup_media(window, cx);
                app.listen_for_shortcuts(cx);
                app.check_launcher_on_start(cx);
                app.refresh_installations(cx);
                app.profile_avatar(cx);
                // 只在欢迎页交接的首次空库主页启动。显式打开文件时优先完成用户指定的操作。
                if first_run && app.lib.data.games.is_empty() && std::env::args_os().len() == 1 {
                    app.find_installed_games(cx);
                }
                // 启动器未运行时，资源管理器会将拖入的文件路径作为启动参数传入。
                // 游戏路径仅用于添加游戏，仍需用户另行点击才能启动。
                let args = std::env::args_os().skip(1).collect::<Vec<_>>();
                match instance::request(&args) {
                    Ok(Some(0)) => (),
                    Ok(Some(id)) => app.launch_shortcut(id, cx),
                    Ok(None) => {
                        for path in args {
                            if let Ok(absolute) = std::path::absolute(path) {
                                app.open_path(absolute, cx);
                            }
                        }
                    }
                    Err(e) => app.message(e.to_string(), true, cx),
                }
                app
            });
            cx.new(|_| ui::MainWindow(content))
        },
    );
    cx.activate(true);
    task
}
