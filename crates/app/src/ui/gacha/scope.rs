use super::{AccountAnalysis, Cx, GachaView, GameId, HashMap, Ninix, Page};
use crate::store::{Game, GameExt as _};
use anyhow::{Context as _, Result};
use gpui::AppContext as _;
#[cfg(test)]
use ninix_core::uigf;
use ninix_core::{GachaAccount, analysis};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const SELECTION: &str = "gacha-selection.json";

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Selection {
    uids: HashMap<GameId, String>,
}

fn candidates(games: &[Game]) -> Vec<(usize, PathBuf)> {
    games
        .iter()
        .enumerate()
        .filter_map(|(index, game)| {
            let id = game.product()?.records()?;
            ninix_hoyo_sdk::gacha::cache::matches_install(&game.path, crate::hoyo::draws(id))
                .then(|| (index, game.path.clone()))
        })
        .collect()
}

fn installed(paths: Vec<(usize, PathBuf)>) -> Vec<usize> {
    paths
        .into_iter()
        .filter_map(|(index, path)| path.is_file().then_some(index))
        .collect()
}

pub(super) fn choices(
    accounts: &[GachaAccount],
    game: GameId,
) -> impl Iterator<Item = (usize, &GachaAccount)> {
    accounts
        .iter()
        .enumerate()
        .filter(move |(_, a)| a.game == game)
}

impl Selection {
    fn account(&self, game: GameId, accounts: &[GachaAccount]) -> Option<usize> {
        let uid = self.uids.get(&game);
        choices(accounts, game)
            .min_by_key(|(_, a)| Some(&a.uid) != uid)
            .map(|(i, _)| i)
    }

    fn resolve(&mut self, game: GameId, accounts: &[GachaAccount]) -> Option<usize> {
        let index = self.account(game, accounts)?;
        let uid = &accounts[index].uid;
        // 默认账号也要记住。用户浏览其他游戏时，可能会导入排序更靠前的 UID。
        if self.uids.get(&game) != Some(uid) {
            self.uids.insert(game, uid.clone());
        }
        Some(index)
    }

    fn save(&self, dir: &Path) -> Result<()> {
        crate::store::replace_file(&dir.join(SELECTION), &serde_json::to_vec(self)?)
            .context("无法保存上次选择的抽卡账号")
    }
}

impl GachaView {
    pub(crate) fn open(dir: &Path) -> Self {
        let selection = std::fs::read(dir.join(SELECTION))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            selection,
            ..Default::default()
        }
    }
}

impl Ninix {
    pub(crate) fn gacha_game(&self) -> Option<GameId> {
        self.gacha_view.game
    }

    pub(crate) fn gacha_account(&self) -> Option<&GachaAccount> {
        let game = self.gacha_game()?;
        self.lib
            .data
            .accounts
            .get(self.account)
            .filter(|a| a.game == game)
    }

    pub(crate) fn gacha_analysis(&self) -> Option<&AccountAnalysis> {
        let account = self.gacha_account()?;
        if !self.gacha_view.histories.contains_key(&account.id) {
            return None;
        }
        self.stats
            .get(self.account)
            .filter(|s| s.game == account.game && s.uid == account.uid)
    }

    pub(crate) fn select_home_account(&mut self) {
        let data = &self.lib.data;
        let game = data
            .current()
            .filter(|_| self.gacha_view.installs.contains(&data.selected))
            .and_then(|_| data.selected_game());
        let index = game
            .and_then(|game| {
                self.gacha_view
                    .selection
                    .resolve(game, &self.lib.data.accounts)
            })
            .unwrap_or(usize::MAX);
        if self.account != index || self.gacha_view.game != game {
            self.wish.cancel_regular();
            if self.page == Page::Gacha && self.gacha_view.game.is_some() {
                self.notice = None;
            }
            self.gacha_view.loading = None;
            self.gacha_view.game = game;
            self.gacha_view.comparing = false;
            self.gacha_view.accounts_open = false;
            self.gacha_view.columns.set_offset(Default::default());
            self.gacha_view.pools.set_offset(Default::default());
            self.account = index;
            self.pool = 0;
        }
    }

    pub(in crate::ui) fn load_selected_pulls(&mut self, refresh: bool, cx: &mut Cx) {
        self.gacha_view.loading = None;
        if let Some(a) = self.gacha_account()
            && !self.gacha_view.histories.contains_key(&a.id)
        {
            let mut account = a.clone();
            let db = self.lib.db.clone();
            let request = rand::random::<u64>();
            self.gacha_view.loading = Some(request);
            let work = cx.background_spawn(async move {
                account.records = db.pulls(&account.id)?;
                let stats = analysis::analyze_account(&account);
                let histories = super::timeline::timelines(&account, &stats.pools);
                Ok::<_, anyhow::Error>((account, stats, histories))
            });
            cx.spawn(async move |this, cx| {
                let result = work.await;
                let _ = this.update(cx, |app, cx| {
                    if app.gacha_view.loading != Some(request) {
                        return;
                    }
                    app.gacha_view.loading = None;
                    match result {
                        Ok((account, stats, histories)) => {
                            if app.gacha_account().is_none_or(|a| a.id != account.id) {
                                return;
                            }
                            app.gacha_view
                                .histories
                                .insert(account.id.clone(), histories);
                            app.lib.data.accounts[app.account] = account;
                            app.stats[app.account] = stats;
                            app.gacha_art(cx);
                            if refresh {
                                app.gacha_auto_refresh(cx);
                            }
                            cx.notify();
                        }
                        Err(error) => {
                            app.message(format!("读取抽卡记录失败 · {error:#}"), true, cx)
                        }
                    }
                });
            })
            .detach();
        } else {
            self.gacha_art(cx);
            if refresh {
                self.gacha_auto_refresh(cx);
            }
        }
    }

    pub(crate) fn gacha_enter(&mut self, cx: &mut Cx) {
        // 仅核对已登记且支持抽卡的主程序，不在绘制时访问磁盘。
        let paths = candidates(&self.lib.data.games);
        let request = rand::random();
        self.gacha_view.loading = Some(request);
        let work = cx.background_spawn(async move { installed(paths) });
        cx.spawn(async move |this, cx| {
            let installs = work.await;
            let _ = this.update(cx, |app, cx| {
                if app.page != Page::Gacha || app.gacha_view.loading != Some(request) {
                    return;
                }
                app.gacha_view.installs = installs;
                app.select_home_account();
                app.load_selected_pulls(true, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn gacha_leave(&mut self, cx: &mut Cx) {
        self.gacha_view.installs.clear();
        self.select_home_account();
        self.gacha_view.loading = None;
        self.wish.cancel_regular();
        self.gacha_view.accounts_open = false;
        self.clear_gacha_art(cx);
    }

    pub(crate) fn gacha_select(&mut self, index: usize, cx: &mut Cx) -> Result<()> {
        let game = self.gacha_game().context("请先选择支持抽卡的游戏")?;
        let account = self
            .lib
            .data
            .accounts
            .get(index)
            .filter(|a| a.game == game)
            .context("请在当前游戏重新选择 UID")?;
        self.gacha_view
            .selection
            .uids
            .insert(game, account.uid.clone());
        self.notice = None;
        self.select_home_account();
        self.load_selected_pulls(true, cx);
        self.gacha_view.selection.save(&self.lib.dir)
    }

    pub(crate) fn apply_gacha(
        &mut self,
        update: ninix_storage::GachaUpdate,
        synced: bool,
        cx: &mut Cx,
    ) -> Result<String> {
        let ninix_storage::GachaUpdate {
            sources,
            stats,
            accounts,
        } = update;
        let first = sources.first().context("文件中没有账号")?;
        let game = self
            .lib
            .data
            .current()
            .and_then(|_| self.lib.data.selected_game());
        let includes_game = sources.iter().any(|a| Some(a.0) == game);
        let target_game = game.unwrap_or(first.0);
        let selected = if synced {
            Some(first.1.clone())
        } else {
            self.gacha_view
                .selection
                .account(target_game, &self.lib.data.accounts)
                .and_then(|index| self.lib.data.accounts.get(index))
                .map(|a| a.uid.clone())
                .or_else(|| {
                    sources
                        .iter()
                        .find(|a| a.0 == target_game)
                        .map(|a| a.1.clone())
                })
        };
        // 合并前记下各游戏原有的默认账号，以免新导入的 UID 排到首位后取而代之。
        for game in GameId::ALL {
            self.gacha_view
                .selection
                .resolve(game, &self.lib.data.accounts);
        }
        self.lib.data.accounts = accounts;
        if let Some(uid) = selected {
            self.gacha_view.selection.uids.insert(target_game, uid);
        }
        for game in GameId::ALL {
            self.gacha_view
                .selection
                .resolve(game, &self.lib.data.accounts);
        }
        self.stats = analysis::analyses(&self.lib.data.accounts);
        // 即使只导入其他游戏的记录，合并也会重排整个账号列表。先按所选 UID 重新定位账号。
        self.gacha_view.reset_records();
        self.select_home_account();
        if synced && self.page == Page::Gacha {
            self.load_selected_pulls(false, cx);
        }
        let mut summary = format!(
            "新增 {} 抽，跳过 {} 条重复记录",
            stats.new_records, stats.duplicate_records
        );
        if !includes_game {
            summary.push_str(" · 请选择或添加对应的游戏查看记录");
        }
        if self.gacha_view.selection.save(&self.lib.dir).is_err() {
            summary.push_str(" · 上次选择的 UID 未能保存");
        }
        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use GameId::{Genshin, StarRail, Zenless};

    #[test]
    fn switching_to_unsupported_games_or_previews_clears_the_account() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let mut app = Ninix::open_at(scratch.path().join("data"))?;
        app.lib.data.games = [
            ("原神", "YuanShen.exe"),
            ("星铁", "StarRail.exe"),
            ("崩坏3", "BH3.exe"),
            ("其他游戏", "other.exe"),
            ("鸣潮", "Wuthering Waves.exe"),
        ]
        .into_iter()
        .map(|(name, path)| Game {
            name: name.into(),
            path: scratch.path().join(path),
            ..Game::default()
        })
        .collect();
        app.lib.data.preview = None;
        for game in &app.lib.data.games {
            std::fs::write(&game.path, [])?;
        }
        app.gacha_view.installs = installed(candidates(&app.lib.data.games));
        assert_eq!(app.gacha_view.installs, [0, 1]);
        app.lib.data.accounts = uigf::parse_str(
            r#"{"hk4e":[{"uid":"101","list":[]}],"hkrpg":[{"uid":"101","list":[]}]}"#,
        )?;
        app.select_home_account();
        assert_eq!(app.gacha_account().unwrap().game, Genshin);
        app.lib.data.selected = 1;
        app.select_home_account();
        assert_eq!(app.gacha_account().unwrap().game, StarRail);
        for index in [2, 3, 4] {
            app.lib.data.selected = index;
            app.select_home_account();
            assert!(app.gacha_account().is_none());
            assert_eq!(app.gacha_view.game, None);
        }
        app.lib.data.selected = 1;
        app.select_home_account();
        assert_eq!(app.gacha_account().unwrap().game, StarRail);
        app.lib.data.preview = Some(crate::catalog::Product::Hoyo(
            ninix_hoyo_sdk::catalog::LauncherGame::Zenless,
        ));
        app.select_home_account();
        assert_eq!(app.gacha_view.game, None);
        assert!(app.gacha_account().is_none());
        Ok(())
    }

    #[test]
    fn scope_survives_game_switch_empty_game_and_import_reordering() -> Result<()> {
        let mut accounts = uigf::parse_str(
            r#"{
            "hk4e":[{"uid":"101","list":[]},{"uid":"202","list":[]}],
            "hkrpg":[{"uid":"101","list":[]},{"uid":"303","list":[]}]
        }"#,
        )?;
        let mut selection = Selection::default();
        selection.uids.insert(Genshin, "202".into());
        selection.uids.insert(StarRail, "101".into());
        let selection: Selection = serde_json::from_slice(&serde_json::to_vec(&selection)?)?;
        assert_eq!(
            choices(&accounts, Genshin)
                .map(|(i, _)| i)
                .collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(
            choices(&accounts, StarRail)
                .map(|(i, _)| i)
                .collect::<Vec<_>>(),
            [2, 3]
        );
        assert_eq!(selection.account(StarRail, &accounts), Some(2));
        assert_eq!(selection.account(Zenless, &accounts), None);
        assert_eq!(selection.account(Genshin, &accounts), Some(1));
        uigf::merge_accounts(
            &mut accounts,
            uigf::parse_str(r#"{"hk4e":[{"uid":"001","list":[]}]}"#)?,
        );
        assert_eq!(selection.account(Genshin, &accounts), Some(2));
        assert_eq!(selection.account(StarRail, &accounts), Some(3));
        Ok(())
    }

    #[test]
    fn local_accounts_and_missing_executables_do_not_create_installations() -> Result<()> {
        let scratch = tempfile::tempdir()?;
        let mut app = Ninix::open_at(scratch.path().join("data"))?;
        app.lib.data.accounts = uigf::parse_str(r#"{"hk4e":[{"uid":"101","list":[]}]}"#)?;
        app.select_home_account();
        assert!(app.gacha_game().is_none());
        app.lib.data.preview = None;
        for path in [
            "YuanShen.exe",
            "other.exe",
            "BH3.exe",
            "StarRail.exe",
            "GenshinImpact.exe",
        ] {
            let path = scratch.path().join(path);
            if !path.ends_with("YuanShen.exe") {
                std::fs::write(&path, [])?;
            }
            app.lib.data.games.push(Game {
                name: crate::store::game_name(&path),
                path,
                ..Game::default()
            });
        }
        app.gacha_view.installs = installed(candidates(&app.lib.data.games));
        assert_eq!(app.gacha_view.installs, [3, 4]);
        app.select_home_account();
        assert!(app.gacha_account().is_none());
        app.lib.data.selected = 4;
        app.select_home_account();
        assert_eq!(app.gacha_account().unwrap().game, Genshin);
        Ok(())
    }

    #[test]
    fn fallback_uid_is_remembered_across_reordered_imports_and_restart() -> Result<()> {
        let mut accounts = uigf::parse_str(r#"{"hk4e":[{"uid":"202","list":[]}]}"#)?;
        let mut selection = Selection::default();
        selection.uids.insert(Genshin, "removed".into());
        assert_eq!(selection.resolve(Genshin, &accounts), Some(0));
        uigf::merge_accounts(
            &mut accounts,
            uigf::parse_str(r#"{"hk4e":[{"uid":"101","list":[]}]}"#)?,
        );
        let dir = std::env::temp_dir().join(format!(
            "ninix-gacha-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir(&dir)?;
        selection.save(&dir)?;
        let view = GachaView::open(&dir);
        assert_eq!(view.selection.account(Genshin, &accounts), Some(1));
        std::fs::remove_file(dir.join(SELECTION))?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }
}
