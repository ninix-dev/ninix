//! 本地业务数据。调用者为每个数据目录持有独占的会话锁。
mod library;
mod records;
mod tasks;
#[cfg(test)]
mod tests;

use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, backup::Backup};

pub use library::{Game, LibraryState, PlaySession, path_key};
pub use records::{BeyondUpdate, GachaUpdate, Updates};
pub use tasks::{Download, Progress};

pub const FILE_NAME: &str = "ninix.db";
const SCHEMA: &str = include_str!("schema.sql");
const VERSION: i32 = 6;
const APP_ID: i32 = 0x4e494e58;

#[derive(Clone)]
pub struct Database(Arc<Mutex<Connection>>);

impl Database {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join(FILE_NAME);
        let mut conn =
            Connection::open(&path).with_context(|| format!("无法打开 {}", path.display()))?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF;")?;
        let (id, version) = identity(&conn)?;
        if (id, version) == (0, 0) {
            let tx = conn.transaction()?;
            ensure!(
                !tx.prepare("SELECT 1 FROM sqlite_schema")?.exists([])?,
                "无法识别数据库，已保留原文件"
            );
            tx.execute_batch(SCHEMA)?;
            tx.commit()?;
        } else {
            check_version(id, version)?;
            if version < VERSION {
                validate_backup(&conn)?;
                // 先独立保存包含 WAL 提交的旧库，备份成功后才开始结构迁移。
                let backups = dir.join("backups");
                fs::create_dir_all(&backups)?;
                let copy = tempfile::Builder::new()
                    .prefix(&format!("before-v{VERSION}-"))
                    .suffix(".db")
                    .tempfile_in(backups)?;
                {
                    let mut dest = Connection::open(copy.path())?;
                    copy_database(&conn, &mut dest)?;
                    dest.execute_batch("PRAGMA journal_mode=DELETE;")?;
                    validate_backup(&dest)?;
                }
                copy.keep()?;
                tasks::migrate_downloads(&mut conn)?;
            }
        }
        check(&conn, "quick_check")
            .with_context(|| format!("数据库检查失败 {}", path.display()))?;
        let mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        ensure!(mode == "wal", "当前目录不支持 SQLite WAL 模式");
        conn.execute_batch("PRAGMA synchronous=FULL;")?;
        Ok(Self(Arc::new(Mutex::new(conn))))
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>> {
        self.0
            .lock()
            .map_err(|_| anyhow::anyhow!("数据库连接已中断"))
    }

    /// 由 SQLite 复制包含 WAL 中已提交数据的一致快照。已有的备份永不覆盖。
    pub fn backup(&self, path: &Path) -> Result<()> {
        let dir = path.parent().context("无效的备份路径")?;
        fs::create_dir_all(dir)?;
        let temp = tempfile::NamedTempFile::new_in(dir)?;
        {
            let mut dest = Connection::open(temp.path())?;
            let source = self.lock()?;
            copy_database(&source, &mut dest)?;
            drop(source);
            dest.execute_batch("PRAGMA journal_mode=DELETE;")?;
            validate_backup(&dest)?;
        }
        temp.persist_noclobber(path)?;
        Ok(())
    }

    /// 恢复前校验源库，并保存当前数据库。调用者须在恢复后重新加载界面状态。
    pub fn restore(&self, path: &Path, safety_copy: &Path) -> Result<()> {
        let source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        source.execute_batch("PRAGMA trusted_schema=OFF; BEGIN;")?;
        validate_backup(&source)?;
        // 旧备份先在临时库升级，既不修改源文件，也不拿未升级的数据覆盖当前库。
        let upgraded = if identity(&source)?.1 < VERSION {
            let mut temp = Connection::open("")?;
            copy_database(&source, &mut temp)?;
            tasks::migrate_downloads(&mut temp)?;
            validate_backup(&temp)?;
            Some(temp)
        } else {
            None
        };
        self.backup(safety_copy)?;
        let mut dest = self.lock()?;
        copy_database(upgraded.as_ref().unwrap_or(&source), &mut dest)
    }
}

fn identity(conn: &Connection) -> Result<(i32, i32)> {
    Ok((
        conn.query_row("PRAGMA application_id", [], |r| r.get(0))?,
        conn.query_row("PRAGMA user_version", [], |r| r.get(0))?,
    ))
}

fn check_version(id: i32, version: i32) -> Result<()> {
    ensure!(id == APP_ID, "不是 Ninix 数据库，已保留原文件");
    ensure!(
        (1..=VERSION).contains(&version),
        "不支持数据库版本 {version}，当前支持版本 1 至 {VERSION}。已保留原文件"
    );
    Ok(())
}

fn check(conn: &Connection, pragma: &str) -> Result<()> {
    let result: String = conn.query_row(&format!("PRAGMA {pragma}"), [], |r| r.get(0))?;
    ensure!(result == "ok", "数据库完整性检查失败 · {result}");
    Ok(())
}

fn validate_backup(conn: &Connection) -> Result<()> {
    let (id, version) = identity(conn)?;
    check_version(id, version)?;
    let reference = Connection::open_in_memory()?;
    reference.execute_batch(SCHEMA)?;
    if version < VERSION {
        reference.execute_batch("DROP TABLE download_tasks;")?;
        reference.execute_batch(match version {
            1 => include_str!("v1_downloads.sql"),
            2 => include_str!("v2_downloads.sql"),
            3 => include_str!("v3_downloads.sql"),
            4 => include_str!("v4_downloads.sql"),
            5 => include_str!("v5_downloads.sql"),
            _ => anyhow::bail!("无法识别下载任务表"),
        })?;
    }
    let schema = |db: &Connection| -> rusqlite::Result<Vec<String>> {
        db.prepare("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY name")?
            .query_map([], |row| row.get(0))?
            .collect()
    };
    ensure!(
        schema(conn)? == schema(&reference)?,
        "备份结构与当前数据库不匹配"
    );
    check(conn, "integrity_check")?;
    ensure!(
        !conn.prepare("PRAGMA foreign_key_check")?.exists([])?,
        "备份中存在无效的关联记录"
    );
    ensure!(
        conn.prepare(
            "SELECT 1 FROM library_state WHERE selected < max(1,(SELECT count(*) FROM games))"
        )?
        .exists([])?,
        "备份中的游戏索引无效"
    );
    Ok(())
}

fn copy_database(source: &Connection, dest: &mut Connection) -> Result<()> {
    let backup = Backup::new(source, dest)?;
    ensure!(
        matches!(backup.step(-1)?, rusqlite::backup::StepResult::Done),
        "数据库正忙，无法完成复制"
    );
    Ok(())
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().context("文件路径包含无效字符")
}
