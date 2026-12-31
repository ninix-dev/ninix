use super::*;
use crate::catalog::Product;
use crate::download::{Control, Info, Job, Op, Progress, Reply};
use anyhow::{Context as _, Result, ensure};
use ninix_hoyo_sdk::catalog::LauncherGame;
use std::{
    fs,
    path::{Path, PathBuf},
};
pub(crate) mod alerts;
mod center;
mod folders;
mod preload;
pub(super) use preload::HomeUpdate;
mod manager;
mod queue;
mod tasks;
use queue::State;
pub(crate) mod tuning;
use tasks::Transfer;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Event {
    Tuning(tuning::Edit),
    Alerts(alerts::Edit),
    Open(u64),
    List,
    Center,
    StopCheck,
    UpdateTab(bool),
    ToggleUpdate(usize),
    SelectUpdates,
    ApplyUpdates,
    Parallel(u8),
    PauseAll,
    ResumeAll,
    ResumeHeld,
    Reorder(u64, u64),
    Refresh,
    Storage(Option<char>),
    Install,
    Close,
    Manage(usize),
    Plugins(usize),
    Voices(usize),
    Repair(usize),
    DefaultFolder,
    Folder(folders::Browse),
    Reservation,
    Region(bool),
    Audio(u8),
    Run(Op),
    Pause(u64),
    Resume(u64),
    Forget(u64),
}

fn action(event: Event) -> Action {
    Action::Download(event)
}

// 进度由安装组件驱动，暂停或空闲时无需定时重绘。
fn progress_ring(percent: f64, glyph: &'static str) -> Div {
    use gpui::{PathBuilder, canvas, point};
    let part = percent.clamp(0., 1.) as f32;
    let accent = colors().primary;
    let arc = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let center = bounds.center();
            let r = bounds.size.width / 2. - px(1.25);
            let mut path = PathBuilder::stroke(px(2.5));
            path.move_to(point(center.x, center.y - r));
            let (sin, cos) = (std::f32::consts::TAU * part).sin_cos();
            path.arc_to(
                point(r, r),
                px(0.),
                part > 0.5,
                true,
                point(center.x + r * sin, center.y - r * cos),
            );
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(accent));
            }
        },
    );
    row()
        .relative()
        .size(px(30.))
        .justify_center()
        .child(
            layer()
                .rounded_full()
                .border_2()
                .border_color(if part >= 1. {
                    rgb(accent)
                } else {
                    rgba(0xffffff48)
                }),
        )
        .when(part > 0. && part < 1., |s| {
            s.child(layer().child(arc.size_full()))
        })
        .child(icon(glyph, 14., 0xffffff))
}

pub(crate) struct Downloads {
    pub(crate) bandwidth: crate::download::Bandwidth,
    focus: Option<gpui::FocusHandle>,
    pub(super) directory: crate::feed::Feed,
    loading_directory: bool,
    preloads: preload::Preloads,
    folder: Option<folders::Picker>,
    tuning: Option<tuning::Draft>,
    draft: Transfer,
    tasks: Vec<Transfer>,
    detail: Option<u64>,
    list: bool,
    center: Option<center::Center>,
    inbox: Option<alerts::Tab>,
    desktop_pending: bool,
    volumes: Vec<crate::store::volumes::Volume>,
    revision: u64,
}

impl Downloads {
    pub fn open(db: &ninix_storage::Database) -> Result<Self> {
        let tasks = db
            .downloads()?
            .into_iter()
            .map(|(row, progress)| Transfer::restore(row, progress))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            bandwidth: Default::default(),
            focus: None,
            directory: Default::default(),
            loading_directory: false,
            preloads: Default::default(),
            folder: None,
            tuning: None,
            draft: Transfer::new(Job::default(), None),
            tasks,
            detail: None,
            list: false,
            center: None,
            inbox: None,
            desktop_pending: false,
            volumes: vec![],
            revision: 0,
        })
    }

    pub(crate) fn dialog_open(&self) -> bool {
        self.focus.is_some()
    }

    pub fn choosing_folder(&self) -> bool {
        self.focus.is_some()
            && self.detail.is_none()
            && !self.list
            && self.center.is_none()
            && self.inbox.is_none()
            && self.draft.job.fresh
            && !self.draft.busy()
    }

    pub(crate) fn sync_directory(&mut self, feed: &crate::feed::Feed) {
        if !feed.releases.is_empty() {
            self.directory.releases.clone_from(&feed.releases);
        }
    }

    pub(super) fn released(&self, game: Product) -> bool {
        self.directory
            .releases
            .iter()
            .find(|(id, _)| *id == game)
            .map_or(
                game != Product::Hoyo(LauncherGame::NexusAnima),
                |(_, available)| *available,
            )
    }

    pub(crate) fn initial_game(&self) -> Product {
        self.tasks
            .iter()
            .find(|t| t.job.fresh)
            .map_or(Product::Hoyo(LauncherGame::Genshin), |t| t.job.game)
    }

    pub(crate) fn close_dialog(&mut self) {
        self.focus = None;
        self.center = None;
        self.inbox = None;
        self.tuning = None;
        self.detail = None;
        self.list = false;
        self.folder = None;
        if self.draft.busy() {
            self.draft.pause();
            self.draft = Transfer::new(self.draft.job.clone(), None);
        }
    }

    fn remove_task(&mut self, id: u64) {
        self.tasks.retain(|t| t.id != id);
        if self.detail == Some(id) {
            self.close_dialog();
        }
    }

    pub(super) fn badge(
        &self,
        game: Option<Product>,
        exe: Option<&Path>,
    ) -> Option<(&'static str, &'static str)> {
        let Some(task) = self.tasks.iter().find(|t| t.applies_to(game, exe)) else {
            return self.preloads.badge(exe?);
        };
        Some(if task.stopping {
            ("pause", "正在暂停")
        } else if task.busy() {
            ("circle-dot", task.phase())
        } else if task.state.ready() || task.state == State::Held {
            ("clock", task.phase())
        } else if task.error.is_some() {
            ("refresh-cw", "任务中断")
        } else {
            ("pause", "已暂停")
        })
    }

    pub(super) fn install_button(&self, cx: &Cx, game: Product, glass: Div) -> Div {
        let (event, label) = if !self.released(game) {
            if game == Product::Hoyo(LauncherGame::NexusAnima) {
                (Event::Reservation, "官网预约")
            } else {
                (Event::Reservation, "暂未开放下载")
            }
        } else {
            (Event::Install, "下载游戏")
        };
        let title = format!("{} · {label}", game.title());
        row()
            .gap(px(10.))
            .child(
                glass.child(
                    press_named(
                        cx,
                        Action::Pick(if game == Product::WUWA {
                            Pick::Locate(game)
                        } else {
                            Pick::Game
                        }),
                        "locate-exe",
                    )
                    .h_full()
                    .px(px(16.))
                    .gap(px(7.))
                    .rounded_full()
                    .tooltip(hint("选择已安装的游戏主程序"))
                    .hover(|s| s.bg(rgba(0xffffff20)))
                    .child(icon("folder-open", 16., 0xffffff))
                    .child(text("定位游戏", 14., 0xffffff)),
                ),
            )
            .child(
                press_named(cx, action(event), "install-home")
                    .w(px(home::LAUNCH_WIDTH))
                    .h(px(home::LAUNCH_HEIGHT))
                    .rounded_full()
                    .shadow_md()
                    .bg(rgb(colors().primary))
                    .hover(|s| s.bg(rgb(crate::theme::blend(colors().primary, 0xffffff, 0.15))))
                    .tooltip(hint(title))
                    .child(strong(label, 15., colors().on_primary())),
            )
    }
}
impl Transfer {
    fn transfer_control(&self) -> (Event, &'static str, &'static str) {
        if self.stopping {
            (Event::Open(self.id), "circle-dot", "等待")
        } else if self.scheduled() {
            (Event::Pause(self.id), "pause", "暂停")
        } else if self.error.is_some() {
            (Event::Resume(self.id), "refresh-cw", "重试")
        } else {
            (Event::Resume(self.id), "play", "继续")
        }
    }

    fn phase(&self) -> &'static str {
        if self.stopping {
            return "正在暂停…";
        }
        if self.error.is_some() {
            return "任务中断";
        }
        if !self.busy() {
            return self.state.label();
        }
        if !self.pending() {
            return if self.job.op == Op::VoiceInfo {
                "正在检查语音包和本地占用…"
            } else if self.job.op == Op::PluginInfo {
                "正在检查游戏插件…"
            } else {
                "检查版本和资源…"
            };
        }
        match self.progress.as_ref().map(|p| p.step.as_str()) {
            Some("Downloading") => match self.job.op {
                Op::Pre => "预下载中",
                Op::Update | Op::Hot => "更新中",
                Op::Repair => "修复中",
                Op::Plugin => "更新插件中",
                _ => "下载中",
            },
            Some("Verifying") => "校验文件",
            Some("Patching") => "合并补丁",
            Some("Decompressing") => "解压中",
            Some("Cleaning") if self.job.op == Op::VoiceRemove => "卸载语音包",
            Some("Cleaning") => "清理分块",
            _ => "准备资源…",
        }
    }

    fn percent_label(&self) -> Option<String> {
        self.progress
            .as_ref()
            .map(|p| format!("{:.1}%", p.percent.clamp(0., 1.) * 100.))
    }

    pub(super) fn home_progress(&self, cx: &Cx, glass: Div) -> Div {
        use super::game_settings::size;
        let (event, glyph, label) = self.transfer_control();
        let p = self.progress.as_ref();
        let status = match p {
            Some(p) if self.busy() && !self.stopping && p.speed > 0 && p.step == "Downloading" => {
                format!("{}/s", size(p.speed as u64))
            }
            _ => self.phase().to_owned(),
        };
        let mut detail = format!("{} · {}", self.job.game.title(), self.phase());
        if let Some(p) = p.filter(|p| p.total > 0) {
            detail.push_str(&format!(
                "  {} / {}",
                size(p.finished.max(0) as u64),
                size(p.total as u64)
            ));
        }
        // 下载速度和剩余位数变化时，暂停键和详情键不跟着移动。
        glass
            .w(px(236.))
            .child(
                press_named(cx, action(event), "home-transfer")
                    .flex_1()
                    .justify_start()
                    .h_full()
                    .rounded_full()
                    .pl(px(7.))
                    .pr(px(10.))
                    .gap(px(10.))
                    .hover(|s| s.bg(rgba(0xffffff20)))
                    .tooltip(hint(format!("{detail} · {label}")))
                    .child(progress_ring(p.map_or(0., |p| p.percent), glyph))
                    .when_some(self.percent_label(), |s, label| {
                        s.child(num(label, 15., 0xffffff))
                    })
                    .child(text(status, 13., 0xe6ebfa).min_w_0().truncate()),
            )
            .child(
                press_named(cx, action(Event::Open(self.id)), "task-info")
                    .size(px(home::LAUNCH_HEIGHT))
                    .rounded_full()
                    .hover(|s| s.bg(rgba(0xffffff20)))
                    .tooltip(hint("查看任务详情"))
                    .child(icon("info", 18., 0xffffff)),
            )
    }
}
impl Ninix {
    pub(crate) fn load_game_icons(&mut self, cx: &mut Cx) {
        if self.downloads.loading_directory
            || self
                .downloads
                .directory
                .icons
                .iter()
                .any(|(p, _)| matches!(p, Product::Hoyo(_)))
            || self
                .media
                .feeds
                .values()
                .any(|f| f.icons.iter().any(|(p, _)| matches!(p, Product::Hoyo(_))))
        {
            return;
        }
        let dir = self.lib.cache.clone();
        let offline = self.media.offline();
        self.downloads.loading_directory = true;
        let work = cx.background_spawn(async move {
            if offline {
                crate::feed::cached_directory(&dir)
            } else {
                crate::feed::directory(&dir)
                    .ok()
                    .or_else(|| crate::feed::cached_directory(&dir))
            }
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                app.downloads.loading_directory = false;
                if let Some(feed) = result {
                    app.downloads.directory = feed;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn download_folder(&mut self, folder: &Path, cx: &mut Cx) -> Result<()> {
        let d = &mut self.downloads;
        ensure!(d.choosing_folder(), "任务已变化，请重新选择目录");
        d.draft.job.validate_new(&self.lib.data)?;
        ensure!(d.released(d.draft.job.game), "此游戏暂未开放下载");
        d.folder = None;
        d.draft.job.select_folder(folder);
        d.draft.info = None;
        self.start_download(Op::Info, None, cx)
    }

    pub(crate) fn download_event(&mut self, e: Event, cx: &mut Cx) -> Result<()> {
        match e {
            Event::Tuning(edit) => return self.edit_tuning(edit, cx),
            Event::Alerts(edit) => return self.alert_event(edit, cx),
            Event::Center
            | Event::StopCheck
            | Event::UpdateTab(_)
            | Event::ToggleUpdate(_)
            | Event::SelectUpdates
            | Event::ApplyUpdates => return self.update_center_event(e, cx),
            Event::Close if self.downloads.tuning.is_some() => {
                self.downloads.tuning = None;
                if !self.downloads.list {
                    self.downloads.close_dialog();
                }
                return Ok(());
            }
            Event::Close => {
                if self.downloads.folder.take().is_none() {
                    self.downloads.close_dialog();
                }
                return Ok(());
            }
            Event::Parallel(n) => {
                self.media.set_tuning(
                    &self.lib.dir,
                    crate::download::Tuning {
                        parallel: n,
                        ..self.media.tuning()
                    },
                )?;
                self.schedule_downloads(cx);
                return Ok(());
            }
            Event::Storage(drive) => {
                self.enter_page(Page::Games, cx);
                self.scan_space(drive, cx);
                return Ok(());
            }
            Event::Reorder(from, to) => {
                self.downloads.reorder(from, to, &self.lib.db)?;
                self.schedule_downloads(cx);
                return Ok(());
            }
            Event::Refresh => {
                self.schedule_downloads(cx);
                return Ok(());
            }
            Event::List | Event::Open(_) => {
                let d = &mut self.downloads;
                d.center = None;
                d.inbox = None;
                if let Event::Open(id) = e {
                    if d.task(id).is_none() {
                        return Ok(());
                    }
                    d.detail = Some(id);
                    d.list = false;
                } else {
                    d.detail = None;
                    d.list = true;
                }
                d.focus = Some(cx.focus_handle());
                if d.list {
                    self.schedule_downloads(cx);
                }
                return Ok(());
            }
            Event::Install
            | Event::Manage(_)
            | Event::Repair(_)
            | Event::Plugins(_)
            | Event::Voices(_) => {
                let job = match e {
                    Event::Manage(i) | Event::Repair(i) | Event::Plugins(i) | Event::Voices(i) => {
                        let game = self.lib.data.games.get(i).context("找不到游戏")?;
                        let product = game.product().context("该游戏仅支持本地启动")?;
                        let mut job = Job::installed(&game.path)?;
                        ensure!(product == job.game, "游戏与配置不匹配");
                        if matches!(e, Event::Voices(_)) {
                            ensure!(product.manages_voice(), "此游戏不支持语音包管理");
                            job.op = Op::VoiceInfo;
                            job.audio = 0;
                        } else if matches!(e, Event::Plugins(_)) {
                            job.op = Op::PluginInfo;
                            job.audio = 0;
                        } else if matches!(e, Event::Repair(_)) {
                            job.op = Op::RepairInfo;
                            job.audio = 0;
                        }
                        if self.lib.data.preview.is_some() || i != self.lib.data.selected {
                            self.act(Action::Select(i), cx)?;
                        }
                        job
                    }
                    _ => {
                        let game = self.lib.data.preview.context("该游戏已安装")?;
                        ensure!(self.downloads.released(game), "此游戏暂未开放下载");
                        let mut job = self.downloads.draft.job.clone();
                        if job.game != game || !job.fresh {
                            job = Job::default();
                            job.select_game(game);
                        }
                        job.validate_new(&self.lib.data)?;
                        if job.path.as_os_str().is_empty()
                            && let Some(home) = dirs::home_dir()
                        {
                            job.select_folder(&home.join("Games"));
                        }
                        job
                    }
                };
                self.enter_page(Page::Home, cx);
                let d = &mut self.downloads;
                d.focus = Some(cx.focus_handle());
                if let Some(task) = d.selected_task(&self.lib.data) {
                    d.detail = Some(task.id);
                    return Ok(());
                }
                let query = job.op;
                d.draft = Transfer::new(job, None);
                if !d.draft.job.path.as_os_str().is_empty() && !self.media.offline() {
                    self.start_download(query, None, cx)?;
                }
                return Ok(());
            }
            Event::Pause(_)
            | Event::PauseAll
            | Event::Resume(_)
            | Event::ResumeAll
            | Event::ResumeHeld => {
                let id = match e {
                    Event::Pause(id) | Event::Resume(id) => Some(id),
                    _ => None,
                };
                let state = if matches!(e, Event::Pause(_) | Event::PauseAll) {
                    State::Paused
                } else {
                    ensure!(!self.media.offline(), "请先在设置里关闭离线模式");
                    State::Waiting
                };
                if id == Some(self.downloads.draft.id) {
                    self.downloads.draft.pause();
                    return Ok(());
                }
                self.downloads.set_state(
                    &self.lib.db,
                    id,
                    state,
                    matches!(e, Event::ResumeHeld),
                )?;
                if state == State::Waiting && id.is_some() && !self.downloads.list {
                    self.downloads.close_dialog();
                }
                self.schedule_downloads(cx);
                return Ok(());
            }
            Event::Forget(id) => {
                let d = &mut self.downloads;
                let t = d.task(id).context("任务已结束")?;
                ensure!(!t.scheduled(), "请先暂停下载");
                self.lib.db.clear_download(&t.job.path)?;
                d.remove_task(id);
                self.schedule_downloads(cx);
                return Ok(());
            }
            Event::Reservation => {
                if self.lib.data.preview == Some(Product::Hoyo(LauncherGame::NexusAnima)) {
                    cx.open_url("https://yyjl.mihoyo.com/");
                    return Ok(());
                }
                anyhow::bail!("该游戏暂未开放下载");
            }
            _ => (),
        }
        let d = &mut self.downloads.draft;
        ensure!(!d.busy(), "请等待版本检查结束");
        d.error = None;
        match e {
            Event::Folder(browse) if d.job.fresh => self.browse_folder(browse, cx)?,
            Event::DefaultFolder => {
                let folder = dirs::home_dir().context("找不到用户目录")?.join("Games");
                self.download_folder(&folder, cx)?;
            }
            Event::Region(_) | Event::Audio(_) if d.job.fresh => {
                match e {
                    Event::Region(global) => d.job.global = global,
                    Event::Audio(bit) => {
                        ensure!(
                            d.job.game.separate_audio() && matches!(bit, 1 | 2 | 4 | 8),
                            "不支持此语音包"
                        );
                        ensure!(d.job.audio != bit, "请至少保留一种语音");
                        d.job.audio ^= bit;
                    }
                    _ => unreachable!(),
                }
                if let Some(parent) = d.job.path.parent().map(Path::to_owned) {
                    d.job.select_folder(&parent);
                }
                d.info = None;
                if !d.job.path.as_os_str().is_empty() && !self.media.offline() {
                    self.start_download(Op::Info, None, cx)?;
                }
            }
            Event::Audio(bit) if d.job.op == Op::VoiceInfo => {
                ensure!(
                    d.info
                        .as_ref()
                        .is_some_and(|info| info.voices.iter().any(|v| v.bit == bit)),
                    "未找到该语言的资源"
                );
                d.job.audio = bit;
            }
            Event::Audio(bit) if d.job.op == Op::RepairInfo => {
                ensure!(
                    matches!(bit, 1 | 2 | 4 | 8) && d.job.game.separate_audio(),
                    "不支持此语音包"
                );
                if d.info.as_ref().is_some_and(|info| info.audio & bit == 0) {
                    d.job.audio ^= bit;
                }
            }
            Event::Run(op) => self.start_download(op, None, cx)?,
            _ => (),
        }
        Ok(())
    }

    fn start_download(&mut self, op: Op, resume: Option<u64>, cx: &mut Cx) -> Result<()> {
        let d = &mut self.downloads;
        let source = match resume {
            Some(id) => d.task(id).context("任务已结束")?,
            None => &d.draft,
        };
        let mut job = source.job.clone();
        if job.fresh || op == Op::Install {
            job.validate_new(&self.lib.data)?;
            ensure!(d.released(job.game), "该游戏暂未开放下载");
            ensure!(matches!(op, Op::Info | Op::Install), "无效的安装操作");
        }
        ensure!(!self.media.offline(), "请先在设置里关闭离线模式");
        ensure!(!job.path.as_os_str().is_empty(), "请先选择安装位置");
        if !op.query() {
            ensure!(
                !d.tasks
                    .iter()
                    .any(|t| Some(t.id) != resume && t.conflicts(&job)),
                "安装目录或游戏已有任务，请在下载任务中继续"
            );
            if matches!(op, Op::VoiceAdd | Op::VoiceRemove) {
                let game = self
                    .lib
                    .data
                    .games
                    .iter()
                    .find(|g| job.matches(&g.path) && g.product() == Some(job.game))
                    .context("游戏安装已变化")?;
                ensure!(
                    job.game.manages_voice() && matches!(job.audio, 1 | 2 | 4 | 8),
                    "请选择一种语音"
                );
                if op == Op::VoiceRemove {
                    let options = crate::launch_options::Options::load(&self.lib.dir, &game.path)?;
                    ensure!(
                        !options.voice.is_some_and(|i| job.audio == 1 << i),
                        "请先在「画面与语音」切换启动时指定的语音"
                    );
                }
            }
            for (i, game) in self.lib.data.games.iter().enumerate() {
                if job.matches(&game.path) {
                    ensure!(
                        !self.lib.running(i) && !self.lib.starting(i),
                        "请退出游戏再继续"
                    );
                }
            }
            if resume.is_none() {
                let info = source.info.as_ref().context("请先检查版本")?;
                let task = queue::confirmed(job, op, info)?;
                d.enqueue(&self.lib.db, task)?;
                d.close_dialog();
                self.schedule_downloads(cx);
                return Ok(());
            }
        }
        job.op = op;
        let check_hot =
            op == Op::Info
                && job.game == Product::Hoyo(LauncherGame::Genshin)
                && !job.fresh
                && self.lib.data.current().is_some_and(|g| {
                    job.matches(&g.path) && self.media.checks_hot_updates(&g.path)
                })
                && !self.lib.running(self.lib.data.selected)
                && !self.lib.starting(self.lib.data.selected);
        let (control, rx) = Control::start(
            job.clone(),
            &self.lib.db,
            self.media.tuning().threads,
            d.bandwidth.clone(),
            check_hot,
        )?;
        let task = if let Some(id) = resume {
            d.task_mut(id).context("任务已结束")?
        } else {
            d.draft = Transfer::new(job, None);
            &mut d.draft
        };
        let id = task.id;
        if task.progress.is_some() && op != Op::Pre {
            // 续传前的完整安装大小已包含部分落盘文件，改用安装组件的复查结果。
            task.disk = None;
        }
        task.control = Some(control);
        task.error = None;
        task.stopping = false;
        cx.spawn(async move |this, cx| {
            while let Ok(reply) = rx.recv().await {
                if this
                    .update(cx, |app, cx| {
                        let finished = !matches!(reply, Reply::Progress(_))
                            && app.downloads.task(id).is_some();
                        app.download_reply(id, reply, cx);
                        if finished {
                            app.schedule_downloads(cx);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Ok(())
    }

    fn download_reply(&mut self, id: u64, reply: Reply, cx: &mut Cx) {
        let d = &mut self.downloads;
        let Some(task) = d.task_mut(id) else { return };
        if let Reply::Progress(progress) = reply {
            if progress.step == "Downloading" {
                task.checked_space = None;
            }
            task.progress = Some(progress);
            return;
        }
        task.control = None;
        task.stopping = false;
        let job = task.job.clone();
        if let Reply::Error {
            required: Some(bytes),
            ..
        } = &reply
            && task.pending()
            && task.state.ready()
        {
            task.checked_space = Some(*bytes);
            task.state = State::Space;
            return;
        }
        if task.pending() && !matches!(reply, Reply::Done { .. }) {
            if task.state != State::Held {
                task.state = State::Paused;
            }
            if let Reply::Error { message, .. } = reply {
                task.error = Some(message);
            }
            if let Err(e) = d.persist(&self.lib.db) {
                self.message(format!("无法保存队列 · {e}"), true, cx);
            } else if d.focus.is_none() && d.task(id).is_some_and(|t| t.error.is_some()) {
                self.message(
                    format!("{} · 下载任务失败，请查看详情", job.game.title()),
                    true,
                    cx,
                );
            }
            return;
        }
        match reply {
            Reply::Info(info) => {
                if d.draft.id == id {
                    if job.op == Op::VoiceInfo {
                        d.draft.job.audio = 0;
                    } else if job.op == Op::RepairInfo {
                        d.draft.job.audio = info.audio;
                    } else if job.op == Op::PluginInfo {
                        d.preloads.record_plugin(&job, info.plugin_update);
                    } else {
                        d.preloads.record(&job, &info);
                    }
                    let saved = if job.op == Op::Info && !job.fresh {
                        self.lib
                            .data
                            .games
                            .iter()
                            .find(|g| job.matches(&g.path) && g.product() == Some(job.game))
                            .map(|g| {
                                self.media.observe_update(
                                    &self.lib.dir,
                                    &g.path,
                                    &job,
                                    &info,
                                    false,
                                )
                            })
                            .transpose()
                    } else {
                        Ok(None)
                    };
                    d.draft.info = Some(info);
                    if let Err(e) = saved {
                        self.message(format!("未能更新游戏通知 · {e}"), true, cx);
                    }
                }
            }
            Reply::Paused | Reply::Progress(_) | Reply::Budget => (),
            Reply::Error { message, .. } => {
                task.error = Some(message);
                if d.focus.is_none() {
                    self.message(
                        format!("{} · 下载任务失败，请查看详情", job.game.title()),
                        true,
                        cx,
                    );
                }
            }
            Reply::Done {
                executable,
                repaired,
            } => {
                d.preloads.finished(&job);
                let notice_result = self
                    .lib
                    .data
                    .games
                    .iter()
                    .find(|g| job.matches(&g.path) && g.product() == Some(job.game))
                    .map(|g| self.media.complete_update(&self.lib.dir, &g.path, job.op))
                    .transpose();
                let summary = if job.op == Op::Repair {
                    format!(
                        "{} · 校验完成，已修复 {repaired} 个游戏文件",
                        job.game.title()
                    )
                } else {
                    format!("{} · {}完成", job.game.title(), job.op.title())
                };
                let cleared = self.lib.db.clear_download(&job.path);
                d.remove_task(id);
                if job.op == Op::Install {
                    match self.lib.finish_install(job.game, executable) {
                        Ok(selected) => {
                            if selected {
                                self.follow_game(cx);
                                self.sync_playback(cx);
                            }
                            if self.page == Page::Gacha {
                                self.gacha_enter(cx);
                            }
                        }
                        Err(e) => {
                            self.message(format!("已安装，请手动添加游戏 · {e}"), true, cx);
                            return;
                        }
                    }
                }
                if job.op == Op::Install {
                    self.refresh_installations(cx);
                }
                if let Err(e) = cleared {
                    self.message(format!("无法清除任务记录 · {e}"), true, cx);
                } else if let Err(e) = notice_result {
                    self.message(format!("{summary}，但未能更新通知 · {e}"), true, cx);
                } else {
                    self.message(summary, false, cx);
                }
            }
        }
    }

    pub(super) fn download_dialog(
        &self,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Option<Stateful<Div>> {
        let d = &self.downloads;
        let focus = d.focus.as_ref()?;
        if !focus.is_focused(window) {
            focus.focus(window, cx);
        }
        let size = window.viewport_size();
        let dialog = if let Some(tuning) = &d.tuning {
            preferences::dialog(self.artwork(cx), size)
                .w(px(792.))
                .child(tuning.render(cx))
        } else {
            let body = if let Some(tab) = d.inbox {
                self.alert_view(tab, cx, f32::from(size.height))
            } else if let Some(center) = &d.center {
                center.view(self, cx, f32::from(size.height))
            } else if d.list {
                d.task_list(cx, f32::from(size.height), self.media.tuning().parallel)
            } else if let Some(picker) = &d.folder {
                picker.render(cx)
            } else {
                self.download_options(cx)
            };
            col()
                .w(px(if d.list || d.center.is_some() || d.inbox.is_some() {
                    810.
                } else if d.folder.is_some() {
                    720.
                } else {
                    568.
                }))
                .p(px(24.))
                .gap(px(18.))
                .rounded(px(16.))
                .border_1()
                .border_color(rgba(0xffffff33))
                .bg(rgba(tint(colors().surface, 0xe8)))
                .shadow_lg()
                .child(body)
        }
        .id("download-options")
        .occlude();
        Some(
            layer()
                .id("download-mask")
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .track_focus(focus)
                .on_key_down(cx.listener(|app, event: &gpui::KeyDownEvent, _, cx| {
                    cx.stop_propagation();
                    if event.keystroke.key == "escape" {
                        app.dispatch(action(Event::Close), cx);
                    } else if app.downloads.tuning.is_some() {
                        app.tuning_key(event, cx);
                    }
                }))
                .child(
                    layer()
                        .overflow_hidden()
                        .opacity(0.60)
                        .child(blurred_background(
                            self.artwork(cx),
                            size.width.into(),
                            size.height.into(),
                        )),
                )
                .child(
                    layer()
                        .id("dismiss-download")
                        .occlude()
                        .bg(rgba(0x05071838))
                        .on_click(
                            cx.listener(|app, _, _, cx| app.dispatch(action(Event::Close), cx)),
                        ),
                )
                .child(motion::enter(dialog, "install-options", 8., 160)),
        )
    }

    fn download_options(&self, cx: &Cx) -> Div {
        let d = &self.downloads;
        let d = d.detail.and_then(|id| d.task(id)).unwrap_or(&d.draft);
        let job = &d.job;
        let locked = d.busy() || d.pending();
        let heading =
            if d.pending() || matches!(job.op, Op::RepairInfo | Op::PluginInfo | Op::VoiceInfo) {
                job.op.title()
            } else if job.fresh {
                "安装游戏"
            } else if job.game == Product::WUWA {
                "检查更新"
            } else {
                "更新与预下载"
            };
        let top = row()
            .gap(px(12.))
            .child(self.game_icon(job.game.title(), 34.))
            .child(strong(
                format!("{} · {heading}", job.game.title()),
                17.,
                colors().text,
            ))
            .child(space())
            .when(d.pending(), |s| {
                s.child(small(cx, action(Event::List), "download").tooltip(hint("下载管理")))
            })
            .when(!locked && !job.fresh, |s| {
                s.child(
                    small(cx, action(Event::Run(job.op)), "refresh-cw")
                        .tooltip(hint("重新检查版本")),
                )
            })
            .child(small(cx, action(Event::Close), "x").tooltip(hint("关闭")));
        let mut body = col().gap(px(18.)).child(top);
        if job.fresh && !d.pending() {
            let mut opts = row().gap(px(6.)).child(subtitle("区服"));
            for global in [false, true] {
                let label = job.server_label(global);
                opts = opts.child(chip(
                    cx,
                    action(Event::Region(global)),
                    label,
                    job.global == global,
                ));
            }
            opts = opts.child(space());
            if job.game == Product::WUWA {
                opts = opts.child(subtitle("高清资源 · 游戏内管理语音"));
            } else if job.game == Product::Hoyo(LauncherGame::Honkai3) {
                opts = opts.child(subtitle("语音随游戏安装"));
            } else {
                opts = opts.child(subtitle("语音包"));
                for (bit, lang) in [(1, "中文"), (2, "英语"), (4, "日语"), (8, "韩语")] {
                    opts = opts.child(chip(
                        cx,
                        action(Event::Audio(bit)),
                        lang,
                        job.audio & bit != 0,
                    ));
                }
            }
            body = body.child(opts.when(locked, |s| {
                s.relative()
                    .opacity(0.65)
                    .child(layer().id("checking-options").occlude())
            }));
        } else {
            body = body.child(
                row()
                    .gap(px(12.))
                    .child(subtitle(job.server_label(job.global)))
                    .child(space())
                    .when(d.pending(), |s| {
                        s.child(strong(job.target_label().to_owned(), 16., colors().primary))
                    }),
            );
        }
        let empty = job.path.as_os_str().is_empty();
        let path = if empty {
            "选择位置或拖入目录，将自动创建游戏专用文件夹".to_owned()
        } else {
            job.path.display().to_string()
        };
        body = body.child(
            row()
                .gap(px(12.))
                .child(icon("folder-open", 18., colors().primary))
                .child(
                    text(&path, 14., colors().text)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .id("install-path")
                        .tooltip(hint(path)),
                )
                .when(empty && !locked, |s| {
                    s.child(
                        button(cx, action(Event::DefaultFolder), "", "默认位置", false)
                            .tooltip(hint("用户目录下的 Games 文件夹")),
                    )
                })
                .when(job.fresh && !locked, |s| {
                    s.child(button(
                        cx,
                        action(Event::Folder(folders::Browse::Open)),
                        "",
                        if empty {
                            "选择位置"
                        } else {
                            "更改位置"
                        },
                        empty,
                    ))
                }),
        );
        if !empty {
            body = body.child(
                d.status(cx)
                    .when(job.fresh && !d.pending() && !self.media.offline(), |s| {
                        s.min_h(px(89.)).justify_end()
                    }),
            );
        }
        if matches!(d.state, State::Space | State::Missing) {
            body = body.child(
                row()
                    .gap(px(8.))
                    .child(subtitle("释放空间后会自动重试"))
                    .child(space())
                    .child(button(
                        cx,
                        action(Event::Storage(d.drive())),
                        "chart-column",
                        "存储空间",
                        false,
                    ))
                    .child(button(
                        cx,
                        action(Event::Refresh),
                        "refresh-cw",
                        "重新检查",
                        false,
                    )),
            );
        }
        if let Some(err) = &d.error {
            body = body.child(
                text(err, 14., colors().error)
                    .truncate()
                    .id("download-error")
                    .tooltip(hint(err.clone())),
            );
        }
        body
    }
}

impl Transfer {
    fn voice_options(&self, info: &Info, cx: &Cx) -> Div {
        use super::game_settings::size;
        use crate::download::voice_name;
        let mut body = col().gap(px(10.)).child(
            row()
                .child(strong("选择语言", 15., colors().text))
                .child(space())
                .child(subtitle(&format!(
                    "正式版 {}    磁盘可用 {}",
                    info.local,
                    size(info.free)
                ))),
        );
        for voice in &info.voices {
            let installed = info.audio & voice.bit != 0;
            let label = if installed {
                format!("已安装    本地占用 {}", size(voice.local))
            } else {
                format!(
                    "下载 {}    安装后约 {}",
                    size(voice.bytes),
                    size(voice.disk)
                )
            };
            let active = self.job.audio == voice.bit;
            body = body.child(
                press(cx, action(Event::Audio(voice.bit)))
                    .w_full()
                    .h(px(40.))
                    .px(px(12.))
                    .rounded(px(9.))
                    .gap(px(10.))
                    .bg(rgba(tint(
                        colors().primary,
                        if active { 0x38 } else { 0x0c },
                    )))
                    .hover(|s| s.bg(rgba(tint(colors().primary, 0x28))))
                    .child(strong(voice_name(voice.bit), 15., colors().text))
                    .child(space())
                    .child(text(
                        label,
                        13.,
                        if installed {
                            colors().success
                        } else {
                            colors().subtle_text()
                        },
                    ))
                    .child(icon("check", 16., colors().primary).opacity(if active {
                        1.
                    } else {
                        0.
                    })),
            );
        }
        let mut line = row().gap(px(8.)).pt(px(4.));
        if let Some(v) = info.voices.iter().find(|v| v.bit == self.job.audio) {
            let label = voice_name(v.bit);
            if info.audio & v.bit != 0 {
                if info.audio == v.bit {
                    line = line.child(subtitle("请至少保留一种语音。可先安装其他语言。"));
                } else {
                    line = line
                        .child(subtitle("请先切换游戏内语音。只移除校验通过的独有资源。"))
                        .child(space())
                        .child(
                            button(
                                cx,
                                action(Event::Run(Op::VoiceRemove)),
                                "trash",
                                &format!("确认卸载{label}"),
                                false,
                            )
                            .bg(rgba(tint(colors().error, 0x30))),
                        );
                }
            } else if info.free < v.disk.saturating_add(256 << 20) {
                line = line
                    .child(text("空间不足，释放后自动安装", 14., colors().error))
                    .child(space())
                    .child(button(
                        cx,
                        action(Event::Run(Op::VoiceAdd)),
                        "clock",
                        "加入队列",
                        true,
                    ));
            } else {
                line = line
                    .child(subtitle("仅安装所选语言，安装后可在游戏内切换。"))
                    .child(space())
                    .child(button(
                        cx,
                        action(Event::Run(Op::VoiceAdd)),
                        "download",
                        &format!("安装{label}"),
                        true,
                    ));
            }
        } else {
            line = line.child(subtitle(
                "选择一种语言进行安装或卸载。其他语言和游戏本体的共享文件会保留。",
            ));
        }
        body.child(line)
    }

    fn status(&self, cx: &Cx) -> Div {
        use super::game_settings::size;
        let run = |op: Op| button(cx, action(Event::Run(op)), "download", op.title(), true);
        let mut body = col().gap(px(14.));
        let mut line = row().gap(px(10.));
        if self.busy() || self.pending() {
            let status = self.phase();
            if let Some(p) = &self.progress {
                let mut details = row().gap(px(16.)).child(num(
                    format!("{:.1}%", p.percent * 100.),
                    24.,
                    colors().primary,
                ));
                if p.total > 0 {
                    details = details.child(subtitle(&format!(
                        "{}  /  {}",
                        size(p.finished.max(0) as u64),
                        size(p.total as u64)
                    )));
                }
                if p.speed > 0 && self.busy() {
                    details = details
                        .child(space())
                        .child(subtitle(&format!("{}/s", size(p.speed as u64))));
                }
                body = body.child(details).child(meter(
                    "download-progress",
                    (p.percent * 10000.) as usize,
                    10000,
                    colors().primary,
                ));
            }
            line = line
                .child(strong(status, 15., colors().text))
                .child(space());
            if !self.scheduled() {
                line = line
                    .child(subtitle(match self.job.op {
                        Op::Update | Op::Repair | Op::VoiceRemove => "移除后可能仍需更新或修复",
                        _ => "移除任务会保留已下载的文件",
                    }))
                    .child(button(
                        cx,
                        action(Event::Forget(self.id)),
                        "x",
                        "移除任务",
                        false,
                    ))
                    .child(button(
                        cx,
                        action(Event::Resume(self.id)),
                        "play",
                        if self.error.is_some() {
                            "重试"
                        } else {
                            "继续"
                        },
                        true,
                    ));
            } else if !self.stopping {
                line = line.child(button(
                    cx,
                    action(Event::Pause(self.id)),
                    "",
                    if self.pending() { "暂停" } else { "取消" },
                    false,
                ));
            }
        } else if let Some(info) = &self.info {
            if self.job.op == Op::VoiceInfo {
                return self.voice_options(info, cx);
            }
            if self.job.op == Op::PluginInfo {
                if info.plugins.is_empty() {
                    return body.child(strong("游戏插件已是最新", 15., colors().success));
                }
                let mut list = col()
                    .id("plugin-list")
                    .max_h(px(176.))
                    .overflow_y_scroll()
                    .gap(px(9.));
                for p in &info.plugins {
                    let local = if p.local.is_empty() {
                        "未记录版本"
                    } else {
                        &p.local
                    };
                    let version = if local == p.version {
                        format!("{local} · 需要修复")
                    } else {
                        format!("{local} → {}", p.version)
                    };
                    list = list.child(
                        row()
                            .w_full()
                            .gap(px(14.))
                            .child(strong(p.id.clone(), 14., colors().text).flex_1().truncate())
                            .child(
                                text(version, 14., colors().muted)
                                    .max_w(px(280.))
                                    .truncate(),
                            )
                            .child(subtitle(&size(p.bytes))),
                    );
                }
                line = line
                    .child(strong(
                        format!("预计下载 {}", size(info.bytes)),
                        14.,
                        colors().text,
                    ))
                    .child(space());
                line = if info.enough_space() {
                    line.child(subtitle("请先退出游戏")).child(run(Op::Plugin))
                } else {
                    line.child(strong("空间不足", 14., colors().error))
                        .child(button(
                            cx,
                            action(Event::Run(Op::Plugin)),
                            "clock",
                            "加入队列",
                            true,
                        ))
                };
                return body
                    .child(subtitle(&format!(
                        "只更新以下插件，游戏版本 {} 保持不变",
                        info.local
                    )))
                    .child(list)
                    .child(line);
            }
            let stat = |label: &str, value: String, color| {
                col()
                    .flex_1()
                    .gap(px(3.))
                    .child(text(label, 12., colors().muted))
                    .child(strong(value, 15., color).truncate())
            };
            let mut stats = row().child(stat("最新版本", info.latest.clone(), colors().text));
            if self.job.fresh {
                stats = stats
                    .child(stat("预计下载", size(info.bytes), colors().text))
                    .child(stat("安装大小", size(info.disk), colors().text));
                line = if !info.enough_space() && !info.resume {
                    line.child(strong(
                        "空间不足，请更改位置或排队等待",
                        14.,
                        colors().error,
                    ))
                    .child(space())
                    .child(button(
                        cx,
                        action(Event::Run(Op::Install)),
                        "clock",
                        "加入队列",
                        true,
                    ))
                } else {
                    line.child(space()).child(run(Op::Install))
                };
            } else {
                stats = stats.child(stat("本地版本", info.local.clone(), colors().text));
                let langs = [(1, "中"), (2, "英"), (4, "日"), (8, "韩")]
                    .into_iter()
                    .filter_map(|(bit, label)| (info.audio & bit != 0).then_some(label))
                    .collect::<Vec<_>>()
                    .join(" ");
                if self.job.game != Product::WUWA {
                    stats = stats.child(stat(
                        "已安装语音",
                        if langs.is_empty() {
                            "默认".into()
                        } else {
                            langs
                        },
                        colors().text,
                    ));
                }
                if info.update().is_some() {
                    line = line
                        .child(subtitle("将按需下载并校验游戏文件"))
                        .child(space())
                        .child(run(Op::Update));
                } else if self.job.op == Op::RepairInfo {
                    if self.job.game.separate_audio() {
                        let mut voices = row().gap(px(7.)).child(subtitle("校验语音"));
                        for (bit, label) in [(1, "中文"), (2, "英语"), (4, "日语"), (8, "韩语")]
                        {
                            let installed = info.audio & bit != 0;
                            voices = voices.child(
                                chip(
                                    cx,
                                    action(Event::Audio(bit)),
                                    label,
                                    installed || self.job.audio & bit != 0,
                                )
                                .when(installed, |s| {
                                    s.relative().opacity(0.65).child(
                                        layer().id(("existing-audio", bit as usize)).occlude(),
                                    )
                                }),
                            );
                        }
                        body = body.child(voices);
                    }
                    let note = if self.job.game == Product::Hoyo(LauncherGame::Honkai3) {
                        "按官方清单校验并补齐损坏或缺失的游戏文件。"
                    } else {
                        "按官方清单补齐损坏或缺失的文件。保留已装语音，额外勾选的语音将一并下载。"
                    };
                    body = body.child(text(note, 13., colors().muted));
                    line = line
                        .child(subtitle("请先退出游戏"))
                        .child(space())
                        .child(run(Op::Repair));
                } else {
                    let state = if self.job.game == Product::WUWA {
                        String::new()
                    } else if info.pre.is_empty() {
                        "暂未开放预下载".into()
                    } else if info.cached {
                        format!("{} 已预下载", info.pre)
                    } else {
                        format!("{} 可预下载", info.pre)
                    };
                    let hot = self.job.game == Product::Hoyo(LauncherGame::Genshin)
                        && info.hot_available();
                    if info.hot_check_failed {
                        body = body.child(subtitle("热更新检查失败，可点击「热更新」重试。"));
                    }
                    line = line
                        .child(strong(
                            if hot {
                                "有热更新"
                            } else {
                                "主版本已是最新"
                            },
                            14.,
                            colors().success,
                        ))
                        .child(subtitle(&state))
                        .child(space());
                    if self.job.game == Product::Hoyo(LauncherGame::Genshin) {
                        line = line.child(button(
                            cx,
                            action(Event::Run(Op::Hot)),
                            "refresh-cw",
                            "热更新",
                            hot,
                        ));
                    }
                    if !info.pre.is_empty() && !info.cached {
                        if info.bytes > 0 {
                            body = body.child(
                                row()
                                    .gap(px(8.))
                                    .child(icon("download", 16., colors().primary))
                                    .child(text("预计下载", 14., colors().muted))
                                    .child(strong(size(info.bytes), 15., colors().text)),
                            );
                        }
                        if !info.enough_space() {
                            line = line.child(button(
                                cx,
                                action(Event::Run(Op::Pre)),
                                "clock",
                                "排队预下载",
                                true,
                            ));
                        } else {
                            line = line.child(button(
                                cx,
                                action(Event::Run(Op::Pre)),
                                "download",
                                Op::Pre.title(),
                                !hot,
                            ));
                        }
                    }
                }
            }
            stats = stats.child(stat(
                "磁盘可用",
                size(info.free),
                if !info.enough_space() {
                    colors().error
                } else {
                    colors().text
                },
            ));
            body = body.child(stats);
        } else {
            line = line.child(space()).child(button(
                cx,
                action(Event::Run(self.job.op)),
                "refresh-cw",
                self.job.op.title(),
                true,
            ));
        }
        body.child(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_never_uses_the_previous_installation() {
        use crate::store::{Data, Game};
        let profile = tempfile::tempdir().unwrap();
        let mut d =
            Downloads::open(&ninix_storage::Database::open(profile.path()).unwrap()).unwrap();
        let mut data = Data::default();
        data.games.push(Game {
            name: "原神".into(),
            path: profile.path().join("YuanShen.exe"),
            cover: Some(profile.path().join("custom.png")),
            ..Default::default()
        });
        let mut job = Job::default();
        job.select_game(Product::Hoyo(LauncherGame::Zenless));
        job.op = Op::Install;
        job.select_folder(profile.path());
        d.tasks.push(Transfer::new(job, None));
        assert!(d.selected_task(&data).is_none());
        data.preview = Some(Product::Hoyo(LauncherGame::Zenless));
        assert!(d.selected_task(&data).is_some());
        assert_eq!(d.initial_game(), Product::Hoyo(LauncherGame::Zenless));
        assert!(data.current().is_none() && data.cover().is_none());
        assert_eq!(data.current_name(), Some("绝区零"));
        assert_eq!(data.selected_game(), Some(GameId::Zenless));
        assert!(!data.has_product(Product::Hoyo(LauncherGame::Zenless)));
        let saved = Data {
            preview: None,
            ..data.clone()
        };
        assert_eq!(saved.current_name(), Some("原神"));
        data.preview = Some(Product::Hoyo(LauncherGame::Genshin));
        assert!(Job::default().validate_new(&data).is_err());
        assert!(d.selected_task(&data).is_none());
        d.draft
            .job
            .select_game(Product::Hoyo(LauncherGame::Honkai3));
        assert_eq!(d.draft.job.audio, 0);
        d.draft
            .job
            .select_game(Product::Hoyo(LauncherGame::PetitPlanet));
        assert_eq!(d.draft.job.audio, 1);
        let wuwa = Product::Kuro(ninix_kuro_sdk::catalog::Game::WutheringWaves);
        data.preview = Some(wuwa);
        assert!(d.selected_task(&data).is_none() && d.has_other_tasks(&data));
        let local = d.tasks[0].job.path.join("Wuthering Waves.exe");
        assert!(d.badge(Some(wuwa), Some(&local)).is_none());
        assert!(!d.released(Product::Hoyo(LauncherGame::NexusAnima)));
        d.directory
            .releases
            .push((Product::Hoyo(LauncherGame::NexusAnima), true));
        assert!(d.released(Product::Hoyo(LauncherGame::NexusAnima)));
    }

    #[test]
    fn home_control_follows_the_installation_and_transfer_state() {
        let profile = tempfile::tempdir().unwrap();
        let mut d =
            Downloads::open(&ninix_storage::Database::open(profile.path()).unwrap()).unwrap();
        let game = profile.path().join("one/YuanShen.exe");
        let other = profile.path().join("two/StarRail.exe");
        let mut a = Transfer::new(
            Job {
                path: game.parent().unwrap().into(),
                op: Op::Update,
                fresh: false,
                ..Job::default()
            },
            None,
        );
        let b = Transfer::new(
            Job {
                game: Product::Hoyo(LauncherGame::StarRail),
                path: other.parent().unwrap().into(),
                op: Op::Pre,
                fresh: false,
                ..Job::default()
            },
            None,
        );
        assert!(!a.conflicts(&b.job));
        assert!(a.conflicts(&a.job));
        assert!(matches!(a.transfer_control().0, Event::Resume(_)));
        a.control = Some(Control::default());
        let id = a.id;
        d.tasks.extend([a, b]);
        assert!(d.blocks(&game) && !d.blocks(&other));
        d.tasks[1].control = Some(Control::default());
        d.task_mut(id).unwrap().pause();
        assert!(d.tasks[0].stopping && !d.tasks[1].stopping);
        assert!(d.blocks(&other));
        d.remove_task(id);
        assert!(!d.blocks(&game) && d.blocks(&other));
        assert!(d.task_mut(id).is_none());
    }
}
