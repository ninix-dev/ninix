//! 设置页的数据管理。首次启动选择目录的流程在 welcome 中。
use super::components::preferences::{path_caption, section, separator, setting};
use super::*;
use crate::profile::{self, Locations};
use anyhow::{Context as _, Result, ensure};
use gpui::PathPromptOptions;
use std::path::PathBuf;

pub(super) fn paths(folder: bool) -> PathPromptOptions {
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
    scan: Option<gpui::Task<()>>,
    size: Option<u64>,
    pub(super) busy: bool,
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
        // 再次进入或清理后只接收最后一次统计结果。
        self.storage.scan = Some(cx.spawn(async move |this, cx| {
            let size = size.await.ok();
            let _ = this.update(cx, |app, cx| {
                app.storage.size = size;
                app.storage.scan = None;
                cx.notify();
            });
        }));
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

    pub(super) fn storage_panel(&self, cx: &Cx, height: f32) -> Div {
        if let Some((event, target)) = &self.storage.pending {
            return storage_confirmation(cx, *event, target);
        }
        let header = heading("folder-open", "本地数据", colors().primary)
            .child(space())
            .child(
                press(cx, Action::Standard)
                    .gap(px(5.))
                    .h_full()
                    .px(px(6.))
                    .rounded(px(8.))
                    .hover(|s| s.bg(rgba(0xffffff12)))
                    .child(text("UIGF 抽卡标准", 13., colors().accent))
                    .child(icon("external-link", 14., colors().accent))
                    .tooltip(hint(
                        "支持 UIGF 导入和单账号导出，字段不全的记录仍可在本地分析。",
                    )),
            )
            .child(button(
                cx,
                Action::Pick(Pick::Battle),
                "upload",
                "导入战绩备份",
                false,
            ));
        let directory = setting(height, "数据目录", path_caption("data-path", &self.lib.dir))
            .when(profile::override_root().is_none(), |s| {
                s.child(
                    button(cx, action(Event::Move), "arrow-right", "迁移目录", false).w(px(114.)),
                )
            })
            .child(button(cx, Action::DataDir, "folder-open", "打开目录", false).w(px(116.)));
        let database = setting(height, "数据库", subtitle("游戏库和本地记录"))
            .child(button(cx, action(Event::Restore), "upload", "恢复备份", false).w(px(114.)))
            .child(button(cx, action(Event::Backup), "download", "备份数据库", false).w(px(116.))
                .tooltip(hint("将游戏库、计时、抽卡和下载任务备份到 backups 文件夹，不包含设置和登录凭据。")));
        let usage = match self.storage.size {
            Some(n) => format!("已使用 {}", game_settings::size(n)),
            None if self.storage.scan.is_some() => "正在统计…".into(),
            None => "无法统计占用空间".into(),
        };
        let limit = match self.media.cache_limit() {
            0 => "不限大小".into(),
            n => format!("上限 {n} GiB"),
        };
        let cache = setting(height, "媒体缓存", subtitle(&usage))
            .child(
                button(
                    cx,
                    action(Event::Limit),
                    "sliders-horizontal",
                    &limit,
                    false,
                )
                .w(px(114.))
                .tooltip(hint("点击切换缓存上限，启动时优先清理较早保存的媒体")),
            )
            .child(button(cx, action(Event::Clear), "trash", "清理缓存", false).w(px(116.)));
        section(header)
            .child(directory)
            .child(separator())
            .child(database)
            .child(separator())
            .child(cache)
    }
}

fn storage_confirmation(cx: &Cx, event: Event, target: &std::path::Path) -> Div {
    let (title, label, note) = if matches!(event, Event::Restore) {
        (
            "恢复数据库备份",
            "备份文件",
            "将替换游戏库、游玩历史、抽卡和下载任务。恢复前会自动备份当前数据库。",
        )
    } else {
        (
            "迁移数据目录",
            "新存储目录",
            "将复制数据库、设置、凭据和备份，保留原目录。缓存会按需重建。",
        )
    };
    section(heading("info", title, colors().warning))
        .child(
            col().gap(px(10.)).py(px(12.)).child(subtitle(note)).child(
                col()
                    .gap(px(4.))
                    .px(px(12.))
                    .py(px(9.))
                    .rounded(px(9.))
                    .bg(rgba(0x00000036))
                    .child(strong(label, 14., colors().text))
                    .child(path_caption("storage-target", target)),
            ),
        )
        .child(space())
        .child(
            row()
                .gap(px(8.))
                .pb(px(12.))
                .child(subtitle("完成后请重新打开 Ninix"))
                .child(space())
                .child(button(cx, action(Event::Cancel), "", "取消", false))
                .child(button(
                    cx,
                    action(Event::Confirm),
                    "check",
                    "确认并退出",
                    true,
                )),
        )
}
