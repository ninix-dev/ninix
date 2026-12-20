use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use std::path::PathBuf;

use crate::{Database, text};

#[derive(Debug, PartialEq, Eq)]
pub struct Download {
    pub game: String,
    pub global: bool,
    pub audio: u8,
    pub path: PathBuf,
    pub fresh: bool,
    pub op: String,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct Progress {
    pub step: String,
    pub percent: f64,
    pub speed: i64,
    pub finished: i64,
    pub total: i64,
}

impl Database {
    pub fn progress(&self) -> Result<Option<Progress>> {
        Ok(self.lock()?.query_row("SELECT step,percent,finished,total FROM download_tasks WHERE id=1 AND step IS NOT NULL", [], |r| Ok(Progress {
            step:r.get(0)?, percent:r.get(1)?, finished:r.get(2)?, total:r.get(3)?, speed:0,
        })).optional()?)
    }

    pub fn save_progress(&self, progress: &Progress) -> Result<()> {
        self.lock()?.execute(
            "UPDATE download_tasks SET step=?1,percent=?2,finished=?3,total=?4 WHERE id=1",
            params![
                progress.step,
                progress.percent,
                progress.finished,
                progress.total
            ],
        )?;
        Ok(())
    }

    pub fn download(&self) -> Result<Option<Download>> {
        Ok(self
            .lock()?
            .query_row(
                "SELECT game,global,audio,path,fresh,op,target FROM download_tasks WHERE id=1",
                [],
                |r| {
                    Ok(Download {
                        game: r.get(0)?,
                        global: r.get(1)?,
                        audio: r.get(2)?,
                        path: PathBuf::from(r.get::<_, String>(3)?),
                        fresh: r.get(4)?,
                        op: r.get(5)?,
                        target: r.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn save_download(&self, task: &Download) -> Result<()> {
        self.lock()?.execute("INSERT INTO download_tasks(id,game,global,audio,path,fresh,op,target)
            VALUES(1,?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET
            game=excluded.game,global=excluded.global,audio=excluded.audio,path=excluded.path,
            fresh=excluded.fresh,op=excluded.op,target=excluded.target,step=NULL,percent=NULL,finished=NULL,total=NULL
            WHERE (game,global,audio,path,fresh,op,target) != (?1,?2,?3,?4,?5,?6,?7)",
            params![task.game, task.global, task.audio, text(&task.path)?, task.fresh, task.op, task.target])?;
        Ok(())
    }

    pub fn clear_download(&self) -> Result<()> {
        self.lock()?
            .execute("DELETE FROM download_tasks WHERE id=1", [])?;
        Ok(())
    }
}
