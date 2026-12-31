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
    pub(super) state: State,
    pub(super) disk: Option<u64>,
    pub(super) checked_space: Option<u64>,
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
            state: State::Paused,
            disk: None,
            checked_space: None,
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

    pub(super) fn applies_to(&self, product: Option<Product>, exe: Option<&Path>) -> bool {
        product == Some(self.job.game) && exe.map_or(self.job.fresh, |path| self.job.matches(path))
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
            .find(|t| t.applies_to(data.product(), data.current().map(|g| g.path.as_path())))
    }

    pub(in crate::ui) fn inline_task(&self, data: &crate::store::Data) -> Option<&Transfer> {
        self.selected_task(data).filter(|t| t.job.op != Op::Pre)
    }

    pub(in crate::ui) fn has_other_tasks(&self, data: &crate::store::Data) -> bool {
        !self.tasks.is_empty() && (self.tasks.len() > 1 || self.selected_task(data).is_none())
    }

    pub fn busy(&self) -> bool {
        self.draft.busy() || self.tasks.iter().any(Transfer::scheduled)
    }

    pub(crate) fn forget_location(&mut self, exe: &Path) {
        self.preloads.forget(exe);
    }

    pub(crate) fn has_task_in(&self, exe: &Path) -> bool {
        crate::catalog::install_root(exe).is_some_and(|dir| {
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
            .any(|t| t.job.matches(exe) && (t.scheduled() || t.job.op != Op::Pre))
    }

    pub(crate) fn pause_offline(&mut self) {
        self.revision += 1;
        self.preloads.cancel();
        if self.center.is_some() {
            self.close_dialog();
        }
        self.draft.pause();
        for t in &mut self.tasks {
            if t.state.ready() {
                t.state = State::Held;
            }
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
}
