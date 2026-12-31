//! 管理当前游戏的官方内容、本地背景和视频解码器。
pub(crate) mod game_updates;
mod transition;
pub use transition::Outgoing;

use crate::catalog::Product;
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
use ninix_hoyo_sdk::catalog::LauncherGame;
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
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    hot_update_checks: HashMap<PathBuf, bool>,
    #[serde(default)]
    game_check_hours: Option<u8>,
    #[serde(default)]
    mute_game_notifications: bool,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    game_updates: HashMap<PathBuf, game_updates::Watch>,
    #[serde(default)]
    preview_modes: HashMap<Product, Mode>,
    #[serde(default)]
    backgrounds: HashMap<Product, String>,
    #[serde(default)]
    offline: bool,
    #[serde(default)]
    theme: Theme,
    #[serde(default)]
    records_collapsed: bool,
    #[serde(default)]
    news_collapsed: bool,
    #[serde(default)]
    cache_limit_gib: u8,
    #[serde(default)]
    close_to_tray: bool,
    #[serde(default)]
    skip_update_check: bool,
    #[serde(default)]
    include_prereleases: bool,
    #[serde(default)]
    downloads: crate::download::Tuning,
    #[serde(default)]
    day_start: u8,
}

#[derive(Default)]
pub struct Media {
    prefs: Preferences,
    pub feeds: HashMap<Product, Feed>,
    pub refreshing: HashSet<Product>,
    checked: HashMap<Product, Instant>,
    pub failed: HashSet<Product>,
    pub downloading: HashSet<Product>,
    pub category: &'static str,
    pub slide: usize,
    pub expanded: bool,
    last_slide: Option<Instant>,
    pub poster: Option<PathBuf>,
    pub frame: Option<gpui::Entity<Art>>,
    pub outgoing: Option<Outgoing>,
    pub official: bool,
    pub overlay: Option<Overlay>,
    theme: Option<PathBuf>,
    decoder: video::Decoder,
    player: Option<gpui::Task<()>>,
    movie: Option<PathBuf>,
    playing: Option<PathBuf>,
    pub movie_error: Option<String>,
    visible: bool,
    video_size: u32,
    selection: u64,
}

impl Media {
    pub fn open(dir: &Path) -> Self {
        let prefs = fs::read(dir.join("settings.json"))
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
    pub fn cache_limit(&self) -> u8 {
        self.prefs.cache_limit_gib
    }

    pub fn cycle_cache_limit(&mut self, dir: &Path) -> Result<()> {
        let cache_limit_gib = match self.cache_limit() {
            0 => 1,
            1 => 2,
            2 => 5,
            _ => 0,
        };
        self.save(
            dir,
            Preferences {
                cache_limit_gib,
                ..self.prefs.clone()
            },
        )
    }

    pub fn ui_theme(&self) -> Theme {
        self.prefs.theme
    }
    pub fn records_collapsed(&self) -> bool {
        self.prefs.records_collapsed
    }
    pub fn news_collapsed(&self) -> bool {
        self.prefs.news_collapsed
    }
    pub fn toggle_news(&mut self, dir: &Path) -> Result<()> {
        self.save(
            dir,
            Preferences {
                news_collapsed: !self.prefs.news_collapsed,
                ..self.prefs.clone()
            },
        )?;
        self.last_slide = Some(Instant::now());
        Ok(())
    }
    pub fn toggle_records_pane(&mut self, dir: &Path) -> Result<()> {
        self.save(
            dir,
            Preferences {
                records_collapsed: !self.prefs.records_collapsed,
                ..self.prefs.clone()
            },
        )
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
    pub fn tuning(&self) -> crate::download::Tuning {
        self.prefs.downloads.bounded()
    }
    pub fn set_tuning(&mut self, dir: &Path, downloads: crate::download::Tuning) -> Result<()> {
        self.save(
            dir,
            Preferences {
                downloads: downloads.bounded(),
                ..self.prefs.clone()
            },
        )
    }
    pub fn day_start(&self) -> u8 {
        self.prefs.day_start.min(23)
    }
    pub fn set_day_start(&mut self, dir: &Path, day_start: u8) -> Result<()> {
        self.save(
            dir,
            Preferences {
                day_start,
                ..self.prefs.clone()
            },
        )
    }
    pub fn auto_update_check(&self) -> bool {
        !self.prefs.skip_update_check
    }
    pub fn set_auto_update_check(&mut self, dir: &Path, enabled: bool) -> Result<()> {
        self.save(
            dir,
            Preferences {
                skip_update_check: !enabled,
                ..self.prefs.clone()
            },
        )
    }
    pub fn include_prereleases(&self) -> bool {
        self.prefs.include_prereleases
    }
    pub fn set_include_prereleases(&mut self, dir: &Path, include_prereleases: bool) -> Result<()> {
        self.save(
            dir,
            Preferences {
                include_prereleases,
                ..self.prefs.clone()
            },
        )
    }
    pub fn close_to_tray(&self) -> bool {
        self.prefs.close_to_tray
    }
    pub fn set_close_to_tray(&mut self, dir: &Path, enabled: bool) -> Result<()> {
        self.save(
            dir,
            Preferences {
                close_to_tray: enabled,
                ..self.prefs.clone()
            },
        )
    }
    pub(crate) fn checks_hot_updates(&self, exe: &Path) -> bool {
        crate::catalog::hoyo_exe(exe) == Some(LauncherGame::Genshin)
            && self
                .prefs
                .hot_update_checks
                .get(exe)
                .copied()
                .unwrap_or(true)
    }
    /// 手动关闭需要保存 false，只有移除安装时才清除偏好。
    pub(crate) fn set_hot_update_check(
        &mut self,
        dir: &Path,
        exe: &Path,
        enabled: Option<bool>,
    ) -> Result<()> {
        let mut next = self.prefs.clone();
        if let Some(enabled) = enabled {
            next.hot_update_checks.insert(exe.into(), enabled);
            if !enabled && let Some(watch) = next.game_updates.get_mut(exe) {
                watch.resolve(game_updates::Kind::Hot);
            }
        } else if next.hot_update_checks.remove(exe).is_none() {
            return Ok(());
        }
        self.save(dir, next)
    }
    pub(crate) fn relocate_preferences(&mut self, old: &Path, new: &Path) {
        if let Some(mode) = self.prefs.modes.remove(old) {
            self.prefs.modes.insert(new.into(), mode);
        }
        if let Some(watch) = self
            .prefs
            .game_updates
            .remove(game_updates::key(old).as_ref())
        {
            self.prefs
                .game_updates
                .insert(game_updates::key(new).into_owned(), watch);
        }
        if let Some(enabled) = self.prefs.hot_update_checks.remove(old) {
            self.prefs.hot_update_checks.insert(new.into(), enabled);
        }
    }
    fn save(&mut self, dir: &Path, next: Preferences) -> Result<()> {
        store::replace_file(&dir.join("settings.json"), &serde_json::to_vec(&next)?)?;
        self.prefs = next;
        Ok(())
    }
}

#[test]
fn prereleases_are_opt_in_and_independent_of_startup_checks() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    assert!(!Media::open(dir).include_prereleases());
    fs::write(dir.join("settings.json"), r#"{"skip_update_check":true}"#)?;
    let mut media = Media::open(dir);
    assert!(!media.include_prereleases());
    media.set_include_prereleases(dir, true)?;
    let mut media = Media::open(dir);
    assert!(media.include_prereleases());
    assert!(!media.auto_update_check());
    media.set_auto_update_check(dir, true)?;
    assert!(Media::open(dir).include_prereleases());
    media.set_include_prereleases(dir, false)?;
    assert!(!Media::open(dir).include_prereleases());
    Ok(())
}

#[test]
fn hot_update_checks_default_to_genshin_and_remember_each_installation() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let cn = dir.join("cn/YuanShen.exe");
    let global = dir.join("global/GenshinImpact.exe");
    let mut media = Media::open(dir);
    assert!(media.checks_hot_updates(&cn));
    assert!(media.checks_hot_updates(&global));
    assert!(!media.checks_hot_updates(&dir.join("StarRail.exe")));

    media.set_hot_update_check(dir, &cn, Some(false))?;
    let mut media = Media::open(dir);
    assert!(!media.checks_hot_updates(&cn));
    assert!(media.checks_hot_updates(&global));
    media.set_hot_update_check(dir, &cn, None)?;
    assert!(Media::open(dir).checks_hot_updates(&cn));
    Ok(())
}

fn is_movie(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("mp4") || x.eq_ignore_ascii_case("webm"))
}

impl Ninix {
    pub fn current_feed(&self) -> Option<&Feed> {
        self.media.feeds.get(&self.lib.data.product()?)
    }
    pub fn official_background(&self) -> Option<&feed::Background> {
        let game = self.lib.data.product()?;
        let key = self.media.prefs.backgrounds.get(&game).map(String::as_str);
        self.current_feed()?
            .background(key, self.mode() == Mode::Video)
    }
    fn official_video(&self) -> Option<&str> {
        self.official_background()?.video_url.as_deref()
    }
    pub fn shortcuts(&self) -> impl Iterator<Item = &feed::Banner> {
        self.current_feed()
            .into_iter()
            .flat_map(|feed| &feed.shortcuts)
            .chain(
                self.official_background()
                    .and_then(|bg| bg.highlight.as_ref()),
            )
    }
    fn has_only_posters(&self) -> bool {
        self.current_feed().is_some_and(|feed| {
            !feed.backgrounds.is_empty() && feed.backgrounds.iter().all(|bg| bg.video_url.is_none())
        })
    }
    pub fn mode(&self) -> Mode {
        let data = &self.lib.data;
        let preferred = data
            .current()
            .and_then(|game| self.media.prefs.modes.get(&game.path).copied())
            .filter(|mode| *mode != Mode::Local || data.cover().is_some())
            .or_else(|| data.cover().map(|_| Mode::Local))
            .or_else(|| {
                self.media
                    .prefs
                    .preview_modes
                    .get(&data.product()?)
                    .copied()
            })
            .unwrap_or(Mode::Video);
        if preferred == Mode::Video && self.has_only_posters() {
            Mode::Picture
        } else {
            preferred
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
        let limit = self.media.cache_limit();
        if limit > 0 {
            let cache = self.lib.cache.clone();
            cx.background_spawn(async move {
                let _ = crate::profile::media_cache(&cache, Some(u64::from(limit) << 30));
            })
            .detach();
        }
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
        self.battle_enter(cx);
        cx.spawn(async move |this, cx| {
            let mut last_minute = chrono::Utc::now().timestamp() / 60;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this
                    .update(cx, |app, cx| {
                        app.check_preload(cx);
                        if app.page != Page::Home || !app.media.visible {
                            return;
                        }
                        if !app.media.news_collapsed()
                            && app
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
                        // 静态背景下也要在跨日和预计回满后更新便笺文案。
                        let minute = chrono::Utc::now().timestamp() / 60;
                        if minute != last_minute {
                            last_minute = minute;
                            if app.battle.has_timed_note() {
                                cx.notify();
                            }
                        }
                        // 仅在首页可见时检查便笺是否过期，沿用战绩缓存和在途请求。
                        app.battle_enter(cx);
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
        if let Some(game) = self.lib.data.product() {
            if !self.media.feeds.contains_key(&game)
                && let Some(cache) = feed::cached(&self.lib.cache, game)
            {
                self.downloads.sync_directory(&cache);
                self.media.feeds.insert(game, cache);
            }
            self.refresh_feed(false, cx);
            if game == Product::WUWA
                && self
                    .lib
                    .data
                    .games
                    .iter()
                    .any(|g| matches!(crate::store::GameExt::product(g), Some(Product::Hoyo(_))))
            {
                self.load_game_icons(cx);
            }
        } else if self
            .lib
            .data
            .games
            .iter()
            .any(|game| crate::store::GameExt::product(game).is_some())
        {
            self.load_game_icons(cx);
        }
        self.apply_scene(cx);
    }
    fn reset_scene(&mut self, cx: &mut Context<Self>) {
        self.art_version += 1;
        self.begin_transition(cx);
        self.stop_player(cx);
        self.media.poster = None;
        self.media.movie = None;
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
        let Some(game) = self.lib.data.product() else {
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
        let dir = self.lib.cache.clone();
        let work = cx.background_spawn(async move { feed::refresh(&dir, game) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                app.media.refreshing.remove(&game);
                let current = app.lib.data.product() == Some(game);
                match result {
                    Ok(data) => {
                        let previous = app.official_video().map(str::to_owned);
                        app.downloads.sync_directory(&data);
                        app.media.feeds.insert(game, data);
                        if current {
                            if app.official_video() != previous.as_deref() {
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
            Action::Shortcut(i) => self.shortcuts().nth(i).map(|s| &s.url),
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
    fn remember_mode(&mut self, mode: Mode, choice: Option<String>) -> Result<()> {
        let mut next = self.media.prefs.clone();
        if let Some(product) = self.lib.data.preview {
            next.preview_modes.insert(product, mode);
        } else if let Some(game) = self.lib.data.current() {
            next.modes.insert(game.path.clone(), mode);
        }
        if let (Some(id), Some(key)) = (self.lib.data.product(), choice) {
            next.backgrounds.insert(id, key);
        }
        self.media.save(&self.lib.dir, next)
    }
    pub fn choose_background(&mut self, index: usize, cx: &mut Context<Self>) -> Result<()> {
        let Some(bg) = self
            .current_feed()
            .and_then(|feed| feed.backgrounds.get(index))
        else {
            anyhow::bail!("官方背景已更新，请重新选择")
        };
        let mode = if bg.video_url.is_some() {
            Mode::Video
        } else {
            Mode::Picture
        };
        self.remember_mode(mode, Some(bg.key()))?;
        self.activate_background(cx);
        Ok(())
    }
    fn activate_background(&mut self, cx: &mut Context<Self>) {
        self.media.selection += 1;
        self.media.movie_error = None;
        self.apply_scene(cx);
    }
    pub fn choose_mode(&mut self, mode: Mode, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            mode != Mode::Local || self.lib.data.cover().is_some(),
            "请先选择本地背景"
        );
        ensure!(
            mode != Mode::Video || !self.has_only_posters(),
            "该游戏当前只有官方图片"
        );
        let choice = match mode {
            Mode::Video => self.current_feed().and_then(|feed| {
                let id = self.lib.data.product()?;
                let key = self.media.prefs.backgrounds.get(&id).map(String::as_str);
                feed.background(key, true).map(feed::Background::key)
            }),
            Mode::Picture => self.official_background().map(feed::Background::key),
            Mode::Local => None,
        };
        self.remember_mode(mode, choice)?;
        self.activate_background(cx);
        Ok(())
    }
    pub fn pick_wallpaper(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.lib.data.preview.is_some() {
            return self.message("安装完成后可设置自定义背景", false, cx);
        }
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
                    app.remember_mode(Mode::Local, None)?;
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
        let game = self.lib.data.product();
        self.media.official = mode != Mode::Local && game.is_some();
        let theme = self
            .official_background()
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
        self.media.movie = custom.filter(|p| is_movie(p));
        if mode == Mode::Video
            && let Some(game) = game
            && let Some(url) = self.official_video()
        {
            let dir = self.lib.cache.clone();
            if let Some(path) = feed::cached_video(&dir, game, url) {
                self.media.movie = Some(path);
            } else if !self.media.offline()
                && self.media.movie_error.is_none()
                && !self.media.downloading.contains(&game)
            {
                let url = url.to_owned();
                self.media.downloading.insert(game);
                let request = url.clone();
                let work = cx.background_spawn(async move { feed::video(&dir, game, &request) });
                cx.spawn(async move |this, cx| {
                    let result = work.await;
                    let _ = this.update(cx, |app, cx| {
                        app.media.downloading.remove(&game);
                        if app.lib.data.product() != Some(game) || app.mode() != Mode::Video {
                            return;
                        }
                        if app.official_video() != Some(url.as_str()) {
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
        self.sync_poster(cx);
        cx.notify();
    }
    fn sync_poster(&mut self, cx: &mut Context<Self>) {
        // 解码器预热或失败时显示海报。播放期间无需在视频帧背后再保留整张海报。
        let local = self.mode() == Mode::Local;
        let picture = if self.media.frame.is_some() {
            None
        } else {
            self.lib
                .data
                .cover()
                .filter(|p| local && !is_movie(p))
                .cloned()
                .or_else(|| self.official_background().map(|bg| bg.image.clone()))
        };
        if self.media.poster == picture {
            return;
        }
        self.art_version += 1;
        let version = self.art_version;
        self.media.poster = picture.clone();
        let Some(path) = picture else {
            self.art
                .replace(Art::builtin(self.lib.data.selected_game()), cx);
            return;
        };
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
                        if local {
                            app.message(format!("{e:#}"), true, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn artwork<'a>(&'a self, cx: &'a gpui::App) -> &'a Art {
        self.media
            .frame
            .as_ref()
            .map_or(&self.art, |frame| frame.read(cx))
    }
    fn stop_player(&mut self, cx: &mut Context<Self>) {
        // 取消接收任务会同时丢弃 Player，唤醒等待中的解码线程。
        self.media.player = None;
        self.media.playing = None;
        if let Some(old) = self.media.frame.take() {
            old.update(cx, |art, cx| art.release(cx));
            cx.notify();
        }
    }
    pub fn sync_playback(&mut self, cx: &mut Context<Self>) {
        // 页面切换和游戏启动状态只影响画面展示，播放器、解码时钟和当前帧均保持不变。
        let should_play = self.media.visible && self.media.movie_error.is_none();
        let next = self.media.movie.as_ref().filter(|_| should_play);
        if next.is_none() {
            self.media.decoder = video::Decoder::default();
        }
        if next == self.media.playing.as_ref() {
            return;
        }
        let next = next.cloned();
        self.stop_player(cx);
        let Some(path) = next else { return };
        let player = match self
            .media
            .decoder
            .start(path.clone(), self.media.video_size)
        {
            Ok(player) => player,
            Err(e) => {
                self.media.movie_error = Some(e.to_string());
                self.sync_poster(cx);
                return;
            }
        };
        self.media.playing = Some(path);
        self.media.player = Some(cx.spawn(async move |this, cx| {
            loop {
                let frame = player.next_frame().await;
                let keep = this.update(cx, |app, cx| {
                    match frame {
                        Ok(frame) => {
                            if let Some(current) = &app.media.frame {
                                current.update(cx, |art, cx| {
                                    art.replace(frame.into(), cx);
                                    cx.notify();
                                });
                            } else {
                                app.media.frame = Some(cx.new(|_| frame.into()));
                                app.sync_poster(cx);
                                cx.notify();
                            }
                        }
                        Err(err) => {
                            app.stop_player(cx);
                            app.media.decoder = video::Decoder::default();
                            app.media.movie_error = Some(format!("视频解码失败 · {err}"));
                            app.sync_poster(cx);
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
        }));
    }
}
