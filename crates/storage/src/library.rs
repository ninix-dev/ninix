use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};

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
    /// 接管仍在运行的游戏时，只读取这份安装最近一次游玩的快照。
    pub fn last_play_session(&self, path: &Path) -> Result<Option<PlaySession>> {
        let db = self.lock()?;
        Ok(db
            .query_row(
                "SELECT id,started_at,seconds,finished FROM play_sessions WHERE path_key=?1
             ORDER BY started_at DESC, rowid DESC LIMIT 1",
                [text(&path_key(path))?],
                |r| play_session(path, r),
            )
            .optional()?)
    }

    /// 返回这份安装的游玩明细。未正常结束的会话只使用最后保存的秒数。
    pub fn play_sessions(&self, path: &Path) -> Result<Vec<PlaySession>> {
        let db = self.lock()?;
        let mut query = db.prepare(
            "SELECT id,started_at,seconds,finished FROM play_sessions WHERE path_key=?1 ORDER BY started_at",
        )?;
        let rows = query.query_map([text(&path_key(path))?], |r| play_session(path, r))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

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

    /// 只更换一份安装的路径，在同一事务内保留排序、时长和每次游玩明细。
    pub fn relocate_game(&self, old: &Path, new: &Path, cover: Option<&Path>) -> Result<()> {
        let from = path_key(old);
        let to = path_key(new);
        ensure!(
            old.is_absolute() && new.is_absolute() && from != to,
            "请选择不同的游戏路径"
        );
        let mut db = self.lock()?;
        let tx = db.transaction()?;
        for row in tx
            .prepare("SELECT path FROM download_tasks")?
            .query_map([], |r| r.get::<_, String>(0))?
        {
            let root = path_key(Path::new(&row?));
            for dir in [from.parent(), to.parent()].into_iter().flatten() {
                ensure!(
                    !dir.starts_with(&root) && !root.starts_with(dir),
                    "安装目录有未完成的下载任务，请先完成或移除任务"
                );
            }
        }
        let (from, to) = (text(&from)?, text(&to)?);
        // 先创建新父行，避免删除旧父行时级联清除会话。
        let inserted = tx.execute(
            "INSERT INTO games(path_key,path,name,position,cover,seconds,last_played)
             SELECT ?1,?2,name,position,?3,seconds,last_played FROM games WHERE path_key=?4 AND path=?5",
            params![to,text(new)?,cover.map(text).transpose()?,from,text(old)?],
        )?;
        ensure!(inserted == 1, "游戏路径已变化，请重新选择");
        tx.execute(
            "UPDATE play_sessions SET path_key=?1 WHERE path_key=?2",
            params![to, from],
        )?;
        tx.execute("DELETE FROM games WHERE path_key=?1", [from])?;
        tx.commit()?;
        Ok(())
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

fn play_session(path: &Path, r: &rusqlite::Row<'_>) -> rusqlite::Result<PlaySession> {
    Ok(PlaySession {
        id: r.get(0)?,
        path: path.to_owned(),
        started_at: r.get(1)?,
        seconds: r.get::<_, i64>(2)?.max(0) as u64,
        finished: r.get(3)?,
    })
}
