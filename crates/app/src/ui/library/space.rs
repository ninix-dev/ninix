//! 游戏库的磁盘总览。按安装路径保留操作目标，排序和筛选不改变游戏库顺序。
use super::*;
use crate::{
    catalog::{Product, install_root},
    store::{
        cleanup::{KINDS, Kind, Plan, Total},
        installation::Target,
        migration::Usage,
        volumes::{self, Volume},
    },
};
use anyhow::{Context as _, Result, ensure};
use game_settings::size;
use gpui::{FocusHandle, KeyDownEvent};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

mod batch;
mod dialog;
mod view;
use batch::{Batch, Phase};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Open,
    Close,
    Refresh,
    Drive(Option<char>),
    Manage(usize),
    Voices(usize),
    Uninstall(usize),
    Preview(Option<usize>),
    Select(usize),
    Toggle(Kind),
    Review,
    Confirm,
    Back,
}

fn event(e: Event) -> Action {
    Action::Space(e)
}

struct Entry {
    name: String,
    exe: PathBuf,
    usage: Option<Usage>,
    cache: Option<Arc<Plan>>,
    note: Option<String>,
    pending: bool,
}

impl Entry {
    fn root(&self) -> &Path {
        install_root(&self.exe).unwrap_or(&self.exe)
    }

    fn drive(&self) -> Option<char> {
        volumes::drive(&self.exe)
    }

    fn total(&self, selected: [bool; 3]) -> Total {
        self.cache
            .as_ref()
            .map(|p| p.total(selected))
            .unwrap_or_default()
    }

    fn scan(&mut self, target: &Target, cancel: &AtomicBool) -> Result<()> {
        ensure!(
            Product::from_exe(&self.exe).is_some(),
            "暂不支持统计此游戏的安装目录"
        );
        let albums = album::protected_folders(&target.profile, &self.exe)?;
        let preview = target.storage(&albums, cancel)?;
        self.usage = Some(preview.plan.usage);
        self.pending = !matches!(preview.pending, Ok(None));
        if self.note.is_none() {
            self.note = preview.blocked;
        }
        if self.pending {
            self.note = Some("上次迁移未完成，请在存储管理中处理".into());
        }
        if self.note.is_none() && preview.plan.usage.cache > 0 {
            let cache = target.preview_cleanup(&preview.plan, &albums, cancel)?;
            self.cache = Some(Arc::new(cache));
        }
        Ok(())
    }
}

#[derive(Default)]
struct Summary {
    count: usize,
    scanned: usize,
    bytes: u64,
    cleanup: Total,
}

fn accumulate(sum: &mut Total, add: Total) {
    sum.bytes = sum.bytes.saturating_add(add.bytes);
    sum.count += add.count;
}

pub(crate) struct Space {
    cancel: Arc<AtomicBool>,
    drives: Vec<Volume>,
    filter: Option<char>,
    entries: Vec<Entry>,
    progress: Option<(usize, usize)>,
    batch: Option<Batch>,
}

impl Drop for Space {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Space {
    fn visible(&self, drive: Option<char>) -> impl Iterator<Item = (usize, &Entry)> {
        self.entries
            .iter()
            .enumerate()
            .filter(move |(_, e)| drive.is_none() || e.drive() == drive)
    }

    fn summary(&self, drive: Option<char>) -> Summary {
        let mut result = Summary::default();
        for (_, entry) in self.visible(drive) {
            result.count += 1;
            if let Some(usage) = entry.usage {
                result.scanned += 1;
                result.bytes = result.bytes.saturating_add(usage.total());
            }
            accumulate(&mut result.cleanup, entry.total([true; 3]));
        }
        result
    }

    fn eligible(&self, only: Option<usize>) -> Vec<(usize, bool)> {
        self.visible(self.filter)
            .filter(|(i, e)| only.is_none_or(|id| id == *i) && e.total([true; 3]).count > 0)
            .map(|(i, _)| (i, true))
            .collect()
    }

    fn sort(&mut self) {
        self.entries
            .sort_by_key(|e| std::cmp::Reverse(e.usage.map(|u| u.total())));
    }
}

enum Progress {
    Disks(Vec<Volume>),
    Item(Entry),
    Done,
}

impl Ninix {
    pub(super) fn refresh_space(&mut self, cx: &mut Cx) {
        if let Some(s) = &self.installs.space
            && s.batch.is_none()
        {
            self.scan_space(s.filter, cx);
        }
    }

    pub(in crate::ui) fn scan_space(&mut self, filter: Option<char>, cx: &mut Cx) {
        let cancel = Arc::new(AtomicBool::new(false));
        let targets: Vec<_> = self
            .lib
            .data
            .games
            .iter()
            .map(|g| {
                let entry = Entry {
                    exe: g.path.clone(),
                    name: g.name.clone(),
                    usage: None,
                    cache: None,
                    note: self.ensure_idle(&g.path).err().map(|e| e.to_string()),
                    pending: false,
                };
                (entry, self.installation(&g.path))
            })
            .collect();
        self.installs.space = Some(Space {
            cancel: cancel.clone(),
            filter,
            entries: Vec::new(),
            drives: Vec::new(),
            progress: Some((0, targets.len())),
            batch: None,
        });
        let (tx, rx) = async_channel::bounded(2);
        let stop = cancel.clone();
        cx.background_spawn(async move {
            let drives = volumes::local();
            if tx.send(Progress::Disks(drives)).await.is_err() {
                return;
            }
            for (mut entry, target) in targets {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if let Err(e) = entry.scan(&target, &stop) {
                    entry.note = Some(format!("{e:#}"));
                }
                if stop.load(Ordering::Relaxed) || tx.send(Progress::Item(entry)).await.is_err() {
                    return;
                }
            }
            let _ = tx.send(Progress::Done).await;
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Ok(progress) = rx.recv().await {
                let active = this.update(cx, |app, cx| {
                    let Some(s) = app
                        .installs
                        .space
                        .as_mut()
                        .filter(|s| Arc::ptr_eq(&s.cancel, &cancel))
                    else {
                        return false;
                    };
                    match progress {
                        Progress::Disks(drives) => {
                            if !drives.iter().any(|d| Some(d.drive) == s.filter) {
                                s.filter = None;
                            }
                            s.drives = drives;
                        }
                        Progress::Item(entry) => {
                            s.entries.push(entry);
                            if let Some((done, _)) = &mut s.progress {
                                *done += 1;
                            }
                        }
                        Progress::Done => {
                            s.sort();
                            s.progress = None;
                        }
                    }
                    cx.notify();
                    true
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn installation_index(&self, exe: &Path) -> Result<usize> {
        self.lib
            .data
            .games
            .iter()
            .position(|g| g.path == exe)
            .context("游戏库已变化，请刷新存储空间")
    }

    pub(crate) fn space_event(&mut self, e: Event, cx: &mut Cx) -> Result<()> {
        ensure!(self.page == Page::Games, "请先打开游戏库");
        if self.space_dialog_open() {
            return self.batch_event(e, cx);
        }
        if matches!(e, Event::Open) {
            self.notice = None;
            self.scan_space(None, cx);
            return Ok(());
        }
        let Some(s) = self.installs.space.as_mut() else {
            return Ok(());
        };
        match e {
            Event::Close => self.installs.space = None,
            Event::Refresh => self.refresh_space(cx),
            Event::Drive(drive) => {
                s.filter = if s.filter == drive { None } else { drive };
            }
            Event::Preview(only) if s.progress.is_none() => {
                s.batch = Some(Batch::new(s, only, cx.focus_handle())?);
            }
            Event::Manage(index) | Event::Voices(index) | Event::Uninstall(index)
                if s.progress.is_none() =>
            {
                let exe = s.entries.get(index).context("找不到安装")?.exe.clone();
                let i = self.installation_index(&exe)?;
                match e {
                    Event::Voices(_) => {
                        self.ensure_idle(&exe)?;
                        ensure!(!self.media.offline(), "请先关闭离线模式，再检查官方语音包");
                        self.download_event(downloads::Event::Voices(i), cx)?;
                    }
                    Event::Uninstall(_) => {
                        self.ensure_idle(&exe)?;
                        self.removal_event(RemovalEvent::Uninstall(i), cx)?;
                    }
                    _ => self.migration_event(MigrationEvent::Open(i), cx)?,
                }
            }
            _ => (),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
