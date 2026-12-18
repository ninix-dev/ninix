//! 管理当前游戏的官方内容、本地背景和视频解码器。
use crate::{
    Action, Art, Ninix, Page,
    art::Overlay,
    feed::{self, Feed},
    store,
    theme::Theme,
    video,
};
use anyhow::{Result, ensure};
use gpui::{AppContext as _, Context, Window};
use ninix_core::GameId;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Video,
    Picture,
    Local,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Preferences {
    #[serde(default)]
    modes: HashMap<PathBuf, Mode>,
    #[serde(default)]
    offline: bool,
    #[serde(default)]
    theme: Theme,
}

#[derive(Default)]
pub struct Media {
    prefs: Preferences,
    pub feeds: HashMap<GameId, Feed>,
    pub refreshing: HashSet<GameId>,
    checked: HashMap<GameId, Instant>,
    pub failed: HashSet<GameId>,
    pub downloading: HashSet<GameId>,
    pub category: &'static str,
    pub slide: usize,
    pub expanded: bool,
    last_slide: Option<Instant>,
    pub poster: Option<PathBuf>,
    pub frame: Option<Art>,
    pub overlay: Option<Overlay>,
    theme: Option<PathBuf>,
    player: Option<video::Player>,
    movie: Option<PathBuf>,
    playing: Option<PathBuf>,
    pub movie_error: Option<String>,
    visible: bool,
    video_size: u32,
    session: u64,
    selection: u64,
}

impl Media {
    pub fn open(dir: &Path) -> Self {
        let prefs = fs::read(dir.join("appearance.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        Self {
            prefs,
            visible: true,
            category: "活动",
            ..Self::default()
        }
    }
    pub fn offline(&self) -> bool {
        self.prefs.offline
    }
    pub fn ui_theme(&self) -> Theme {
        self.prefs.theme
    }
    pub fn set_ui_theme(&mut self, dir: &Path, theme: Theme) -> Result<()> {
        if self.ui_theme() != theme {
            self.save(
                dir,
                Preferences {
                    theme,
                    ..self.prefs.clone()
                },
            )?;
        }
        Ok(())
    }
    fn save(&mut self, dir: &Path, next: Preferences) -> Result<()> {
        store::replace_file(&dir.join("appearance.json"), &serde_json::to_vec(&next)?)?;
        self.prefs = next;
        Ok(())
    }
}

fn is_movie(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("mp4") || x.eq_ignore_ascii_case("webm"))
}

impl Ninix {
    pub fn current_feed(&self) -> Option<&Feed> {
        self.media.feeds.get(&self.lib.data.selected_game()?)
    }
    pub fn mode(&self) -> Mode {
        let data = &self.lib.data;
        if let Some(game) = data.games.get(data.selected)
            && let Some(mode) = self.media.prefs.modes.get(&game.path)
            && (*mode != Mode::Local || data.cover().is_some())
        {
            return *mode;
        }
        if data.cover().is_some() {
            Mode::Local
        } else {
            Mode::Video
        }
    }
    fn video_size(window: &Window) -> u32 {
        let size = window.viewport_size();
        let needed =
            f32::from(size.width).max(f32::from(size.height) * 16. / 9.) * window.scale_factor();
        if needed <= 1320. {
            1280
        } else if needed <= 1610. {
            1600
        } else {
            1920
        }
    }
    pub fn setup_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.media.video_size = Self::video_size(window);
        cx.observe_window_bounds(window, |app, window, cx| {
            let size = Self::video_size(window);
            if app.media.video_size != size && window.is_visible() {
                app.media.video_size = size;
                app.stop_player(cx);
                app.sync_playback(cx);
            }
        })
        .detach();
        cx.observe_window_visibility(window, |this, visibility, _, cx| {
            this.media.visible = visibility.is_visible();
            this.sync_playback(cx);
        })
        .detach();
        self.enter_game(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this
                    .update(cx, |app, cx| {
                        if app.page != Page::Home || !app.media.visible {
                            return;
                        }
                        if app
                            .media
                            .last_slide
                            .is_some_and(|t| t.elapsed() >= Duration::from_secs(7))
                            && let Some(count) = app.current_feed().map(|f| f.banners.len())
                            && count > 1
                        {
                            app.select_slide((app.media.slide + 1) % count);
                            cx.notify();
                        }
                        app.refresh_feed(false, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
    pub fn enter_game(&mut self, cx: &mut Context<Self>) {
        self.media.selection += 1;
        self.media.movie_error = None;
        self.media.expanded = false;
        self.media.category = "活动";
        self.select_slide(0);
        self.reset_scene(cx);
        if let Some(game) = self.lib.data.selected_game() {
            if !self.media.feeds.contains_key(&game)
                && let Some(cache) = feed::cached(&self.lib.dir, game)
            {
                self.media.feeds.insert(game, cache);
            }
            self.refresh_feed(false, cx);
        }
        self.apply_scene(cx);
    }
    fn reset_scene(&mut self, cx: &mut Context<Self>) {
        self.art_version += 1;
        self.stop_player(cx);
        self.media.poster = None;
        self.media.movie = None;
        self.art
            .replace(Art::builtin(self.lib.data.selected_game()), cx);
    }
    pub fn toggle_offline(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let mut prefs = self.media.prefs.clone();
        prefs.offline = !prefs.offline;
        self.media.save(&self.lib.dir, prefs)?;
        if !self.media.offline() {
            self.media.checked.clear();
            self.refresh_feed(true, cx);
        }
        self.apply_scene(cx);
        Ok(())
    }
    pub fn refresh_feed(&mut self, manual: bool, cx: &mut Context<Self>) {
        let Some(game) = self.lib.data.selected_game() else {
            return;
        };
        if self.media.offline() {
            if manual {
                self.message("当前只使用缓存，请在设置中开启联网更新", false, cx);
            }
            return;
        }
        if !manual
            && self
                .media
                .checked
                .get(&game)
                .is_some_and(|t| t.elapsed() < Duration::from_secs(1800))
        {
            return;
        }
        if !self.media.refreshing.insert(game) {
            return;
        }
        self.media.checked.insert(game, Instant::now());
        self.media.failed.remove(&game);
        if manual {
            self.media.movie_error = None;
        }
        let dir = self.lib.dir.clone();
        let work = cx.background_spawn(async move { feed::refresh(&dir, game) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                app.media.refreshing.remove(&game);
                let current = app.lib.data.selected_game() == Some(game);
                match result {
                    Ok(data) => {
                        let different = app
                            .media
                            .feeds
                            .get(&game)
                            .is_none_or(|prev| prev.video_url != data.video_url);
                        app.media.feeds.insert(game, data);
                        if current {
                            if different {
                                app.media.movie_error = None;
                            }
                            if app
                                .current_feed()
                                .is_none_or(|f| f.banners.len() <= app.media.slide)
                            {
                                app.select_slide(0);
                            }
                            app.apply_scene(cx);
                            if manual {
                                app.message("已更新官方背景与资讯", false, cx);
                            }
                        }
                    }
                    Err(err) => {
                        app.media.failed.insert(game);
                        if current && manual {
                            app.message(format!("更新失败 · {err}"), true, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn select_slide(&mut self, index: usize) {
        self.media.slide = index;
        self.media.last_slide = Some(Instant::now());
    }
    pub fn open_news_link(&self, action: Action, cx: &mut Context<Self>) -> Result<()> {
        let url = self.current_feed().and_then(|f| match action {
            Action::OpenSlide(i) => f.banners.get(i).map(|b| &b.url),
            Action::OpenPost(i) => f.posts.get(i).map(|p| &p.url),
            Action::Shortcut(i) => f.shortcuts.get(i).map(|s| &s.url),
            _ => None,
        });
        let Some(url) =
            url.filter(|url| url.starts_with("https://") && !url.chars().any(char::is_control))
        else {
            anyhow::bail!("此条内容没有可用的网页链接")
        };
        cx.open_url(url);
        Ok(())
    }
    fn remember_mode(&mut self, mode: Mode) -> Result<()> {
        if let Some(game) = self.lib.data.games.get(self.lib.data.selected) {
            let mut next = self.media.prefs.clone();
            next.modes.insert(game.path.clone(), mode);
            self.media.save(&self.lib.dir, next)?;
        }
        Ok(())
    }
    pub fn choose_mode(&mut self, mode: Mode, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            mode != Mode::Local || self.lib.data.cover().is_some(),
            "请先选择本地背景"
        );
        self.remember_mode(mode)?;
        self.media.selection += 1;
        self.media.movie_error = None;
        self.apply_scene(cx);
        Ok(())
    }
    pub fn pick_wallpaper(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Ok(path) = std::path::absolute(&path) else {
            return self.message("找不到本地背景", true, cx);
        };
        self.media.selection += 1;
        let selection = self.media.selection;
        let load = cx.background_spawn(async move {
            if is_movie(&path) {
                ensure!(path.is_file(), "找不到视频文件");
                Ok((path, None))
            } else {
                let pair = Art::load(&path)?;
                Ok((path, Some(pair)))
            }
        });
        cx.spawn(async move |this, cx| {
            let result: Result<_> = load.await;
            let _ = this.update(cx, |app, cx| {
                if app.media.selection != selection {
                    return;
                }
                let result = result.and_then(|(path, decoded)| {
                    app.lib.set_cover(Some(path.clone()))?;
                    app.remember_mode(Mode::Local)?;
                    app.media.movie_error = None;
                    if let Some(pair) = decoded {
                        app.art_version += 1;
                        app.media.poster = Some(path);
                        app.art.replace(pair.into(), cx);
                    }
                    app.enter_page(Page::Home, cx);
                    app.apply_scene(cx);
                    Ok(())
                });
                if let Err(e) = result {
                    app.message(format!("{e:#}"), true, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn apply_scene(&mut self, cx: &mut Context<Self>) {
        let mode = self.mode();
        let game = self.lib.data.selected_game();
        let theme = self
            .current_feed()
            .filter(|_| mode == Mode::Video)
            .and_then(|f| f.theme.clone());
        if self.media.theme != theme {
            if let Some(old) = self.media.overlay.take() {
                cx.drop_image(old.image, None);
            }
            self.media.theme = theme.clone();
            if let Some(path) = theme {
                let work = cx.background_spawn(async move { (Overlay::load(&path), path) });
                cx.spawn(async move |this, cx| {
                    let (result, path) = work.await;
                    let _ = this.update(cx, |app, cx| {
                        if app.media.theme.as_ref() == Some(&path) && app.media.overlay.is_none() {
                            app.media.overlay = result.ok();
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        let custom = self
            .lib
            .data
            .cover()
            .filter(|_| mode == Mode::Local)
            .cloned();
        let picture = custom
            .as_ref()
            .filter(|p| !is_movie(p))
            .cloned()
            .or_else(|| self.current_feed()?.background.clone());
        if self.media.poster != picture {
            self.art_version += 1;
            let version = self.art_version;
            self.media.poster = picture.clone();
            if let Some(path) = picture {
                let work = cx.background_spawn(async move { Art::load(&path) });
                cx.spawn(async move |this, cx| {
                    let result = work.await;
                    let _ = this.update(cx, |app, cx| {
                        if app.art_version != version {
                            return;
                        }
                        match result {
                            Ok(pair) => app.art.replace(pair.into(), cx),
                            Err(e) => {
                                app.media.poster = None;
                                app.art
                                    .replace(Art::builtin(app.lib.data.selected_game()), cx);
                                if mode == Mode::Local {
                                    app.message(format!("{e:#}"), true, cx);
                                }
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            } else {
                self.art.replace(Art::builtin(game), cx);
            }
        }
        self.media.movie = custom.filter(|p| is_movie(p));
        if mode == Mode::Video
            && let Some(game) = game
            && let Some(data) = self.current_feed()
            && data.video_url.is_some()
        {
            let dir = self.lib.dir.clone();
            if let Some(path) = feed::cached_video(&dir, game, data) {
                self.media.movie = Some(path);
            } else if !self.media.offline()
                && self.media.movie_error.is_none()
                && !self.media.downloading.contains(&game)
            {
                let data = data.clone();
                self.media.downloading.insert(game);
                let url = data.video_url.clone();
                let work = cx.background_spawn(async move { feed::video(&dir, game, &data) });
                cx.spawn(async move |this, cx| {
                    let result = work.await;
                    let _ = this.update(cx, |app, cx| {
                        app.media.downloading.remove(&game);
                        if app.lib.data.selected_game() != Some(game) || app.mode() != Mode::Video {
                            return;
                        }
                        if app.current_feed().is_some_and(|f| f.video_url != url) {
                            app.apply_scene(cx);
                            return;
                        }
                        match result {
                            Ok(path) => {
                                app.media.movie = Some(path);
                                app.sync_playback(cx);
                            }
                            Err(e) => app.media.movie_error = Some(format!("视频获取失败 · {e}")),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        self.sync_playback(cx);
        cx.notify();
    }
    pub fn artwork(&self) -> &Art {
        self.media.frame.as_ref().unwrap_or(&self.art)
    }
    fn stop_player(&mut self, cx: &mut Context<Self>) {
        self.media.session += 1;
        self.media.player = None;
        self.media.playing = None;
        if let Some(old) = self.media.frame.take() {
            old.release(cx);
            cx.notify();
        }
    }
    pub fn sync_playback(&mut self, cx: &mut Context<Self>) {
        // 页面切换和游戏启动状态只影响画面展示，播放器、解码时钟和当前帧均保持不变。
        let should_play = self.media.visible && self.media.movie_error.is_none();
        let next = self.media.movie.clone().filter(|_| should_play);
        if next == self.media.playing {
            return;
        }
        self.stop_player(cx);
        let Some(path) = next else { return };
        let session = self.media.session;
        match video::start(path.clone(), self.media.video_size) {
            Ok(player) => {
                self.media.player = Some(player);
                self.media.playing = Some(path);
            }
            Err(e) => {
                self.media.movie_error = Some(e.to_string());
                return;
            }
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let keep = this.update(cx, |app, cx| {
                    if app.media.session != session {
                        return false;
                    }
                    let Some(player) = app.media.player.as_ref() else {
                        return false;
                    };
                    match player.next_frame() {
                        Ok(Some(frame)) => {
                            if let Some(old) = app.media.frame.replace(frame.into()) {
                                old.release(cx);
                            }
                            cx.notify();
                        }
                        Ok(None) => (),
                        Err(err) => {
                            app.stop_player(cx);
                            app.media.movie_error = Some(format!("视频解码失败 · {err}"));
                            cx.notify();
                            return false;
                        }
                    }
                    true
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }
}
