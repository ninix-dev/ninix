//! 调度只处理已确认的任务。查版本和首页预检不占用并行名额。
use super::*;
use crate::store::volumes;
use ninix_storage::Database;
use std::{collections::BTreeMap, time::Duration};

const TEMP: u64 = 256 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum State {
    #[default]
    Paused,
    // 重开启动器后保留上次的队列，用户确认前不启动安装器。
    Held,
    Waiting,
    Space,
    Disk,
    Missing,
}

impl State {
    pub(super) fn ready(self) -> bool {
        matches!(
            self,
            Self::Waiting | Self::Space | Self::Disk | Self::Missing
        )
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Paused => "已暂停",
            Self::Held => "待继续",
            Self::Waiting => "排队中",
            Self::Space => "等待释放空间",
            Self::Disk => "等待同盘任务",
            Self::Missing => "磁盘不可用",
        }
    }
}

impl Transfer {
    pub(in crate::ui) fn scheduled(&self) -> bool {
        self.busy() || self.state.ready()
    }

    pub(super) fn restore(
        row: ninix_storage::Download,
        progress: Option<Progress>,
    ) -> Result<Self> {
        let (queued, disk) = (row.queued, row.disk_bytes);
        let mut task = Self::new(Job::restore(row)?, progress);
        if queued {
            task.state = State::Held;
        }
        task.disk = disk;
        Ok(task)
    }

    pub(super) fn drive(&self) -> Option<char> {
        volumes::drive(&self.job.path)
    }

    pub(super) fn required(&self) -> Option<u64> {
        if self.checked_space.is_some() {
            return self.checked_space;
        }
        if self.job.op == Op::VoiceRemove {
            return Some(0);
        }
        let mut disk = self.disk;
        if let Some(p) = &self.progress {
            if self.job.op == Op::Pre && p.step == "Downloading" && p.total > 0 {
                // 预下载进度使用分块落盘大小，其余任务可能是压缩传输量，不能直接相减。
                let remaining = p.total.saturating_sub(p.finished).max(0) as u64;
                disk = Some(disk.map_or(remaining, |n| n.min(remaining)));
            } else if !self.busy() {
                return None;
            } else if matches!(self.job.op, Op::Install | Op::VoiceAdd) {
                disk = disk.map(|n| n.saturating_sub(p.written));
            }
        }
        disk.map(|n| n.saturating_add(TEMP))
    }
}

#[derive(Default)]
pub(super) struct Demand {
    pub(super) bytes: u64,
    pub(super) unknown: bool,
    count: usize,
}

impl Demand {
    fn add(&mut self, task: &Transfer) {
        let size = task.required();
        self.unknown |= size.is_none();
        self.bytes = self.bytes.saturating_add(size.unwrap_or(TEMP));
        self.count += 1;
    }

    fn check(&self, task: &Transfer, free: u64) -> State {
        let need = task.required();
        if self.unknown || (self.count > 0 && need.is_none()) {
            State::Disk
        } else if need.unwrap_or(TEMP) > free.saturating_sub(self.bytes) {
            State::Space
        } else {
            State::Waiting
        }
    }
}

// 单项确认和批量更新共用目标版本、插件清单与磁盘预估。
pub(super) fn confirmed(mut job: Job, op: Op, info: &Info) -> Result<Transfer> {
    job.target = if matches!(op, Op::VoiceAdd | Op::VoiceRemove) {
        ensure!(
            job.op == Op::VoiceInfo
                && info.voices.iter().any(|v| v.bit == job.audio)
                && (info.audio & job.audio != 0) == (op == Op::VoiceRemove),
            "请重新检查语音包"
        );
        ensure!(
            op != Op::VoiceRemove || info.audio != job.audio,
            "请至少保留一种语音"
        );
        &info.voice_target
    } else if op == Op::Plugin {
        ensure!(
            job.op == Op::PluginInfo && !info.plugins.is_empty(),
            "请先检查插件"
        );
        &info.plugin_target
    } else if op == Op::Pre {
        &info.pre
    } else {
        &info.latest
    }
    .clone();
    ensure!(!job.target.is_empty(), "未获取到可用版本");
    let disk = match op {
        Op::Install if !info.resume => Some(info.disk),
        Op::Pre | Op::Plugin => Some(info.disk),
        Op::VoiceAdd => info
            .voices
            .iter()
            .find(|v| v.bit == job.audio)
            .map(|v| v.disk),
        Op::VoiceRemove => Some(0),
        // 更新、修复与中断的安装需在校验本地文件后才能确定实际增量。
        _ => None,
    };
    job.op = op;
    let mut task = Transfer::new(job, None);
    task.disk = disk;
    task.state = State::Waiting;
    Ok(task)
}

impl Downloads {
    pub(super) fn enqueue(&mut self, db: &Database, task: Transfer) -> Result<()> {
        ensure!(
            !self.tasks.iter().any(|t| t.conflicts(&task.job)),
            "安装目录或游戏已有任务，请在下载管理中继续"
        );
        task.job.enqueue(db, task.disk)?;
        self.tasks.push(task);
        Ok(())
    }

    pub(super) fn demands(&self, active_only: bool) -> BTreeMap<char, Demand> {
        let mut result = BTreeMap::<char, Demand>::new();
        for t in &self.tasks {
            if (t.busy() || (!active_only && t.state != State::Paused))
                && let Some(drive) = t.drive()
            {
                result.entry(drive).or_default().add(t);
            }
        }
        result
    }

    pub(super) fn free(&self, drive: char) -> Option<u64> {
        self.volumes
            .iter()
            .find(|v| v.drive == drive)
            .map(|v| v.free)
    }

    // 在一次容量快照上依次预留，暂停请求须等安装器退出后才释放名额和空间。
    fn plan(&mut self, limit: u8) -> Vec<u64> {
        let mut slots =
            usize::from(limit).saturating_sub(self.tasks.iter().filter(|t| t.busy()).count());
        let mut used = self.demands(true);
        let mut start = Vec::new();
        for t in &mut self.tasks {
            if t.busy() || !t.state.ready() {
                continue;
            }
            t.state = State::Waiting;
            let Some(volume) = self.volumes.iter().find(|v| Some(v.drive) == t.drive()) else {
                t.state = State::Missing;
                continue;
            };
            let demand = used.entry(volume.drive).or_default();
            t.state = demand.check(t, volume.free);
            if slots > 0 && t.state == State::Waiting {
                demand.add(t);
                start.push(t.id);
                slots -= 1;
            }
        }
        start
    }

    pub(super) fn persist(&self, db: &Database) -> Result<()> {
        db.save_queue(
            &self
                .tasks
                .iter()
                .map(|t| (t.job.path.as_path(), t.state != State::Paused))
                .collect::<Vec<_>>(),
        )
    }

    pub(super) fn reorder(&mut self, from: u64, to: u64, db: &Database) -> Result<()> {
        let index = |id| {
            self.tasks
                .iter()
                .position(|t| t.id == id)
                .context("任务已结束")
        };
        let (a, b) = (index(from)?, index(to)?);
        if a != b {
            let task = self.tasks.remove(a);
            self.tasks.insert(b, task);
            if let Err(e) = self.persist(db) {
                let task = self.tasks.remove(b);
                self.tasks.insert(a, task);
                return Err(e);
            }
        }
        Ok(())
    }

    pub(super) fn set_state(
        &mut self,
        db: &Database,
        id: Option<u64>,
        state: State,
        held_only: bool,
    ) -> Result<()> {
        let selected = |t: &Transfer| {
            id.is_none_or(|i| t.id == i)
                && (!held_only || t.state == State::Held)
                && (state == State::Paused || !t.busy())
        };
        let rows = self
            .tasks
            .iter()
            .map(|t| {
                let next = if selected(t) { state } else { t.state };
                (t.job.path.as_path(), next != State::Paused)
            })
            .collect::<Vec<_>>();
        db.save_queue(&rows)?;
        for task in self.tasks.iter_mut().filter(|t| selected(t)) {
            task.state = state;
            if state == State::Paused {
                task.pause();
            } else {
                task.error = None;
            }
        }
        Ok(())
    }
}

impl Ninix {
    pub(super) fn schedule_downloads(&mut self, cx: &mut Cx) {
        let d = &mut self.downloads;
        d.revision += 1;
        let revision = d.revision;
        let waiting = d.tasks.iter().any(|t| t.state.ready() && !t.busy());
        if d.tasks.is_empty() || (!waiting && !d.list) {
            return;
        }
        let work = cx.background_spawn(async { volumes::local() });
        cx.spawn(async move |this, cx| {
            let volumes = work.await;
            let _ = this.update(cx, |app, cx| {
                if app.downloads.revision != revision {
                    return;
                }
                app.downloads.volumes = volumes;
                if !app.media.offline() {
                    app.run_queue(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_queue(&mut self, cx: &mut Cx) {
        let limit = self.media.tuning().parallel;
        let mut failed = false;
        for id in self.downloads.plan(limit) {
            let op = self.downloads.task(id).unwrap().job.op;
            // 出队时再次检查游戏、安装目录和启动状态。一个任务失败不能卡住其他任务。
            if let Err(e) = self.start_download(op, Some(id), cx) {
                let task = self.downloads.task_mut(id).unwrap();
                task.state = State::Paused;
                task.error = Some(format!("{e:#}"));
                failed = true;
            }
        }
        if failed {
            if let Err(e) = self.downloads.persist(&self.lib.db) {
                self.message(format!("无法保存队列 · {e}"), true, cx);
            } else {
                self.message("部分任务无法启动，请查看任务详情", true, cx);
            }
            self.schedule_downloads(cx);
        } else if self.downloads.tasks.iter().any(|t| {
            matches!(t.state, State::Space | State::Missing) || (self.downloads.list && t.busy())
        }) {
            let revision = self.downloads.revision;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.downloads.revision == revision {
                        app.schedule_downloads(cx);
                    }
                });
            })
            .detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::volumes::Volume;
    const GIB: u64 = 1 << 30;

    fn task(path: &str, disk: Option<u64>) -> Transfer {
        let mut t = Transfer::new(
            Job {
                op: Op::Pre,
                fresh: false,
                path: path.into(),
                target: "1.2.0".into(),
                ..Job::default()
            },
            None,
        );
        t.state = State::Waiting;
        t.disk = disk;
        t
    }

    fn setup(db: &Database) -> Downloads {
        let mut d = Downloads::open(db).unwrap();
        for drive in ['D', 'E'] {
            d.volumes.push(Volume {
                drive,
                free: 100 * GIB,
                total: 150 * GIB,
            });
        }
        d
    }

    #[test]
    fn disk_reservations_skip_blocked_drives_and_keep_stopping_tasks() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut d = setup(&Database::open(tmp.path())?);
        d.tasks = vec![
            task(r"D:\第一份", Some(70 * GIB)),
            task(r"d:\第二份", Some(60 * GIB)),
            task(r"E:\游戏", Some(60 * GIB)),
            task(r"F:\离线盘", Some(1)),
        ];
        let ids = d.tasks.iter().map(|t| t.id).collect::<Vec<_>>();
        assert_eq!(d.plan(2), [ids[0], ids[2]]);
        assert_eq!(d.tasks[1].state, State::Space);
        assert_eq!(d.tasks[3].state, State::Missing);
        assert_eq!(d.demands(false)[&'D'].bytes, 130 * GIB + 2 * TEMP);
        d.tasks[0].control = Some(Control::default());
        d.tasks[0].state = State::Paused;
        d.tasks[0].pause();
        assert!(d.plan(1).is_empty());
        assert_eq!(d.plan(2), [ids[2]]);
        d.tasks[0].control = None;
        d.tasks[0].stopping = false;
        assert_eq!(d.plan(1), [ids[1]]);
        d.volumes[0].free = 60 * GIB + TEMP - 1;
        assert_eq!(d.plan(1), [ids[2]]);
        d.volumes[0].free += 1;
        assert_eq!(d.plan(1), [ids[1]]);
        Ok(())
    }

    #[test]
    fn only_verified_space_and_preload_bytes_can_reduce_reservations() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut d = setup(&Database::open(tmp.path())?);
        let mut a = task(r"D:\原神", None);
        let id = a.id;
        a.job.op = Op::Repair;
        a.progress = Some(Progress {
            step: "Downloading".into(),
            percent: 0.8,
            speed: 0,
            finished: 80,
            written: 0,
            total: 100,
        });
        assert_eq!(a.required(), None);
        d.tasks = vec![a, task(r"D:\星铁", Some(GIB))];
        assert_eq!(d.plan(2), [id]);
        assert_eq!(d.tasks[1].state, State::Disk);
        d.tasks[0].checked_space = Some(120 * GIB);
        assert_eq!(d.plan(2), [d.tasks[1].id]);
        assert_eq!(d.tasks[0].state, State::Space);
        d.tasks[0].job.op = Op::Pre;
        d.tasks[0].checked_space = None;
        assert_eq!(d.tasks[0].required(), Some(20 + TEMP));
        d.tasks[0].disk = Some(6);
        assert_eq!(d.tasks[0].required(), Some(6 + TEMP));
        assert_eq!(d.plan(2).len(), 2);
        let task = &mut d.tasks[0];
        task.job.op = Op::Install;
        task.control = Some(Control::default());
        task.disk = Some(500);
        task.progress.as_mut().unwrap().written = 260;
        assert_eq!(task.required(), Some(240 + TEMP));
        task.control = None;
        assert_eq!(task.required(), None);
        Ok(())
    }

    #[test]
    fn restart_keeps_priority_without_resuming_manual_pauses() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let db = Database::open(tmp.path())?;
        for name in [r"D:\一", r"D:\二", r"D:\三"] {
            task(name, Some(GIB)).job.enqueue(&db, Some(GIB))?;
        }
        let mut d = setup(&db);
        let ids = d.tasks.iter().map(|t| t.id).collect::<Vec<_>>();
        d.reorder(ids[2], ids[0], &db)?;
        d.set_state(&db, Some(ids[0]), State::Paused, false)?;
        let mut d = setup(&db);
        assert!(d.plan(2).is_empty());
        assert_eq!(d.tasks[0].job.path, Path::new(r"D:\三"));
        assert_eq!(d.tasks[0].disk, Some(GIB));
        assert_eq!(d.tasks[1].state, State::Paused);
        d.set_state(&db, None, State::Waiting, true)?;
        let first = d.tasks[0].id;
        assert_eq!(d.plan(1), [first]);
        assert!(d.blocks(Path::new(r"D:\三\YuanShen.exe")));
        assert!(!d.blocks(Path::new(r"D:\一\YuanShen.exe")));
        d.tasks[0].control = Some(Control::default());
        d.set_state(&db, None, State::Paused, false)?;
        assert!(d.tasks[0].stopping && d.plan(2).is_empty());
        assert!(db.downloads()?.iter().all(|(t, _)| !t.queued));
        d.tasks[0].control = None;
        d.tasks[0].stopping = false;
        d.set_state(&db, None, State::Waiting, false)?;
        assert_eq!(d.plan(2), [first, d.tasks[1].id]);
        d.pause_offline();
        assert!(d.plan(2).is_empty());
        Ok(())
    }
}
