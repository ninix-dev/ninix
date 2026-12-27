//! 游戏库按路径标识安装。选取和确认各核对一次，文件选择器返回后不再依赖原列表索引。
use super::*;
use crate::store::{
    self,
    relocate::{CHANNELS, Candidate, Channel, Channels},
};
use anyhow::{Context as _, Result, ensure};
use gpui::{FocusHandle, KeyDownEvent, PathPromptOptions};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct State {
    pub(crate) dialog: Option<Dialog>,
    pub(crate) space: Option<super::space::Space>,
    channels: Channels,
    generation: u64,
}

impl State {
    pub(crate) fn open(dir: &Path) -> Self {
        let channels = fs::read(dir.join(CHANNELS))
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default();
        Self {
            channels,
            ..Self::default()
        }
    }
    pub(in crate::ui) fn login_supported(&self, path: &Path) -> bool {
        self.channels.get(path).is_some_and(|c| c.login_supported)
    }
    pub(in crate::ui) fn label(&self, path: &Path) -> Option<&'static str> {
        self.channels.get(path).map(Channel::label)
    }

    fn save(&self, dir: &Path) -> Result<()> {
        store::replace_file(&dir.join(CHANNELS), &serde_json::to_vec(&self.channels)?)
    }
}

pub(crate) struct Dialog {
    focus: FocusHandle,
    name: String,
    old: PathBuf,
    busy: bool,
    choice: Option<Candidate>,
    error: Option<String>,
}

impl Ninix {
    pub(crate) fn refresh_installations(&mut self, cx: &mut Cx) {
        if self.migration.is_none() {
            self.refresh_space(cx);
        }
        self.installs.generation += 1;
        let id = self.installs.generation;
        let paths: Vec<_> = self.lib.data.games.iter().map(|g| g.path.clone()).collect();
        let mut channels = self.installs.channels.clone();
        let probe = cx.background_spawn(async move {
            channels.retain(|p, _| paths.contains(p));
            for exe in paths {
                if let Ok(Some(region)) = store::relocate::channel(&exe) {
                    channels.insert(exe, region);
                }
            }
            channels
        });
        cx.spawn(async move |this, cx| {
            let channels = probe.await;
            let _ = this.update(cx, |app, cx| {
                if app.installs.generation == id && app.installs.channels != channels {
                    app.installs.channels = channels;
                    if app.installs.save(&app.lib.dir).is_err() {
                        app.message("无法保存游戏区服，下次打开时将重新识别", true, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn available_location(&self, exe: &Path) -> Result<()> {
        ensure!(
            !self.downloads.has_task_in(exe),
            "该目录有未完成的下载任务，请先完成或移除任务"
        );
        Ok(())
    }

    pub(super) fn apply_location(&mut self, candidate: &Candidate, cx: &mut Cx) -> Result<bool> {
        let i = self
            .lib
            .check_location(&candidate.old, Some(&candidate.new))?;
        self.available_location(&candidate.old)?;
        self.available_location(&candidate.new)?;
        let cleanup = self.lib.relocate(candidate)?;
        self.media
            .relocate_preferences(&candidate.old, &candidate.new);
        self.downloads.forget_location(&candidate.old);
        self.downloads.forget_location(&candidate.new);
        self.refresh_installations(cx);
        if self.lib.data.selected == i && self.lib.data.preview.is_none() {
            self.follow_game(cx);
            self.sync_playback(cx);
        }
        Ok(cleanup.is_some())
    }

    pub(crate) fn library_event(&mut self, event: Event, cx: &mut Cx) -> Result<()> {
        ensure!(self.page == Page::Games, "请先打开游戏库");
        match event {
            Event::Move(i, up) => {
                self.lib.reorder(i, up)?;
                self.game_strip_start = None;
                self.hovered = None;
            }
            Event::Locate(i) => {
                let game = self.lib.data.games.get(i).context("游戏已移除")?;
                self.lib.check_location(&game.path, None)?;
                self.available_location(&game.path)?;
                self.notice = None;
                self.installs.dialog = Some(Dialog {
                    focus: cx.focus_handle(),
                    name: game.name.clone(),
                    old: game.path.clone(),
                    busy: false,
                    choice: None,
                    error: None,
                });
            }
            Event::Pick => {
                let Some(d) = &self.installs.dialog else {
                    return Ok(());
                };
                if d.busy {
                    return Ok(());
                }
                let focus = d.focus.clone();
                let answer = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("选择移动后的游戏主程序".into()),
                });
                cx.spawn(async move |this, cx| {
                    let answer = answer.await;
                    let _ = this.update(cx, |app, cx| {
                        if app
                            .installs
                            .dialog
                            .as_ref()
                            .is_none_or(|d| d.focus != focus)
                        {
                            return;
                        }
                        match answer {
                            Ok(Ok(Some(mut paths))) => {
                                if let Some(path) = paths.pop() {
                                    app.inspect_location(path, false, cx);
                                }
                            }
                            Ok(Ok(None)) => (),
                            _ => app.message("无法选择游戏主程序", true, cx),
                        }
                    });
                })
                .detach();
            }
            Event::Confirm => {
                if let Some(c) = self
                    .installs
                    .dialog
                    .as_ref()
                    .and_then(|d| d.choice.as_ref())
                {
                    self.inspect_location(c.new.clone(), true, cx);
                }
            }
            Event::Cancel => self.installs.dialog = None,
        }
        Ok(())
    }

    pub(crate) fn inspect_location(&mut self, target: PathBuf, confirm: bool, cx: &mut Cx) {
        let Some(d) = self.installs.dialog.as_mut() else {
            return;
        };
        if d.busy {
            return;
        }
        d.busy = true;
        d.error = None;
        let original = d.choice.take();
        let old = d.old.clone();
        let focus = d.focus.clone();
        let known = self.installs.channels.get(&old).cloned();
        let work = cx.background_spawn(async move { Candidate::inspect(old, &target, known) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                if app
                    .installs
                    .dialog
                    .as_ref()
                    .is_none_or(|d| d.focus != focus)
                {
                    return;
                }
                let result = (|| -> Result<()> {
                    let candidate = result?;
                    if !confirm {
                        app.lib
                            .check_location(&candidate.old, Some(&candidate.new))?;
                        app.available_location(&candidate.old)?;
                        app.available_location(&candidate.new)?;
                        app.installs.dialog.as_mut().unwrap().choice = Some(candidate);
                        return Ok(());
                    }
                    ensure!(
                        original.as_ref() == Some(&candidate),
                        "安装信息已变化，请重新选择"
                    );
                    let cleanup = app.apply_location(&candidate, cx)?;
                    app.installs.dialog = None;
                    if cleanup {
                        app.message("已重新定位，旧设置将在重启时继续清理", true, cx);
                    } else {
                        app.message("已重新定位，游玩记录和设置已保留", false, cx);
                    }
                    Ok(())
                })();
                if let Some(d) = &mut app.installs.dialog {
                    d.busy = false;
                    if let Err(e) = result {
                        d.error = Some(format!("{e:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Dialog {
    pub(in crate::ui) fn render(
        &self,
        app: &Ninix,
        window: &mut Window,
        cx: &mut Cx,
    ) -> impl IntoElement {
        if !self.focus.is_focused(window) {
            self.focus.focus(window, cx)
        }
        let slot = |title: &'static str, path: &Path, channel: Option<&Channel>| {
            let full = path.display().to_string();
            col()
                .gap(px(6.))
                .child(
                    row()
                        .gap(px(9.))
                        .child(strong(title, 14., colors().text))
                        .when_some(channel, |s, c| {
                            s.child(text(c.label(), 13., colors().primary))
                        }),
                )
                .child(
                    text(full.clone(), 13., colors().subtle_text())
                        .truncate()
                        .id(title)
                        .tooltip(hint(full)),
                )
        };
        let old = self
            .choice
            .as_ref()
            .and_then(|v| v.before.as_ref())
            .or_else(|| app.installs.channels.get(&self.old));
        let picked = self.choice.is_some();
        let card = col()
            .w(px(614.))
            .rounded(px(18.))
            .bg(rgb(colors().surface))
            .border_1()
            .border_color(rgb(colors().border))
            .gap(px(18.))
            .p(px(24.))
            .child(
                row()
                    .gap(px(12.))
                    .child(app.game_icon(&self.name, 42.))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(strong("重新定位游戏", 20., colors().text))
                            .child(subtitle(&self.name).truncate()),
                    )
                    .child(small(cx, action(Event::Cancel), "x")),
            )
            .child(divider())
            .child(slot("原主程序", &self.old, old))
            .child(
                press_named(cx, action(Event::Pick), "locate-drop")
                    .w_full()
                    .p(px(16.))
                    .rounded(px(12.))
                    .gap(px(12.))
                    .border_1()
                    .border_color(rgb(colors().border))
                    .bg(rgb(colors().background))
                    .hover(|s| s.border_color(rgb(colors().primary)))
                    .child(icon("folder-open", 22., colors().primary))
                    .when_some(self.choice.as_ref(), |s, c| {
                        s.child(
                            slot("新主程序", &c.new, c.after.as_ref())
                                .flex_1()
                                .min_w_0(),
                        )
                        .child(text("重选", 14., colors().primary))
                    })
                    .when(!picked, |s| {
                        s.child(
                            col()
                                .gap(px(6.))
                                .flex_1()
                                .child(strong(
                                    if self.busy {
                                        "正在核对游戏…"
                                    } else {
                                        "选择移动后的主程序"
                                    },
                                    15.,
                                    colors().text,
                                ))
                                .child(subtitle(
                                    "也可以将同名 EXE 拖到窗口，或用 Ctrl + V 粘贴完整路径",
                                )),
                        )
                    }),
            )
            .when_some(self.error.as_deref(), |s, e| {
                s.child(text(e, 13., colors().error))
            })
            .when(picked && old.is_none(), |s| {
                s.child(text(
                    "原区服未知，请确认新旧路径属于同一份游戏。",
                    13.,
                    colors().warning,
                ))
            })
            .child(subtitle(
                "保留时长、背景、相册和启动设置。不会移动或删除游戏文件。",
            ))
            .child(
                row()
                    .gap(px(10.))
                    .child(space())
                    .child(button(cx, action(Event::Cancel), "", "取消", false))
                    .when(picked, |s| {
                        s.child(button(
                            cx,
                            action(Event::Confirm),
                            "check",
                            "确认定位",
                            true,
                        ))
                    })
                    .when(!picked, |s| {
                        s.child(button(
                            cx,
                            action(Event::Pick),
                            "folder-open",
                            "选择主程序",
                            true,
                        ))
                    }),
            );
        layer()
            .id("relocate")
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, _, cx| {
                cx.stop_propagation();
                let key = &e.keystroke;
                match key.key.as_str() {
                    "escape" => app.dispatch(action(Event::Cancel), cx),
                    "v" if key.modifiers.control => {
                        if let Some(s) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            let path = PathBuf::from(s.trim().trim_matches('"'));
                            if path.is_absolute() && store::is_exe(&path) {
                                app.inspect_location(path, false, cx);
                            } else {
                                app.message("请粘贴游戏主程序的完整路径", true, cx);
                            }
                        }
                    }
                    _ => (),
                }
            }))
            .child(layer().bg(rgba(0x0507159c)))
            .child(motion::enter(card, "relocate-in", 12., 190))
    }
}
