use super::*;
use crate::launch_options::After;
use ninix_storage::Download;
use serde_json::{Value, json};

fn install(root: &Path, folder: &str, biz: &str) -> Result<PathBuf> {
    let dir = root.join(folder);
    fs::create_dir_all(&dir)?;
    let exe = dir.join("StarRail.exe");
    fs::write(&exe, b"fixture")?;
    fs::write(
        dir.join("config.ini"),
        format!("[General]\ngame_biz={biz}\nchannel=1\nsub_channel=1\n"),
    )?;
    executable(&exe)
}

fn prefs(dir: &Path, exe: &Path) -> Result<()> {
    let album = exe.with_file_name("Photos");
    fs::write(
        dir.join("settings.json"),
        serde_json::to_vec(&json!({"modes":{(exe.to_str().unwrap()):"Local"},
                "game_updates":{(exe.to_str().unwrap()):{"disabled":true}},
                "hot_update_checks":{(exe.to_str().unwrap()):true},"offline":true,"other":7}))?,
    )?;
    fs::write(
        dir.join("screenshot-folders.json"),
        serde_json::to_vec(&json!({(exe.to_str().unwrap()):[album,dir.join("external")]}))?,
    )?;
    Options {
        after: After::Tray,
        account: Some("123456789".to_owned()),
        shortcut_id: Some("0123456789abcdef0123456789abcdef".into()),
        ..Default::default()
    }
    .save(dir, exe)
}

fn verify(dir: &Path, keep: &Path, remove: &Path) -> Result<()> {
    let read =
        |name: &str| -> Result<Value> { Ok(serde_json::from_slice(&fs::read(dir.join(name))?)?) };
    let settings = read("settings.json")?;
    assert_eq!(settings["modes"], json!({(keep.to_str().unwrap()):"Local"}));
    assert_eq!(
        settings["hot_update_checks"],
        json!({(keep.to_str().unwrap()):true})
    );
    assert_eq!(
        settings["game_updates"],
        json!({(keep.to_str().unwrap()):{"disabled":true}})
    );
    assert_eq!(settings["other"], 7);
    assert_eq!(
        read("screenshot-folders.json")?,
        json!({(keep.to_str().unwrap()):[keep.with_file_name("Photos"),dir.join("external")]})
    );
    assert_eq!(
        Options::load(dir, keep)?.shortcut_id.as_deref(),
        Some("0123456789abcdef0123456789abcdef")
    );
    assert_eq!(Options::load(dir, keep)?.after, After::Tray);
    assert_eq!(
        Options::load(dir, keep)?.account.as_deref(),
        Some("123456789")
    );
    assert!(!Options::file(dir, remove).exists());
    assert!(!dir.join(PENDING).exists());
    Ok(())
}

#[test]
fn reorder_then_relocate_missing_game_and_reuse_original_slot() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("data");
    let a = install(root.path(), "原来", "hkrpg_cn")?;
    let b = install(root.path(), "副本", "hkrpg_global")?;
    let mut lib = Library::open(dir.clone())?;
    lib.add(b.clone())?;
    lib.add(a.clone())?;
    prefs(&dir, &a)?;
    lib.data.games[1].seconds = 365;
    lib.set_cover(Some(a.with_file_name("poster.jpg")))?;
    lib.reorder(1, true)?;
    assert_eq!(lib.data.current().unwrap().path, a);
    assert_eq!(lib.data.selected, 0);
    assert!(lib.reorder(0, true).is_err());
    assert!(lib.check_location(&a, Some(&b)).is_err());
    let known = channel(&a)?;
    let new = install(root.path(), "新位置", "hkrpg_cn")?;
    fs::remove_file(a.with_file_name("config.ini"))?;
    fs::remove_file(&a)?;
    assert!(Candidate::inspect(a.clone(), &b, known.clone()).is_err());
    let change = Candidate::inspect(a.clone(), &new, known)?;
    assert!(lib.relocate(&change)?.is_none());
    verify(&dir, &new, &a)?;
    assert_eq!(
        lib.data.current().unwrap().cover,
        Some(new.with_file_name("poster.jpg"))
    );
    fs::write(&a, b"other")?;
    lib.add(a.clone())?;
    drop(lib);
    let lib = Library::open(dir.clone())?;
    assert_eq!(lib.data.games[0].path, new);
    assert_eq!(lib.data.games[1].path, b);
    assert_eq!(lib.data.games[0].seconds, 365);
    assert_eq!(lib.data.games[2].seconds, 0);
    assert_eq!(lib.data.current().unwrap().path, a);
    assert_eq!(fs::read(&new)?, b"fixture");
    Ok(())
}

#[test]
fn refuse_config_mismatch_invalid_files_and_existing_settings() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("data");
    let a = install(root.path(), "A", "hkrpg_cn")?;
    let b = install(root.path(), "B", "hkrpg_cn")?;
    let mut lib = Library::open(dir.clone())?;
    lib.add(a.clone())?;
    let other = b.with_file_name("other.exe");
    fs::write(&other, b"other")?;
    for path in [
        &a,
        &other,
        &b.with_file_name("missing.exe"),
        &b.with_file_name("config.ini"),
    ] {
        assert!(Candidate::inspect(a.clone(), path, None).is_err());
    }
    let change = Candidate::inspect(a.clone(), &b, None)?;
    Options {
        after: After::Minimize,
        ..Default::default()
    }
    .save(&dir, &b)?;
    assert!(lib.relocate(&change).is_err());
    assert_eq!(Options::load(&dir, &b)?.after, After::Minimize);
    assert_eq!(lib.data.current().unwrap().path, a);
    assert!(!dir.join(PENDING).exists());
    fs::write(
        b.with_file_name("config.ini"),
        "game_biz=hkrpg_cn\nchannel=14\n",
    )?;
    assert!(Candidate::inspect(a, &b, None).is_err());
    Ok(())
}

#[test]
fn paused_tasks_rollback_all_mappings() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join("data");
    let a = install(root.path(), "A", "hkrpg_cn")?;
    let b = install(root.path(), "B", "hkrpg_cn")?;
    let mut lib = Library::open(dir.clone())?;
    lib.add(a.clone())?;
    prefs(&dir, &a)?;
    let change = Candidate::inspect(a.clone(), &b, None)?;
    for path in [a.parent().unwrap(), b.parent().unwrap()] {
        lib.db.save_download(&Download {
            queued: false,
            disk_bytes: None,
            game: "star_rail".into(),
            global: false,
            audio: 1,
            path: path.into(),
            fresh: false,
            op: "pre".into(),
            target: "9.9.0".into(),
        })?;
        assert!(lib.relocate(&change).is_err());
        assert_eq!(lib.data.current().unwrap().path, a);
        assert_eq!(lib.db.library()?.games[0].path, a);
        verify(&dir, &a, &b)?;
        lib.db.clear_download(path)?;
    }
    Ok(())
}

#[test]
fn recover_interrupted_relocation_on_either_side_of_commit() -> Result<()> {
    for committed in [false, true] {
        let root = tempfile::tempdir()?;
        let dir = root.path().join("data");
        let a = install(root.path(), "A", "hkrpg_cn")?;
        let b = install(root.path(), "B", "hkrpg_cn")?;
        let mut lib = Library::open(dir.clone())?;
        lib.add(a.clone())?;
        prefs(&dir, &a)?;
        let change = Change::prepare(&dir, &a, &b)?;
        change.stage(&dir)?;
        if committed {
            lib.db.relocate_game(&a, &b, None)?;
        }
        drop(lib);
        let lib = Library::open(dir.clone())?;
        let (keep, remove) = if committed { (&b, &a) } else { (&a, &b) };
        verify(&dir, keep, remove)?;
        assert_eq!(&lib.data.current().unwrap().path, keep);
    }
    Ok(())
}

#[test]
fn remap_only_files_below_the_old_installation() {
    let old = Path::new(r"D:\Games\Rail\StarRail.exe");
    let new = Path::new(r"E:\新位置\StarRail.exe");
    assert_eq!(
        moved_path(Path::new(r"d:\games\RAIL\Photos\图.png"), old, new),
        Path::new(r"E:\新位置\Photos\图.png")
    );
    let sibling = Path::new(r"D:\Games\RailBackup\Photos");
    assert_eq!(moved_path(sibling, old, new), sibling);
}

#[test]
fn reject_unknown_target_if_original_channel_was_identified() -> Result<()> {
    let root = tempfile::tempdir()?;
    let a = install(root.path(), "A", "hkrpg_cn")?;
    let b = install(root.path(), "B", "hkrpg_cn")?;
    let config = b.with_file_name("config.ini");
    fs::remove_file(&config)?;
    assert!(Candidate::inspect(a.clone(), &b, None).is_err());
    fs::write(&config, "game_biz=nap_cn")?;
    assert!(Candidate::inspect(a.clone(), &b, None).is_err());
    fs::write(&config, "game_biz=hkrpg_cn\ngame_biz=hkrpg_global")?;
    assert!(Candidate::inspect(a.clone(), &b, None).is_err());
    fs::remove_file(a.with_file_name("config.ini"))?;
    fs::remove_file(config)?;
    let candidate = Candidate::inspect(a, &b, None)?;
    assert!(candidate.before.is_none() && candidate.after.is_none());
    Ok(())
}
