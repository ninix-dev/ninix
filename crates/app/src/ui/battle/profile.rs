use super::{Battle, Cx, Ninix, Page, api, model::Tab};
use crate::{Connect, game_login, store::Game, vault};
use anyhow::{Context, Result, ensure};
use gpui::{AppContext as _, RenderImage};
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

const FILE: &str = "miyoushe.bin";

#[derive(Clone, Copy, Debug)]
pub(crate) enum ProfileEvent {
    Open,
    Add,
    Select(usize),
    Toggle,
    Logout,
}

#[derive(Clone, Serialize, Deserialize)]
struct Member {
    id: String,
    nickname: String,
    avatar: Option<String>,
    records: String,
    passport: String,
    enabled: bool,
}

impl Member {
    fn parse(cookie: &str) -> Result<Self> {
        let session = ninix_hoyo_sdk::records::Session::parse(cookie)?;
        Ok(Self {
            id: session.id,
            nickname: "米游社账号".into(),
            avatar: None,
            records: session.records,
            passport: session.passport,
            enabled: false,
        })
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Book {
    current: Option<usize>,
    members: Vec<Member>,
}

impl Book {
    fn current(&self) -> Option<&Member> {
        self.members.get(self.current?)
    }

    fn commit(&mut self, dir: &Path, change: impl FnOnce(&mut Book) -> Result<()>) -> Result<()> {
        let mut next = self.clone();
        change(&mut next)?;
        let target = dir.join(FILE);
        if next.members.is_empty() {
            vault::clear(&target)?;
        } else {
            let mut bytes = serde_json::to_vec(&next)?;
            let result = vault::save(&target, &bytes);
            bytes.fill(0);
            result?;
        }
        *self = next;
        Ok(())
    }

    fn select(&mut self, index: usize) -> Result<()> {
        ensure!(index < self.members.len(), "账号已移除");
        self.current = Some(index);
        Ok(())
    }

    fn forget(&mut self) -> Result<()> {
        let index = self.current.take().context("没有正在使用的账号")?;
        self.members.remove(index);
        Ok(())
    }

    fn toggle(&mut self) -> Result<()> {
        let i = self.current.context("请先登录")?;
        let member = &mut self.members[i];
        ensure!(
            !member.passport.is_empty() || member.enabled,
            "本次登录仅获战绩权限，请点 ＋ 重新连接支持游戏登录的通行证会话"
        );
        member.enabled = !member.enabled;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Profile {
    book: Arc<Mutex<Book>>,
    active: Arc<AtomicBool>,
    epoch: u64,
    pub(super) open: bool,
    pub(super) image: Option<Arc<RenderImage>>,
}

pub(super) struct Label {
    pub name: String,
    pub id: String,
    pub enabled: bool,
    pub available: bool,
}

impl Profile {
    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn initial(&self) -> char {
        self.book()
            .current()
            .and_then(|m| m.nickname.chars().next())
            .unwrap_or('米')
    }

    pub(super) fn labels(&self) -> (Option<usize>, Vec<Label>) {
        let book = self.book();
        (
            book.current,
            book.members
                .iter()
                .map(|user| Label {
                    name: user.nickname.clone(),
                    id: user.id.clone(),
                    enabled: user.enabled,
                    available: !user.passport.is_empty(),
                })
                .collect(),
        )
    }
}

impl Battle {
    pub(crate) fn restore(dir: &Path) -> Result<Self> {
        let mut state = Self::default();
        if let Some(mut bytes) = vault::load(&dir.join(FILE))? {
            let stored = serde_json::from_slice(&bytes);
            bytes.fill(0);
            let book: Book = stored.ok().context("本地登录记录格式无效")?;
            ensure!(
                book.current.is_none_or(|i| i < book.members.len()),
                "本地账号索引无效"
            );
            for member in &book.members {
                let parsed = Member::parse(&member.records)?;
                ensure!(
                    parsed.id == member.id
                        && parsed.records == member.records
                        && (!member.enabled || !member.passport.is_empty()),
                    "本地账号信息不一致"
                );
            }
            *state.profile.book() = book;
            state.resume_account();
        }
        Ok(state)
    }

    pub(crate) fn account_epoch(&self) -> u64 {
        self.profile.epoch
    }
    pub(crate) fn close_profile(&mut self) {
        self.profile.open = false;
    }
    pub(crate) fn profile_open(&self) -> bool {
        self.profile.open
    }
    pub(crate) fn connected(&self) -> bool {
        self.profile.book().current().is_some()
    }
    pub(crate) fn profile_image(&self) -> Option<&Arc<RenderImage>> {
        self.profile.image.as_ref()
    }

    pub(crate) fn cancel_pending(&mut self) {
        self.profile.active.store(false, Ordering::Release);
        self.profile.active = Arc::new(AtomicBool::new(true));
        self.profile.epoch = self.profile.epoch.wrapping_add(1);
    }

    pub(super) fn resume_account(&mut self) {
        self.cancel_pending();
        self.session = self
            .profile
            .book()
            .current()
            .map(|user| Arc::new(user.records.clone()));
    }

    // 仅在角色绑定接口验证该账号通过后调用。
    fn attach_session(&mut self, dir: &Path, cookie: String) -> Result<()> {
        let member = Member::parse(&cookie)?;
        self.profile.book().commit(dir, |book| {
            let index = book.members.iter().position(|a| a.id == member.id);
            if let Some(index) = index {
                let old = &book.members[index];
                let enabled = old.enabled && !member.passport.is_empty();
                book.members[index] = Member {
                    nickname: old.nickname.clone(),
                    avatar: old.avatar.clone(),
                    enabled,
                    ..member
                };
                book.select(index)
            } else {
                book.members.push(member);
                book.select(book.members.len() - 1)
            }
        })?;
        self.resume_account();
        Ok(())
    }

    pub(crate) fn game_login(
        &self,
        dir: &Path,
        game: Option<&Game>,
        offline: bool,
    ) -> Result<Option<game_login::Login>> {
        let profile = &self.profile;
        let book = profile.book();
        let Some(user) = book.current().filter(|u| u.enabled) else {
            return Ok(None);
        };
        if !game.is_some_and(|g| game_login::supports(&g.path)) {
            return Ok(None);
        }
        ensure!(
            !offline,
            "游戏登录需要联网。请恢复联网或在头像中关闭「使用当前账号登录游戏」"
        );
        let id = user.id.clone();
        let previous = Arc::new(user.passport.clone());
        let accounts = profile.book.clone();
        let active = profile.active.clone();
        let dir = dir.to_owned();
        Ok(Some(game_login::Login::new(
            previous.clone(),
            id.clone(),
            move |updated| {
                let mut saved = accounts
                    .lock()
                    .map_err(|_| anyhow::anyhow!("无法更新登录状态"))?;
                saved.commit(&dir, |next| {
                    let index = next.current.context("账号已退出")?;
                    let current = &mut next.members[index];
                    ensure!(
                        active.load(Ordering::Acquire)
                            && current.enabled
                            && current.id == id
                            && current.passport == *previous,
                        "当前授权已变更，请重试"
                    );
                    current.passport = updated;
                    Ok(())
                })
            },
            profile.active.clone(),
        )))
    }
}

impl Ninix {
    pub(crate) fn battle_connect(&mut self, cookie: String, cx: &mut Cx) -> Result<()> {
        ensure!(
            !self.media.offline(),
            "当前处于离线模式，请先在设置中恢复联网"
        );
        let member = Member::parse(&cookie)?;
        let game = self.lib.data.selected_game().unwrap_or(self.plan.game);
        let tab = self.battle.query.tab;
        self.battle.cancel_pending();
        let epoch = self.battle.account_epoch();
        self.message("正在验证米游社账号…", false, cx);
        let work = cx.background_spawn(async move { api::roles(&member.records, game) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                if app.battle.account_epoch() != epoch || app.media.offline() {
                    return;
                }
                if app.lib.data.selected_game().unwrap_or(app.plan.game) != game {
                    app.message("游戏已切换，请重新连接米游社", true, cx);
                    return;
                }
                let roles = match result.and_then(|roles| {
                    app.battle.attach_session(&app.lib.dir, cookie)?;
                    Ok(roles)
                }) {
                    Ok(roles) => roles,
                    Err(e) => {
                        app.message(format!("连接失败 · {e}"), true, cx);
                        return;
                    }
                };
                app.change_profile(cx);
                let b = &mut app.battle;
                b.roles = roles;
                b.enter_game(game);
                if b.roles.is_empty() {
                    b.error = Some(format!("当前账号没有绑定{}国服角色", game.title()));
                } else if Tab::for_game(game).contains(&tab) {
                    b.select_tab(tab);
                }
                if app.page == Page::Battle {
                    app.battle_enter(cx);
                }
                app.message("已登录米游社，登录状态已加密保存", false, cx);
            });
        })
        .detach();
        Ok(())
    }

    fn change_profile(&mut self, cx: &mut Cx) {
        self.wish.reset_access();
        if let Some(icon) = self.battle.profile.image.take() {
            cx.drop_image(icon, None);
        }
        self.battle.reset(cx);
        self.battle.resume_account();
        self.battle.close_profile();
        self.ledger = Default::default();
        self.profile_avatar(cx);
    }

    pub(crate) fn profile_avatar(&self, cx: &mut Cx) {
        if self.media.offline() {
            return;
        }
        let profile = &self.battle.profile;
        let book = profile.book();
        let Some(user) = book.current() else {
            return;
        };
        let id = user.id.clone();
        let saved_avatar = user.avatar.clone();
        let epoch = profile.epoch;
        let work = cx.background_spawn(async move {
            let info = api::public_profile(&id);
            let url = info
                .as_ref()
                .and_then(|v| v.1.as_ref())
                .or(saved_avatar.as_ref());
            let icon = url
                .and_then(|url| api::avatar_url(url))
                .and_then(|url| crate::art::official_icon(&url, 144));
            (info, icon)
        });
        cx.spawn(async move |this, cx| {
            let (info, icon) = work.await;
            let _ = this.update(cx, |app, cx| {
                let profile = &mut app.battle.profile;
                if profile.epoch != epoch || app.media.offline() {
                    return;
                }
                if let Some(icon) = icon
                    && let Some(old) = profile.image.replace(icon)
                {
                    cx.drop_image(old, None);
                }
                if let Some((name, url)) = info {
                    let mut book = profile.book();
                    if let Some(i) = book.current
                        && (book.members[i].nickname != name || book.members[i].avatar != url)
                    {
                        let _ = book.commit(&app.lib.dir, |next| {
                            next.members[i].nickname = name;
                            next.members[i].avatar = url;
                            Ok(())
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn profile_event(&mut self, event: ProfileEvent, cx: &mut Cx) -> Result<()> {
        match event {
            ProfileEvent::Open => {
                self.notice = None;
                if self.battle.profile.book().members.is_empty() {
                    self.start_prompt(Connect::Battle, cx);
                } else {
                    self.battle.profile.open = !self.battle.profile.open;
                }
            }
            ProfileEvent::Add => {
                self.battle.close_profile();
                self.start_prompt(Connect::Battle, cx);
            }
            ProfileEvent::Select(index) => {
                self.battle
                    .profile
                    .book()
                    .commit(&self.lib.dir, |b| b.select(index))?;
                self.change_profile(cx);
                if self.page == Page::Battle {
                    self.battle_enter(cx);
                }
            }
            ProfileEvent::Toggle => {
                self.battle
                    .profile
                    .book()
                    .commit(&self.lib.dir, Book::toggle)?;
                self.battle.profile.active.store(false, Ordering::Release);
                self.battle.profile.active = Arc::new(AtomicBool::new(true));
                self.notice = None;
            }
            ProfileEvent::Logout => {
                self.battle
                    .profile
                    .book()
                    .commit(&self.lib.dir, Book::forget)?;
                self.change_profile(cx);
                self.clear_gacha_authorizations()
                    .context("已退出米游社，但未能清除抽卡临时授权")?;
                self.message(
                    "已退出当前账号并清除所有抽卡临时授权，本地记录已保留",
                    false,
                    cx,
                );
            }
        }
        Ok(())
    }

    pub(super) fn expire_account(&mut self, cx: &mut Cx) {
        let result = self
            .battle
            .profile
            .book()
            .commit(&self.lib.dir, Book::forget);
        if result.is_err() {
            let _ = self.battle.profile.book().forget();
        }
        self.change_profile(cx);
        let message = if result.is_ok() {
            "米游社会话已失效，请重新登录"
        } else {
            "会话已失效，无法移除本地授权，请检查目录权限后重新登录"
        };
        self.battle.error = Some(message.into());
        self.message(message, true, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "ninix-login-test-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ))
    }

    const FIXTURE: &str = "account_id_v2=123456789; cookie_token_v2=synthetic-only";

    #[test]
    fn confirmed_login_survives_two_restarts() -> Result<()> {
        let dir = temp();
        let mut app = Ninix::open_at(dir.clone())?;
        app.battle.attach_session(&dir, FIXTURE.to_owned())?;
        assert!(app.battle.connected());
        drop(app);
        for _ in 0..2 {
            let restored = Ninix::open_at(dir.clone())?;
            assert!(
                restored.battle.connected(),
                "confirmed login disappeared on restart"
            );
            assert!(
                restored
                    .battle
                    .session
                    .as_ref()
                    .is_some_and(|v| v.as_str() == FIXTURE)
            );
        }
        for file in fs::read_dir(&dir)? {
            let path = file?.path();
            if path.is_file() {
                assert!(!fs::read(&path)?.windows(14).any(|v| v == b"synthetic-only"));
            }
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn switching_and_signout_invalidate_launch_without_reviving_other_members() -> Result<()> {
        let dir = temp();
        fs::create_dir(&dir)?;
        let mut b = Battle::default();
        let game = Game {
            path: dir.join("YuanShen.exe"),
            ..Default::default()
        };
        let full = format!("{FIXTURE}; mid=sample-a; stoken=example-only; other=omitted");
        b.attach_session(&dir, full)?;
        assert!(b.game_login(&dir, Some(&game), false)?.is_none());
        b.profile.book().commit(&dir, Book::toggle)?;
        let mut b = Battle::restore(&dir)?;
        assert!(b.game_login(&dir, Some(&game), false)?.is_some());
        assert!(b.game_login(&dir, Some(&game), true).is_err());
        assert!(b.game_login(&dir, Some(&Game::default()), false)?.is_none());
        assert!(b.session.as_ref().is_some_and(|v| v.as_str() == FIXTURE));
        let active = b.profile.active.clone();
        b.attach_session(&dir, FIXTURE.replace("123456789", "56789"))?;
        assert!(!active.load(Ordering::Acquire));
        assert!(b.profile.book().commit(&dir, Book::toggle).is_err());
        assert!(b.game_login(&dir, Some(&game), false)?.is_none());
        b.profile.book().commit(&dir, Book::forget)?;
        let mut b = Battle::restore(&dir)?;
        assert!(!b.connected() && b.session.is_none());
        b.profile.book().commit(&dir, |book| book.select(0))?;
        b.resume_account();
        assert!(b.game_login(&dir, Some(&game), false)?.is_some());
        b.profile.book().commit(&dir, Book::forget)?;
        assert!(!dir.join(FILE).exists());
        assert!(!Battle::restore(&dir)?.connected());
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn invalid_session_never_replaces_a_good_one_and_corruption_is_recoverable() -> Result<()> {
        let dir = temp();
        fs::create_dir(&dir)?;
        let mut b = Battle::default();
        b.attach_session(&dir, FIXTURE.to_owned())?;
        for invalid in [
            "foo=bar",
            "account_id=3",
            "account_id=3; ltuid=4; cookie_token=sample",
            "account_id=3; cookie_token=sample\r\n",
        ] {
            assert!(b.attach_session(&dir, invalid.into()).is_err());
        }
        assert!(Battle::restore(&dir)?.connected());
        fs::write(dir.join(FILE), b"damaged")?;
        let app = Ninix::open_at(dir.clone())?;
        assert!(!app.battle.connected() && app.notice.is_some());
        assert!(fs::read(dir.join(FILE))? == b"damaged");
        drop(app);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
