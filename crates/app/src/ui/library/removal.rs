//! 游戏库与首页共用的移除确认。始终按弹窗中的主程序路径匹配，不能用旧下标删除另一份安装。
use super::*;
use crate::store::{self, installation::Target, uninstall::Plan};
use anyhow::{Context as _, Result, ensure};
use gpui::{FocusHandle, KeyDownEvent};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug)]
pub(crate) enum RemovalEvent {
    Only(usize),
    Uninstall(usize),
    ConfirmOnly,
    ConfirmUninstall,
    Cancel,
}

enum Stage {
    Only,
    Checking,
    Ready(Plan),
    Failed(String),
    Deleting,
}

pub(crate) struct Removal {
    focus: FocusHandle,
    exe: PathBuf,
    name: String,
    stage: Stage,
}

impl Ninix {
    pub(crate) fn uninstalling(&self) -> bool {
        self.removing
            .as_ref()
            .is_some_and(|d| matches!(d.stage, Stage::Deleting))
    }

    fn removal_index(&self, exe: &Path) -> Result<usize> {
        let i = self
            .lib
            .data
            .games
            .iter()
            .position(|g| g.path == exe)
            .context("游戏已移除")?;
        ensure!(
            !self.lib.starting(i) && !self.lib.running(i),
            "请先退出游戏"
        );
        Ok(i)
    }

    pub(in crate::ui) fn ensure_idle(&self, exe: &Path) -> Result<()> {
        self.removal_index(exe)?;
        ensure!(
            !self.downloads.has_task_in(exe),
            "该目录有未完成的下载任务，请先完成或移除任务"
        );
        ensure!(
            !self.game_settings.as_ref().is_some_and(|s| s.operating()),
            "正在管理游戏资源，请稍后再试"
        );
        Ok(())
    }

    pub(super) fn installation(&self, exe: &Path) -> Target {
        Target {
            exe: exe.into(),
            profile: self.lib.dir.clone(),
            others: self
                .lib
                .data
                .games
                .iter()
                .filter(|g| g.path != exe)
                .map(|g| g.path.clone())
                .collect(),
        }
    }

    fn uninstall_target(&self, exe: &Path) -> Result<Target> {
        self.ensure_idle(exe)?;
        Ok(self.installation(exe))
    }

    pub(crate) fn removal_event(&mut self, event: RemovalEvent, cx: &mut Cx) -> Result<()> {
        use RemovalEvent::*;
        if self.uninstalling() {
            return Ok(());
        }
        match event {
            Cancel => self.removing = None,
            Only(i) | Uninstall(i) => {
                let game = self.lib.data.games.get(i).context("游戏已移除")?;
                ensure!(
                    self.removing.as_ref().is_none_or(|d| d.exe == game.path),
                    "游戏列表已变化，请重新选择"
                );
                let focus = cx.focus_handle();
                self.notice = None;
                let mut dialog = Removal {
                    focus: focus.clone(),
                    exe: game.path.clone(),
                    name: game.name.clone(),
                    stage: Stage::Only,
                };
                if matches!(event, Uninstall(_)) {
                    let target = self.uninstall_target(&dialog.exe);
                    dialog.stage = Stage::Checking;
                    let work = cx.background_spawn(async move {
                        let target = target?;
                        target.preview(&album::protected_folders(&target.profile, &target.exe)?)
                    });
                    cx.spawn(async move |this, cx| {
                        let result = work.await;
                        let _ = this.update(cx, |app, cx| {
                            if let Some(d) = app.removing.as_mut().filter(|d| d.focus == focus) {
                                d.stage = match result {
                                    Ok(plan) => Stage::Ready(plan),
                                    Err(e) => Stage::Failed(format!("{e:#}")),
                                };
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
                self.removing = Some(dialog);
            }
            ConfirmOnly => {
                if let Some(d) = &self.removing
                    && matches!(d.stage, Stage::Only)
                {
                    self.forget_game(&d.exe.clone(), cx)?;
                    self.message("已从游戏库移除，本地文件保留", false, cx);
                }
            }
            ConfirmUninstall => {
                let Some(d) = &self.removing else {
                    return Ok(());
                };
                if !matches!(d.stage, Stage::Ready(_)) {
                    return Ok(());
                }
                let target = self.uninstall_target(&d.exe)?;
                self.lib.save().context("无法保存游戏库，已取消卸载")?;
                let d = self.removing.as_mut().unwrap();
                let Stage::Ready(plan) = std::mem::replace(&mut d.stage, Stage::Deleting) else {
                    unreachable!()
                };
                let exe = d.exe.clone();
                let work = cx.background_spawn(async move {
                    let albums = album::protected_folders(&target.profile, &target.exe)?;
                    target.uninstall(plan, &albums)
                });
                cx.spawn(async move |this, cx| {
                    let result = work.await;
                    let _ = this.update(cx, |app, cx| {
                        let Some(d) = app.removing.as_mut().filter(|d| d.exe == exe) else {
                            return;
                        };
                        if let Err(e) = result {
                            d.stage = Stage::Failed(format!("卸载未完成，游戏库条目已保留。{e:#}"));
                            cx.notify();
                            return;
                        }
                        app.removing = None;
                        if let Err(e) = app.forget_game(&exe, cx) {
                            app.message(format!("游戏文件已删除。{e:#}"), true, cx);
                        } else {
                            app.message("游戏已卸载，截图保留在原位置", false, cx);
                        }
                        app.sync_playback(cx);
                    });
                })
                .detach();
            }
        }
        Ok(())
    }

    fn forget_game(&mut self, path: &Path, cx: &mut Cx) -> Result<()> {
        let i = self.removal_index(path)?;
        let changed = self.lib.data.preview.is_none() && self.lib.data.selected == i;
        self.lib.remove(i)?;
        self.removing = None;
        self.downloads.forget_location(path);
        self.refresh_installations(cx);
        if changed {
            if self.lib.data.games.is_empty() {
                self.lib.data.preview = Some(self.downloads.initial_game());
            }
            self.follow_game(cx);
        }
        crate::launch_options::Options::default()
            .save(&self.lib.dir, path)
            .context("已从游戏库移除，但未能清除该安装的启动设置")?;
        let key = crate::media::game_updates::key(path);
        if !self
            .lib
            .data
            .games
            .iter()
            .any(|g| crate::media::game_updates::key(&g.path) == key)
        {
            self.media
                .remove_watch(&self.lib.dir, path)
                .context("已从游戏库移除，但未能清除更新通知")?;
        }
        self.media
            .set_hot_update_check(&self.lib.dir, path, None)
            .context("已从游戏库移除，但未能清除热更新设置")
    }
}

impl Removal {
    pub(in crate::ui) fn render(
        &self,
        app: &Ninix,
        window: &mut Window,
        cx: &mut Cx,
    ) -> impl IntoElement {
        use RemovalEvent::*;
        if !self.focus.is_focused(window) {
            self.focus.focus(window, cx);
        }
        let only = matches!(self.stage, Stage::Only);
        let busy = matches!(self.stage, Stage::Deleting);
        let i = app.lib.data.games.iter().position(|g| g.path == self.exe);
        let full = self.exe.display().to_string();
        let region = match &self.stage {
            Stage::Ready(plan) => Some(plan.channel.label()),
            _ => app.installs.label(&self.exe),
        };
        let header = row()
            .gap(px(12.))
            .child(app.game_icon(&self.name, 42.))
            .child(
                col()
                    .gap(px(3.))
                    .min_w_0()
                    .flex_1()
                    .child(strong(
                        if only {
                            "从游戏库移除"
                        } else {
                            "卸载游戏"
                        },
                        20.,
                        colors().text,
                    ))
                    .child(subtitle(&self.name).truncate()),
            )
            .when_some(
                i.filter(|_| !busy && store::uninstall::supported(&self.exe)),
                |s, i| {
                    s.child(
                        preferences::segments()
                            .child(preferences::segment(
                                cx,
                                Action::Removal(Only(i)),
                                "仅从游戏库移除",
                                only,
                            ))
                            .child(preferences::segment(
                                cx,
                                Action::Removal(Uninstall(i)),
                                "卸载游戏",
                                !only,
                            )),
                    )
                },
            );
        let mut card = col()
            .w(px(612.))
            .p(px(24.))
            .gap(px(16.))
            .rounded(px(18.))
            .shadow_lg()
            .bg(rgb(colors().surface))
            .border_1()
            .border_color(rgb(colors().border))
            .child(header)
            .child(
                col()
                    .gap(px(6.))
                    .p(px(14.))
                    .rounded(px(10.))
                    .bg(rgb(colors().background))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(icon("folder-open", 16., colors().primary))
                            .child(strong("游戏主程序", 14., colors().text))
                            .when_some(region, |s, region| {
                                s.child(text(region, 13., colors().primary))
                            }),
                    )
                    .child(
                        text(full.clone(), 14., colors().text)
                            .whitespace_normal()
                            .max_h(px(85.))
                            .id("removal-path")
                            .overflow_y_scroll()
                            .tooltip(hint(full)),
                    ),
            );
        let mut footer = row().gap(px(10.)).child(space());
        let confirm = match &self.stage {
            Stage::Only => {
                card = card.child(subtitle("保留所有本地游戏文件、截图和抽卡记录。"));
                Some((ConfirmOnly, "确认移除"))
            }
            Stage::Checking => {
                card = card.child(subtitle("正在核对游戏目录并计算文件大小…"));
                None
            }
            Stage::Ready(plan) => {
                let stem = self.exe.file_stem().unwrap_or_default().to_string_lossy();
                card = card
                    .child(strong(format!("将永久删除 {} 个文件，约 {}", plan.count(), game_settings::size(plan.bytes)), 16., colors().error))
                    .child(subtitle(&format!("包括主程序、安装配置、已识别的运行文件，以及 {stem}_Data、chunk、ldiff 和 .ninix-parts 目录下的文件。请先备份自行放入的文件。")))
                    .child(subtitle("内置截图目录和已添加的自定义相册保留在原位置。抽卡记录不受影响。"));
                Some((ConfirmUninstall, "确认卸载"))
            }
            Stage::Failed(e) => {
                card = card.child(
                    text(e, 14., colors().error)
                        .max_h(px(110.))
                        .id("removal-error")
                        .overflow_y_scroll(),
                );
                None
            }
            Stage::Deleting => {
                card = card.child(strong(
                    "正在卸载，请勿启动游戏或关闭 Ninix…",
                    15.,
                    colors().primary,
                ));
                None
            }
        };
        if let Some((event, label)) = confirm {
            card = card.child(subtitle(
                "同时移除这份安装的游戏库条目、启动设置和游玩记录。",
            ));
            footer = footer.child(
                button(cx, Action::Removal(event), "trash", label, false)
                    .bg(rgba(tint(colors().error, 0x33))),
            );
        }
        if !busy {
            card = card.child(footer.child(button(cx, Action::Removal(Cancel), "", "取消", false)));
        }
        layer()
            .id("removal")
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, _, cx| {
                cx.stop_propagation();
                if e.keystroke.key == "escape" {
                    app.dispatch(Action::Removal(Cancel), cx);
                }
            }))
            .child(layer().bg(rgba(0x0507159c)))
            .child(motion::enter(card, "removal-in", 10., 160))
    }
}
