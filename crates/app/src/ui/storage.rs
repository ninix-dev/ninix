use super::*;
use crate::profile::{self, Locations};
use anyhow::{Context as _, Result, ensure};
use gpui::{App, Bounds, PathPromptOptions, TitlebarOptions, WindowBounds, WindowOptions, size};
use std::path::PathBuf;

pub(crate) struct Chooser {
    locations: Locations,
    root: PathBuf,
    error: Option<String>,
}

fn paths(folder: bool) -> PathPromptOptions {
    PathPromptOptions {
        files: !folder,
        directories: folder,
        multiple: false,
        prompt: Some(
            if folder {
                "选择存储目录"
            } else {
                "选择 Ninix 数据库备份"
            }
            .into(),
        ),
    }
}

impl Chooser {
    pub fn open(locations: Locations, cx: &mut App) -> Result<()> {
        let root = if locations.portable {
            &locations.program
        } else {
            &locations.local
        }
        .clone();
        let size = size(px(560.), px(410.));
        let bounds = Bounds::centered(None, size, cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size),
                titlebar: Some(TitlebarOptions {
                    title: Some("Ninix".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| {
                cx.new(|_| Self {
                    locations,
                    root,
                    error: None,
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
        Ok(())
    }

    fn choose(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.root = root;
        self.error = None;
        cx.notify();
    }

    fn browse(&mut self, cx: &Context<Self>) {
        let selected = cx.prompt_for_paths(paths(true));
        cx.spawn(async move |this, cx| {
            let response = selected.await;
            let _ = this.update(cx, |view, cx| match response {
                Ok(Ok(Some(mut paths))) => {
                    if let Some(root) = paths.pop() {
                        view.choose(root, cx);
                    }
                }
                Ok(Ok(None)) => (),
                _ => {
                    view.error = Some("无法打开目录选择窗口".into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = Ninix::open_at(self.root.join("data")).and_then(|app| {
            self.locations.select(&self.root)?;
            Ok(app)
        });
        match result {
            Ok(app) => {
                let handle = window.window_handle();
                let task = crate::open_main(app, cx);
                cx.spawn(async move |this, cx| match task.await {
                    Ok(_) => {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                    Err(e) => {
                        let _ = this.update(cx, |view, cx| {
                            view.error = Some(format!("{e:#}"));
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                cx.notify();
            }
        }
    }
}

impl Render for Chooser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut layout = col()
            .size_full()
            .p(px(28.))
            .gap(px(11.))
            .bg(rgb(colors().background))
            .child(strong("选择本地存储位置", 23., colors().text))
            .child(subtitle(
                "游戏库、抽卡记录和缓存将保存在这里。以后可以在设置中迁移。",
            ));
        let portable = self.locations.portable;
        let custom = self.root != self.locations.program && self.root != self.locations.local;
        for (idx, (label, path)) in [
            (
                if portable {
                    "程序所在目录 · 推荐"
                } else {
                    "程序所在目录 · 无写入权限"
                },
                Some(self.locations.program.clone()),
            ),
            ("系统应用数据目录", Some(self.locations.local.clone())),
            ("自定义目录", None),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = path.as_ref().map_or(custom, |p| p == &self.root);
            let detail = if let Some(p) = &path {
                p.display().to_string()
            } else if custom {
                self.root.display().to_string()
            } else {
                "浏览其他磁盘或文件夹".into()
            };
            layout = layout.child(
                row()
                    .id(("location", idx))
                    .gap(px(12.))
                    .px(px(14.))
                    .h(px(59.))
                    .flex_none()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(if selected {
                        colors().primary
                    } else {
                        colors().border
                    }))
                    .bg(rgb(if selected {
                        colors().selection
                    } else {
                        colors().surface
                    }))
                    .child(icon(
                        if selected { "check" } else { "folder-open" },
                        18.,
                        colors().primary,
                    ))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(strong(label, 14., colors().text))
                            .child(text(detail, 12., colors().subtle_text()).truncate()),
                    )
                    .when(idx == 0 && !portable, |s| s.opacity(0.5))
                    .when(idx != 0 || portable, |s| {
                        s.cursor_pointer()
                            .hover(|s| s.border_color(rgb(colors().primary)))
                            .on_click(cx.listener(move |view, _, _, cx| match &path {
                                Some(p) => view.choose(p.clone(), cx),
                                None => view.browse(cx),
                            }))
                    }),
            );
        }
        layout.child(space()).child(
            row()
                .gap(px(10.))
                .child(
                    text(self.error.clone().unwrap_or_default(), 12., colors().error)
                        .flex_1()
                        .min_w_0(),
                )
                .child(
                    row()
                        .id("continue")
                        .cursor_pointer()
                        .justify_center()
                        .rounded(px(9.))
                        .w(px(100.))
                        .h(px(36.))
                        .bg(rgb(colors().primary))
                        .hover(|s| s.opacity(0.88))
                        .child(strong("进入 Ninix", 14., colors().on_primary()))
                        .on_click(cx.listener(|view, _, window, cx| view.confirm(window, cx))),
                ),
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Backup,
    Restore,
    Move,
    Clear,
    Limit,
    Confirm,
    Cancel,
}

#[derive(Default)]
pub(crate) struct Storage {
    pending: Option<(Event, PathBuf)>,
    size: Option<u64>,
    busy: bool,
}

fn action(event: Event) -> Action {
    Action::Storage(event)
}

impl Ninix {
    pub(crate) fn storage_enter(&mut self, cx: &mut Cx) {
        self.storage.pending = None;
        let dir = self.lib.cache.clone();
        let size =
            cx.background_spawn(
                async move { profile::media_cache(&dir, None).map(|(size, _)| size) },
            );
        cx.spawn(async move |this, cx| {
            let size = size.await.ok();
            let _ = this.update(cx, |app, cx| {
                app.storage.size = size;
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn storage_event(&mut self, event: Event, cx: &mut Cx) -> Result<()> {
        ensure!(!self.storage.busy, "正在处理本地数据，请稍候");
        match event {
            Event::Move | Event::Restore => {
                let receiver = cx.prompt_for_paths(paths(matches!(event, Event::Move)));
                cx.spawn(async move |this, cx| {
                    let result = receiver.await;
                    let _ = this.update(cx, |app, cx| match result {
                        Ok(Ok(Some(mut paths))) => {
                            if let Some(path) = paths.pop() {
                                app.storage.pending = Some((event, path));
                                cx.notify();
                            }
                        }
                        Ok(Ok(None)) => (),
                        _ => app.message("无法打开文件选择窗口", true, cx),
                    });
                })
                .detach();
            }
            Event::Confirm => {
                let (operation, path) = self.storage.pending.take().context("请重新选择操作")?;
                ensure!(self.imports.is_empty(), "正在导入记录，请稍候");
                ensure!(
                    !self.lib.active()
                        && !self.lib.launching()
                        && !self.downloads.busy()
                        && !self.signing_in,
                    "请先结束游戏、下载和登录操作"
                );
                self.lib.save()?;
                match operation {
                    Event::Restore => {
                        ensure!(
                            path.extension()
                                .is_some_and(|x| x.eq_ignore_ascii_case("db")),
                            "请选择 .db 备份"
                        );
                        self.lib
                            .db
                            .restore(&path, &profile::backup_path(&self.lib.dir))?;
                        self.lib.restored = true;
                    }
                    Event::Move => {
                        ensure!(
                            profile::override_root().is_none(),
                            "请先取消 NINIX_DATA_DIR 目录覆盖"
                        );
                        profile::migrate(
                            &self.lib.db,
                            &self.lib.dir,
                            &path,
                            &Locations::detect()?,
                        )?;
                    }
                    _ => return Ok(()),
                }
                cx.quit();
            }
            Event::Cancel => self.storage.pending = None,
            Event::Limit => {
                self.media.cycle_cache_limit(&self.lib.dir)?;
                let message = if self.media.cache_limit() == 0 {
                    "已关闭媒体缓存自动清理"
                } else {
                    "下次启动时，超出上限的媒体缓存将按保存时间从旧到新清理"
                };
                self.message(message, false, cx);
            }
            Event::Backup | Event::Clear => {
                let backup = matches!(event, Event::Backup);
                if backup {
                    self.lib.save()?;
                }
                let db = self.lib.db.clone();
                let target = profile::backup_path(&self.lib.dir);
                let dir = self.lib.cache.clone();
                self.storage.busy = true;
                let work = cx.background_spawn(async move {
                    if backup {
                        db.backup(&target).map(|_| {
                            format!(
                                "已备份到 backups\\{}",
                                target.file_name().unwrap_or_default().to_string_lossy()
                            )
                        })
                    } else {
                        profile::media_cache(&dir, Some(0))
                            .map(|(_, n)| format!("已清理 {:.1} MiB 媒体缓存", n as f64 / 1048576.))
                    }
                });
                cx.spawn(async move |this, cx| {
                    let result = work.await;
                    let _ = this.update(cx, |app, cx| {
                        app.storage.busy = false;
                        if !backup {
                            app.storage_enter(cx);
                        }
                        match result {
                            Ok(msg) => app.message(msg, false, cx),
                            Err(err) => app.message(format!("操作失败 · {err:#}"), true, cx),
                        }
                    });
                })
                .detach();
            }
        }
        Ok(())
    }

    pub(super) fn storage_panel(&self, cx: &Cx) -> Div {
        let mut card = panel()
            .py(px(15.))
            .gap(px(9.))
            .child(heading("folder-open", "本地数据", colors().primary))
            .child(
                row()
                    .gap(px(12.))
                    .child(
                        text(
                            self.lib.dir.display().to_string(),
                            13.,
                            colors().subtle_text(),
                        )
                        .flex_1()
                        .truncate(),
                    )
                    .child(button(
                        cx,
                        Action::Pick(Pick::Battle),
                        "upload",
                        "导入战绩备份",
                        false,
                    ))
                    .child(button(
                        cx,
                        Action::DataDir,
                        "folder-open",
                        "打开目录",
                        false,
                    )),
            );
        if let Some((event, path)) = &self.storage.pending {
            let note = if matches!(event, Event::Restore) {
                "将替换游戏库、游玩历史、抽卡及下载任务。当前数据库会先备份。"
            } else {
                "将复制数据库、设置、凭据和备份，保留原目录。缓存会按需重建。"
            };
            return card
                .child(subtitle(note))
                .child(text(path.display().to_string(), 13., colors().text).truncate())
                .child(
                    row()
                        .gap(px(8.))
                        .child(subtitle("完成后请重新打开 Ninix。"))
                        .child(space())
                        .child(button(cx, action(Event::Cancel), "", "取消", false))
                        .child(button(
                            cx,
                            action(Event::Confirm),
                            "check",
                            "确认并退出",
                            true,
                        )),
                );
        }
        let size = self
            .storage
            .size
            .map(|n| format!("媒体缓存 {:.1} MiB", n as f64 / 1048576.))
            .unwrap_or_else(|| "媒体缓存".into());
        let limit = match self.media.cache_limit() {
            0 => "不限大小".into(),
            n => format!("上限 {n} GiB"),
        };
        card = card.child(subtitle(
            "数据库备份包含游戏库、计时、抽卡和下载任务。设置和登录凭据单独存放。",
        ));
        card.child(
            row()
                .gap(px(8.))
                .child(button(
                    cx,
                    action(Event::Backup),
                    "download",
                    "备份数据库",
                    false,
                ))
                .child(button(
                    cx,
                    action(Event::Restore),
                    "upload",
                    "恢复备份",
                    false,
                ))
                .when(profile::override_root().is_none(), |s| {
                    s.child(button(
                        cx,
                        action(Event::Move),
                        "folder-open",
                        "迁移目录",
                        false,
                    ))
                })
                .child(space())
                .child(subtitle(&size))
                .child(button(cx, action(Event::Limit), "", &limit, false))
                .child(button(cx, action(Event::Clear), "trash", "清理缓存", false)),
        )
    }
}
