//! 通知只引导查看更新中心。检查结果不能直接触发下载。
use super::*;
use crate::media::game_updates::{self, Kind};
use std::time::Duration;

mod view;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Notices,
    Settings,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Edit {
    Show(Tab),
    ReadAll,
    Review(usize, Kind, i64),
    Hours(u8),
    Desktop,
    Watch(usize),
}

fn alert(edit: Edit) -> Action {
    action(Event::Alerts(edit))
}

impl Ninix {
    pub(super) fn record_update(
        &mut self,
        exe: &Path,
        job: &Job,
        info: &Info,
        automatic: bool,
        cx: &mut Cx,
    ) {
        match self
            .media
            .observe_update(&self.lib.dir, exe, job, info, automatic)
        {
            Err(e) => self.message(format!("未能保存游戏更新通知 · {e}"), true, cx),
            Ok(true) if self.media.desktop_notifications() && !self.downloads.desktop_pending => {
                // 把相邻返回的安装合并成一条系统横幅，只在展示前读取当前未读数。
                self.downloads.desktop_pending = true;
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(3)).await;
                    let _ = this.update(cx, |app, _| {
                        app.downloads.desktop_pending = false;
                        if !app.media.offline()
                            && app.media.game_check_hours() > 0
                            && app.media.desktop_notifications()
                            && app.downloads.center.is_none()
                            && app.downloads.inbox.is_none()
                        {
                            app.tray.notify_updates(app.media.unread_count());
                        }
                    });
                })
                .detach();
            }
            Ok(_) => (),
        }
    }

    pub(crate) fn open_update_notification(&mut self, cx: &mut Cx) {
        self.tray.show();
        if self.downloads.center.is_some() {
            return;
        }
        // 系统回调可能在编辑或确认过程中抵达，保留尚未完成的操作和输入。
        if self.changing_installation()
            || self.prompt.is_some()
            || self.removing.is_some()
            || self.game_settings.is_some()
            || self.migration.is_some()
            || self.discovery.is_some()
            || self.playtime.is_some()
            || self.installs.dialog.is_some()
            || self.updates.dialog_open()
            || (self.downloads.dialog_open()
                && self.downloads.inbox.is_none()
                && (!self.downloads.list || self.downloads.tuning.is_some()))
        {
            self.message("请先完成当前操作，再从通知中心查看游戏更新", false, cx);
            return;
        }
        self.dispatch(action(Event::Center), cx);
    }

    pub(super) fn alert_event(&mut self, edit: Edit, cx: &mut Cx) -> Result<()> {
        let dir = &self.lib.dir;
        match edit {
            Edit::Show(tab) => {
                self.downloads.close_dialog();
                self.downloads.inbox = Some(tab);
                self.downloads.focus = Some(cx.focus_handle());
                self.notice = None;
            }
            Edit::ReadAll => self.media.read_notices(dir)?,
            Edit::Review(index, kind, at) => {
                let game = self.lib.data.games.get(index).context("游戏已移除")?;
                self.media.read_notice(dir, &game.path, kind, at)?;
                if self.downloads.has_task_in(&game.path) {
                    return self.download_event(Event::List, cx);
                }
                self.download_event(Event::Center, cx)?;
                if kind == Kind::Preload {
                    self.download_event(Event::UpdateTab(true), cx)?;
                }
            }
            Edit::Hours(hours) => {
                self.media.set_game_check_hours(dir, hours)?;
                if hours == 0 {
                    self.downloads.preloads.cancel();
                } else {
                    self.check_preload(cx);
                }
            }
            Edit::Desktop => self.media.toggle_desktop_notifications(dir)?,
            Edit::Watch(index) => {
                let exe = &self.lib.data.games.get(index).context("游戏已移除")?.path;
                self.media.toggle_watch(dir, exe)?;
                self.downloads.forget_location(exe);
                self.check_preload(cx);
            }
        }
        Ok(())
    }
}
