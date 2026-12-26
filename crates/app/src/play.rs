//! 启动游戏，接管外部启动的游戏。两种来源共用计时和保存流程。
pub(crate) mod history;
use crate::{Ninix, store};
use anyhow::{Result, ensure};
use gpui::{AppContext as _, Context};
use std::time::{Duration, Instant};

impl Ninix {
    pub(super) fn watch_games(&self, cx: &Context<Self>) {
        let db = self.lib.db.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(paths) = this.read_with(cx, |app, _| app.lib.idle_paths()) {
                // 空库或全部在运行时无需扫描。快照失败时下轮重试，不影响已有的计时器。
                if !paths.is_empty() {
                    let db = db.clone();
                    let found = cx
                        .background_spawn(async move { store::Library::detect(paths, &db) })
                        .await;
                    if let Ok(found) = found
                        && !found.is_empty()
                    {
                        let _ = this.update(cx, |app, cx| app.attach_games(found, cx));
                    }
                }
                cx.background_executor().timer(Duration::from_secs(2)).await;
            }
        })
        .detach();
    }

    fn attach_games(&mut self, found: Vec<store::Detected>, cx: &mut Context<Self>) {
        let tracking = self.lib.active();
        let mut changed = false;
        for game in found {
            if let Some(i) = self.lib.attach(game) {
                self.invalidate_hot_update(i);
                changed = true;
            }
        }
        if changed {
            let save = self.lib.checkpoint();
            self.play_started(tracking, save, cx);
        }
    }

    fn invalidate_hot_update(&mut self, i: usize) {
        // 游戏运行时也可能自行同步资源，退出后不能沿用启动前的热更新提示。
        if let Some(game) = self.lib.data.games.get(i)
            && self.media.checks_hot_updates(&game.path)
        {
            self.downloads.forget_location(&game.path);
        }
    }

    pub(super) fn launch_game(
        &mut self,
        i: usize,
        shortcut: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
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
        );
        // 在启动线程读完当前安装的设置后，再判断是否需要游戏账号。
        let launch = self.lib.launch_configured(i, shortcut, login)?;
        self.invalidate_hot_update(i);
        self.hovered = None;
        self.notice = None;
        cx.spawn(async move |this, cx| {
            let outcome = launch.wait().await;
            let _ = this.update(cx, |app, cx| {
                let tracking = app.lib.active();
                let after = outcome.after(app.lib.data.current());
                let save = app.lib.finish_launch(outcome);
                use crate::launch_options::After;
                match after {
                    After::Keep => (),
                    After::Minimize => app.tray.minimize(false),
                    After::Tray => app.tray.minimize(true),
                }
                app.play_started(tracking, save, cx);
            });
        })
        .detach();
        Ok(())
    }

    fn play_started(
        &mut self,
        tracking: bool,
        save: Result<store::PendingSave>,
        cx: &mut Context<Self>,
    ) {
        match save {
            Ok(save) => Self::watch_save(save, cx),
            Err(e) => self.message(format!("{e:#}"), true, cx),
        }
        self.refresh_playtime(cx);
        // 即使保存启动记录失败，已经运行的游戏仍需计时。
        if !tracking && self.lib.active() {
            self.track(cx);
        }
        cx.notify();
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
        // 只检查已持有的句柄。最后一款游戏退出后停止计时和定期重绘。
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
                    app.refresh_playtime(cx);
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
