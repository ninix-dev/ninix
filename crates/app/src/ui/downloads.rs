use super::*;
use crate::download::{Control, Info, Job, Op, Progress, Reply};
use anyhow::{Context as _, Result, ensure};
use ninix_hoyo_sdk::catalog::LauncherGame;
use std::{
    fs,
    path::{Path, PathBuf},
};
mod folders;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Event {
    Open,
    Install,
    ShowTask,
    Close,
    Manage(usize),
    DefaultFolder,
    Folder(folders::Browse),
    Reservation,
    Region(bool),
    Audio(u8),
    Run(Op),
    Pause,
    Resume,
    Forget,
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
    focus: Option<gpui::FocusHandle>,
    pub(super) directory: crate::feed::Feed,
    loading_directory: bool,
    folder: Option<folders::Picker>,
    job: Job,
    info: Option<Info>,
    control: Option<Control>,
    stopping: bool,
    progress: Option<Progress>,
    error: Option<String>,
    completed: Option<String>,
}

impl Downloads {
    pub fn open(db: &ninix_storage::Database) -> Result<Self> {
        Ok(Self {
            focus: None,
            directory: Default::default(),
            loading_directory: false,
            folder: None,
            job: Job::restore(db)?,
            info: None,
            control: None,
            stopping: false,
            progress: db.progress()?,
            error: None,
            completed: None,
        })
    }

    pub fn choosing_folder(&self) -> bool {
        self.focus.is_some() && self.job.fresh && !self.pending() && !self.busy()
    }

    pub fn busy(&self) -> bool {
        self.control.is_some()
    }
    pub(super) fn pending(&self) -> bool {
        self.job.op != Op::Info
    }
    pub fn blocks(&self, exe: &Path) -> bool {
        self.pending() && self.job.matches(exe) && (self.busy() || self.job.op != Op::Pre)
    }

    pub fn pause(&mut self) {
        if let Some(control) = &self.control {
            control.pause();
            self.stopping = true;
        }
    }

    fn transfer_control(&self) -> (Event, &'static str, &'static str) {
        if self.stopping {
            (Event::Open, "circle-dot", "等待")
        } else if self.busy() {
            (Event::Pause, "pause", "暂停")
        } else if self.error.is_some() {
            (Event::Resume, "refresh-cw", "重试")
        } else {
            (Event::Resume, "play", "继续")
        }
    }

    pub(crate) fn sync_directory(&mut self, feed: &crate::feed::Feed) {
        if !feed.releases.is_empty() {
            self.directory.releases.clone_from(&feed.releases);
        }
    }

    pub(super) fn released(&self, game: LauncherGame) -> bool {
        self.directory
            .releases
            .iter()
            .find(|(id, _)| *id == game)
            .map_or(game != LauncherGame::NexusAnima, |(_, available)| {
                *available
            })
    }

    pub(crate) fn initial_game(&self) -> LauncherGame {
        if self.pending() {
            self.job.game
        } else {
            LauncherGame::Genshin
        }
    }

    pub(crate) fn close_dialog(&mut self) {
        self.focus = None;
        self.folder = None;
    }

    fn applies_to(&self, game: Option<LauncherGame>, exe: Option<&Path>) -> bool {
        self.pending()
            && match exe {
                Some(exe) => self.job.matches(exe),
                None => self.job.fresh && game == Some(self.job.game),
            }
    }

    pub(super) fn selected_task(&self, data: &crate::store::Data) -> bool {
        self.applies_to(data.preview, data.current().map(|g| g.path.as_path()))
    }

    pub(super) fn badge(
        &self,
        game: Option<LauncherGame>,
        exe: Option<&Path>,
    ) -> Option<(&'static str, &'static str)> {
        if !self.applies_to(game, exe) {
            return None;
        }
        Some(if self.stopping {
            ("pause", "正在暂停")
        } else if self.busy() {
            ("circle-dot", self.phase())
        } else if self.error.is_some() {
            ("refresh-cw", "任务中断")
        } else {
            ("pause", "已暂停")
        })
    }

    pub(super) fn inline_task(&self, data: &crate::store::Data) -> bool {
        self.selected_task(data) && (self.job.op != Op::Pre || self.busy())
    }

    pub(super) fn install_button(&self, cx: &Cx, game: LauncherGame, glass: Div) -> Div {
        let (event, label) = if !self.released(game) {
            if game == LauncherGame::NexusAnima {
                (Event::Reservation, "官网预约")
            } else {
                (Event::Reservation, "暂未开放下载")
            }
        } else if self.pending() {
            (Event::ShowTask, "查看当前任务")
        } else if self.busy() {
            (Event::Open, "正在检查版本")
        } else {
            (Event::Install, "下载游戏")
        };
        let title = if self.pending() && matches!(event, Event::ShowTask) {
            self.home_label().unwrap_or_default()
        } else {
            format!("{} · {label}", game.title())
        };
        row()
            .gap(px(10.))
            .child(
                glass.child(
                    press_named(cx, Action::Pick(Pick::Game), "locate-exe")
                        .h_full()
                        .px(px(16.))
                        .gap(px(7.))
                        .rounded_full()
                        .tooltip(home::hint("选择已安装的游戏主程序"))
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
                    .tooltip(home::hint(title))
                    .child(strong(label, 15., colors().on_primary())),
            )
    }

    fn phase(&self) -> &'static str {
        if self.stopping {
            return "正在暂停…";
        }
        if self.error.is_some() {
            return "任务中断";
        }
        if !self.busy() {
            return "已暂停";
        }
        if !self.pending() {
            return "检查版本和资源…";
        }
        match self.progress.as_ref().map(|p| p.step.as_str()) {
            Some("Downloading") => match self.job.op {
                Op::Pre => "预下载中",
                Op::Update | Op::Hot => "更新中",
                _ => "下载中",
            },
            Some("Verifying") => "校验文件",
            Some("Patching") => "合并补丁",
            Some("Decompressing") => "解压中",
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
                    .tooltip(home::hint(format!("{detail} · {label}")))
                    .child(progress_ring(p.map_or(0., |p| p.percent), glyph))
                    .when_some(self.percent_label(), |s, label| {
                        s.child(num(label, 15., 0xffffff))
                    })
                    .child(text(status, 13., 0xe6ebfa).min_w_0().truncate()),
            )
            .child(
                press_named(cx, action(Event::Open), "task-info")
                    .size(px(home::LAUNCH_HEIGHT))
                    .rounded_full()
                    .hover(|s| s.bg(rgba(0xffffff20)))
                    .tooltip(home::hint("查看任务详情"))
                    .child(icon("info", 18., 0xffffff)),
            )
    }

    pub(super) fn task_shortcut(&self, cx: &Cx, glass: Div, data: &crate::store::Data) -> Div {
        let event = if self.selected_task(data) {
            Event::Open
        } else {
            Event::ShowTask
        };
        let glyph = if self.busy() {
            "download"
        } else if self.error.is_some() {
            "refresh-cw"
        } else {
            "pause"
        };
        glass.child(
            press(cx, action(event))
                .h_full()
                .px(px(13.))
                .gap(px(6.))
                .rounded_full()
                .hover(|s| s.bg(rgba(0xffffff20)))
                .tooltip(home::hint(self.home_label().unwrap_or_default()))
                .child(icon(glyph, 16., 0xffffff))
                .when_some(self.percent_label(), |s, label| {
                    s.child(num(label, 14., 0xffffff))
                }),
        )
    }

    pub(super) fn home_label(&self) -> Option<String> {
        if !self.pending() {
            return None;
        }
        let mut label = format!("{}  ·  {}", self.job.game.title(), self.phase());
        if let Some(percent) = self.percent_label() {
            label.push_str(&format!("  {percent}"));
        }
        Some(label)
    }

    fn reset(&mut self, job: Job) {
        self.folder = None;
        self.job = job;
        self.error = None;
        self.info = None;
        self.progress = None;
        self.completed = None;
    }
}

impl Ninix {
    pub(crate) fn load_game_icons(&mut self, cx: &mut Cx) {
        if self.downloads.loading_directory
            || !self.downloads.directory.icons.is_empty()
            || !self.media.feeds.is_empty()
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
        ensure!(
            d.job.fresh && !d.busy() && !d.pending(),
            "任务已变化，请重新选择目录"
        );
        d.job.validate_new(&self.lib.data)?;
        ensure!(d.released(d.job.game), "该游戏暂未开放下载");
        d.folder = None;
        d.job.select_folder(folder);
        d.info = None;
        self.start_download(Op::Info, cx)
    }

    pub(crate) fn download_event(&mut self, e: Event, cx: &mut Cx) -> Result<()> {
        match e {
            Event::Close => {
                if self.downloads.folder.take().is_none() {
                    self.downloads.close_dialog();
                }
                return Ok(());
            }
            Event::ShowTask => {
                let d = &self.downloads;
                if d.pending() {
                    if let Some(i) = self
                        .lib
                        .data
                        .games
                        .iter()
                        .position(|g| d.job.matches(&g.path))
                    {
                        self.act(Action::Select(i), cx)?;
                    } else if d.job.fresh && !self.lib.data.has_product(d.job.game) {
                        self.act(Action::Preview(d.job.game), cx)?;
                        self.enter_page(Page::Home, cx);
                    } else {
                        self.downloads.focus = Some(cx.focus_handle());
                    }
                }
                return Ok(());
            }
            Event::Open | Event::Install | Event::Manage(_) => {
                let mut check = false;
                let locked = self.downloads.pending() || self.downloads.busy();
                if !locked {
                    match e {
                        Event::Manage(i) => {
                            let game = self.lib.data.games.get(i).context("找不到游戏")?;
                            let job = Job::installed(&game.path)?;
                            if self.lib.data.preview.is_some() || i != self.lib.data.selected {
                                self.act(Action::Select(i), cx)?;
                            }
                            self.downloads.reset(job);
                            check = true;
                        }
                        Event::Install => {
                            let game = self.lib.data.preview.context("该游戏已安装")?;
                            ensure!(self.downloads.released(game), "此游戏暂未开放下载");
                            let d = &mut self.downloads;
                            if d.job.game != game || !d.job.fresh {
                                let mut job = Job::default();
                                job.select_game(game);
                                d.reset(job);
                            }
                            d.job.validate_new(&self.lib.data)?;
                            if d.job.path.as_os_str().is_empty()
                                && let Some(home) = dirs::home_dir()
                            {
                                d.job.select_folder(&home.join("Games"));
                            }
                            check = !d.job.path.as_os_str().is_empty();
                        }
                        _ => (),
                    }
                }
                self.enter_page(Page::Home, cx);
                self.downloads.focus = Some(cx.focus_handle());
                if check && !self.media.offline() {
                    self.start_download(Op::Info, cx)?;
                }
                return Ok(());
            }
            Event::Pause => {
                self.downloads.pause();
                return Ok(());
            }
            _ => (),
        }
        if matches!(e, Event::Reservation) {
            if self.lib.data.preview == Some(LauncherGame::NexusAnima) {
                cx.open_url("https://yyjl.mihoyo.com/");
            } else {
                anyhow::bail!("该游戏暂未开放下载");
            }
            return Ok(());
        }
        let d = &mut self.downloads;
        ensure!(!d.busy(), "请等待当前任务结束");
        if matches!(e, Event::Forget) {
            self.forget_download()?;
            self.downloads.reset(Job::default());
            self.downloads.close_dialog();
            return Ok(());
        }
        if matches!(e, Event::Resume) && d.pending() {
            let op = d.job.op;
            return self.start_download(op, cx);
        }
        ensure!(!d.pending(), "请先完成当前任务");
        d.error = None;
        d.completed = None;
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
                            d.job.game != LauncherGame::Honkai3 && matches!(bit, 1 | 2 | 4 | 8),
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
                    self.start_download(Op::Info, cx)?;
                }
            }
            Event::Run(op) => self.start_download(op, cx)?,
            _ => (),
        }
        Ok(())
    }

    fn forget_download(&self) -> Result<()> {
        self.lib.db.clear_download()
    }

    fn start_download(&mut self, op: Op, cx: &mut Cx) -> Result<()> {
        let d = &mut self.downloads;
        let mut job = d.job.clone();
        if job.fresh || op == Op::Install {
            job.validate_new(&self.lib.data)?;
            ensure!(d.released(job.game), "该游戏暂未开放下载");
            ensure!(matches!(op, Op::Info | Op::Install), "无效的安装操作");
        }
        ensure!(!self.media.offline(), "请先在设置里关闭离线模式");
        ensure!(!job.path.as_os_str().is_empty(), "请先选择安装位置");
        if op != Op::Info {
            for (i, game) in self.lib.data.games.iter().enumerate() {
                if job.matches(&game.path) {
                    ensure!(
                        !self.lib.running(i) && !self.lib.starting(i),
                        "请退出游戏再继续"
                    );
                }
            }
            if !d.pending() {
                let info = d.info.as_ref().context("请先检查版本")?;
                job.target = if op == Op::Pre {
                    &info.pre
                } else {
                    &info.latest
                }
                .clone();
            }
        }
        job.op = op;
        let (control, rx) = Control::start(job.clone(), &self.lib.db)?;
        let last_progress = if d.pending() { d.progress.take() } else { None };
        d.reset(job);
        d.progress = last_progress;
        if op != Op::Info {
            d.close_dialog();
        }
        d.control = Some(control);
        d.stopping = false;
        cx.spawn(async move |this, cx| {
            while let Ok(reply) = rx.recv().await {
                if this
                    .update(cx, |app, cx| {
                        app.download_reply(reply, cx);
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

    fn download_reply(&mut self, reply: Reply, cx: &mut Cx) {
        let d = &mut self.downloads;
        if let Reply::Progress(progress) = reply {
            d.progress = Some(progress);
            return;
        }
        d.control = None;
        d.stopping = false;
        match reply {
            Reply::Info(info) => d.info = Some(info),
            Reply::Paused | Reply::Progress(_) => (),
            Reply::Error { message } => {
                d.error = Some(message);
                if d.focus.is_none() {
                    self.message("下载任务失败，请在首页查看详情", true, cx);
                }
            }
            Reply::Done { executable } => {
                let op = d.job.op;
                let product = d.job.game;
                let summary = format!("{} · {}完成", d.job.game.title(), op.title());
                d.job.fresh = false;
                d.job.op = Op::Info;
                d.progress = None;
                d.completed = Some(summary.clone());
                if let Err(e) = self.forget_download() {
                    self.downloads.error = Some(format!("无法清除任务记录 · {e}"));
                }
                if op == Op::Install {
                    match self.lib.finish_install(product, executable) {
                        Ok(true) => {
                            self.follow_game(cx);
                            self.sync_playback(cx);
                        }
                        Ok(false) => (),
                        Err(e) => {
                            self.message(format!("已安装，请手动添加游戏 · {e}"), true, cx);
                            return;
                        }
                    }
                }
                self.message(summary, false, cx);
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
        let body = if let Some(picker) = &d.folder {
            picker.render(cx)
        } else {
            self.download_options(cx)
        };
        let dialog = col()
            .id("download-options")
            .occlude()
            .w(px(if d.folder.is_some() { 720. } else { 568. }))
            .p(px(24.))
            .gap(px(18.))
            .rounded(px(16.))
            .border_1()
            .border_color(rgba(0xffffff33))
            .bg(rgba(tint(colors().surface, 0xe8)))
            .shadow_lg()
            .child(body);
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
        let job = &d.job;
        let locked = d.busy() || d.pending();
        let heading = if d.pending() {
            job.op.title()
        } else if job.fresh {
            "安装游戏"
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
            .when(!locked && !job.fresh, |s| {
                s.child(
                    small(cx, action(Event::Run(Op::Info)), "refresh-cw")
                        .tooltip(home::hint("重新检查版本")),
                )
            })
            .child(small(cx, action(Event::Close), "x").tooltip(home::hint("关闭")));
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
            if job.game == LauncherGame::Honkai3 {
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
                        s.child(strong(job.target.clone(), 16., colors().primary))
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
                        .tooltip(home::hint(path)),
                )
                .when(empty && !locked, |s| {
                    s.child(
                        button(cx, action(Event::DefaultFolder), "", "默认位置", false)
                            .tooltip(home::hint("用户目录下的 Games 文件夹")),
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
        if let Some(err) = &d.error {
            body = body.child(
                text(err, 14., colors().error)
                    .truncate()
                    .id("download-error")
                    .tooltip(home::hint(err.clone())),
            );
        }
        body
    }
}

impl Downloads {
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
            if !self.busy() {
                line = line
                    .child(subtitle("移除任务会保留已下载的文件"))
                    .child(button(cx, action(Event::Forget), "x", "移除任务", false))
                    .child(button(
                        cx,
                        action(Event::Resume),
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
                    action(Event::Pause),
                    "",
                    if self.pending() { "暂停" } else { "取消" },
                    false,
                ));
            }
        } else if let Some(info) = &self.info {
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
                line = if info.free < info.disk.saturating_add(256 << 20) && !info.resume {
                    line.child(strong(
                        "磁盘可用空间不足，请更改安装位置",
                        14.,
                        colors().error,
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
                stats = stats.child(stat(
                    "已安装语音",
                    if langs.is_empty() {
                        "默认".into()
                    } else {
                        langs
                    },
                    colors().text,
                ));
                if info.local != info.latest {
                    line = line
                        .child(subtitle("将按需下载并校验游戏文件"))
                        .child(space())
                        .child(run(Op::Update));
                } else {
                    let state = if info.pre.is_empty() {
                        "暂未开放预下载".into()
                    } else if info.cached {
                        format!("{} 已预下载", info.pre)
                    } else {
                        format!("{} 可预下载", info.pre)
                    };
                    line = line
                        .child(strong("已是最新版", 14., colors().success))
                        .child(subtitle(&state))
                        .child(space());
                    if self.job.game == LauncherGame::Genshin {
                        line = line.child(button(
                            cx,
                            action(Event::Run(Op::Hot)),
                            "refresh-cw",
                            "热更新",
                            false,
                        ));
                    }
                    if !info.pre.is_empty() && !info.cached {
                        line = line.child(run(Op::Pre));
                    }
                }
            }
            stats = stats.child(stat(
                "磁盘可用",
                size(info.free),
                if info.free < info.disk {
                    colors().error
                } else {
                    colors().text
                },
            ));
            body = body.child(stats);
        } else {
            if let Some(summary) = &self.completed {
                line = line.child(strong(summary, 15., colors().success));
            }
            line = line.child(space()).child(button(
                cx,
                action(Event::Run(Op::Info)),
                "refresh-cw",
                "检查版本",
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
        d.job.select_game(LauncherGame::Zenless);
        d.job.op = Op::Install;
        d.job.select_folder(profile.path());
        assert!(!d.selected_task(&data));
        data.preview = Some(LauncherGame::Zenless);
        assert!(d.selected_task(&data));
        assert_eq!(d.initial_game(), LauncherGame::Zenless);
        assert!(data.current().is_none() && data.cover().is_none());
        assert_eq!(data.current_name(), Some("绝区零"));
        assert_eq!(data.selected_game(), Some(GameId::Zenless));
        assert!(!data.has_product(LauncherGame::Zenless));
        let saved = Data {
            preview: None,
            ..data.clone()
        };
        assert_eq!(saved.current_name(), Some("原神"));
        data.preview = Some(LauncherGame::Genshin);
        assert!(Job::default().validate_new(&data).is_err());
        assert!(!d.selected_task(&data));
        d.job.select_game(LauncherGame::Honkai3);
        assert_eq!(d.job.audio, 0);
        d.job.select_game(LauncherGame::PetitPlanet);
        assert_eq!(d.job.audio, 1);
        assert!(!d.released(LauncherGame::NexusAnima));
        d.directory.releases.push((LauncherGame::NexusAnima, true));
        assert!(d.released(LauncherGame::NexusAnima));
    }

    #[test]
    fn home_control_follows_the_installation_and_transfer_state() {
        let profile = tempfile::tempdir().unwrap();
        let mut d =
            Downloads::open(&ninix_storage::Database::open(profile.path()).unwrap()).unwrap();
        d.job.path = profile.path().join("one");
        let game = d.job.path.join("YuanShen.exe");
        let other = profile.path().join("two/YuanShen.exe");
        assert!(!d.blocks(&game));
        assert!(d.home_label().is_none());
        d.job.op = Op::Update;
        assert!(!d.blocks(&other));
        assert!(d.blocks(&game));
        assert!(matches!(d.transfer_control().0, Event::Resume));
        d.control = Some(Control::default());
        assert!(matches!(d.transfer_control().0, Event::Pause));
        d.pause();
        assert!(matches!(d.transfer_control().0, Event::Open));
        d.control = None;
        d.stopping = false;
        d.job.op = Op::Pre;
        assert!(!d.blocks(&game));
        assert!(d.home_label().unwrap().contains("已暂停"));
    }
}
