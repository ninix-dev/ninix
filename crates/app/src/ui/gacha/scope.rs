use super::{AccountAnalysis, Cx, GachaView, GameId, HashMap, Ninix, Page};
use anyhow::{Context as _, Result, ensure};
use ninix_core::{GachaAccount, analysis, uigf};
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
    pub(crate) fn gacha_game(&self) -> GameId {
        self.gacha_view
            .selection
            .game(self.lib.data.selected_game(), &self.lib.data.accounts)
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
            self.gacha_view.game = Some(game);
            self.gacha_view.details = false;
            self.gacha_view.accounts_open = false;
            self.gacha_view.columns.set_offset(Default::default());
            self.account = index;
            self.pool = 0;
            self.history = 0;
        }
    }

    pub(crate) fn gacha_enter(&mut self, cx: &mut Cx) {
        self.select_home_account();
        self.gacha_art(cx);
        self.gacha_auto_refresh(cx);
    }

    pub(crate) fn gacha_leave(&mut self, cx: &mut Cx) {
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
        ensure!(
            self.lib.data.selected_game().is_none(),
            "请从右下角切换游戏"
        );
        self.gacha_view.selection.manual_game = Some(game);
        self.notice = None;
        self.gacha_enter(cx);
        self.gacha_view.selection.save(&self.lib.dir)
    }

    pub(crate) fn merge(&mut self, accounts: Vec<GachaAccount>, cx: &mut Cx) -> Result<String> {
        self.merge_gacha(accounts, false, cx)
    }

    pub(in crate::ui) fn merge_gacha(
        &mut self,
        accounts: Vec<GachaAccount>,
        synced: bool,
        cx: &mut Cx,
    ) -> Result<String> {
        let first = accounts.first().context("文件中没有账号")?;
        let game = self.gacha_game();
        let manual = self.lib.data.selected_game().is_none();
        let includes_game = accounts.iter().any(|a| a.game == game);
        let target_game = if manual && !includes_game {
            first.game
        } else {
            game
        };
        let selected = if synced {
            ensure!(
                accounts.len() == 1 && first.game == game,
                "更新的游戏与当前游戏不符"
            );
            Some(first.uid.clone())
        } else {
            self.gacha_view
                .selection
                .account(target_game, &self.lib.data.accounts)
                .and_then(|index| self.lib.data.accounts.get(index))
                .or_else(|| accounts.iter().find(|a| a.game == target_game))
                .map(|a| a.uid.clone())
        };
        let original = self.lib.data.accounts.clone();
        // 合并前记下各游戏原有的默认账号，以免新导入的 UID 排到首位后取而代之。
        for game in GameId::ALL {
            self.gacha_view.selection.resolve(game, &original);
        }
        let stats = uigf::merge_accounts(
            std::sync::Arc::make_mut(&mut self.lib.data.accounts),
            accounts,
        );
        if let Err(e) = self.lib.save() {
            self.lib.data.accounts = original;
            return Err(e);
        }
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
        if self.page == Page::Gacha {
            self.gacha_art(cx);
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
