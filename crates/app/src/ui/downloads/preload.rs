//! 首页版本检查只查询当前安装。后台版本查询不接管下载面板，也不写入任务表。
use super::*;
use crate::ui::game_settings::size;
use gpui::{Bounds, Pixels};
use std::{
    collections::HashMap,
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
    probe: Option<Control>,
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
        if let Some(root) = exe.parent()
            && let Some(check) = self.by_dir.remove(root)
            && let Some(probe) = check.probe
        {
            probe.pause();
        }
    }

    pub(super) fn cancel(&mut self) {
        for check in self.by_dir.values() {
            if let Some(probe) = &check.probe {
                probe.pause();
            }
        }
        self.by_dir.clear();
    }

    pub(super) fn record(&mut self, job: &Job, info: &Info) {
        if !job.fresh {
            self.by_dir.insert(
                job.path.clone(),
                Check {
                    at: Instant::now(),
                    probe: None,
                    offer: Offer::from_info(info),
                    update: info.update().map(str::to_owned),
                    plugin_update: info.local == info.latest && info.plugin_update,
                },
            );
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
            let plugin_update = self.by_dir.get(&job.path).is_some_and(|c| c.plugin_update);
            self.by_dir.insert(
                job.path.clone(),
                Check {
                    at: Instant::now(),
                    probe: None,
                    update: None,
                    plugin_update,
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
    fn home_check(&self) -> Option<&Check> {
        let data = &self.lib.data;
        if self.media.offline() || self.downloads.selected_task(data).is_some() {
            return None;
        }
        let dir = data.current()?.path.parent()?;
        self.downloads.preloads.by_dir.get(dir)
    }

    pub(in crate::ui) fn home_update(&self) -> Option<&str> {
        self.home_check()?.update.as_deref()
    }

    pub(in crate::ui) fn home_plugin_update(&self) -> bool {
        self.home_check()
            .is_some_and(|s| s.update.is_none() && s.plugin_update)
    }

    /// 复用首页可见时的低频时钟。按安装目录区分国服、国际服和同一游戏的多份副本。
    pub(crate) fn check_preload(&mut self, cx: &mut Cx) {
        let d = &mut self.downloads;
        if self.page != Page::Home
            || self.media.offline()
            || d.draft.busy()
            || d.selected_task(&self.lib.data).is_some()
        {
            return;
        }
        let Some(game) = self.lib.data.current() else {
            return;
        };
        let Some(product) = game.product() else {
            return;
        };
        let Some(root) = game.path.parent() else {
            return;
        };
        if d.preloads
            .by_dir
            .get(root)
            .is_some_and(|s| s.at.elapsed() < Duration::from_secs(900))
        {
            return;
        }

        let root = root.to_owned();
        let exe = game.path.clone();
        let at = Instant::now();
        let probe = Control::default();
        let check = d.preloads.by_dir.entry(root.clone()).or_insert(Check {
            at,
            offer: None,
            update: None,
            plugin_update: false,
            probe: None,
        });
        check.at = at;
        check.plugin_update = false;
        check.probe = Some(probe.clone());
        let work = cx.background_spawn(async move { probe.inspect(&exe, product).ok() });
        cx.spawn(async move |this, cx| {
            let info = work.await;
            let _ = this.update(cx, |app, cx| {
                // 手动刷新或下载完成后，较早的版本查询不能覆盖新结果。
                let Some(state) = app
                    .downloads
                    .preloads
                    .by_dir
                    .get_mut(&root)
                    .filter(|s| s.at == at)
                else {
                    return;
                };
                state.probe = None;
                state.update = info.as_ref().and_then(Info::update).map(str::to_owned);
                state.plugin_update |= info
                    .as_ref()
                    .is_some_and(|i| i.local == i.latest && i.plugin_update);
                state.offer = info.as_ref().and_then(Offer::from_info);
                if app.lib.data.current().and_then(|g| g.path.parent()) == Some(root.as_path()) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::ui) fn preload_card(&self, cx: &Cx, poster: Bounds<Pixels>) -> Option<Div> {
        let data = &self.lib.data;
        let exe = &data.current()?.path;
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
            let offer = d.preloads.by_dir.get(exe.parent()?)?.offer.as_ref()?;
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
            plugin_target: String::new(),
            plugins: Vec::new(),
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
