use super::*;
use crate::{Download, Progress};
use ninix_core::{beyond, uigf};

#[test]
fn database_contract_and_version_guard() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = Database::open(tmp.path())?;
    {
        let conn = db.lock()?;
        assert_eq!(identity(&conn)?, (APP_ID, VERSION));
        for (key, expected) in [
            ("foreign_keys", 1),
            ("synchronous", 2),
            ("busy_timeout", 5000),
        ] {
            assert_eq!(
                conn.query_row(&format!("PRAGMA {key}"), [], |r| r.get::<_, i32>(0))?,
                expected
            );
        }
        assert_eq!(
            conn.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))?,
            "wal"
        );
        conn.execute_batch("PRAGMA user_version=99")?;
    }
    drop(db);
    assert!(Database::open(tmp.path()).is_err());
    let conn = Connection::open(tmp.path().join(FILE_NAME))?;
    assert_eq!(identity(&conn)?, (APP_ID, 99));
    let foreign = tempfile::tempdir()?;
    let other = Connection::open(foreign.path().join(FILE_NAME))?;
    other.execute_batch("CREATE TABLE unrelated(value TEXT)")?;
    assert!(Database::open(foreign.path()).is_err());
    assert_eq!(identity(&other)?, (0, 0));
    Ok(())
}

#[test]
fn backup_is_consistent_and_bad_restore_is_non_destructive() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = Database::open(tmp.path())?;
    let sample = uigf::parse_str(include_str!("../../../samples/demo.json"))?;
    assert_eq!(db.merge_gacha(sample.clone())?.stats.new_records, 882);
    let before = db.lock()?.total_changes();
    assert_eq!(db.merge_gacha(sample.clone())?.stats.new_records, 0);
    assert_eq!(db.lock()?.total_changes(), before);
    let path = tmp.path().join("backups/test.db");
    db.backup(&path)?;
    assert!(db.backup(&path).is_err());
    let batch = beyond::parse(include_bytes!("../../../samples/beyond.json"))?;
    assert_eq!(db.merge_beyond(batch)?.added, 6);
    let safety = tmp.path().join("before.db");
    let broken = tmp.path().join("broken.db");
    fs::write(&broken, b"broken")?;
    assert!(db.restore(&broken, &safety).is_err());
    assert!(!safety.exists());
    assert_eq!(db.beyond()?[0].list.len(), 6);
    db.restore(&path, &safety)?;
    assert!(db.beyond()?.is_empty());
    assert_eq!(db.accounts()?.len(), 3);
    for a in sample {
        assert_eq!(db.pulls(&a.id)?, a.records);
    }
    db.restore(&safety, &tmp.path().join("second.db"))?;
    assert_eq!(db.beyond()?[0].list.len(), 6);
    Ok(())
}

#[test]
fn mixed_import_rolls_back_both_histories() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = Database::open(tmp.path())?;
    let sample = uigf::parse_str(include_str!("../../../samples/demo.json"))?;
    let mut odes = beyond::parse(include_bytes!("../../../samples/beyond.json"))?;
    odes[0].list[0].rank_type = "999".into();
    assert!(db.import(sample, odes).is_err());
    assert!(db.accounts()?.is_empty());
    assert!(db.beyond()?.is_empty());
    Ok(())
}

#[test]
fn rollback_and_enrichment_are_atomic() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let db = Database::open(temp.path())?;
    let sample = uigf::parse_str(include_str!("../../../samples/demo.json"))?;
    db.lock()?.execute_batch(
        "CREATE TEMP TRIGGER fail BEFORE INSERT ON gacha_records
        WHEN (SELECT count(*) FROM gacha_records)>10 BEGIN SELECT RAISE(ABORT,'stopped'); END",
    )?;
    assert!(db.merge_gacha(sample.clone()).is_err());
    assert!(db.accounts()?.is_empty());
    db.lock()?.execute_batch("DROP TRIGGER fail")?;
    let mut partial = sample[0].clone();
    partial.records.truncate(1);
    partial.records[0].name_is_fallback = true;
    partial.records[0].name = "unknown".into();
    db.merge_gacha(vec![partial])?;
    let stats = db.merge_gacha(sample.clone())?.stats;
    assert_eq!(stats.duplicate_records, 1);
    assert_eq!(db.pulls(&sample[0].id)?, sample[0].records);
    Ok(())
}

#[test]
fn timing_only_updates_one_game_and_session() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = Database::open(tmp.path())?;
    let state = LibraryState {
        games: ["one.exe", "two.exe"]
            .into_iter()
            .map(|p| Game {
                path: tmp.path().join(p),
                ..Game::default()
            })
            .collect(),
        ..LibraryState::default()
    };
    db.save_library(&LibraryState::default(), &state, &[])?;
    let mut row = PlaySession {
        id: "one".into(),
        path: state.games[1].path.clone(),
        started_at: "2026-12-10 12:00:00".into(),
        seconds: 10,
        finished: false,
    };
    for seconds in [10, 20] {
        let prev = db.library()?;
        let mut next = prev.clone();
        next.games[1].seconds = seconds;
        row.seconds = seconds;
        row.finished = seconds == 20;
        let before = db.lock()?.total_changes();
        db.save_library(&prev, &next, std::slice::from_ref(&row))?;
        assert_eq!(db.lock()?.total_changes() - before, 2);
    }
    let (count, elapsed): (i32, i32) = db.lock()?.query_row(
        "SELECT count(*),sum(seconds) FROM play_sessions WHERE finished=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!((count, elapsed), (1, 20));
    assert!(db.play_sessions(&state.games[0].path)?.is_empty());
    assert!(db.last_play_session(&state.games[0].path)?.is_none());
    let history = db.play_sessions(&row.path)?;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].seconds, 20);
    assert!(history[0].finished);
    row.id = "two".into();
    row.seconds = 0;
    row.finished = false;
    let current = db.library()?;
    db.save_library(&current, &current, &[row])?;
    let last = db.last_play_session(&state.games[1].path)?.unwrap();
    assert_eq!(last.id, "two");
    assert!(!last.finished);
    Ok(())
}

#[test]
fn task_progress_survives_restart_and_resets_on_replacement() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let task = Download {
        game: "genshin".into(),
        global: false,
        audio: 1,
        path: tmp.path().join("game"),
        fresh: true,
        op: "install".into(),
        target: "1.0".into(),
        queued: false,
        disk_bytes: None,
    };
    let db = Database::open(tmp.path())?;
    db.save_download(&task)?;
    db.save_progress(
        &task.path,
        &Progress {
            step: "Downloading".into(),
            percent: 0.2,
            speed: 400,
            finished: 20,
            written: 0,
            total: 100,
        },
    )?;
    drop(db);
    let db = Database::open(tmp.path())?;
    assert_eq!(db.downloads()?[0].0, task);
    db.save_download(&task)?;
    let mut second = Download {
        path: tmp.path().join("another"),
        ..task
    };
    db.save_download(&second)?;
    let mut rows = db.downloads()?;
    assert_eq!(rows.len(), 2);
    assert!(rows[1].1.is_none());
    let progress = rows.remove(0).1.unwrap();
    assert_eq!(
        (progress.finished, progress.total, progress.speed),
        (20, 100, 0)
    );
    db.save_progress(&second.path, &progress)?;
    db.clear_download(&task.path)?;
    assert_eq!(db.downloads()?[0].1, Some(progress));
    second.target = "2.0".into();
    db.save_download(&second)?;
    assert!(db.downloads()?[0].1.is_none());
    db.clear_download(&second.path)?;
    assert!(db.downloads()?.is_empty());
    Ok(())
}

#[test]
fn upgrade_and_restore_v1_preserve_the_paused_task() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let old = Connection::open(root.join(FILE_NAME))?;
    old.execute_batch(SCHEMA)?;
    old.execute_batch("DROP TABLE download_tasks; PRAGMA user_version=1;")?;
    old.execute_batch(include_str!("v1_downloads.sql"))?;
    old.execute("INSERT INTO download_tasks VALUES(1,'star_rail',0,1,?1,0,'pre','4.8.0','Downloading',0.5,12,24)",[text(root)?])?;
    drop(old);
    let db = Database::open(root)?;
    let copy = root.join("backups").read_dir()?.next().unwrap()?.path();
    assert_eq!(identity(&Connection::open(&copy)?)?.1, 1);
    let before = db.downloads()?;
    assert_eq!(before[0].1.as_ref().unwrap().finished, 12);
    db.clear_download(root)?;
    db.restore(&copy, &root.join("safe.db"))?;
    assert_eq!(db.downloads()?, before);
    db.backup(&root.join("v2.db"))?;
    Ok(())
}

#[test]
fn v2_restore_keeps_multiple_tasks_and_adds_repair() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let old = Connection::open(root.join(FILE_NAME))?;
    old.execute_batch(SCHEMA)?;
    old.execute_batch("DROP TABLE download_tasks; PRAGMA user_version=2;")?;
    old.execute_batch(include_str!("v2_downloads.sql"))?;
    for name in ["cn", "global"] {
        let path = root.join(name);
        old.execute("INSERT INTO download_tasks VALUES(?1,'star_rail',?2,1,?3,0,'pre','4.8.0','Downloading',0.5,12,24)", rusqlite::params![text(&path_key(&path))?, name=="global",text(&path)?])?;
    }
    drop(old);
    let db = Database::open(root)?;
    let copy = root.join("backups").read_dir()?.next().unwrap()?.path();
    let before = db.downloads()?;
    assert_eq!(before.len(), 2);
    let mut repair = db.downloads()?.remove(0).0;
    repair.op = "repair".into();
    db.save_download(&repair)?;
    assert_eq!(db.downloads()?[0], (repair, None));
    let backup = root.join("with-repair.db");
    db.restore(&copy, &backup)?;
    assert_eq!(db.downloads()?, before);
    db.restore(&backup, &root.join("safe.db"))?;
    assert_eq!(db.downloads()?[0].0.op, "repair");
    Ok(())
}

#[test]
fn relocate_is_atomic_and_preserves_sessions_and_selection() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let db = Database::open(root)?;
    let state = LibraryState {
        games: ["A", "B"]
            .into_iter()
            .map(|name| Game {
                name: "原神".into(),
                path: root.join(name).join("YuanShen.exe"),
                seconds: 32,
                last_played: Some("2026-11-01 12:10".into()),
                ..Default::default()
            })
            .collect(),
        selected: 1,
        wallpaper: None,
    };
    let old = &state.games[1].path;
    let new = root.join("C").join("YuanShen.exe");
    let sessions = [("a", 0), ("b", 1), ("c", 1)].map(|(id, index)| PlaySession {
        id: id.into(),
        path: state.games[index].path.clone(),
        started_at: "2026-11-01 12:10".into(),
        seconds: 16,
        finished: true,
    });
    db.save_library(&LibraryState::default(), &state, &sessions)?;
    assert!(db.relocate_game(old, &state.games[0].path, None).is_err());
    db.lock()?.execute_batch(
        "CREATE TRIGGER reject_change BEFORE DELETE ON games BEGIN SELECT RAISE(ABORT,'test'); END",
    )?;
    assert!(db.relocate_game(old, &new, None).is_err());
    assert_eq!(db.library()?.games, state.games);
    let times = |p: &Path| -> Result<i64> {
        Ok(db.lock()?.query_row(
            "SELECT coalesce(sum(seconds),0) FROM play_sessions WHERE path_key=?1",
            [text(&path_key(p))?],
            |r| r.get(0),
        )?)
    };
    assert_eq!(times(old)?, 32);
    db.lock()?.execute_batch("DROP TRIGGER reject_change")?;
    let cover = root.join("art.png");
    db.relocate_game(old, &new, Some(&cover))?;
    let now = db.library()?;
    assert_eq!(now.selected, 1);
    assert_eq!(now.games[1].path, new);
    assert_eq!(now.games[1].seconds, 32);
    assert_eq!(now.games[1].last_played, state.games[1].last_played);
    assert_eq!(now.games[1].cover.as_ref(), Some(&cover));
    assert_eq!(times(old)?, 0);
    assert_eq!(times(&new)?, 32);
    assert_eq!(times(&state.games[0].path)?, 16);
    Ok(())
}

#[test]
fn v4_plugin_and_voice_tasks_survive_upgrade_and_restore() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let old = Connection::open(root.join(FILE_NAME))?;
    old.execute_batch(SCHEMA)?;
    old.execute_batch("DROP TABLE download_tasks; PRAGMA user_version=4;")?;
    old.execute_batch(include_str!("v4_downloads.sql"))?;
    let path = root.join("模拟游戏");
    old.execute("INSERT INTO download_tasks VALUES(?1,'star_rail',0,0,?2,0,'plugin','1@fixture','Downloading',0.5,12,24)",
        rusqlite::params![text(&path_key(&path))?,text(&path)?])?;
    drop(old);
    let db = Database::open(root)?;
    let backup = root.join("backups").read_dir()?.next().unwrap()?.path();
    let before = db.downloads()?;
    assert_eq!(before[0].0.op, "plugin");
    for op in ["voiceadd", "voiceremove"] {
        let mut task = db.downloads()?.remove(0).0;
        task.op = op.into();
        task.audio = 4;
        task.target = "1.0.0@1@fixture".into();
        db.save_download(&task)?;
        let copy = root.join(format!("{op}.db"));
        db.restore(&backup, &copy)?;
        assert_eq!(db.downloads()?, before);
        db.restore(&copy, &root.join(format!("{op}-safe.db")))?;
        assert_eq!(db.downloads()?[0].0, task);
    }
    Ok(())
}

#[test]
fn v3_repair_and_preload_survive_plugin_upgrade_and_restore() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let old = Connection::open(root.join(FILE_NAME))?;
    old.execute_batch(SCHEMA)?;
    old.execute_batch("DROP TABLE download_tasks; PRAGMA user_version=3;")?;
    old.execute_batch(include_str!("v3_downloads.sql"))?;
    for op in ["pre", "repair"] {
        let path = root.join(op);
        old.execute("INSERT INTO download_tasks VALUES(?1,'star_rail',0,1,?2,0,?3,'4.8.0','Downloading',0.5,12,24)", rusqlite::params![text(&path_key(&path))?,text(&path)?,op])?;
    }
    drop(old);
    let db = Database::open(root)?;
    let copy = root.join("backups").read_dir()?.next().unwrap()?.path();
    let before = db.downloads()?;
    assert_eq!(before.len(), 2);
    assert_eq!(before[1].0.op, "repair");
    assert_eq!(before[1].1.as_ref().unwrap().finished, 12);
    let mut job = db.downloads()?.remove(0).0;
    job.op = "plugin".into();
    job.target = "1.0@fixture".into();
    db.save_download(&job)?;
    db.save_progress(&job.path, before[0].1.as_ref().unwrap())?;
    db.restore(&copy, &root.join("plugins.db"))?;
    assert_eq!(db.downloads()?, before);
    db.restore(&root.join("plugins.db"), &root.join("safe.db"))?;
    assert_eq!(db.downloads()?[0].0, job);
    assert_eq!(db.downloads()?[0].1, before[0].1);
    Ok(())
}

#[test]
fn v5_queue_order_and_manual_pauses_survive_restart_and_restore() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let old = Connection::open(root.join(FILE_NAME))?;
    old.execute_batch(SCHEMA)?;
    old.execute_batch("DROP TABLE download_tasks; PRAGMA user_version=5;")?;
    old.execute_batch(include_str!("v5_downloads.sql"))?;
    let a = root.join("一");
    let b = root.join("二");
    for path in [&a, &b] {
        old.execute("INSERT INTO download_tasks VALUES(?1,'star_rail',0,1,?2,0,'voiceadd','1@fixture','Downloading',0.5,12,24)",
            rusqlite::params![text(&path_key(path))?,text(path)?])?;
    }
    drop(old);
    let db = Database::open(root)?;
    let backup = root.join("backups").read_dir()?.next().unwrap()?.path();
    let before = db.downloads()?;
    assert!(!before[0].0.queued && before[0].0.disk_bytes.is_none());
    assert_eq!(before[0].0.path, a);
    db.save_queue(&[(&b, true), (&a, false)])?;
    assert!(
        db.save_queue(&[(&a, true), (&root.join("不存在"), false)])
            .is_err()
    );
    drop(db);
    let db = Database::open(root)?;
    let after = db.downloads()?;
    assert_eq!(after[0].0.path, b);
    assert!(after[0].0.queued && !after[1].0.queued);
    assert_eq!(after[0].1, before[1].1);
    let copy = root.join("新的队列.db");
    db.restore(&backup, &copy)?;
    assert_eq!(db.downloads()?, before);
    db.restore(&copy, &root.join("恢复前.db"))?;
    assert_eq!(db.downloads()?, after);
    Ok(())
}
