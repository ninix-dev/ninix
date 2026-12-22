//! 授权仅用于用户本次启动游戏。票据不写入磁盘，账号会话不传给子进程。
use anyhow::{Context, Result, ensure};
use ninix_hoyo_sdk::{Game, launch};
use std::fs::File;
use std::path::Path;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use crate::feed::http::Client;

#[cfg(test)]
mod tests;
mod trust;

fn business(path: &Path) -> Option<Game> {
    match path.file_name()?.to_str()?.to_ascii_lowercase().as_str() {
        "yuanshen.exe" => Some(Game::Genshin),
        "starrail.exe" => Some(Game::StarRail),
        "zenlesszonezero.exe" => Some(Game::Zenless),
        _ => None,
    }
}

/// 仅供按钮选择启动方式，工作线程仍须验证游戏安装。
pub(crate) fn supports(path: &Path) -> bool {
    business(path).is_some()
}

pub(crate) fn official_config(exe: &Path, config: &str) -> bool {
    business(exe).is_some_and(|game| trust::official_config(config, game.biz()))
}

pub(crate) struct Login {
    cookie: Arc<String>,
    userid: String,
    refresh: Box<dyn FnOnce(String) -> Result<()> + Send>,
    active: Arc<AtomicBool>,
}

pub(crate) struct Authorization {
    argument: String,
    active: Arc<AtomicBool>,
    // 验证后继续持有文件锁，防止调用 CreateProcess 或 ShellExecuteEx 前文件被替换。
    _locks: Vec<File>,
}

impl Authorization {
    pub(crate) fn argument(&self) -> Result<&str> {
        check_active(&self.active)?;
        Ok(&self.argument)
    }
}

fn check_active(active: &AtomicBool) -> Result<()> {
    ensure!(
        active.load(Ordering::Acquire),
        "账号登录授权已取消，请重新启动游戏"
    );
    Ok(())
}

impl Login {
    #[cfg(test)]
    pub(crate) fn refresh_fixture(self, updated: String) -> Result<()> {
        (self.refresh)(updated)
    }

    pub(crate) fn new(
        cookie: Arc<String>,
        userid: String,
        refresh: impl FnOnce(String) -> Result<()> + Send + 'static,
        active: Arc<AtomicBool>,
    ) -> Self {
        Self {
            cookie,
            userid,
            refresh: Box::new(refresh),
            active,
        }
    }

    pub(crate) fn authorize(self, selected: &Path, exe: &Path) -> Result<Authorization> {
        check_active(&self.active)?;
        let game = business(selected).context("当前程序不支持账号登录，请关闭开关后普通启动")?;
        ensure!(
            business(exe) == Some(game),
            "游戏主程序已变更，请重新添加游戏"
        );
        let locks = trust::installation(exe, game.biz())?;
        check_active(&self.active)?;
        let client = Client::new(Instant::now() + Duration::from_secs(20))
            .map_err(|_| anyhow::anyhow!("无法连接米哈游，请检查网络"))?;
        let active = self.active.clone();
        let argument = self.exchange(game, |req| {
            client
                .post_json(req.host, req.path, req.headers, req.body)
                .map_err(|_| std::io::ErrorKind::Other.into())
        })?;
        Ok(Authorization {
            argument,
            active,
            _locks: locks,
        })
    }

    fn exchange(
        self,
        game: Game,
        post: impl FnMut(launch::Request<'_>) -> std::io::Result<Vec<u8>>,
    ) -> Result<String> {
        let session = launch::Session::parse(&self.cookie, &self.userid)?;
        Ok(session.authorize(
            game,
            post,
            |updated| (self.refresh)(updated).is_ok(),
            || self.active.load(Ordering::Acquire),
        )?)
    }
}
