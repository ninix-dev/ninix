//! 首页与全库检查共用按目录隔离的查询和缓存。后台查询不写入任务表。
use super::*;
use crate::ui::game_settings::size;
use gpui::{Bounds, Pixels};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Preloads {
    by_dir: HashMap<PathBuf, Check>,
}

struct Check {
    at: Instant,
    offer: Option<Offer>,
    update: Option<String>,
    plugin_update: bool,
    hot_update: bool,
    probe: Option<Arc<Control>>,
    failed: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::ui) enum HomeUpdate<'a> {
    Game(&'a str),
    Plugin,
    Hot,
}

impl Check {
    fn due(&self, interval: Duration) -> bool {
        self.probe.is_none() && self.at.elapsed() >= interval
    }

    fn next(&self) -> Option<HomeUpdate<'_>> {
        if let Some(version) = &self.update {
            Some(HomeUpdate::Game(version))
        } else if self.plugin_update {
            Some(HomeUpdate::Plugin)
        } else {
            self.hot_update.then_some(HomeUpdate::Hot)
        }
    }

    fn from_info(at: Instant, info: Option<&Info>) -> Self {
        Self {
            at,
            offer: info.and_then(Offer::from_info),
            update: info.and_then(Info::update).map(str::to_owned),
            plugin_update: info.is_some_and(|i| i.local == i.latest && i.plugin_update),
            hot_update: info.is_some_and(Info::hot_available),
            probe: None,
            failed: false,
        }
    }
}

struct Offer {
    version: String,
    bytes: u64,
    cached: bool,
}

impl Offer {
    fn from_info(info: &Info) -> Option<Self> {
        (!info.pre.is_empty() && info.local == info.latest).then(|| Self {
            version: info.pre.clone(),
            bytes: info.bytes,
            cached: info.cached,
        })
    }
}

impl Preloads {
    pub(super) fn forget(&mut self, exe: &std::path::Path) {
        if let Some(root) = crate::catalog::install_root(exe)
            && let Some(check) = self.by_dir.remove(root)
            && let Some(probe) = check.probe
        {
            probe.pause();
        }
    }

    pub(super) fn stop_checks(&mut self) {
        self.by_dir.retain(|_, check| {
            if let Some(probe) = &check.probe {
                probe.pause();
                return false;
            }
            true
        });
    }

    pub(super) fn status(&self, exe: &Path) -> &'static str {
        match crate::catalog::install_root(exe).and_then(|root| self.by_dir.get(root)) {
            Some(check) if check.probe.is_some() => "检查中",
            Some(check) if check.failed => "检查失败",
            Some(_) => "已检查",
            None => "待检查",
        }
    }

    pub(super) fn badge(&self, exe: &Path) -> Option<(&'static str, &'static str)> {
        let check = self.by_dir.get(crate::catalog::install_root(exe)?)?;
        match check.next() {
            Some(HomeUpdate::Game(_)) => Some(("refresh-cw", "游戏可更新")),
            Some(HomeUpdate::Plugin) => Some(("refresh-cw", "插件可更新")),
            Some(HomeUpdate::Hot) => Some(("refresh-cw", "有热更新")),
            None if check.offer.as_ref().is_some_and(|o| !o.cached) => {
                Some(("download", "可预下载"))
            }
            None => None,
        }
    }

    pub(super) fn cancel(&mut self) {
        self.stop_checks();
        self.by_dir.clear();
    }

    pub(super) fn record(&mut self, job: &Job, info: &Info) {
        if !job.fresh {
            let previous = self.by_dir.insert(
                job.path.clone(),
                Check::from_info(Instant::now(), Some(info)),
            );
            if let Some(probe) = previous.and_then(|s| s.probe) {
                probe.pause();
            }
        }
    }

    pub(super) fn record_plugin(&mut self, job: &Job, available: bool) {
        if let Some(check) = self.by_dir.get_mut(&job.path) {
            // 手动校验也会查出同版本损坏，保留此前的游戏更新和预下载结果。
            check.plugin_update = available;
        }
    }

    pub(super) fn finished(&mut self, job: &Job) {
        if job.op == Op::Pre {
            let previous = self.by_dir.get(&job.path);
            let plugin_update = previous.is_some_and(|c| c.plugin_update);
            let hot_update = previous.is_some_and(|c| c.hot_update);
            self.by_dir.insert(
                job.path.clone(),
                Check {
                    at: Instant::now(),
                    probe: None,
                    failed: false,
                    update: None,
                    plugin_update,
                    hot_update,
                    offer: Some(Offer {
                        version: job.target.clone(),
                        bytes: 0,
                        cached: true,
                    }),
                },
            );
        } else {
            self.by_dir.remove(&job.path);
        }
    }
}

impl Ninix {
    pub(in crate::ui) fn home_update(&self) -> Option<HomeUpdate<'_>> {
        let data = &self.lib.data;
        if self.media.offline() || self.downloads.selected_task(data).is_some() {
            return None;
        }
        let game = data.current()?;
        let product = game.product()?;
        let result = self
            .downloads
            .preloads
            .by_dir
            .get(crate::catalog::install_root(&game.path)?)?
            .next()?;
        if result == HomeUpdate::Hot
            && (product != Product::Hoyo(LauncherGame::Genshin)
                || !self.media.checks_hot_updates(&game.path))
        {
            return None;
        }
        Some(result)
    }

    /// 窗口隐藏时也会触发。已检查的安装按各自的完成时间计算下一次检查。
    pub(crate) fn check_preload(&mut self, cx: &mut Cx) {
        let hours = self.media.game_check_hours();
        let d = &self.downloads;
        if hours == 0
            || self.media.offline()
            || self.changing_installation()
            || d.center.is_some()
            || d.draft.busy()
        {
            return;
        }
        let interval = Duration::from_secs(u64::from(hours) * 3600);
        let active = d
            .preloads
            .by_dir
            .values()
            .filter(|s| s.probe.is_some())
            .count();
        let mut slots = center::MAX_CHECKS.saturating_sub(active);
        let selected = self.lib.data.selected;
        let games = &self.lib.data.games;
        // 优先检查首页安装。重复的启动入口在第一份查询创建后即共享在途标记。
        for i in std::iter::once(selected).chain((0..games.len()).filter(|i| *i != selected)) {
            if slots == 0 {
                break;
            }
            let Some(game) = self.lib.data.games.get(i) else {
                continue;
            };
            let exe = &game.path;
            let Some(root) = crate::catalog::install_root(exe) else {
                continue;
            };
            if self
                .downloads
                .preloads
                .by_dir
                .get(root)
                .is_some_and(|s| !s.due(interval))
                || !self.media.watches(exe)
                || Product::from_exe(exe).is_none()
            {
                continue;
            }
            let Ok(product) = self.update_candidate(exe) else {
                continue;
            };
            let exe = exe.clone();
            let root = root.to_owned();
            self.probe_installation(exe, root, product, cx);
            slots -= 1;
        }
    }

    fn probe_installation(&mut self, exe: PathBuf, root: PathBuf, product: Product, cx: &mut Cx) {
        let hot = self.media.checks_hot_updates(&exe);
        let probe = Arc::new(Control::default());
        let state = self
            .downloads
            .preloads
            .by_dir
            .entry(root.clone())
            .or_insert_with(|| Check::from_info(Instant::now(), None));
        state.probe = Some(probe.clone());
        let worker = probe.clone();
        let path = exe.clone();
        let work = cx.background_spawn(async move { worker.inspect(&path, product, hot) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                // 关停、手动检查、迁移和移除后，旧管道返回的结果一律丢弃。
                if !app
                    .downloads
                    .preloads
                    .by_dir
                    .get(&root)
                    .and_then(|s| s.probe.as_ref())
                    .is_some_and(|p| Arc::ptr_eq(p, &probe))
                {
                    return;
                }
                if app.media.game_check_hours() == 0
                    || !app.media.watches(&exe)
                    || app.media.checks_hot_updates(&exe) != hot
                    || app.update_candidate(&exe).ok() != Some(product)
                {
                    app.downloads.preloads.forget(&exe);
                    return;
                }
                match result {
                    Ok((job, info)) => {
                        app.downloads.preloads.record(&job, &info);
                        app.record_update(&exe, &job, &info, true, cx);
                        if hot
                            && info.hot_check_failed
                            && app.page == Page::Home
                            && app.lib.data.current().is_some_and(|g| g.path == exe)
                        {
                            app.message("热更新检查失败，可在「更新与预下载」中重试", true, cx);
                        }
                    }
                    Err(_) => {
                        // 暂时离线时保留上一次可用结果，并按正常间隔重试。
                        if let Some(state) = app.downloads.preloads.by_dir.get_mut(&root) {
                            state.probe = None;
                            state.failed = true;
                            state.at = Instant::now();
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn preload_card(&self, cx: &Cx, poster: Bounds<Pixels>) -> Option<Div> {
        let data = &self.lib.data;
        let game = data.current()?;
        game.product()?;
        let exe = &game.path;
        let d = &self.downloads;
        if self.lib.running(data.selected) || self.lib.starting(data.selected) {
            return None;
        }
        // 与下方时钟共用同一帧的高斯模糊纹理和透光率，前景文字保持锐利。
        let panel = || {
            frosted_panel(self.artwork(cx), poster, home::GLASS_OPACITY)
                .w(px(256.))
                .h(px(64.))
                .mr(px(4.))
        };
        let card = if let Some(task) = d.preloading(data) {
            task.progress_card(cx, panel())
        } else {
            if self.media.offline() || d.selected_task(data).is_some() {
                return None;
            }
            let offer = d
                .preloads
                .by_dir
                .get(crate::catalog::install_root(exe)?)?
                .offer
                .as_ref()?;
            let review = action(Event::Manage(data.selected));
            let (title, note, glyph, accent) = if offer.cached {
                (
                    format!("{} 已预下载", offer.version),
                    "版本上线后即可更新".to_owned(),
                    "check",
                    0x78f2d2,
                )
            } else {
                let note = if offer.bytes > 0 {
                    format!("预计下载 {}", size(offer.bytes))
                } else {
                    "查看版本与下载详情".to_owned()
                };
                (
                    format!("{} 预下载", offer.version),
                    note,
                    "download",
                    colors().primary,
                )
            };
            panel().child(
                press_named(cx, review, "preload-offer")
                    .size_full()
                    .rounded(px(R))
                    .px(px(15.))
                    .gap(px(12.))
                    .hover(|s| s.bg(rgba(0xffffff18)))
                    .tooltip(hint("查看版本与预下载详情"))
                    .child(
                        row()
                            .size(px(36.))
                            .flex_none()
                            .rounded_full()
                            .justify_center()
                            .bg(rgb(accent))
                            .child(icon(
                                glyph,
                                19.,
                                if offer.cached {
                                    0x123630
                                } else {
                                    colors().on_primary()
                                },
                            )),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(strong(title, 15., 0xffffff).truncate())
                            .child(text(note, 13., 0xe3e8ff).truncate()),
                    )
                    .child(icon("chevron-right", 16., 0xf2f2ff)),
            )
        };
        Some(div().child(motion::enter(
            card,
            ("preload-card", data.selected),
            7.,
            200,
        )))
    }
}

impl Downloads {
    pub(in crate::ui) fn preloading(&self, data: &crate::store::Data) -> Option<&Transfer> {
        self.selected_task(data).filter(|t| t.job.op == Op::Pre)
    }
}

impl Transfer {
    fn progress_card(&self, cx: &Cx, panel: Div) -> Div {
        let (event, glyph, label) = self.transfer_control();
        let progress = self.progress.as_ref().filter(|p| p.total > 0);
        let status = if let Some(p) = progress
            && self.busy()
            && !self.stopping
            && p.speed > 0
        {
            format!("预下载 · {}/s", size(p.speed as u64))
        } else {
            format!("{} · {}", self.job.target, self.phase())
        };
        let amount = progress.map_or_else(
            || {
                if self.busy() {
                    "正在准备资源…".into()
                } else {
                    "点击查看预下载详情".into()
                }
            },
            |p| {
                format!(
                    "{:.1}%  ·  {} / {}",
                    p.percent * 100.,
                    size(p.finished.max(0) as u64),
                    size(p.total as u64)
                )
            },
        );
        panel
            .child(
                press_named(cx, action(Event::Open(self.id)), "preload-details")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .rounded(px(R))
                    .pl(px(15.))
                    .pr(px(4.))
                    .hover(|s| s.bg(rgba(0xffffff12)))
                    .tooltip(hint("查看预下载详情"))
                    .child(
                        col()
                            .w_full()
                            .gap(px(2.))
                            .child(strong(status, 14., 0xffffff).truncate())
                            .child(text(amount, 12., 0xe3e8ff).truncate()),
                    ),
            )
            .child(
                press_named(cx, action(event), "preload-control")
                    .size(px(44.))
                    .mr(px(8.))
                    .rounded_full()
                    .hover(|s| s.bg(rgba(0xffffff20)))
                    .tooltip(hint(format!("{label}预下载")))
                    .child(progress_ring(progress.map_or(0., |p| p.percent), glyph)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(local: &str, latest: &str) -> Info {
        Info {
            latest: latest.into(),
            local: local.into(),
            plugin_update: true,
            hot_update: false,
            hot_check_failed: false,
            plugin_target: String::new(),
            plugins: Vec::new(),
            voices: Vec::new(),
            voice_target: String::new(),
            pre: "4.0.0".into(),
            cached: false,
            resume: false,
            bytes: 25,
            disk: 25,
            free: 0,
            audio: 1,
        }
    }

    #[test]
    fn automatic_checks_wait_for_interval_and_cancel_pending_probes() {
        let mut cache = Preloads::default();
        let mut check = Check::from_info(Instant::now() - Duration::from_secs(3601), None);
        assert!(check.due(Duration::from_secs(3600)));
        assert!(!check.due(Duration::from_secs(3 * 3600)));
        check.probe = Some(Arc::new(Control::default()));
        assert!(!check.due(Duration::from_secs(3600)));
        cache.by_dir.insert("cn".into(), check);
        cache.by_dir.insert(
            "global".into(),
            Check::from_info(Instant::now(), Some(&info("3.0", "4.0"))),
        );
        cache.stop_checks();
        assert!(!cache.by_dir.contains_key(Path::new("cn")));
        assert_eq!(
            cache.badge(Path::new("global/StarRail.exe")),
            Some(("refresh-cw", "游戏可更新"))
        );
    }

    #[test]
    fn hot_update_is_per_install_and_yields_to_game_and_plugin_updates() {
        let mut cache = Preloads::default();
        let job = Job {
            path: "cn".into(),
            fresh: false,
            ..Job::default()
        };
        let mut data = info("7.3.0", "7.4.0");
        data.hot_update = true;
        cache.record(&job, &data);
        assert_eq!(
            cache.by_dir[&job.path].next(),
            Some(HomeUpdate::Game("7.4.0"))
        );
        data.local.clone_from(&data.latest);
        cache.record(&job, &data);
        assert_eq!(cache.by_dir[&job.path].next(), Some(HomeUpdate::Plugin));
        data.plugin_update = false;
        cache.record(&job, &data);
        assert_eq!(cache.by_dir[&job.path].next(), Some(HomeUpdate::Hot));
        cache.record_plugin(&job, true);
        assert_eq!(cache.by_dir[&job.path].next(), Some(HomeUpdate::Plugin));
        cache.record_plugin(&job, false);
        cache.finished(&Job {
            op: Op::Pre,
            target: data.pre.clone(),
            ..job.clone()
        });
        assert!(cache.by_dir[&job.path].offer.as_ref().unwrap().cached);
        assert_eq!(cache.by_dir[&job.path].next(), Some(HomeUpdate::Hot));
        let other = Job {
            path: "global".into(),
            ..job.clone()
        };
        data.hot_check_failed = true;
        cache.record(&other, &data);
        assert_eq!(cache.by_dir[&other.path].next(), None);
        assert!(cache.by_dir[&other.path].offer.is_some());
        for op in [Op::Update, Op::Plugin, Op::Hot, Op::Repair] {
            cache.record(&job, &info("7.3.0", "7.4.0"));
            cache.finished(&Job { op, ..job.clone() });
            assert!(!cache.by_dir.contains_key(&job.path));
            assert!(cache.by_dir.contains_key(&other.path));
        }
    }

    #[test]
    fn official_update_precedes_preload_and_only_follows_the_checked_install() {
        let root = tempfile::tempdir().unwrap();
        let mut cache = Preloads::default();
        let job = Job {
            path: root.path().join("cn"),
            fresh: false,
            ..Job::default()
        };
        let other = Job {
            path: root.path().join("global"),
            ..job.clone()
        };
        cache.record(&job, &info("3.9.0", "3.10.0"));
        cache.record(&other, &info("3.10.0", "3.10.0"));
        assert_eq!(cache.by_dir[&job.path].update.as_deref(), Some("3.10.0"));
        assert!(cache.by_dir[&job.path].offer.is_none());
        assert!(cache.by_dir[&other.path].update.is_none());
        assert!(cache.by_dir[&other.path].offer.is_some());
        assert!(!cache.by_dir[&job.path].plugin_update);
        assert!(cache.by_dir[&other.path].plugin_update);
        cache.record_plugin(&other, false);
        assert!(!cache.by_dir[&other.path].plugin_update);
        assert!(cache.by_dir[&other.path].offer.is_some());
        cache.finished(&job);
        assert!(!cache.by_dir.contains_key(&job.path));
        assert!(cache.by_dir.contains_key(&other.path));
        cache.cancel();
        assert!(cache.by_dir.is_empty());
        for local in ["3.11.0", "3.10", "", "3.-1", "3.8.bad", "3.1.0.2.0"] {
            assert!(info(local, "3.10.0").update().is_none());
        }
    }
}
