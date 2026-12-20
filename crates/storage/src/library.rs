use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use rusqlite::params;

use crate::{Database, text};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Game {
    pub name: String,
    pub path: PathBuf,
    pub cover: Option<PathBuf>,
    pub seconds: u64,
    pub last_played: Option<String>,
}

#[derive(Clone, Default)]
pub struct LibraryState {
    pub games: Vec<Game>,
    pub selected: usize,
    pub wallpaper: Option<PathBuf>,
}

pub struct PlaySession {
    pub id: String,
    pub path: PathBuf,
    pub started_at: String,
    pub seconds: u64,
    pub finished: bool,
}

pub fn path_key(path: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path.to_owned()
    }
}

impl Database {
    pub fn library(&self) -> Result<LibraryState> {
        let db = self.lock()?;
        let (selected, wallpaper) = db.query_row(
            "SELECT selected, wallpaper FROM library_state WHERE id=1",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?.map(PathBuf::from),
                ))
            },
        )?;
        let games = db
            .prepare("SELECT name,path,cover,seconds,last_played FROM games ORDER BY position")?
            .query_map([], |row| {
                Ok(Game {
                    name: row.get(0)?,
                    path: PathBuf::from(row.get::<_, String>(1)?),
                    cover: row.get::<_, Option<String>>(2)?.map(PathBuf::from),
                    seconds: row.get::<_, i64>(3)? as u64,
                    last_played: row.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(LibraryState {
            games,
            selected: selected.try_into()?,
            wallpaper,
        })
    }

    pub fn save_library(
        &self,
        previous: &LibraryState,
        state: &LibraryState,
        sessions: &[PlaySession],
    ) -> Result<()> {
        ensure!(state.selected < state.games.len().max(1), "无效的游戏索引");
        let mut db = self.lock()?;
        let tx = db.transaction()?;
        for old in &previous.games {
            if !state.games.iter().any(|game| game.path == old.path) {
                tx.execute(
                    "DELETE FROM games WHERE path_key=?1",
                    [text(&path_key(&old.path))?],
                )?;
            }
        }
        for (index, game) in state.games.iter().enumerate() {
            if previous.games.get(index) == Some(game) {
                continue;
            }
            tx.execute(
                "INSERT INTO games(path_key,path,name,position,cover,seconds,last_played)
                VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(path_key) DO UPDATE SET
                path=excluded.path,name=excluded.name,position=excluded.position,
                cover=excluded.cover,seconds=excluded.seconds,last_played=excluded.last_played",
                params![
                    text(&path_key(&game.path))?,
                    text(&game.path)?,
                    game.name,
                    i64::try_from(index)?,
                    game.cover.as_deref().map(text).transpose()?,
                    i64::try_from(game.seconds)?,
                    game.last_played
                ],
            )?;
        }
        if state.selected != previous.selected || state.wallpaper != previous.wallpaper {
            tx.execute(
                "UPDATE library_state SET selected=?1,wallpaper=?2 WHERE id=1",
                params![
                    i64::try_from(state.selected)?,
                    state.wallpaper.as_deref().map(text).transpose()?
                ],
            )?;
        }
        for s in sessions {
            tx.execute(
                "INSERT INTO play_sessions(id,path_key,started_at,seconds,finished)
                VALUES (?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET
                seconds=excluded.seconds,finished=excluded.finished",
                params![
                    s.id,
                    text(&path_key(&s.path))?,
                    s.started_at,
                    i64::try_from(s.seconds)?,
                    s.finished
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}
