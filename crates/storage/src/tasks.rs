use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};

use crate::{Database, path_key, text};

#[derive(Debug, PartialEq, Eq)]
pub struct Download {
    pub game: String,
    pub global: bool,
    pub audio: u8,
    pub path: PathBuf,
    pub fresh: bool,
    pub op: String,
    pub target: String,
    pub queued: bool,
    pub disk_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct Progress {
    pub step: String,
    pub percent: f64,
    pub speed: i64,
    pub finished: i64,
    // 仅本次安装进程有效。恢复任务时由安装器重新核对已有文件。
    #[serde(default)]
    pub written: u64,
    pub total: i64,
}

// 从新库的建表语句创建任务表，避免迁移后的结构与备份校验的参考结构不一致。
pub(super) fn migrate_downloads(conn: &mut Connection) -> Result<()> {
    let reference = Connection::open_in_memory()?;
    reference.execute_batch(super::SCHEMA)?;
    let ddl: String = reference.query_row(
        "SELECT sql FROM sqlite_schema WHERE type='table' AND name='download_tasks'",
        [],
        |r| r.get(0),
    )?;
    let tx = conn.transaction()?;
    tx.execute_batch("ALTER TABLE download_tasks RENAME TO legacy_download;")?;
    tx.execute_batch(&ddl)?;
    if super::identity(&tx)?.1 >= 2 {
        tx.execute_batch(
            "INSERT INTO download_tasks SELECT *,rowid,0,NULL FROM legacy_download ORDER BY rowid;",
        )?;
    } else {
        let path: Option<String> = tx
            .query_row("SELECT path FROM legacy_download", [], |r| r.get(0))
            .optional()?;
        if let Some(path) = path {
            tx.execute(
            "INSERT INTO download_tasks
             SELECT ?1,game,global,audio,path,fresh,op,target,step,percent,finished,total,0,0,NULL FROM legacy_download",
            [key(Path::new(&path))?],
        )?;
        }
    }
    tx.execute_batch("DROP TABLE legacy_download;")?;
    tx.pragma_update(None, "user_version", super::VERSION)?;

    tx.commit()?;
    Ok(())
}

fn key(path: &Path) -> Result<String> {
    Ok(text(&path_key(&path.components().collect::<PathBuf>()))?.to_owned())
}

impl Database {
    pub fn save_progress(&self, path: &Path, progress: &Progress) -> Result<()> {
        self.lock()?.execute(
            "UPDATE download_tasks SET step=?1,percent=?2,finished=?3,total=?4 WHERE path_key=?5",
            params![
                progress.step,
                progress.percent,
                progress.finished,
                progress.total,
                key(path)?
            ],
        )?;
        Ok(())
    }

    /// 任务和进度从同一行读取。重启后保留进度，实时速度重新计算。
    pub fn downloads(&self) -> Result<Vec<(Download, Option<Progress>)>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT game,global,audio,path,fresh,op,target,step,percent,finished,total,queued,disk_bytes
             FROM download_tasks ORDER BY position,rowid",
        )?;
        let rows = stmt.query_map([], |r| {
            let task = Download {
                game: r.get(0)?,
                global: r.get(1)?,
                audio: r.get(2)?,
                path: PathBuf::from(r.get::<_, String>(3)?),
                fresh: r.get(4)?,
                op: r.get(5)?,
                target: r.get(6)?,
                queued: r.get(11)?,
                disk_bytes: r.get::<_, Option<i64>>(12)?.map(|n| n as u64),
            };
            let progress = if let Some(step) = r.get::<_, Option<String>>(7)? {
                Some(Progress {
                    step,
                    percent: r.get(8)?,
                    finished: r.get(9)?,
                    written: 0,
                    total: r.get(10)?,
                    speed: 0,
                })
            } else {
                None
            };
            Ok((task, progress))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save_download(&self, task: &Download) -> Result<()> {
        self.lock()?.execute("INSERT INTO download_tasks(path_key,game,global,audio,path,fresh,op,target,position,queued,disk_bytes)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,(SELECT COALESCE(MAX(position),-1)+1 FROM download_tasks),?9,?10) ON CONFLICT(path_key) DO UPDATE SET
            game=excluded.game,global=excluded.global,audio=excluded.audio,path=excluded.path,
            fresh=excluded.fresh,op=excluded.op,target=excluded.target,queued=excluded.queued,disk_bytes=excluded.disk_bytes,
            step=NULL,percent=NULL,finished=NULL,total=NULL
            WHERE (game,global,audio,fresh,op,target) != (?2,?3,?4,?6,?7,?8)",
            params![key(&task.path)?, task.game, task.global, task.audio, text(&task.path)?, task.fresh, task.op, task.target, task.queued, task.disk_bytes.map(i64::try_from).transpose()?])?;
        Ok(())
    }

    /// 调整顺序和暂停状态时只更新调度字段，保留安装线程最近写入的进度。
    pub fn save_queue(&self, tasks: &[(&Path, bool)]) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        {
            let mut update =
                tx.prepare("UPDATE download_tasks SET position=?1,queued=?2 WHERE path_key=?3")?;
            for (index, (path, queued)) in tasks.iter().enumerate() {
                anyhow::ensure!(
                    update.execute(params![i64::try_from(index)?, queued, key(path)?])? == 1,
                    "下载任务已变化，请重新打开启动器"
                );
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn clear_download(&self, path: &Path) -> Result<()> {
        self.lock()?
            .execute("DELETE FROM download_tasks WHERE path_key=?1", [key(path)?])?;
        Ok(())
    }
}
