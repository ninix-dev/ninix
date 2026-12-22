use super::{AccountAnalysis, Cx, GachaView, GameId, HashMap, Ninix, Page};
use anyhow::{Context as _, Result, ensure};
use gpui::AppContext as _;
#[cfg(test)]
use ninix_core::uigf;
use ninix_core::{GachaAccount, analysis};
use serde::{Deserialize, Serialize};
use std::path::Path;

const SELECTION: &str = "gacha-selection.json";

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Selection {
    manual_game: Option<GameId>,
    uids: HashMap<GameId, String>,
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
    fn game(&self, installed: Option<GameId>, accounts: &[GachaAccount]) -> GameId {
        installed
            .or(self.manual_game)
            .or_else(|| accounts.first().map(|a| a.game))
            .unwrap_or(GameId::Genshin)
    }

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
    pub(super) fn gacha_home_game(&self) -> Option<GameId> {
        // 空游戏库中的默认预览不能遮住用户上次手动选择的游戏。
        if self.lib.data.games.is_empty() {
            None
        } else {
            self.lib.data.selected_game()
        }
    }

    pub(crate) fn gacha_preview(&mut self) {
        if self.lib.data.games.is_empty()
            && let Some(game) = self.lib.data.selected_game()
        {
            self.gacha_view.selection.manual_game = Some(game);
        }
    }

    pub(crate) fn gacha_game(&self) -> GameId {
        self.gacha_view
            .selection
            .game(self.gacha_home_game(), &self.lib.data.accounts)
    }

    pub(crate) fn gacha_account(&self) -> Option<&GachaAccount> {
        self.lib
            .data
            .accounts
            .get(self.account)
            .filter(|a| a.game == self.gacha_game())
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
        let game = self.gacha_game();
        let index = self
            .gacha_view
            .selection
            .resolve(game, &self.lib.data.accounts)
            .unwrap_or(usize::MAX);
        if self.account != index || self.gacha_view.game != Some(game) {
            self.wish.cancel_regular();
            if self.page == Page::Gacha {
                self.notice = None;
            }
            self.gacha_view.loading = None;
            self.gacha_view.game = Some(game);
            self.gacha_view.comparing = false;
            self.gacha_view.accounts_open = false;
            self.gacha_view.columns.set_offset(Default::default());
            self.gacha_view.pools.set_offset(Default::default());
            self.account = index;
            self.pool = 0;
        }
    }

    fn load_selected_pulls(&mut self, refresh: bool, cx: &mut Cx) {
        self.gacha_view.loading = None;
        if let Some(a) = self.lib.data.accounts.get(self.account)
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
        self.select_home_account();
        self.load_selected_pulls(true, cx);
    }

    pub(crate) fn gacha_leave(&mut self, cx: &mut Cx) {
        self.gacha_view.loading = None;
        self.wish.cancel_regular();
        self.gacha_view.accounts_open = false;
        self.clear_gacha_art(cx);
    }

    pub(crate) fn gacha_select(&mut self, index: usize, cx: &mut Cx) -> Result<()> {
        let game = self.gacha_game();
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
        self.gacha_enter(cx);
        self.gacha_view.selection.save(&self.lib.dir)
    }

    pub(super) fn gacha_switch_game(&mut self, game: GameId, cx: &mut Cx) -> Result<()> {
        ensure!(self.gacha_home_game().is_none(), "请从右下角切换游戏");
        self.gacha_view.selection.manual_game = Some(game);
        self.notice = None;
        self.gacha_enter(cx);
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
        let game = self.gacha_game();
        let manual = self.gacha_home_game().is_none();
        let includes_game = sources.iter().any(|a| a.0 == game);
        let target_game = if manual && !includes_game {
            first.0
        } else {
            game
        };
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
        if manual {
            self.gacha_view.selection.manual_game = Some(target_game);
        }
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
        if !manual && !includes_game {
            summary.push_str(" · 文件中只有其他游戏的记录，请切换游戏查看");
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
    fn manual_game_is_only_used_without_a_supported_game() -> Result<()> {
        let accounts = uigf::parse_str(r#"{"hkrpg":[{"uid":"101","list":[]}]}"#)?;
        let mut selection = Selection::default();
        assert_eq!(selection.game(None, &accounts), StarRail);
        selection.manual_game = Some(Genshin);
        assert_eq!(selection.game(None, &accounts), Genshin);
        assert_eq!(selection.game(Some(Zenless), &accounts), Zenless);
        assert_eq!(selection.account(Zenless, &accounts), None);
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
