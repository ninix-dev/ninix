//! 网页登录与游戏启动共用国服通行证的传输和设备信息。仅启动时申请票据，票据不落盘，账号会话不传给子进程。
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
    local: bool,
    active: Arc<AtomicBool>,
    // 验证后继续持有文件锁，防止调用 CreateProcess 或 ShellExecuteEx 前文件被替换。
    _locks: Vec<File>,
}

impl Authorization {
    pub(crate) fn arguments(&self, custom: &str) -> Result<impl Iterator<Item = &str>> {
        check_active(&self.active)?;
        let storage = if self.local {
            "login_storage_type=local"
        } else {
            "login_storage_type=session"
        };
        // 兼容已在启动设置中指定存储方式的安装，避免传入两个互相冲突的参数。
        let specified = custom.split_ascii_whitespace().any(|arg| {
            arg.trim_matches('"')
                .split_once('=')
                .is_some_and(|(name, _)| name.eq_ignore_ascii_case("login_storage_type"))
        });
        Ok(std::iter::once(self.argument.as_str()).chain((!specified).then_some(storage)))
    }
}

fn check_active(active: &AtomicBool) -> Result<()> {
    ensure!(
        active.load(Ordering::Acquire),
        "账号登录授权已取消，请重新启动游戏"
    );
    Ok(())
}

pub(crate) fn transport() -> Result<impl FnMut(launch::Request<'_>) -> std::io::Result<Vec<u8>>> {
    let client = Client::new(Instant::now() + Duration::from_secs(20))
        .map_err(|_| anyhow::anyhow!("无法连接米哈游，请检查网络"))?;
    Ok(move |req: launch::Request<'_>| {
        client
            .post_json(req.host, req.path, req.headers, req.body)
            .map_err(|_| std::io::ErrorKind::Other.into())
    })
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

    pub(crate) fn authorize(
        self,
        selected: &Path,
        exe: &Path,
        dir: &Path,
    ) -> Result<Authorization> {
        check_active(&self.active)?;
        let game = business(selected).context("当前程序不支持账号登录，请关闭开关后普通启动")?;
        ensure!(
            business(exe) == Some(game),
            "游戏主程序已变更，请重新添加游戏"
        );
        let locks = trust::installation(exe, game.biz())?;
        check_active(&self.active)?;
        let active = self.active.clone();
        let device = crate::login::record_device(&dir.join("credentials")).ok();
        let pair = device.as_ref().map(|d| (d.id.as_str(), d.fp.as_str()));
        let argument = self.exchange(game, pair, transport()?)?;
        // 从移动介质运行时，默认使用临时会话。
        let local =
            std::env::current_exe().is_ok_and(|path| crate::store::discovery::fixed_drive(&path));
        Ok(Authorization {
            argument,
            local,
            active,
            _locks: locks,
        })
    }

    fn exchange(
        self,
        game: Game,
        device: Option<(&str, &str)>,
        post: impl FnMut(launch::Request<'_>) -> std::io::Result<Vec<u8>>,
    ) -> Result<String> {
        let mut session = launch::Session::parse(&self.cookie, &self.userid)?;
        if let Some((id, fp)) = device {
            session = session.with_device(id, fp)?;
        }
        Ok(session.authorize(
            game,
            post,
            |updated| (self.refresh)(updated).is_ok(),
            || self.active.load(Ordering::Acquire),
        )?)
    }
}
