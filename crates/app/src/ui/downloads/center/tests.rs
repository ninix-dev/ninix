use super::*;

fn report(local: &str, latest: &str) -> Report {
    let info = serde_json::from_value(serde_json::json!({
        "local": local, "latest": latest, "pre": "5.0.0", "cached": false, "resume": false,
        "bytes": 1024, "disk": 512, "free": 1_000_000_000, "audio": 1,
        "hot_update": true
    }))
    .unwrap();
    Report {
        job: Job {
            fresh: false,
            path: r"D:\模拟".into(),
            ..Job::default()
        },
        info,
        plugin: None,
        warning: None,
    }
}

#[test]
fn main_release_wins_and_preload_uses_its_own_disk_estimate() -> Result<()> {
    let mut r = report("4.2.0", "4.10.0");
    let main = r.transfer(false)?;
    assert_eq!(main.job.op, Op::Update);
    assert_eq!(main.job.target, "4.10.0");
    assert_eq!(main.disk, None);
    assert!(r.transfer(true).is_err());
    r.info.local.clone_from(&r.info.latest);
    assert_eq!(r.transfer(false)?.job.op, Op::Hot);
    let pre = r.transfer(true)?;
    assert_eq!(pre.job.op, Op::Pre);
    assert_eq!(pre.job.target, "5.0.0");
    assert_eq!(pre.disk, Some(512));
    r.info.cached = true;
    r.info.hot_check_failed = true;
    assert!(r.operation(true).is_none() && r.operation(false).is_none());
    assert!(report("4.11.0", "4.10.0").operation(false).is_none());
    Ok(())
}

#[test]
fn plugins_require_their_own_manifest_and_kuro_has_no_preload() -> Result<()> {
    let mut r = report("4.0.0", "4.0.0");
    r.info.plugin_update = true;
    assert!(r.operation(false).is_none());
    let mut plugin = report("4.0.0", "4.0.0").info;
    plugin.plugin_target = "4.0.0@fixture".into();
    plugin.disk = 1234;
    plugin.plugins.push(crate::download::Plugin {
        id: "test".into(),
        local: "1".into(),
        version: "2".into(),
        bytes: 256,
    });
    r.plugin = Some(plugin);
    let task = r.transfer(false)?;
    assert_eq!(task.job.op, Op::Plugin);
    assert_eq!(task.job.audio, 0);
    assert_eq!(task.job.target, "4.0.0@fixture");
    assert_eq!(task.disk, Some(1234));
    r.job.game = Product::WUWA;
    assert!(r.operation(false).is_none() && r.operation(true).is_none());
    r.info.resume = true;
    assert_eq!(r.operation(false), Some(Op::Update));
    Ok(())
}

#[test]
fn stop_invalidates_probes_and_tabs_keep_independent_selections() {
    let active = Arc::new(Control::default());
    let row = |status| Entry {
        name: "星铁".into(),
        exe: "StarRail.exe".into(),
        status,
        selected: [true; 2],
    };
    let mut c = Center {
        preload: false,
        rows: vec![
            row(Status::Checking(active.clone())),
            row(Status::Waiting),
            row(Status::Checked(Box::new(report("4.0.0", "4.0.0")))),
            row(Status::Failed("模拟错误".into())),
        ],
    };
    assert_eq!(c.pending(), 2);
    assert!(c.current(0, &active));
    assert!(!c.current(0, &Arc::new(Control::default())));
    c.stop();
    assert!(!c.current(0, &active));
    assert_eq!(c.pending(), 0);
    assert_eq!(c.selected(), 1);
    c.toggle_all();
    assert_eq!(c.selected(), 0);
    c.preload = true;
    assert_eq!(c.selected(), 1);
}

#[test]
fn batch_keeps_existing_tasks_and_rejects_nested_installations() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = ninix_storage::Database::open(dir.path())?;
    let mut d = Downloads::open(&db)?;
    let mut r = report("4.0.0", "4.1.0");
    r.job.path = dir.path().join("国服");
    d.enqueue(&db, r.transfer(false)?)?;
    assert!(d.enqueue(&db, r.transfer(false)?).is_err());
    r.job.path.push("子目录");
    assert!(d.enqueue(&db, r.transfer(false)?).is_err());
    r.job.path = dir.path().join("国际服");
    r.job.global = true;
    d.enqueue(&db, r.transfer(false)?)?;
    let saved = db.downloads()?;
    assert_eq!(saved.len(), 2);
    assert!(!saved[0].0.global && saved[1].0.global);
    assert!(
        saved
            .iter()
            .all(|(row, _)| row.queued && row.target == "4.1.0")
    );
    Ok(())
}
