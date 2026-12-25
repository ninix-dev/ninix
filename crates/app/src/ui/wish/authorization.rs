use super::*;
use crate::vault;
use std::{collections::HashMap, path::Path};

const FILE: &str = "credentials/gacha-authorization.bin";

// 只保存经筛选的官方查询参数，按游戏和服务端响应确认的 UID 归档。
// 授权内容不得出现在调试输出或错误信息中。
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Grants(HashMap<GameId, HashMap<String, String>>);

impl Grants {
    fn load(dir: &Path) -> Result<Self> {
        let Some(mut bytes) = vault::load(&dir.join(FILE))? else {
            return Ok(Self::default());
        };
        let grants = serde_json::from_slice(&bytes)
            .ok()
            .context("无法读取抽卡授权，请重新连接");
        bytes.fill(0);
        grants
    }

    fn take(mut self, game: GameId, uid: &str) -> Option<String> {
        self.0.get_mut(&game)?.remove(uid)
    }

    fn update(dir: &Path, game: GameId, uid: &str, link: Option<String>) -> Result<()> {
        let mut grants = Self::load(dir)?;
        if let Some(link) = link {
            grants
                .0
                .entry(game)
                .or_default()
                .insert(uid.to_owned(), link);
        } else {
            if grants
                .0
                .get_mut(&game)
                .and_then(|uids| uids.remove(uid))
                .is_none()
            {
                return Ok(());
            }
            grants.0.retain(|_, uids| !uids.is_empty());
        }
        let path = dir.join(FILE);
        if grants.0.is_empty() {
            return vault::clear(&path);
        }
        let mut bytes = serde_json::to_vec(&grants)?;
        let result = vault::save(&path, &bytes);
        bytes.fill(0);
        result
    }
}

impl Ninix {
    pub(crate) fn clear_gacha_authorizations(&mut self) -> Result<()> {
        self.wish.cancel_regular();
        vault::clear(&self.lib.dir.join(FILE))
    }

    pub(in crate::ui) fn gacha_revoke(&mut self, cx: &mut Cx) -> Result<()> {
        self.wish.reset_access();
        let account = self.gacha_account().context("请先选择 UID")?;
        Grants::update(&self.lib.dir, account.game, &account.uid, None)?;
        self.message("已解除当前 UID 的抽卡授权，保留本地记录", false, cx);
        Ok(())
    }

    pub(in crate::ui) fn gacha_prompt(&mut self, new_uid: bool, cx: &mut Cx) {
        self.wish.cancel_regular();
        self.wish.new_uid = new_uid;
        self.start_prompt(crate::Connect::Gacha, cx);
    }

    pub(in crate::ui) fn gacha_auto_refresh(&mut self, cx: &mut Cx) {
        let Some(game) = self.gacha_game() else {
            return;
        };
        if self.page != Page::Gacha || self.media.offline() || self.wish.progress.is_some() {
            return;
        }
        match self.refresh_saved(cx) {
            Ok(true) => (),
            Err(e) => self.message(e.to_string(), true, cx),
            Ok(false) => {
                // 用户可能在浏览其他页面时打开了游戏内的历史记录。只在已获授权的安装目录中恢复查找。
                let kind = hoyo::draws(game);
                // 已有 UID 缺少授权时，可能是用户主动撤销了授权。
                if self.gacha_account().is_none()
                    && let Some(exe) = self.allowed_install(kind)
                {
                    self.wait_for_history(kind, exe, Source::Game(kind), None, cx);
                }
            }
        }
    }

    fn allowed_install(&self, kind: History) -> Option<PathBuf> {
        let path = self.wish.permitted_installs.get(&kind)?;
        (kind.install(&self.lib.data).ok()? == path).then(|| path.clone())
    }

    fn refresh_saved(&mut self, cx: &mut Cx) -> Result<bool> {
        if let Some(account) = self.gacha_account()
            && let Some(link) = Grants::load(&self.lib.dir)?.take(account.game, &account.uid)
        {
            self.begin_sync(Grant::parse(&link)?, Source::Saved, cx)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn on_history_page(&self, kind: History) -> bool {
        match kind {
            History::Beyond => self.page == Page::Beyond,
            _ => self.page == Page::Gacha && self.gacha_game().map(hoyo::draws) == Some(kind),
        }
    }

    pub(crate) fn add_history_game(
        &mut self,
        kind: Option<History>,
        path: PathBuf,
        cx: &mut Cx,
    ) -> Result<()> {
        let kind = if let Some(kind) = kind {
            ensure!(self.on_history_page(kind), "已切换游戏或页面，请重新选择");
            ensure!(
                cache::matches_install(&path, kind),
                "请选择{}的游戏主程序，不能使用启动器",
                hoyo::game_id(kind.game()).title()
            );
            kind
        } else {
            ensure!(
                self.page == Page::Gacha && self.gacha_game().is_none(),
                "已切换游戏或页面，请重新选择"
            );
            GameId::ALL
                .into_iter()
                .map(hoyo::draws)
                .find(|&history| cache::matches_install(&path, history))
                .context("请选择原神、崩坏：星穹铁道或绝区零的游戏主程序")?
        };
        let index = self.lib.add(path)?;
        // add 已核对主程序存在，立即让本次授权使用这份安装。
        if self.page == Page::Gacha
            && let Err(pos) = self.gacha_view.installs.binary_search(&index)
        {
            self.gacha_view.installs.insert(pos, index);
        }
        self.refresh_installations(cx);
        self.follow_game(cx);
        if self.page == Page::Gacha {
            // 选中的安装可能已有本地记录。这里由用户发起同步，不再触发自动更新。
            self.load_selected_pulls(false, cx);
        }
        if self.media.offline() {
            self.message("已添加游戏，请开启联网更新后同步", false, cx);
            return Ok(());
        }
        self.history_refresh(kind, cx)
    }

    pub(in crate::ui) fn history_refresh(&mut self, kind: History, cx: &mut Cx) -> Result<()> {
        ensure!(self.on_history_page(kind), "请重新选择记录页");
        ensure!(
            !self.media.offline(),
            "当前为离线模式，可导入文件或在设置中开启联网更新"
        );
        ensure!(self.wish.progress.is_none(), "已有抽卡记录正在更新");
        self.notice = None;
        let exe = match kind.install(&self.lib.data) {
            Ok(path) => path.to_owned(),
            Err(e) => {
                if kind != History::Beyond && self.refresh_saved(cx)? {
                    return Ok(());
                }
                return Err(e);
            }
        };
        if self.wish.permitted_installs.get(&kind) != Some(&exe) {
            self.prompt_history(kind, exe, cx);
            return Ok(());
        }
        self.read_history(kind, exe, cx)
    }

    pub(in crate::ui) fn read_history(
        &mut self,
        kind: History,
        exe: PathBuf,
        cx: &mut Cx,
    ) -> Result<()> {
        ensure!(
            self.on_history_page(kind) && kind.install(&self.lib.data)? == exe,
            "所选游戏已变更，请重新选择更新记录"
        );
        ensure!(
            !self.media.offline() && self.wish.progress.is_none(),
            "请联网并等待当前任务结束后重试"
        );
        self.wish.permitted_installs.insert(kind, exe.clone());
        self.wait_for_history(kind, exe, Source::Game(kind), None, cx);
        Ok(())
    }

    // 授权过期后只在用户允许的原安装目录中重试一次。
    // 自动续期已保存的授权时，仍须核对当前游戏所选的 UID。
    pub(super) fn retry_history(&mut self, source: Source, expired: &Grant, cx: &mut Cx) -> bool {
        let (kind, next) = match source {
            Source::Saved => {
                let Some(game) = self.gacha_game() else {
                    return false;
                };
                (hoyo::draws(game), Source::CurrentUid)
            }
            Source::Game(History::Beyond) => (History::Beyond, Source::Beyond),
            Source::Game(kind) => (kind, Source::NewUid),
            _ => return false,
        };
        let Some(exe) = self.allowed_install(kind) else {
            return false;
        };
        if !self.on_history_page(kind) {
            return false;
        }
        self.wait_for_history(kind, exe, next, Some(expired.to_owned()), cx);
        true
    }

    fn wait_for_history(
        &mut self,
        kind: History,
        exe: PathBuf,
        source: Source,
        expired: Option<Grant>,
        cx: &mut Cx,
    ) {
        let beyond = kind == History::Beyond;
        let id = self.begin_request(beyond, "正在查找历史页".into());
        let label = kind.label();
        let until = std::time::Instant::now() + Duration::from_secs(60);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let renewing = expired.is_some();
            let mut watcher = cache::Watcher::new(&exe, kind, None, expired);
            let result = loop {
                let active = this.update(cx, |app, cx| {
                    if !app.wish_active(id, cx) {
                        return false;
                    }
                    if !app.on_history_page(kind) || kind.install(&app.lib.data).ok() != Some(&exe)
                    {
                        app.wish.cancel();
                        cx.notify();
                        return false;
                    }
                    true
                });
                if !matches!(active, Ok(true)) {
                    return;
                }
                let (found, next) = cx
                    .background_spawn(async move { (watcher.poll(), watcher) })
                    .await;
                watcher = next;
                match found {
                    Ok(Some(grant)) => break Ok(grant),
                    Ok(None) => (),
                    Err(error) => break Err(error.into()),
                }
                let remain = until.saturating_duration_since(std::time::Instant::now());
                if remain.is_zero() {
                    break Err(anyhow::anyhow!(
                        "未检测到新的{label}，请在游戏内打开记录页后再点更新"
                    ));
                }
                let active = this.update(cx, |app, cx| {
                    if !app.wish_active(id, cx) {
                        return false;
                    }
                    let hint = if renewing {
                        "授权过期，请重新打开"
                    } else {
                        "请在游戏内打开"
                    };
                    app.wish.progress =
                        Some((beyond, format!("{hint}{label} · {}s", remain.as_secs() + 1)));
                    cx.notify();
                    true
                });
                if !matches!(active, Ok(true)) {
                    return;
                }
                cx.background_executor()
                    .timer(Duration::from_secs(1).min(remain))
                    .await;
            };
            let _ = this.update(cx, |app, cx| {
                if !app.wish_active(id, cx) {
                    return;
                }
                app.wish.progress = None;
                app.wish.target = None;
                if !app.on_history_page(kind) || kind.install(&app.lib.data).ok() != Some(&exe) {
                    cx.notify();
                    return;
                }
                if let Err(e) = result.and_then(|grant| app.begin_sync(grant, source, cx)) {
                    app.message(e.to_string(), true, cx);
                }
                app.sync_playback(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn finish_regular(
        &mut self,
        accounts: Vec<ninix_core::GachaAccount>,
        grant: Option<Grant>,
        cx: &mut Cx,
    ) -> Result<String> {
        let account = accounts.first().context("官方记录页暂无可更新的记录")?;
        let game = account.game;
        let uid = account.uid.clone();
        let mut summary = if account.records.is_empty()
            && self
                .gacha_account()
                .is_some_and(|a| a.game == game && a.uid == uid)
        {
            "已是最新记录".to_owned()
        } else {
            anyhow::ensure!(
                accounts.len() == 1 && Some(game) == self.gacha_game(),
                "更新的游戏与当前游戏不符"
            );
            let update = self.lib.db.merge_gacha(accounts)?;
            self.apply_gacha(update, true, cx)?
        };
        if let Some(grant) = grant
            && Grants::update(&self.lib.dir, game, &uid, Some(grant.expose_for_storage())).is_err()
        {
            summary.push_str(" · 授权未能加密保存，下次请重新授权");
        }
        Ok(format!("UID {uid} · {summary}"))
    }

    pub(super) fn remove_expired_grant(&self) -> Result<()> {
        if let Some(account) = self.gacha_account() {
            Grants::update(&self.lib.dir, account.game, &account.uid, None)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn encrypted_grants_are_scoped_and_can_be_revoked_individually() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "ninix-grants-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir(&dir)?;
        let path = dir.join(FILE);
        for (game, uid, link) in [
            (GameId::Genshin, "101", "fixture-a"),
            (GameId::Genshin, "202", "fixture-b"),
            (GameId::StarRail, "101", "fixture-c"),
        ] {
            Grants::update(&dir, game, uid, Some(link.into()))?;
        }
        assert!(!fs::read(&path)?.windows(7).any(|x| x == b"fixture"));
        Grants::update(&dir, GameId::Genshin, "101", None)?;
        assert!(Grants::load(&dir)?.take(GameId::Genshin, "101").is_none());
        assert!(Grants::load(&dir)?.take(GameId::Genshin, "202").as_deref() == Some("fixture-b"));
        assert!(Grants::load(&dir)?.take(GameId::StarRail, "101").as_deref() == Some("fixture-c"));
        Grants::update(&dir, GameId::Genshin, "202", None)?;
        Grants::update(&dir, GameId::StarRail, "101", None)?;
        assert!(!path.exists());
        fs::remove_dir(dir.join("credentials"))?;
        fs::remove_dir(dir)?;
        Ok(())
    }
}
