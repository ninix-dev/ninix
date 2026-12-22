//! 任务的界面标识只在本次运行中有效，持久化键是安装目录。
//! 异步回调按 ID 分派，移除一个任务不会让其他任务的消息落到错误的行。
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

pub(in crate::ui) struct Transfer {
    pub(super) id: u64,
    pub(super) job: Job,
    pub(super) info: Option<Info>,
    pub(super) control: Option<Control>,
    pub(super) stopping: bool,
    pub(super) progress: Option<Progress>,
    pub(super) error: Option<String>,
}

impl Transfer {
    pub(super) fn new(job: Job, progress: Option<Progress>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            job,
            info: None,
            control: None,
            stopping: false,
            progress,
            error: None,
        }
    }

    pub(in crate::ui) fn busy(&self) -> bool {
        self.control.is_some()
    }

    pub(super) fn pending(&self) -> bool {
        !self.job.op.query()
    }

    pub(super) fn pause(&mut self) {
        if let Some(control) = &self.control {
            control.pause();
            self.stopping = true;
        }
    }

    pub(super) fn applies_to(&self, game: Option<LauncherGame>, exe: Option<&Path>) -> bool {
        match exe {
            Some(exe) => self.job.matches(exe),
            None => self.job.fresh && game == Some(self.job.game),
        }
    }

    pub(super) fn conflicts(&self, other: &Job) -> bool {
        let a = ninix_storage::path_key(&self.job.path);
        let b = ninix_storage::path_key(&other.path);
        // 父子安装目录同样会互相影响清理和校验。同一款游戏也只能发起一次全新安装。
        a.starts_with(&b)
            || b.starts_with(&a)
            || self.job.fresh && other.fresh && self.job.game == other.game
    }
}

impl Downloads {
    pub(super) fn task_mut(&mut self, id: u64) -> Option<&mut Transfer> {
        if self.draft.id == id {
            Some(&mut self.draft)
        } else {
            self.tasks.iter_mut().find(|t| t.id == id)
        }
    }

    pub(super) fn task(&self, id: u64) -> Option<&Transfer> {
        self.tasks.iter().find(|t| t.id == id)
    }

    pub(in crate::ui) fn selected_task(&self, data: &crate::store::Data) -> Option<&Transfer> {
        self.tasks
            .iter()
            .find(|t| t.applies_to(data.preview, data.current().map(|g| g.path.as_path())))
    }

    pub(in crate::ui) fn inline_task(&self, data: &crate::store::Data) -> Option<&Transfer> {
        self.selected_task(data).filter(|t| t.job.op != Op::Pre)
    }

    pub(in crate::ui) fn has_other_tasks(&self, data: &crate::store::Data) -> bool {
        !self.tasks.is_empty() && (self.tasks.len() > 1 || self.selected_task(data).is_none())
    }

    pub fn busy(&self) -> bool {
        self.draft.busy() || self.tasks.iter().any(Transfer::busy)
    }

    pub(crate) fn forget_location(&mut self, exe: &Path) {
        self.preloads.forget(exe);
    }

    pub(crate) fn has_task_in(&self, exe: &Path) -> bool {
        exe.parent().is_some_and(|dir| {
            let dir = ninix_storage::path_key(dir);
            self.tasks.iter().any(|t| {
                let root = ninix_storage::path_key(&t.job.path);
                root.starts_with(&dir) || dir.starts_with(root)
            })
        })
    }

    pub fn blocks(&self, exe: &Path) -> bool {
        self.tasks
            .iter()
            .any(|t| t.job.matches(exe) && (t.busy() || t.job.op != Op::Pre))
    }

    pub(crate) fn pause_offline(&mut self) {
        self.preloads.cancel();
        self.draft.pause();
        for t in &mut self.tasks {
            t.pause();
        }
    }

    pub(in crate::ui) fn task_shortcut(&self, cx: &Cx, glass: Div) -> Div {
        let active = self.tasks.iter().filter(|t| t.busy()).count();
        glass.child(
            press_named(cx, action(Event::List), "task-list")
                .h_full()
                .px(px(13.))
                .gap(px(7.))
                .rounded_full()
                .hover(|s| s.bg(rgba(0xffffff20)))
                .tooltip(hint(format!("下载任务 · {active} 个正在进行")))
                .child(icon("download", 16., 0xffffff))
                .child(num(self.tasks.len().to_string(), 14., 0xffffff)),
        )
    }

    pub(super) fn task_list(&self, cx: &Cx, height: f32) -> Div {
        use super::super::game_settings::size;
        let active = self.tasks.iter().filter(|t| t.busy()).count();
        let speed = self
            .tasks
            .iter()
            .filter(|t| t.busy())
            .filter_map(|t| t.progress.as_ref())
            .map(|p| p.speed.max(0) as u64)
            .sum();
        let mut list = col()
            .id("task-rows")
            .max_h(px((height - 200.).max(160.)))
            .gap(px(10.))
            .overflow_y_scroll();
        for t in &self.tasks {
            let (event, glyph, label) = t.transfer_control();
            let amount = t.progress.as_ref().filter(|p| p.total > 0).map(|p| {
                let mut s = format!(
                    "{:.1}% · {} / {}",
                    p.percent * 100.,
                    size(p.finished.max(0) as u64),
                    size(p.total as u64)
                );
                if t.busy() && p.speed > 0 {
                    s.push_str(&format!(" · {}/s", size(p.speed as u64)));
                }
                s
            });
            let detail = format!(
                "{} · {} · {}",
                t.job.server_label(t.job.global),
                t.job.target_label(),
                t.phase()
            );
            list = list.child(
                row()
                    .flex_none()
                    .w_full()
                    .rounded(px(12.))
                    .bg(rgba(0xffffff0c))
                    .p(px(12.))
                    .gap(px(10.))
                    .child(
                        press_named(cx, action(Event::Open(t.id)), "task-detail")
                            .flex_1()
                            .min_w_0()
                            .justify_start()
                            .gap(px(12.))
                            .tooltip(hint(t.job.path.display().to_string()))
                            .child(progress_ring(
                                t.progress.as_ref().map_or(0., |p| p.percent),
                                "download",
                            ))
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(3.))
                                    .child(
                                        strong(
                                            format!(
                                                "{} · {}",
                                                t.job.game.title(),
                                                t.job.op.title()
                                            ),
                                            14.,
                                            colors().text,
                                        )
                                        .truncate(),
                                    )
                                    .child(text(detail, 12., colors().muted).truncate())
                                    .when_some(amount, |s, a| {
                                        s.child(text(a, 12., colors().text).truncate())
                                    }),
                            ),
                    )
                    .child(button(cx, action(event), glyph, label, false))
                    .child(
                        small(cx, action(Event::Open(t.id)), "chevron-right")
                            .tooltip(hint("任务详情")),
                    ),
            );
        }
        col()
            .gap(px(16.))
            .child(
                row()
                    .gap(px(10.))
                    .child(heading("download", "下载任务", colors().primary))
                    .child(subtitle(&format!("{active} / {} 进行中", self.tasks.len())))
                    .child(space())
                    .when(speed > 0, |s| {
                        s.child(num(format!("{}/s", size(speed)), 14., colors().text))
                    })
                    .child(
                        small(cx, tuning::open(), "settings").tooltip(hint("下载限速与线程设置")),
                    )
                    .child(small(cx, action(Event::Close), "x").tooltip(hint("关闭"))),
            )
            .child(list)
    }
}
