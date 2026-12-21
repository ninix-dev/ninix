use super::*;
use crate::vault;

#[test]
fn saved_locations_round_trip_and_missing_drives_are_not_reinitialized() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let locations = Locations::new(tmp.path().to_owned(), Some(tmp.path().join("local")))?;
    assert!(locations.configured()?.is_none());
    let local = tmp.path().join("local");
    let docs = tmp.path().join("文档").join("Ninix");
    for root in [&local, &docs] {
        let data = root.join("data");
        prepare(&data)?;
        Database::open(&data)?;
        locations.select(root)?;
        let reopened = Locations::new(tmp.path().to_owned(), Some(local.clone()))?;
        assert_eq!(reopened.configured()?, Some(data));
    }
    let data = tmp.path().join("data");
    Database::open(&data)?;
    locations.select(tmp.path())?;
    assert_eq!(locations.configured()?, Some(data));
    assert_eq!(
        fs::read_to_string(&locations.config)?,
        "[storage]\ndata-dir=.\n"
    );
    locations.select(&tmp.path().join("unavailable"))?;
    assert!(locations.configured().is_err());
    assert!(!tmp.path().join("unavailable").exists());
    Ok(())
}

#[test]
fn migration_preserves_credentials_backups_and_old_copy() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let locations = Locations::new(tmp.path().to_owned(), Some(tmp.path().join("local")))?;
    let data = tmp.path().join("data");
    prepare(&data)?;
    let db = Database::open(&data)?;
    db.merge_gacha(ninix_core::uigf::parse_str(include_str!(
        "../../../../samples/demo.json"
    ))?)?;
    locations.select(tmp.path())?;
    let credentials = "credentials/miyoushe.bin";
    vault::save(&data.join(credentials), b"fixture")?;
    fs::write(data.join("settings.json"), b"{}")?;
    fs::write(data.join("library.json"), b"ignored")?;
    db.backup(&data.join("backups/test.db"))?;
    let target = tmp.path().join("本地 存档");
    fs::create_dir(&target)?;
    let dest = target.join("data");
    assert!(migrate(&db, &data, &data, &locations).is_err());
    assert_eq!(locations.configured()?, Some(data.clone()));
    migrate(&db, &data, &target, &locations)?;
    assert_eq!(locations.configured()?, Some(dest.clone()));
    assert_eq!(db.accounts()?.len(), 3);
    assert_eq!(Database::open(&dest)?.accounts()?.len(), 3);
    assert_eq!(fs::read(data.join("library.json"))?, b"ignored");
    assert!(!dest.join("library.json").exists());
    assert!(dest.join("backups/test.db").is_file());
    assert_eq!(vault::load(&dest.join(credentials))?.unwrap(), b"fixture");
    assert_eq!(fs::read(dest.join("settings.json"))?, b"{}");
    assert!(migrate(&db, &data, &target, &locations).is_err());
    Ok(())
}

#[test]
fn cache_cleanup_leaves_unmanaged_files_alone() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("cache");
    for folder in ["official-feed/star-rail", "webview2", "record-avatars"] {
        fs::create_dir_all(dir.join(folder))?;
    }
    let keep = [
        "official-feed/readme.txt",
        "webview2/profile",
        "record-avatars/photo.png",
    ];
    let cache = [
        "official-feed/star-rail/media-abcde01234567890.mp4",
        "record-avatars/0000000000000000.png",
        "official-feed/star-rail.json",
    ];
    for path in keep.into_iter().chain(cache) {
        fs::write(dir.join(path), b"sample")?;
    }
    assert_eq!(media_cache(&dir, None)?, (18, 0));
    assert_eq!(media_cache(&dir, Some(12))?, (12, 6));
    assert_eq!(media_cache(&dir, Some(0))?, (0, 12));
    assert_eq!(media_cache(&dir, None)?, (0, 0));
    for path in keep {
        assert!(dir.join(path).exists());
    }
    Ok(())
}
