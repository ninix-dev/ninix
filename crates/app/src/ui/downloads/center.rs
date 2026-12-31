//! 游戏更新中心按本机安装检查。查询不占下载名额，确认后才向队列追加任务。
use super::*;
use crate::catalog::install_root;
use std::{collections::HashSet, sync::Arc};

mod view;

pub(super) const MAX_CHECKS: usize = 3;

pub(super) struct Center {
    rows: Vec<Entry>,
    preload: bool,
}

struct Entry {
    name: String,
    exe: PathBuf,
    status: Status,
    selected: [bool; 2],
}

enum Status {
    Waiting,
    Checking(Arc<Control>),
    Skipped(String),
    Enqueued,
    Rejected(String),
    Failed(String),
    Checked(Box<Report>),
}

struct Report {
    job: Job,
    info: Info,
    plugin: Option<Info>,
    warning: Option<String>,
}

impl Report {
    fn inspect(exe: &Path, product: Product, hot: bool, probe: &Control) -> Result<Self> {
        let job = Job::installed(exe)?;
        ensure!(job.game == product, "游戏与配置不匹配");
        let mut info = probe.inspect_job(&job, hot)?;
        if !hot {
            info.hot_update = false;
            info.hot_check_failed = false;
        }
        ensure!(
            !info.local.is_empty() && !info.latest.is_empty(),
            "未取得游戏版本"
        );
        ensure!(
            info.local == info.latest || info.update().is_some(),
            "版本异常或本地版本较高，已跳过"
        );
        let mut warning = info.hot_check_failed.then(|| "热更新检查失败".to_owned());
        let mut plugin = None;
        // 常规查询只提供插件更新标记。另取同一版本的插件清单才能确认下载目标。
        if product != Product::WUWA && info.local == info.latest && info.plugin_update {
            match probe.inspect_job(&plugin_query(&job), false) {
                Ok(p)
                    if p.local == info.local
                        && !p.plugin_target.is_empty()
                        && !p.plugins.is_empty() =>
                {
                    plugin = Some(p)
                }
                Ok(_) => warning = Some("插件清单已变化，请重新检查".into()),
                Err(e) => warning = Some(format!("插件检查失败 · {e:#}")),
            }
        }
        Ok(Self {
            job,
            info,
            plugin,
            warning,
        })
    }

    fn operation(&self, preload: bool) -> Option<Op> {
        let info = &self.info;
        if info.update().is_some() || (self.job.game == Product::WUWA && info.resume) {
            return (!preload).then_some(Op::Update);
        }
        if self.job.game == Product::WUWA || info.local != info.latest {
            return None;
        }
        if preload {
            return (!info.cached && !info.pre.is_empty()).then_some(Op::Pre);
        }
        if self.plugin.is_some() {
            return Some(Op::Plugin);
        }
        (self.job.game == Product::Hoyo(LauncherGame::Genshin) && info.hot_available())
            .then_some(Op::Hot)
    }

    fn transfer(&self, preload: bool) -> Result<Transfer> {
        let op = self.operation(preload).context("没有可用更新")?;
        if op == Op::Plugin {
            let plugin = self.plugin.as_ref().context("请重新检查插件")?;
            queue::confirmed(plugin_query(&self.job), op, plugin)
        } else {
            queue::confirmed(self.job.clone(), op, &self.info)
        }
    }
}

fn plugin_query(job: &Job) -> Job {
    Job {
        op: Op::PluginInfo,
        audio: 0,
        ..job.clone()
    }
}

impl Entry {
    fn available(&self, preload: bool) -> bool {
        matches!(&self.status, Status::Checked(report) if report.operation(preload).is_some())
    }

    fn chosen(&self, preload: bool) -> bool {
        self.selected[usize::from(preload)] && self.available(preload)
    }
}

impl Center {
    fn pending(&self) -> usize {
        self.rows
            .iter()
            .filter(|e| matches!(e.status, Status::Waiting | Status::Checking(_)))
            .count()
    }

    fn available(&self, preload: bool) -> usize {
        self.rows.iter().filter(|e| e.available(preload)).count()
    }

    fn selected(&self) -> usize {
        self.rows.iter().filter(|e| e.chosen(self.preload)).count()
    }

    fn stop(&mut self) {
        for row in &mut self.rows {
            match &row.status {
                Status::Checking(probe) => probe.pause(),
                Status::Waiting => (),
                _ => continue,
            }
            row.status = Status::Skipped("已停止检查".into());
        }
    }

    fn toggle_all(&mut self) {
        let checked = self.selected() < self.available(self.preload);
        for row in &mut self.rows {
            row.selected[usize::from(self.preload)] = checked;
        }
    }

    fn current(&self, index: usize, probe: &Arc<Control>) -> bool {
        self.rows.get(index).is_some_and(
            |row| matches!(&row.status, Status::Checking(active) if Arc::ptr_eq(active,probe)),
        )
    }
}

impl Drop for Center {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Ninix {
    pub(super) fn update_candidate(&self, exe: &Path) -> Result<Product> {
        ensure!(!self.media.offline(), "仅用缓存，已跳过检查");
        ensure!(!self.changing_installation(), "正在管理游戏文件");
        let product = Product::from_exe(exe).context("仅支持本地启动")?;
        ensure!(self.downloads.released(product), "暂未开放更新");
        self.ensure_idle(exe)?;
        // 鸣潮的外壳与客户端可以同时入库，任一入口在运行都不能更新。
        let root = install_root(exe).context("无法识别安装目录")?;
        for (i, game) in self.lib.data.games.iter().enumerate() {
            if game.path != exe
                && install_root(&game.path)
                    .is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(root.as_os_str()))
            {
                ensure!(
                    !self.lib.starting(i) && !self.lib.running(i),
                    "请先退出游戏"
                );
            }
        }
        Ok(product)
    }

    pub(super) fn update_center_event(&mut self, event: Event, cx: &mut Cx) -> Result<()> {
        if matches!(event, Event::Center) {
            let preload = self.downloads.center.as_ref().is_some_and(|c| c.preload);
            self.downloads.close_dialog();
            self.downloads.preloads.stop_checks();
            self.notice = None;
            let mut seen = HashSet::new();
            let mut rows = Vec::new();
            for game in &self.lib.data.games {
                let exe = &game.path;
                if let Some(product) = Product::from_exe(exe)
                    && let Some(root) = install_root(exe)
                    && !seen.insert((product, ninix_storage::path_key(root)))
                {
                    continue;
                }
                let status = match self.update_candidate(exe) {
                    Ok(_) => Status::Waiting,
                    Err(e) => Status::Skipped(e.to_string()),
                };
                rows.push(Entry {
                    name: game.name.clone(),
                    exe: exe.clone(),
                    status,
                    selected: [true; 2],
                });
            }
            self.downloads.center = Some(Center { rows, preload });
            self.downloads.focus = Some(cx.focus_handle());
            self.next_update_check(cx);
            return Ok(());
        }
        let Some(center) = self.downloads.center.as_mut() else {
            return Ok(());
        };
        match event {
            Event::StopCheck => center.stop(),
            Event::UpdateTab(preload) => center.preload = preload,
            Event::ToggleUpdate(index) => {
                if let Some(row) = center
                    .rows
                    .get_mut(index)
                    .filter(|e| e.available(center.preload))
                {
                    let selected = &mut row.selected[usize::from(center.preload)];
                    *selected = !*selected;
                }
            }
            Event::SelectUpdates => center.toggle_all(),
            Event::ApplyUpdates if center.pending() == 0 && center.selected() > 0 => {
                self.apply_updates(cx)?
            }
            _ => (),
        }
        Ok(())
    }

    fn next_update_check(&mut self, cx: &mut Cx) {
        loop {
            let Some(center) = self.downloads.center.as_ref() else {
                return;
            };
            if center
                .rows
                .iter()
                .filter(|e| matches!(e.status, Status::Checking(_)))
                .count()
                >= MAX_CHECKS
            {
                return;
            }
            let Some(index) = center
                .rows
                .iter()
                .position(|e| matches!(e.status, Status::Waiting))
            else {
                return;
            };
            let exe = center.rows[index].exe.clone();
            let candidate = self.update_candidate(&exe);
            let row = &mut self.downloads.center.as_mut().unwrap().rows[index];
            let product = match candidate {
                Ok(product) => product,
                Err(e) => {
                    row.status = Status::Skipped(e.to_string());
                    continue;
                }
            };
            let probe = Arc::new(Control::default());
            row.status = Status::Checking(probe.clone());
            self.downloads.preloads.forget(&exe);
            let hot = self.media.checks_hot_updates(&exe);
            let worker = probe.clone();
            let path = exe.clone();
            let work =
                cx.background_spawn(async move { Report::inspect(&path, product, hot, &worker) });
            cx.spawn(async move |this, cx| {
                let result = work.await;
                let _ = this.update(cx, |app, cx| {
                    // 同一位置在重新检查、关闭或取消后不再接受上一轮的回调。
                    if !app
                        .downloads
                        .center
                        .as_ref()
                        .is_some_and(|c| c.current(index, &probe))
                    {
                        return;
                    }
                    let status = match app.update_candidate(&exe) {
                        Err(e) => Status::Skipped(e.to_string()),
                        Ok(current) if current != product => {
                            Status::Skipped("安装已变化，请重新检查".into())
                        }
                        Ok(_) => match result {
                            Ok(report) => {
                                app.record_update(&exe, &report.job, &report.info, false, cx);
                                app.downloads.preloads.record(&report.job, &report.info);
                                Status::Checked(Box::new(report))
                            }
                            Err(e) => Status::Failed(format!("{e:#}")),
                        },
                    };
                    app.downloads.center.as_mut().unwrap().rows[index].status = status;
                    app.next_update_check(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn apply_updates(&mut self, cx: &mut Cx) -> Result<()> {
        ensure!(!self.media.offline(), "请先在设置里关闭离线模式");
        let mut center = self.downloads.center.take().context("请重新检查更新")?;
        let mut count = 0;
        let mut failed = 0;
        for row in &mut center.rows {
            if !row.chosen(center.preload) {
                continue;
            }
            let Status::Checked(report) = &row.status else {
                continue;
            };
            let mut submit = || -> Result<()> {
                let product = self.update_candidate(&row.exe)?;
                ensure!(
                    product == report.job.game && report.job.matches(&row.exe),
                    "安装已变化，请重新检查"
                );
                let task = report.transfer(center.preload)?;
                ensure!(
                    task.job.op != Op::Hot || self.media.checks_hot_updates(&row.exe),
                    "热更新设置已变化"
                );
                self.downloads.enqueue(&self.lib.db, task)
            };
            match submit() {
                Ok(()) => {
                    row.status = Status::Enqueued;
                    count += 1;
                }
                Err(e) => {
                    row.status = Status::Rejected(format!("{e:#}"));
                    failed += 1;
                }
            }
        }
        if failed > 0 {
            center.preload = false;
            self.downloads.center = Some(center);
            self.schedule_downloads(cx);
            self.message(
                format!("已加入 {count} 项，{failed} 项未加入，请查看原因"),
                true,
                cx,
            );
        } else {
            self.download_event(Event::List, cx)?;
            self.message(format!("已将 {count} 项加入下载队列"), false, cx);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
