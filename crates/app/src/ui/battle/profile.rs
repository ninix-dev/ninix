use super::{Battle, Cx, GameId, Identity, Ninix, Page, Recovery, Role, api};
use crate::{game_login, store::Game, vault};
use anyhow::{Context, Result, ensure};
use gpui::{AppContext as _, RenderImage};
use ninix_hoyo_sdk::records::Session;
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

const FILE: &str = "credentials/miyoushe.bin";

#[derive(Clone, Copy, Debug)]
pub(crate) enum ProfileEvent {
    Open,
    Add,
    Select(usize),
    SelectRole(usize, usize),
    Toggle,
    Logout,
}

// 加密账号中只保存角色名片。战绩、便笺和角色资源缓存不会随账号写入磁盘。
#[derive(Clone, Serialize, Deserialize)]
struct Binding {
    id: Identity,
    name: String,
    server: String,
    level: String,
}

impl Binding {
    fn from_role(role: &Role) -> Self {
        Self {
            id: role.id.clone(),
            name: role.name.clone(),
            server: role.server.clone(),
            level: role.level.clone(),
        }
    }

    fn role(&self) -> Role {
        Role {
            id: self.id.clone(),
            name: self.name.clone(),
            server: self.server.clone(),
            level: self.level.clone(),
            records: Default::default(),
            names: Default::default(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    id: String,
    nickname: String,
    avatar: Option<String>,
    records: String,
    launch: String,
    enabled: bool,
    selected_roles: std::collections::HashMap<GameId, (String, String)>,
    bindings: Vec<Binding>,
}

impl Member {
    fn parse(cookie: &str) -> Result<Self> {
        Ok(Self::from_session(Session::parse(cookie)?))
    }

    fn from_session(session: Session) -> Self {
        Self {
            id: session.id,
            nickname: "米游社账号".into(),
            avatar: None,
            selected_roles: Default::default(),
            bindings: Vec::new(),
            records: session.records,
            launch: session.launch,
            enabled: true,
        }
    }

    fn roles(&self) -> Vec<Role> {
        self.bindings.iter().map(Binding::role).collect()
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Book {
    // 旧版在没有游戏会话时强制写入 false，用户当时无法操作开关。
    #[serde(default)]
    version: u8,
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
        next.version = 1;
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

    fn select_role(&mut self, member: usize, index: usize, game: GameId) -> Result<()> {
        let user = self.members.get_mut(member).context("账号已移除")?;
        let id = &user.bindings.get(index).context("角色已移除")?.id;
        ensure!(id.game == game, "角色已变更");
        user.selected_roles
            .insert(game, (id.uid.clone(), id.region.clone()));
        self.select(member)
    }

    fn forget(&mut self) -> Result<()> {
        let index = self.current.take().context("没有正在使用的账号")?;
        self.members.remove(index);
        Ok(())
    }

    fn toggle(&mut self) -> Result<()> {
        let i = self.current.context("请先登录")?;
        let member = &mut self.members[i];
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
    pub(super) adding: bool,
    pub(super) image: Option<Arc<RenderImage>>,
}

pub(in crate::ui) struct Label {
    pub name: String,
    pub id: String,
    pub enabled: bool,
    pub available: bool,
}

impl Profile {
    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn invalidate_login(&mut self) {
        self.active.store(false, Ordering::Release);
        self.active = Arc::new(AtomicBool::new(true));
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
                    available: !user.launch.is_empty(),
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
            let mut book: Book = stored.ok().context("本地登录记录格式无效")?;
            ensure!(book.version <= 1, "本地登录记录版本过高，请更新 Ninix");
            ensure!(
                book.current.is_none_or(|i| i < book.members.len()),
                "本地账号索引无效"
            );
            for member in &mut book.members {
                let parsed = Member::parse(&member.records)?;
                ensure!(
                    parsed.id == member.id && parsed.records == member.records,
                    "本地账号信息不一致"
                );
                if book.version == 0 && member.launch.is_empty() {
                    member.enabled = true;
                }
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
        self.profile.adding = false;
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
        if let Some(panel) = &mut self.checkin {
            panel.cancel();
        }
        self.warm = None;
        self.close_records();
        self.generation = self.generation.wrapping_add(1);
        self.loading = false;
        self.profile.invalidate_login();
        self.profile.epoch = self.profile.epoch.wrapping_add(1);
    }

    pub(super) fn resume_account(&mut self) {
        self.cancel_pending();
        let book = self.profile.book();
        let user = book.current();
        self.session = user.map(|m| Arc::new(m.records.clone()));
        self.roles = user.map(Member::roles).unwrap_or_default();
        self.selected = None;
    }

    // 列表可直接选中别的已登录账号的角色，选中后才切换整个会话。
    pub(super) fn other_roles(&self, game: GameId) -> Vec<(usize, usize, Role)> {
        let book = self.profile.book();
        let mut roles = Vec::new();
        for (member, user) in book.members.iter().enumerate() {
            if Some(member) == book.current {
                continue;
            }
            for (i, role) in user.bindings.iter().enumerate() {
                if role.id.game == game {
                    roles.push((member, i, role.role()));
                }
            }
        }
        roles
    }

    pub(super) fn preferred_role(&self, game: GameId) -> Option<usize> {
        let book = self.profile.book();
        let roles = self
            .roles
            .iter()
            .enumerate()
            .filter(|(_, r)| r.id.game == game);
        if self.session.is_some()
            && let Some((uid, region)) = book.current().and_then(|m| m.selected_roles.get(&game))
            && let Some((i, _)) = roles
                .clone()
                .find(|(_, r)| &r.id.uid == uid && &r.id.region == region)
        {
            return Some(i);
        }
        roles.map(|(i, _)| i).next()
    }

    pub(super) fn remember_role(&self, dir: &Path, i: usize) -> Result<()> {
        if self.session.is_none() {
            return Ok(());
        }
        let id = &self.roles.get(i).context("角色已移除")?.id;
        ensure!(self.game == Some(id.game), "游戏已切换");
        self.profile.book().commit(dir, |book| {
            let user = &mut book.members[book.current.context("账号已切换")?];
            user.selected_roles
                .insert(id.game, (id.uid.clone(), id.region.clone()));
            Ok(())
        })
    }

    pub(super) fn hide_role(&mut self, dir: &Path, i: usize, cx: &mut Cx) -> Result<()> {
        let id = &self.roles.get(i).context("角色已移除")?.id;
        let game = id.game;
        ensure!(
            self.session.is_some() && self.game == Some(game),
            "游戏或账号已切换"
        );
        self.profile.book().commit(dir, |book| {
            let user = &mut book.members[book.current.context("账号已切换")?];
            user.bindings.retain(|binding| binding.id != *id);
            if self.selected == Some(i) {
                user.selected_roles.remove(&game);
            }
            Ok(())
        })?;
        self.close_records();
        self.loading = false;
        self.roles.remove(i);
        self.reset_portraits(cx);
        self.dismiss_flyouts();
        self.selected = self.preferred_role(game);
        if let Some(i) = self.selected {
            self.select_role(i);
        } else {
            self.leave_panel();
        }
        Ok(())
    }

    // 按游戏、服务器和 UID 匹配当前账号的战绩缓存。
    pub(super) fn replace_roles(
        &mut self,
        dir: &Path,
        game: GameId,
        mut roles: Vec<Role>,
        cx: &mut Cx,
    ) -> Result<()> {
        self.profile.book().commit(dir, |book| {
            let user = &mut book.members[book.current.context("账号已切换")?];
            user.bindings = roles.iter().map(Binding::from_role).collect();
            Ok(())
        })?;
        let previous = self.role().map(|r| r.id.clone());
        for role in &mut roles {
            if let Some(cached) = self.roles.iter_mut().find(|r| r.id == role.id) {
                role.records = std::mem::take(&mut cached.records);
                role.names = std::mem::take(&mut cached.names);
            }
        }
        self.reset_portraits(cx);
        self.roles = roles;
        self.selected = self.preferred_role(game);
        if previous.is_some() && previous.as_ref() != self.role().map(|r| &r.id) {
            self.close_records();
        }
        if self.selected.is_none() {
            self.error = Some(format!(
                "没有可用的{}国服角色，可在角色菜单中刷新信息。",
                game.title()
            ));
        }
        Ok(())
    }

    #[cfg(test)]
    fn attach_session(&mut self, dir: &Path, cookie: String) -> Result<()> {
        self.attach_member(dir, Member::parse(&cookie)?, &[])
    }

    // 会话和该次登录查到的角色一起写入，失败时保留原账号。
    fn attach_member(&mut self, dir: &Path, mut member: Member, roles: &[Role]) -> Result<()> {
        member.bindings = roles.iter().map(Binding::from_role).collect();
        self.profile.book().commit(dir, |book| {
            let index = book.members.iter().position(|a| a.id == member.id);
            if let Some(index) = index {
                let old = &book.members[index];
                crate::login::retain_device(&mut member.records, &old.records)?;
                if member.launch.is_empty() {
                    member.launch.clone_from(&old.launch);
                }
                book.members[index] = Member {
                    nickname: old.nickname.clone(),
                    avatar: old.avatar.clone(),
                    enabled: old.enabled,
                    selected_roles: old.selected_roles.clone(),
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

    pub(in crate::ui) fn launch_accounts(&self) -> Vec<Label> {
        self.profile.labels().1
    }

    /// 解析器随本次启动交给工作线程。选账号不改变米游社当前成员、角色和战绩快照。
    pub(crate) fn game_login(
        &self,
        dir: &Path,
        game: Option<&Game>,
        offline: bool,
    ) -> impl FnOnce(Option<&str>) -> Result<Option<game_login::Login>> + Send + use<> {
        let supported = game
            .filter(|g| game_login::supports(&g.path))
            .map(|g| g.path.clone());
        let accounts = self.profile.book.clone();
        let active = self.profile.active.clone();
        let dir = dir.to_owned();
        move |bound| {
            let Some(path) = supported else {
                ensure!(
                    bound.is_none(),
                    "该主程序不支持绑定账号，请在启动设置中重选"
                );
                return Ok(None);
            };
            let book = accounts
                .lock()
                .map_err(|_| anyhow::anyhow!("无法读取登录状态"))?;
            let user = if let Some(id) = bound {
                let member = book
                    .members
                    .iter()
                    .find(|m| m.id == id)
                    .context("默认账号已退出，请重新登录或在「启动设置」重选账号")?;
                ensure!(
                    member.enabled,
                    "默认账号已关闭游戏登录，请在头像中开启或在「启动设置」重选账号"
                );
                ensure!(
                    !member.launch.is_empty(),
                    "默认账号缺少游戏授权，请通过网页登录该账号或在「启动设置」重选账号"
                );
                member
            } else {
                let Some(user) = book.current().filter(|u| u.enabled) else {
                    return Ok(None);
                };
                if user.launch.is_empty() {
                    // 星铁和绝区零的其他区服也使用同名程序。只对已识别的国服官服拦截普通启动。
                    drop(book);
                    let channel = crate::store::relocate::channel(&path)?;
                    ensure!(
                        !channel.is_some_and(|c| c.login_supported),
                        "当前账号缺少游戏授权，请从头像菜单重新网页登录，或关闭游戏登录后普通启动"
                    );
                    return Ok(None);
                }
                user
            };
            ensure!(
                !offline,
                "游戏登录需要联网。请恢复联网，或取消账号绑定并关闭游戏登录"
            );
            ensure!(active.load(Ordering::Acquire), "账号登录授权已变更，请重试");
            let id = user.id.clone();
            let previous = Arc::new(user.launch.clone());
            drop(book);
            let valid = active.clone();
            let follow = bound.is_none();
            Ok(Some(game_login::Login::new(
                previous.clone(),
                id.clone(),
                move |updated| {
                    let mut saved = accounts
                        .lock()
                        .map_err(|_| anyhow::anyhow!("无法更新登录状态"))?;
                    saved.commit(&dir, |next| {
                        if follow {
                            ensure!(next.current().is_some_and(|m| m.id == id), "账号已切换");
                        }
                        let member = next
                            .members
                            .iter_mut()
                            .find(|m| m.id == id)
                            .context("账号已退出")?;
                        ensure!(
                            valid.load(Ordering::Acquire)
                                && member.enabled
                                && member.launch == *previous,
                            "当前授权已变更，请重试"
                        );
                        member.launch = updated;
                        Ok(())
                    })
                },
                active,
            )))
        }
    }
}

impl Ninix {
    pub(crate) fn battle_connect(
        &mut self,
        session: Session,
        open_records: bool,
        cx: &mut Cx,
    ) -> Result<()> {
        ensure!(
            !self.media.offline(),
            "当前处于离线模式，请先在设置中恢复联网"
        );
        ensure!(!self.signing_in, "请先完成当前登录");
        let member = Member::from_session(session);
        let game = self.lib.data.selected_game().unwrap_or(self.plan.game);
        self.battle.cancel_pending();
        let epoch = self.battle.account_epoch();
        self.signing_in = true;
        self.message("正在验证米游社账号…", false, cx);
        let work = cx.background_spawn(async move {
            api::all_roles(&member.records).map(|roles| (member, roles))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                app.signing_in = false;
                cx.notify();
                if app.battle.account_epoch() != epoch || app.media.offline() {
                    return;
                }
                if app.lib.data.selected_game().unwrap_or(app.plan.game) != game {
                    app.message("游戏已切换，请重新登录米游社", true, cx);
                    return;
                }
                let count = match result.and_then(|(member, roles)| {
                    app.battle.attach_member(&app.lib.dir, member, &roles)?;
                    Ok(roles.len())
                }) {
                    Ok(count) => count,
                    Err(e) => {
                        app.message(format!("登录失败 · {e}"), true, cx);
                        return;
                    }
                };
                app.change_profile(cx);
                app.battle.enter_game(game);
                if open_records {
                    if let Err(e) = app.official_records(cx) {
                        app.message(e.to_string(), true, cx);
                    }
                } else {
                    if app.page == Page::Battle && app.battle.selected.is_some() {
                        app.battle_enter(cx);
                    }
                    let missing = app
                        .battle
                        .profile
                        .book()
                        .current()
                        .is_some_and(|m| m.enabled && m.launch.is_empty());
                    let note = if missing {
                        "。如需登录游戏，请使用网页登录"
                    } else {
                        ""
                    };
                    app.message(
                        format!("已登录米游社，共读取 {count} 个角色{note}"),
                        false,
                        cx,
                    );
                }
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
        let active = (self.page == Page::Battle && self.battle.panel && !self.battle.is_backup())
            .then_some(self.battle.query.tab);
        let checkin = self.page == Page::Battle && self.battle.checkin.is_some();
        self.battle.reset(cx);
        self.battle.resume_account();
        if let Some(tab) = active {
            self.battle
                .enter_game(self.lib.data.selected_game().unwrap_or(self.plan.game));
            self.battle.panel = true;
            self.battle.select_tab(tab);
        }
        self.battle.close_profile();
        self.ledger = Default::default();
        self.profile_avatar(cx);
        if checkin && self.battle.session.is_some() {
            self.checkin_event(super::Event::CheckIn, cx);
        }
        if self.page == Page::Home {
            self.battle_enter(cx);
        }
    }

    pub(crate) fn profile_avatar(&mut self, cx: &mut Cx) {
        let profile = &self.battle.profile;
        let book = profile.book();
        let Some(user) = book.current() else {
            return;
        };
        let id = user.id.clone();
        let saved_avatar = user.avatar.as_deref().and_then(api::avatar_url);
        let epoch = profile.epoch;
        let dir = self.lib.cache.clone();
        let lookup = (!self.media.offline())
            .then(|| cx.background_spawn(async move { api::public_profile(&id) }));
        cx.spawn(async move |this, cx| {
            // 上次已知的头像不必等待昵称请求。换号或退出时丢弃旧账号的异步结果。
            let mut fresh = false;
            if let Some(url) = saved_avatar.clone() {
                let root = dir.clone();
                if let Some((image, valid)) = cx
                    .background_spawn(async move { super::portraits::preview(&root, &url) })
                    .await
                {
                    fresh = valid;
                    let _ = this.update(cx, |app, cx| {
                        let profile = &mut app.battle.profile;
                        if profile.epoch == epoch && profile.image.is_none() {
                            profile.image = Some(image);
                            cx.notify();
                        }
                    });
                }
            }
            let Some(lookup) = lookup else { return };
            let info = lookup.await;
            if !matches!(
                this.update(cx, |app, _| app.battle.profile.epoch == epoch
                    && !app.media.offline()),
                Ok(true)
            ) {
                return;
            }
            let url = info
                .as_ref()
                .and_then(|v| v.1.as_ref())
                .or(saved_avatar.as_ref());
            let icon = if let Some(url) =
                url.filter(|url| !fresh || Some(*url) != saved_avatar.as_ref())
            {
                let url = url.clone();
                cx.background_spawn(async move { super::portraits::load(&dir, &url) })
                    .await
            } else {
                None
            };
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
                self.battle.profile.adding = false;
                self.battle.profile.open = !self.battle.profile.open;
            }
            ProfileEvent::Add => {
                self.battle.profile.adding = true;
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
            ProfileEvent::SelectRole(member, index) => {
                let game = self.lib.data.selected_game().unwrap_or(self.plan.game);
                self.battle
                    .profile
                    .book()
                    .commit(&self.lib.dir, |b| b.select_role(member, index, game))?;
                self.change_profile(cx);
                self.battle_enter(cx);
            }
            ProfileEvent::Toggle => {
                self.battle
                    .profile
                    .book()
                    .commit(&self.lib.dir, Book::toggle)?;
                self.battle.profile.invalidate_login();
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

    // 战绩过期时保留已存的启动授权。
    pub(super) fn expire_account(&mut self, cx: &mut Cx) {
        self.battle.error = Some("米游社战绩登录已过期，请重新登录。".into());
        self.battle.recovery = Recovery::Login;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Query, Tab};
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
        let scratch = tempfile::tempdir()?;
        let dir = scratch.path().join("data");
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

        Ok(())
    }

    #[test]
    fn preferred_role_is_local_to_the_member_and_survives_reconnect() -> Result<()> {
        let dir = temp();
        fs::create_dir(&dir)?;
        let game = GameId::Genshin;
        let roles = || -> Vec<Role> {
            ["100000001", "100000002"]
                .map(|uid| Role {
                    id: super::super::Identity {
                        game,
                        uid: uid.to_owned(),
                        region: "cn_gf01".into(),
                    },
                    name: "示例".into(),
                    server: "天空岛".into(),
                    level: "56".into(),
                    records: Default::default(),
                    names: Default::default(),
                })
                .into()
        };
        let mut state = Battle {
            game: Some(game),
            ..Default::default()
        };
        state.attach_member(&dir, Member::parse(FIXTURE)?, &roles())?;
        state.remember_role(&dir, 1)?;
        state.attach_member(
            &dir,
            Member::parse(&FIXTURE.replace("123456789", "987654321"))?,
            &roles(),
        )?;
        assert_eq!(state.preferred_role(game), Some(0));
        state.remember_role(&dir, 0)?;
        state.attach_member(&dir, Member::parse(FIXTURE)?, &roles())?;
        let mut restored = Battle::restore(&dir)?;
        restored.roles.reverse();
        restored.enter_game(game);
        assert_eq!(restored.role().unwrap().id.uid, "100000002");
        restored.official = Some(Arc::default());
        let window = Arc::downgrade(restored.official.as_ref().unwrap());
        restored.select_role(1);
        assert_eq!(restored.role().unwrap().id.uid, "100000001");
        assert!(
            window.upgrade().is_some(),
            "同一账号切换原神角色时应保留战绩窗口"
        );
        restored.select_role(0);
        assert!(window.upgrade().is_some());
        restored.enter_game(GameId::StarRail);
        assert!(restored.official.is_none());
        restored.enter_game(game);
        assert_eq!(restored.role().unwrap().id.uid, "100000002");
        assert_eq!(restored.active_query(Page::Battle, Some(game)), None);
        restored.panel = true;
        let previous = restored.query;
        assert_eq!(
            restored.active_query(Page::Battle, Some(game)),
            Some(previous)
        );
        restored.leave_panel();
        let notes = Some(Query::new(Tab::Notes));
        assert_eq!(restored.active_query(Page::Home, Some(game)), notes);
        assert_eq!(restored.active_query(Page::Home, None), None);
        assert_eq!(
            restored.active_query(Page::Home, Some(GameId::Zenless)),
            None
        );
        assert_eq!(restored.query, previous);
        restored.daily = true;
        assert_eq!(restored.active_query(Page::Home, Some(game)), notes);
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn saved_roles_switch_the_session_and_never_persist_snapshots() -> Result<()> {
        let dir = temp();
        fs::create_dir(&dir)?;
        let mut b = Battle::default();
        let mut roles = GameId::ALL.map(|game| Role {
            id: Identity {
                game,
                uid: "100000011".into(),
                region: "cn_gf01".into(),
            },
            name: "演示旅行者".into(),
            server: "天空岛".into(),
            level: "51".into(),
            records: Default::default(),
            names: Default::default(),
        });
        roles[0].names.insert("sample".into(), "roster-only".into());
        roles[0]
            .records
            .insert(Default::default(), Default::default());
        b.attach_member(&dir, Member::parse(FIXTURE)?, &roles)?;
        let other = FIXTURE.replace("123456789", "333333333");
        roles[0].id.uid = "100000099".into();
        b.attach_member(&dir, Member::parse(&other)?, &roles[..1])?;
        let mut b = Battle::restore(&dir)?;
        b.enter_game(GameId::Genshin);
        assert_eq!(b.role().unwrap().id.uid, "100000099");
        let choices = b.other_roles(GameId::Genshin);
        assert_eq!(choices.len(), 1);
        let (owner, index, role) = &choices[0];
        assert_eq!(role.id.uid, "100000011");
        assert!(
            b.profile
                .book()
                .commit(&dir, |book| book.select_role(
                    *owner,
                    *index,
                    GameId::Zenless
                ))
                .is_err()
        );
        assert!(b.session.as_deref().is_some_and(|s| s == &other));
        b.profile.book().commit(&dir, |book| {
            book.select_role(*owner, *index, GameId::Genshin)
        })?;
        let mut restored = Battle::restore(&dir)?;
        assert!(restored.session.as_deref().is_some_and(|s| s == FIXTURE));
        for game in GameId::ALL {
            restored.enter_game(game);
            let role = restored.role().unwrap();
            assert_eq!(role.id.uid, "100000011");
            assert!(role.names.is_empty() && role.records.is_empty());
        }
        assert!(
            !fs::read(dir.join(FILE))?
                .windows(9)
                .any(|v| v == b"100000011")
        );
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn reconnect_preserves_game_session_and_manual_opt_out() -> Result<()> {
        let dir = temp();
        fs::create_dir(&dir)?;
        let mut b = Battle::default();
        b.attach_session(
            &dir,
            format!("{FIXTURE}; mid=sample-a; stoken=example-only"),
        )?;
        assert!(b.profile.book().current().unwrap().enabled);
        b.profile.book().commit(&dir, Book::toggle)?;
        b.attach_session(
            &dir,
            format!("{FIXTURE}; DEVICEFP=updated; _MHYUUID=from-page"),
        )?;
        let restored = Battle::restore(&dir)?;
        let book = restored.profile.book();
        let account = book.current().unwrap();
        assert!(!account.enabled && !account.launch.is_empty());
        assert!(!account.records.contains("stoken"));
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn reconnect_keeps_the_same_accounts_device_when_both_fields_are_absent() -> Result<()> {
        let dir = temp();
        fs::create_dir(&dir)?;
        let mut b = Battle::default();
        let pair = "; _MHYUUID=first-site; DEVICEFP=first-fp";
        b.attach_session(&dir, format!("{FIXTURE}{pair}"))?;
        b.attach_session(&dir, FIXTURE.replace("123456789", "987654321"))?;
        assert!(!crate::login::has_device(b.session.as_deref().unwrap()));
        let renewed = FIXTURE.replace("synthetic-only", "renewed-authorization");
        b.attach_session(&dir, renewed.clone())?;
        let expected = Member::parse(&format!("{renewed}{pair}"))?;
        assert!(b.session.as_deref() == Some(&expected.records));
        let restored = Battle::restore(&dir)?;
        assert!(restored.session.as_deref() == Some(&expected.records));
        assert!(restored.profile.book().current().unwrap().launch.is_empty());
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn reconnect_never_fills_in_a_partial_device_or_overwrites_a_new_one() -> Result<()> {
        let dir = temp();
        fs::create_dir(&dir)?;
        let mut b = Battle::default();
        for fields in [
            "_MHYUUID=new",
            "device_fp=new",
            "_MHYUUID=new; DEVICEFP=new",
        ] {
            b.attach_session(&dir, format!("{FIXTURE}; _MHYUUID=old; DEVICEFP=old"))?;
            let fresh = format!("{FIXTURE}; {fields}");
            b.attach_session(&dir, fresh.clone())?;
            assert!(b.session.as_deref() == Some(&Member::parse(&fresh)?.records));
        }
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn account_changes_close_the_window_and_keep_unrelated_authorizations() -> Result<()> {
        let dir = temp();
        fs::create_dir(&dir)?;
        let mut b = Battle::default();
        b.attach_session(&dir, FIXTURE.into())?;
        b.official = Some(Arc::default());
        let window = Arc::downgrade(b.official.as_ref().unwrap());
        let epoch = b.account_epoch();
        assert!(window.upgrade().is_some());
        assert_eq!(b.account_epoch(), epoch);
        assert!(b.session.as_deref().is_some_and(|s| s == FIXTURE));
        b.attach_session(&dir, FIXTURE.replace("123456789", "456"))?;
        assert!(window.upgrade().is_none());
        assert_eq!(b.profile.book().members.len(), 2);
        assert!(b.session.as_deref().is_some_and(|s| s.contains("=456;")));
        assert!(b.roles.is_empty() && b.selected.is_none());
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn passport_login_upgrades_only_the_matching_account_and_preserves_preferences() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path();
        let mut battle = Battle::default();
        battle.attach_session(dir, FIXTURE.into())?;
        battle.profile.book().commit(dir, Book::toggle)?;
        battle.attach_session(dir, FIXTURE.replace("123456789", "456"))?;
        let old = battle.profile.active.clone();
        let session = Session::parse(
            "account_id_v2=123456789; cookie_token_v2=web; account_mid_v2=fixture; stoken=game",
        )?;
        battle.attach_member(dir, Member::from_session(session), &[])?;
        assert!(!old.load(Ordering::Acquire));
        let restored = Battle::restore(dir)?;
        let book = restored.profile.book();
        assert_eq!(book.members.len(), 2);
        let user = book.current().unwrap();
        assert!(user.id == "123456789" && !user.enabled);
        assert!(user.launch == "mid=fixture; stoken=game");
        assert!(user.records.contains("cookie_token_v2=web") && !user.records.contains("stoken"));
        assert!(book.members[1].launch.is_empty());
        Ok(())
    }

    #[test]
    fn enabled_login_never_silently_reuses_another_account_on_official_games() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path();
        let mut b = Battle::default();
        b.attach_session(dir, FIXTURE.into())?;
        for (name, biz) in [
            ("YuanShen.exe", "hk4e_cn"),
            ("StarRail.exe", "hkrpg_cn"),
            ("ZenlessZoneZero.exe", "nap_cn"),
        ] {
            let game = Game {
                path: dir.join(name),
                ..Default::default()
            };
            let config = format!("[General]\nchannel=1\nsub_channel=1\ngame_biz={biz}\n");
            fs::write(dir.join("config.ini"), &config)?;
            let result = b.game_login(dir, Some(&game), false)(None);
            assert!(result.is_err_and(|e| e.to_string().contains("授权")));
            b.profile.book().commit(dir, Book::toggle)?;
            assert!(b.game_login(dir, Some(&game), false)(None)?.is_none());
            b.profile.book().commit(dir, Book::toggle)?;
            fs::write(dir.join("config.ini"), config.replace("_cn", "_bilibili"))?;
            assert!(b.game_login(dir, Some(&game), false)(None)?.is_none());
        }
        Ok(())
    }

    #[test]
    fn login_preference_is_independent_of_the_game_session() -> Result<()> {
        let dir = temp();
        fs::create_dir(&dir)?;
        Battle::default().attach_session(&dir, FIXTURE.to_owned())?;
        let mut b = Battle::restore(&dir)?;
        let upgraded = format!("{FIXTURE}; DEVICEFP=official-fp; _MHYUUID=official-id");
        b.attach_session(&dir, upgraded)?;
        let mut b = Battle::restore(&dir)?;
        assert_eq!(b.profile.book().members.len(), 1);
        assert!(b.profile.book().current().unwrap().enabled);
        assert!(b.profile.book().current().unwrap().launch.is_empty());
        let game = Game {
            path: dir.join("StarRail.exe"),
            ..Default::default()
        };
        assert!(b.game_login(&dir, Some(&game), false)(None)?.is_none());
        let records = b.session.as_deref().unwrap();
        assert!(
            records.contains("DEVICEFP=official-fp") && records.contains("_MHYUUID=official-id")
        );
        let raw = fs::read(dir.join(FILE))?;
        assert!(!raw.windows(9).any(|v| v == b"official-"));
        b.attach_session(&dir, format!("{FIXTURE}; mid=example; stoken=sample"))?;
        assert!(b.game_login(&dir, Some(&game), false)(None)?.is_some());
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn installation_login_keeps_current_account_and_refreshes_only_bound_member() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path();
        let mut b = Battle::default();
        let game = Game {
            path: dir.join("StarRail.exe"),
            ..Default::default()
        };
        let first = format!("{FIXTURE}; mid=sample-a; stoken=fixture-a");
        b.attach_session(dir, first)?;
        b.attach_session(
            dir,
            format!(
                "{}; mid=sample-b; stoken=fixture-b",
                FIXTURE.replace("123456789", "56789")
            ),
        )?;
        let before = b.profile.book().current().unwrap().launch.clone();
        let login = b.game_login(dir, Some(&game), false)(Some("123456789"))?.unwrap();
        login.refresh_fixture("mid=sample-a; stoken=renewed".into())?;
        let mut b = Battle::restore(dir)?;
        {
            let book = b.profile.book();
            assert_eq!(book.current().unwrap().id, "56789");
            assert_eq!(book.current().unwrap().launch, before);
            assert!(book.members[0].launch.contains("renewed"));
        }
        assert!(b.game_login(dir, Some(&game), false)(Some("unavailable")).is_err());
        assert!(b.game_login(dir, Some(&game), true)(Some("123456789")).is_err());
        let stale = b.game_login(dir, Some(&game), false)(Some("123456789"))?.unwrap();
        b.profile.book().commit(dir, |book| book.select(0))?;
        b.resume_account();
        assert!(stale.refresh_fixture("stale".into()).is_err());
        b.profile.book().commit(dir, Book::toggle)?;
        assert!(b.game_login(dir, Some(&game), false)(Some("123456789")).is_err());
        b.profile.book().commit(dir, Book::forget)?;
        b.resume_account();
        assert!(b.game_login(dir, Some(&game), false)(Some("123456789")).is_err());
        assert!(b.game_login(dir, Some(&game), false)(Some("56789"))?.is_some());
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
        assert!(b.game_login(&dir, Some(&game), false)(None)?.is_some());
        let mut b = Battle::restore(&dir)?;
        assert!(b.game_login(&dir, Some(&game), false)(None)?.is_some());
        assert!(b.game_login(&dir, Some(&game), true)(None).is_err());
        assert!(b.game_login(&dir, Some(&Game::default()), false)(None)?.is_none());
        assert!(b.session.as_ref().is_some_and(|v| v.as_str() == FIXTURE));
        let active = b.profile.active.clone();
        b.attach_session(&dir, FIXTURE.replace("123456789", "56789"))?;
        assert!(!active.load(Ordering::Acquire));
        assert!(b.profile.book().current().unwrap().enabled);
        b.profile.book().commit(&dir, Book::toggle)?;
        let b = Battle::restore(&dir)?;
        assert!(!b.profile.book().current().unwrap().enabled);
        assert!(b.game_login(&dir, Some(&game), false)(None)?.is_none());
        b.profile.book().commit(&dir, Book::forget)?;
        let mut b = Battle::restore(&dir)?;
        assert!(!b.connected() && b.session.is_none());
        b.profile.book().commit(&dir, |book| book.select(0))?;
        b.resume_account();
        assert!(b.game_login(&dir, Some(&game), false)(None)?.is_some());
        b.profile.book().commit(&dir, Book::forget)?;
        assert!(!dir.join(FILE).exists());
        assert!(!Battle::restore(&dir)?.connected());
        fs::remove_dir(dir.join("credentials"))?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn invalid_session_never_replaces_a_good_one_and_corruption_is_recoverable() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let dir = scratch.path().join("data");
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

        Ok(())
    }
}
