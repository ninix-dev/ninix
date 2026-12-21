//! 从游戏库启动游戏并跟踪进程。游戏运行状态与记录保存结果分别处理。
use crate::{Ninix, store};
use anyhow::{Result, ensure};
use gpui::Context;
use std::time::{Duration, Instant};

impl Ninix {
    pub(super) fn launch_game(&mut self, i: usize, cx: &mut Context<Self>) -> Result<()> {
        if let Some(game) = self.lib.data.games.get(i) {
            ensure!(
                !self.downloads.blocks(&game.path),
                "请先完成当前游戏的下载任务"
            );
        }
        let login = self.battle.game_login(
            &self.lib.dir,
            self.lib.data.games.get(i),
            self.media.offline(),
        )?;
        let launch = match login {
            Some(login) => self.lib.launch_with_login(i, login)?,
            None => self.lib.launch(i)?,
        };
        self.hovered = None;
        self.notice = None;
        cx.spawn(async move |this, cx| {
            let outcome = launch.wait().await;
            let _ = this.update(cx, |app, cx| {
                let tracking = app.lib.active();
                match app.lib.finish_launch(outcome) {
                    Ok(save) => Self::watch_save(save, cx),
                    Err(e) => app.message(format!("{e:#}"), true, cx),
                }
                // 即使保存启动记录失败，已经启动的游戏仍需计时。
                if !tracking && app.lib.active() {
                    app.track(cx);
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    fn watch_save(save: store::PendingSave, cx: &Context<Self>) {
        cx.spawn(async move |this, cx| {
            if let Err(e) = save.wait().await {
                let _ = this.update(cx, |app, cx| {
                    app.message(format!("游玩记录保存失败 · {e:#}"), true, cx);
                });
            }
        })
        .detach();
    }

    fn track(&self, cx: &Context<Self>) {
        // 只跟踪已启动的子进程，无需扫描系统进程。最后一款游戏退出后停止计时和定期重绘。
        cx.spawn(async move |this, cx| {
            loop {
                // Windows 定时器可能略早唤醒，越过整秒边界再更新按秒取整的计时器。
                let due = Instant::now() + Duration::from_secs(1);
                while let Some(delay) = due.checked_duration_since(Instant::now()) {
                    cx.background_executor()
                        .timer(delay.max(Duration::from_millis(1)))
                        .await;
                }
                let active = this.update(cx, |app, cx| {
                    match app.lib.tick() {
                        Ok(Some(save)) => Self::watch_save(save, cx),
                        Err(e) => app.message(format!("{e:#}"), true, cx),
                        Ok(None) => (),
                    }
                    cx.notify();
                    app.lib.active()
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }
}
