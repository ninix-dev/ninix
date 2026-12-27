//! 首页和游戏库共用同一份安装的空间统计、目标预览和迁移进度。
use super::*;
use crate::store::migration::{Destination, Prepared, Preview, Progress};
use anyhow::{Context as _, Result, ensure};
use gpui::{FocusHandle, KeyDownEvent, PathPromptOptions};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::store::cleanup::{Kind, Plan as CachePlan, Total};
mod cleanup;
mod view;

#[derive(Clone, Copy, Debug)]
pub(crate) enum MigrationEvent {
    Open(usize),
    Pick,
    Voices,
    Resources,
    Toggle(Kind),
    Review,
    Purge,
    Discard,
    Forget,
    ConfirmCleanup,
    Start,
    Cancel,
}

enum Stage {
    Scanning,
    Ready,
    Checking,
    ScanningCache,
    Resources {
        plan: Arc<CachePlan>,
        selected: [bool; 3],
        review: bool,
    },
    Purging,
    Cleanup(bool),
    Cleaning,
    Copying(Progress),
    Finishing,
    Failed(String),
    Done(String),
}

pub(crate) struct Migration {
    focus: FocusHandle,
    name: String,
    exe: PathBuf,
    cancel: Arc<AtomicBool>,
    preview: Option<Arc<Preview>>,
    dest: Option<Arc<Destination>>,
    error: Option<String>,
    cleaned: Option<Total>,
    stage: Stage,
}

impl Migration {
    fn can_choose(&self) -> bool {
        matches!(self.stage, Stage::Ready)
            && self.preview.as_ref().is_some_and(|p| p.blocked.is_none())
    }

    fn recovering(&self) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|p| !matches!(p.pending, Ok(None)))
    }
}

impl Ninix {
    pub(crate) fn changing_installation(&self) -> bool {
        self.uninstalling()
            || self.cleaning_space()
            || self.migration.as_ref().is_some_and(|d| {
                matches!(
                    d.stage,
                    Stage::Copying(_) | Stage::Finishing | Stage::Cleaning | Stage::Purging
                )
            })
    }

    pub(crate) fn migration_event(&mut self, event: MigrationEvent, cx: &mut Cx) -> Result<()> {
        match event {
            MigrationEvent::Open(i) => {
                if self.migration.is_some() || self.uninstalling() {
                    return Ok(());
                }
                let game = self.lib.data.games.get(i).context("游戏已移除")?;
                let target = self.installation(&game.path);
                let focus = cx.focus_handle();
                let cancel = Arc::new(AtomicBool::new(false));
                self.notice = None;
                self.migration = Some(Migration {
                    name: game.name.clone(),
                    exe: game.path.clone(),
                    focus: focus.clone(),
                    cancel: cancel.clone(),
                    preview: None,
                    dest: None,
                    error: None,
                    cleaned: None,
                    stage: Stage::Scanning,
                });
                let work = cx.background_spawn(async move {
                    let albums = album::protected_folders(&target.profile, &target.exe)?;
                    target.storage(&albums, &cancel)
                });
                cx.spawn(async move |this, cx| {
                    let result = work.await;
                    let _ = this.update(cx, |app, cx| {
                        let Some(dialog) = app.migration.as_ref().filter(|d| d.focus == focus)
                        else {
                            return;
                        };
                        let blocked = app.ensure_idle(&dialog.exe).err();
                        let d = app.migration.as_mut().unwrap();
                        match result {
                            Ok(mut preview) => {
                                if let Some(e) = blocked {
                                    preview.blocked = Some(e.to_string());
                                }
                                if let Ok(Some(dest)) = &preview.pending {
                                    d.dest = Some(Arc::new(dest.clone()));
                                }
                                d.preview = Some(Arc::new(preview));
                                d.stage = Stage::Ready;
                            }
                            Err(e) => d.stage = Stage::Failed(format!("{e:#}")),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            MigrationEvent::Pick => {
                let Some(d) = self
                    .migration
                    .as_ref()
                    .filter(|d| d.can_choose() && !d.recovering())
                else {
                    return Ok(());
                };
                let focus = d.focus.clone();
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("选择目标父目录".into()),
                });
                cx.spawn(async move |this, cx| {
                    let answer = picker.await;
                    let _ = this.update(cx, |app, cx| {
                        if app.migration.as_ref().is_none_or(|d| d.focus != focus) {
                            return;
                        }
                        match answer {
                            Ok(Ok(Some(mut paths))) => {
                                if let Some(path) = paths.pop() {
                                    app.choose_migration(path, cx);
                                }
                            }
                            Ok(Ok(None)) => (),
                            _ => app.message("无法选择目标目录", true, cx),
                        }
                    });
                })
                .detach();
            }
            MigrationEvent::Voices => {
                let Some(d) = self
                    .migration
                    .as_ref()
                    .filter(|d| d.can_choose() && !d.recovering())
                else {
                    return Ok(());
                };
                ensure!(!self.media.offline(), "请先关闭离线模式，再检查官方语音包");
                self.ensure_idle(&d.exe)?;
                let i = self.lib.check_location(&d.exe, None)?;
                self.download_event(downloads::Event::Voices(i), cx)?;
                self.migration = None;
            }
            MigrationEvent::Resources => self.inspect_resources(cx)?,
            MigrationEvent::Toggle(kind) => {
                if let Some(Stage::Resources {
                    plan,
                    selected,
                    review: false,
                }) = self.migration.as_mut().map(|d| &mut d.stage)
                    && plan.group(kind).count > 0
                {
                    selected[kind as usize] ^= true;
                }
            }
            MigrationEvent::Review => {
                if let Some(Stage::Resources {
                    plan,
                    selected,
                    review,
                }) = self.migration.as_mut().map(|d| &mut d.stage)
                    && plan.total(*selected).count > 0
                {
                    *review = true;
                }
            }
            MigrationEvent::Purge => self.purge_resources(cx)?,
            MigrationEvent::Start => self.start_migration(cx)?,
            MigrationEvent::Discard | MigrationEvent::Forget => {
                if let Some(d) = self
                    .migration
                    .as_mut()
                    .filter(|d| d.recovering() && matches!(d.stage, Stage::Ready))
                {
                    d.stage = Stage::Cleanup(matches!(event, MigrationEvent::Forget));
                }
            }
            MigrationEvent::ConfirmCleanup => self.cleanup_migration(cx)?,
            MigrationEvent::Cancel => {
                if let Some(d) = &mut self.migration {
                    if let Stage::Resources { review, .. } = &mut d.stage {
                        if *review {
                            *review = false;
                        } else {
                            d.stage = Stage::Ready;
                        }
                        return Ok(());
                    }
                    if matches!(d.stage, Stage::Finishing | Stage::Cleaning | Stage::Purging) {
                        return Ok(());
                    }
                    d.cancel.store(true, Ordering::Relaxed);
                    if !matches!(d.stage, Stage::Copying(_)) {
                        let refresh = matches!(d.stage, Stage::Done(_) | Stage::Failed(_))
                            || d.cleaned.is_some();
                        self.migration = None;
                        if refresh {
                            self.refresh_space(cx);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub(in crate::ui) fn choose_migration(&mut self, parent: PathBuf, cx: &mut Cx) {
        let Some(dialog) = self
            .migration
            .as_ref()
            .filter(|d| d.can_choose() && !d.recovering())
        else {
            return;
        };
        let target = self.installation(&dialog.exe);
        let focus = dialog.focus.clone();
        let d = self.migration.as_mut().unwrap();
        d.stage = Stage::Checking;
        d.dest = None;
        d.error = None;
        cx.notify();
        let work = cx.background_spawn(async move { target.choose(&parent) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                if app.migration.as_ref().is_none_or(|d| d.focus != focus) {
                    return;
                }
                let result = result.and_then(|dest| {
                    app.available_location(&dest.exe)?;
                    Ok(dest)
                });
                let d = app.migration.as_mut().unwrap();
                d.stage = Stage::Ready;
                match result {
                    Ok(dest) => d.dest = Some(Arc::new(dest)),
                    Err(e) => d.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cleanup_migration(&mut self, cx: &mut Cx) -> Result<()> {
        let Some(d) = &self.migration else {
            return Ok(());
        };
        let Stage::Cleanup(forget) = d.stage else {
            return Ok(());
        };
        let focus = d.focus.clone();
        let target = self.installation(&d.exe);
        let preview = d.preview.clone().context("请重新检查安装")?;
        let dest = d.dest.clone();
        if !forget {
            self.ensure_idle(&d.exe)?;
            self.available_location(&dest.as_ref().context("请重新检查迁移目录")?.exe)?;
        }
        self.migration.as_mut().unwrap().stage = Stage::Cleaning;
        let work = cx.background_spawn(async move {
            if forget {
                target.forget_migration()?;
                return Ok::<_, anyhow::Error>("已忽略迁移记录，磁盘上的文件均已保留");
            }
            let albums = album::protected_folders(&target.profile, &target.exe)?;
            target.discard_move(
                &preview.plan,
                dest.as_deref().context("找不到副本")?,
                &albums,
                &AtomicBool::new(false),
            )?;
            Ok("已清理未完成的副本，原安装已保留")
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(d) = app.migration.as_mut().filter(|d| d.focus == focus) {
                    match result {
                        Ok(message) => {
                            app.migration = None;
                            app.refresh_space(cx);
                            app.message(message, false, cx);
                        }
                        Err(e) => d.stage = Stage::Failed(format!("{e:#}")),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        Ok(())
    }

    fn start_migration(&mut self, cx: &mut Cx) -> Result<()> {
        let Some(d) = self.migration.as_ref().filter(|d| d.can_choose()) else {
            return Ok(());
        };
        let dest = d.dest.clone().context("请先选择迁移位置")?;
        let preview = d.preview.clone().unwrap();
        ensure!(
            dest.free >= preview.plan.usage.total().saturating_sub(dest.reusable),
            "目标磁盘剩余空间不足"
        );
        self.ensure_idle(&d.exe)?;
        self.available_location(&dest.exe)?;
        self.lib.check_location(&d.exe, Some(&dest.exe))?;
        let target = self.installation(&d.exe);
        let cancel = d.cancel.clone();
        let focus = d.focus.clone();
        self.lib.save().context("无法保存游戏库，已取消迁移")?;
        self.migration.as_mut().unwrap().stage = Stage::Copying(Progress::default());
        let (tx, rx) = async_channel::bounded(1);
        let work = cx.background_spawn(async move {
            let albums = album::protected_folders(&target.profile, &target.exe)?;
            let mut last = Instant::now();
            target.prepare_move(&preview.plan, &dest, &albums, &cancel, |progress| {
                if last.elapsed() >= Duration::from_millis(120) {
                    let _ = tx.try_send(progress);
                    last = Instant::now();
                }
            })
        });
        cx.spawn(async move |this, cx| {
            while let Ok(progress) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    if let Some(d) = app.migration.as_mut().filter(|d| d.focus == focus) {
                        d.stage = Stage::Copying(progress);
                        cx.notify();
                    }
                });
            }
            let result = work.await;
            let (result, cleaned) = match result {
                Ok(mut prepared) => {
                    let result = this
                        .update(cx, |app, cx| {
                            app.commit_migration(&focus, &mut prepared, cx)
                        })
                        .and_then(|result| result);
                    let cleaned = cx
                        .background_executor()
                        .spawn(async move { prepared.finish() })
                        .await;
                    (result, cleaned)
                }
                Err(e) => (Err(e), true),
            };
            let _ = this.update(cx, |app, cx| {
                let Some(d) = app.migration.as_mut().filter(|d| d.focus == focus) else {
                    return;
                };
                d.stage = match result {
                    Ok(pending) => {
                        let mut msg = String::from("已迁移，游玩记录和设置已保留。");
                        if !cleaned {
                            msg.push_str("原目录仍有文件，请核对后手动整理。");
                        }
                        if pending {
                            msg.push_str("旧设置将在重启时继续清理。");
                        }
                        Stage::Done(msg)
                    }
                    Err(e) => {
                        let mut msg = format!("{e:#}。原安装已保留。");
                        if !cleaned {
                            msg.push_str("目标目录仍有文件，请手动核对。");
                        }
                        Stage::Failed(msg)
                    }
                };
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    fn commit_migration(
        &mut self,
        focus: &FocusHandle,
        prepared: &mut Prepared,
        cx: &mut Cx,
    ) -> Result<bool> {
        let candidate = &prepared.candidate;
        let d = self
            .migration
            .as_mut()
            .filter(|d| {
                &d.focus == focus
                    && d.exe == candidate.old
                    && d.dest
                        .as_ref()
                        .is_some_and(|dest| dest.exe == candidate.new)
            })
            .context("迁移目标已变化")?;
        d.stage = Stage::Finishing;
        cx.notify();
        ensure!(!d.cancel.load(Ordering::Relaxed), "已取消迁移");
        self.ensure_idle(&candidate.old)?;
        let pending = self.apply_location(candidate, cx)?;
        prepared.commit();
        Ok(pending)
    }
}
