//! 调用 SDK 时转换游戏标识，保持游戏库中 `GameId` 的存储格式不变。
use anyhow::{Context as _, Result, ensure};
use ninix_core::GameId;
use ninix_hoyo_sdk::{
    Game,
    gacha::{History, cache},
};
use std::path::Path;

pub(crate) const fn game(id: GameId) -> Game {
    match id {
        GameId::Genshin => Game::Genshin,
        GameId::StarRail => Game::StarRail,
        GameId::Zenless => Game::Zenless,
    }
}

pub(crate) const fn game_id(game: Game) -> GameId {
    match game {
        Game::Genshin => GameId::Genshin,
        Game::StarRail => GameId::StarRail,
        Game::Zenless => GameId::Zenless,
    }
}

pub(crate) const fn draws(id: GameId) -> History {
    History::regular(game(id))
}

/// 由应用层根据当前选择和游戏库里的安装记录确定要查询的游戏。
pub(crate) trait HistoryView {
    fn label(self) -> &'static str;
    fn install(self, data: &crate::store::Data) -> Result<&Path>;
}

impl HistoryView for History {
    fn label(self) -> &'static str {
        match self {
            Self::Genshin => "祈愿历史",
            Self::StarRail => "跃迁历史",
            Self::Zenless => "调频历史",
            Self::Beyond => "颂愿历史",
        }
    }

    fn install(self, data: &crate::store::Data) -> Result<&Path> {
        if let Some(game) = data
            .games
            .get(data.selected)
            .filter(|g| cache::matches_install(&g.path, self))
        {
            return Ok(&game.path);
        }
        let title = game_id(self.game()).title();
        let mut installs = data
            .games
            .iter()
            .filter(|g| cache::matches_install(&g.path, self));
        let first = installs
            .next()
            .with_context(|| format!("请先添加{title}的游戏主程序"))?;
        ensure!(
            installs.next().is_none(),
            "有多个{title}安装，请在顶部选中要更新的游戏"
        );
        Ok(&first.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn use_selected_client_or_the_only_matching_game() -> Result<()> {
        use crate::store::{Data, Game};
        let mut library = Data::default();
        for name in ["other.exe", "StarRail.exe", "YuanShen.exe"] {
            library.games.push(Game {
                path: name.into(),
                ..Game::default()
            });
        }
        assert_eq!(
            History::Genshin.install(&library)?,
            Path::new("YuanShen.exe")
        );
        assert!(History::Zenless.install(&library).is_err());
        library.games.push(Game {
            path: "GenshinImpact.exe".into(),
            ..Game::default()
        });
        assert!(History::Genshin.install(&library).is_err());
        library.selected = 3;
        assert_eq!(
            History::Genshin.install(&library)?,
            Path::new("GenshinImpact.exe")
        );
        Ok(())
    }
}
