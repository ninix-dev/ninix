//! 首页仅针对当前安装的设置。读清单、文件校验及网络传输都在工作线程上完成。
use super::components::preferences::{path_caption, segment, segments, separator, surface};
use super::*;
use crate::cutscenes::{self, Job, Library, Movie, Operation, Status};
use anyhow::{Context as _, Result, ensure};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

mod options;
mod view;
use options::{Edit, Editor, Tab};
pub(super) use view::size;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Open,
    DesktopLink,
    Close,
    Tab(Tab),
    Edit(Edit),
    ToggleHotCheck,
    Resources,
    Refresh,
    Filter(usize),
    Choose(usize),
    HideMenu,
    Show(Operation),
    Toggle(usize),
    ToggleVisible,
    Review,
    Apply,
    Cancel,
}
fn action(e: Event) -> Action {
    Action::GameSettings(e)
}

struct Progress {
    bytes: u64,
    total: u64,
    cancelled: Arc<AtomicBool>,
}

pub(crate) struct Dialog {
    focus: gpui::FocusHandle,
    exe: PathBuf,
    tab: Tab,
    editor: Editor,
    scan: Option<gpui::Task<()>>,
    library: Option<Library>,
    error: Option<String>,
    options: [Vec<String>; 3],
    filters: [usize; 3],
    menu: Option<usize>,
    visible: Vec<usize>,
    selected: BTreeSet<usize>,
    op: Operation,
    review: bool,
    progress: Option<Progress>,
}

impl Dialog {
    pub(crate) fn operating(&self) -> bool {
        self.progress.is_some()
    }

    fn new(exe: PathBuf, editor: Editor, cx: &Cx) -> Self {
        Self {
            focus: cx.focus_handle(),
            exe,
            tab: Tab::Overview,
            editor,
            scan: None,
            library: None,
            error: None,
            options: Default::default(),
            filters: [0; 3],
            menu: None,
            visible: vec![],
            selected: BTreeSet::new(),
            op: Operation::Remove,
            review: false,
            progress: None,
        }
    }

    fn set_library(&mut self, loaded: Result<Library>) {
        self.scan = None;
        self.error = None;
        self.library = match loaded {
            Ok(lib) => Some(lib),
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                None
            }
        };
        self.options = [
            vec!["全部版本".into(), "过往版本".into()],
            vec!["全部任务".into()],
            vec!["全部主角".into()],
        ];
        if let Some(lib) = &self.library {
            for movie in &lib.movies {
                let label = &movie.label;
                for (options, value) in self.options.iter_mut().zip([
                    label.version.as_str(),
                    label.category.as_str(),
                    label.character.as_deref().unwrap_or_default(),
                ]) {
                    if !value.is_empty() && !options.iter().any(|s| s == value) {
                        options.push(value.to_owned());
                    }
                }
            }
        }
        self.filters = [0; 3];
        self.filter();
    }

    fn filter(&mut self) {
        self.selected.clear();
        self.visible.clear();
        let Some(lib) = &self.library else { return };
        let [version, category, character] = self.filters;
        let current = lib.install.version.rsplit_once('.').map_or("", |s| s.0);
        for (idx, m) in lib.movies.iter().enumerate() {
            let l = &m.label;
            let past = || {
                let pair = |s: &str| -> Option<(u16, u16)> {
                    let (a, b) = s.split_once('.')?;
                    Some((a.parse().ok()?, b.parse().ok()?))
                };
                matches!((pair(&l.version),pair(current)),(Some(v),Some(now)) if v<now)
            };
            if (self.op == Operation::Restore) != (m.status == Status::Missing)
                || (version == 1 && !past())
                || (version > 1 && self.options[0][version] != l.version)
                || (category > 0 && self.options[1][category] != l.category)
                || (character > 0 && Some(&self.options[2][character]) != l.character.as_ref())
            {
                continue;
            }
            self.visible.push(idx);
        }
    }

    fn total(&self, lib: &Library) -> u64 {
        self.selected
            .iter()
            .map(|&i| lib.movies[i].asset.size)
            .sum()
    }

    fn available(&self, app: &Ninix, lib: &Library) -> bool {
        let i = app.lib.data.selected;
        !lib.running
            && !app.downloads.blocks(&self.exe)
            && !app.lib.running(i)
            && !app.lib.starting(i)
            && !(self.op == Operation::Restore && app.media.offline())
    }
}

impl Ninix {
    fn load_movies(&mut self, cx: &mut Cx) {
        let Some(d) = self.game_settings.as_mut() else {
            return;
        };
        d.library = None;
        d.error = None;
        d.selected.clear();
        d.visible.clear();
        let exe = d.exe.clone();
        let dir = self.lib.cache.clone();
        let selected = exe.clone();
        let online = !self.media.offline();
        let work = cx.background_spawn(async move { cutscenes::scan(&exe, &dir, online) });
        // 对话框关闭时丢弃回调，避免旧扫描覆盖下一个安装的状态。
        d.scan = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(dialog) = &mut app.game_settings
                    && dialog.exe == selected
                {
                    dialog.set_library(result);
                    cx.notify();
                }
            });
        }));
    }

    pub(crate) fn game_settings_event(&mut self, e: Event, cx: &mut Cx) -> Result<()> {
        let game = self.lib.data.current().context("请先选择游戏")?;
        if e == Event::Open && self.game_settings.is_none() {
            self.notice = None;
            self.hovered = None;
            self.game_settings = Some(Dialog::new(
                game.path.clone(),
                Editor::load(&self.lib.dir, &game.path, self.battle.launch_accounts()),
                cx,
            ));
            return Ok(());
        }
        let Some(d) = self.game_settings.as_mut() else {
            return Ok(());
        };
        ensure!(game.path == d.exe, "当前游戏已变更");
        if let Some(p) = &d.progress {
            if e == Event::Cancel {
                p.cancelled.store(true, Ordering::Relaxed);
            }
            return Ok(());
        }
        if d.review && !matches!(e, Event::Apply | Event::Close | Event::Cancel) {
            return Ok(());
        }
        let menu = d.menu.take();
        match e {
            Event::Open | Event::HideMenu => (),
            Event::DesktopLink => {
                let id = d.editor.shortcut_id(&self.lib.dir, &game.path)?;
                let mut name = game.name.clone();
                if self
                    .lib
                    .data
                    .games
                    .iter()
                    .any(|other| other.name == game.name && other.path != game.path)
                    && let Some(folder) = game.path.parent().and_then(|p| p.file_name())
                {
                    name.push_str(&format!(" · {}", folder.to_string_lossy()));
                }
                self.create_shortcut(game.path.clone(), name, id, cx)?;
            }
            Event::Close if menu.is_some() => (),
            Event::Close | Event::Cancel if d.review => d.review = false,
            Event::Close | Event::Cancel => self.game_settings = None,
            Event::Tab(tab) => {
                d.tab = tab;
                d.editor.blur();
            }
            Event::Edit(edit) => self.edit_options(edit, cx)?,
            Event::ToggleHotCheck => {
                ensure!(cutscenes::supported(&d.exe), "暂仅支持原神正式服");
                let enabled = !self.media.checks_hot_updates(&d.exe);
                self.media
                    .set_hot_update_check(&self.lib.dir, &d.exe, Some(enabled))?;
                self.downloads.forget_location(&d.exe);
                self.check_preload(cx);
            }

            Event::Resources | Event::Refresh => {
                ensure!(cutscenes::supported(&d.exe), "暂仅支持原神正式服");
                d.tab = Tab::Resources;
                d.editor.blur();
                if d.scan.is_none() && (d.library.is_none() || e == Event::Refresh) {
                    self.load_movies(cx)
                }
            }
            Event::Filter(i) => {
                if menu != Some(i) {
                    d.menu = Some(i)
                }
            }
            Event::Choose(idx) => {
                if let Some(i) = menu
                    && idx < d.options[i].len()
                {
                    d.filters[i] = idx;
                    d.filter();
                }
            }
            Event::Show(op) => {
                if d.op != op {
                    d.op = op;
                    d.filter();
                }
            }
            Event::Toggle(i) => {
                if d.visible.contains(&i)
                    && d.library
                        .as_ref()
                        .is_some_and(|lib| lib.movies[i].status != Status::Changed)
                    && !d.selected.remove(&i)
                {
                    d.selected.insert(i);
                }
            }
            Event::ToggleVisible => {
                if d.selected.is_empty() {
                    if let Some(lib) = &d.library {
                        d.selected.extend(
                            d.visible
                                .iter()
                                .copied()
                                .filter(|&i| lib.movies[i].status != Status::Changed),
                        );
                    }
                } else {
                    d.selected.clear();
                }
            }
            Event::Review | Event::Apply => {
                let d = self.game_settings.as_ref().unwrap();
                let lib = d.library.as_ref().context("请等待资源清单加载完成")?;
                ensure!(
                    d.available(self, lib),
                    "请检查游戏运行状态和联网设置，再刷新清单"
                );
                ensure!(!d.selected.is_empty(), "请选择资源");
                if e == Event::Review {
                    self.game_settings.as_mut().unwrap().review = true;
                } else if d.review {
                    let job = Job {
                        install: lib.install.clone(),
                        op: d.op,
                        files: d
                            .selected
                            .iter()
                            .map(|&i| lib.movies[i].asset.clone())
                            .collect(),
                    };
                    self.run_movie_job(job, cx);
                }
            }
        }
        Ok(())
    }

    fn run_movie_job(&mut self, job: Job, cx: &mut Cx) {
        let cancel = Arc::new(AtomicBool::new(false));
        let op = job.op;
        let count = job.files.len();
        let total = job.files.iter().map(|a| a.size).sum();
        let d = self.game_settings.as_mut().unwrap();
        d.review = false;
        d.progress = Some(Progress {
            bytes: 0,
            total,
            cancelled: cancel.clone(),
        });
        let (tx, rx) = async_channel::bounded(1);
        let work = cx.background_spawn(async move {
            let mut last = Instant::now();
            job.run(&cancel, |bytes| {
                if last.elapsed() >= Duration::from_millis(120) {
                    let _ = tx.try_send(bytes);
                    last = Instant::now();
                }
            })
        });
        cx.spawn(async move |this, cx| {
            while let Ok(bytes) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    if let Some(p) = app.game_settings.as_mut().and_then(|d| d.progress.as_mut()) {
                        p.bytes = bytes;
                        cx.notify();
                    }
                });
            }
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(d) = app.game_settings.as_mut() {
                    d.progress = None;
                    if app.media.checks_hot_updates(&d.exe) {
                        app.downloads.forget_location(&d.exe);
                    }
                    if result.is_ok() {
                        d.op = match op {
                            Operation::Remove => Operation::Restore,
                            Operation::Restore => Operation::Remove,
                        };
                    }
                    app.load_movies(cx);
                }
                let verb = if op == Operation::Remove {
                    "移除"
                } else {
                    "恢复"
                };
                match result {
                    Ok(()) => app.message(
                        format!("已{verb} {count} 个过场动画 · {}", view::size(total)),
                        false,
                        cx,
                    ),
                    Err(e) => app.message(format!("{e:#}"), true, cx),
                }
            });
        })
        .detach();
    }
}
