use super::*;
use crate::store::{Library, executable};
use serde_json::json;
use tempfile::{TempDir, tempdir};

fn fixture() -> Result<(TempDir, Target, PathBuf)> {
    let tmp = tempdir()?;
    let profile = tmp.path().join("data");
    let root = tmp.path().join("星铁 甲");
    let parent = tmp.path().join("新位置");
    fs::create_dir(&profile)?;
    fs::create_dir(&parent)?;
    for (rel, data) in [
        ("StarRail.exe", "main"),
        ("config.ini", "game_biz=hkrpg_cn\n"),
        (
            "StarRail_Data/StreamingAssets/Audio/AudioPackage/Windows/Chinese/a.pck",
            "voice",
        ),
        ("StarRail_Data/ScreenShots/1.png", "photo"),
        ("相册/2.jpg", "pic"),
        ("chunk/part", "cache"),
        ("说明.txt", "note"),
    ] {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, data)?;
    }
    fs::create_dir(root.join("empty"))?;
    Ok((
        tmp,
        Target {
            exe: executable(&root.join("StarRail.exe"))?,
            profile,
            others: vec![],
        },
        parent,
    ))
}

fn albums(target: &Target) -> Result<HashSet<PathBuf>> {
    Ok(HashSet::from([
        path_key(&target.root()?.join("相册").canonicalize()?),
        path_key(
            &target
                .root()?
                .join("StarRail_Data/ScreenShots")
                .canonicalize()?,
        ),
    ]))
}

#[test]
fn verified_move_preserves_installation_and_albums() -> Result<()> {
    let (_tmp, target, parent) = fixture()?;
    let root = target.root()?;
    let mut lib = Library::open(target.profile.clone())?;
    lib.add(target.exe.clone())?;
    lib.data.games[0].seconds = 678;
    let prefs = target.profile.join("screenshot-folders.json");
    fs::write(
        &prefs,
        serde_json::to_vec(&json!({(target.exe.to_str().unwrap()): [root.join("相册"),parent]}))?,
    )?;
    let cancel = AtomicBool::new(false);
    let albums = albums(&target)?;
    let preview = target.storage(&albums, &cancel)?;
    assert!(preview.blocked.is_none(), "{:?}", preview.blocked);
    let usage = preview.plan.usage;
    assert_eq!((usage.voice, usage.cache, usage.photos), (5, 5, 8));
    assert_eq!(usage.game, 8 + fs::metadata(root.join("config.ini"))?.len());
    let dest = target.choose(&parent)?;
    let mut progress = Progress::default();
    let mut prepared =
        target.prepare_move(&preview.plan, &dest, &albums, &cancel, |p| progress = p)?;
    assert_eq!(progress.copied, usage.total());
    assert_eq!(progress.verified, usage.total());
    assert!(root.join("说明.txt").exists());
    assert!(fs::write(root.join("说明.txt"), "changed").is_err());
    assert!(fs::write(dest.root.join("说明.txt"), "changed").is_err());
    lib.relocate(&prepared.candidate)?;
    prepared.commit();
    assert!(prepared.finish());
    assert!(!root.exists());
    assert_eq!(fs::read(dest.root.join("说明.txt"))?, b"note");
    assert_eq!(fs::read(dest.root.join("相册/2.jpg"))?, b"pic");
    assert_eq!(
        fs::read(dest.root.join("StarRail_Data/ScreenShots/1.png"))?,
        b"photo"
    );
    assert!(dest.root.join("empty").is_dir());
    assert!(!dest.root.join(install_state::LOCK).exists());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(prefs)?)?,
        json!({(dest.exe.to_str().unwrap()): [dest.root.join("相册"), parent]})
    );
    drop(lib);
    let lib = Library::open(target.profile.clone())?;
    assert_eq!(lib.data.games[0].seconds, 678);
    assert_eq!(lib.data.games[0].path, dest.exe);
    Ok(())
}

#[test]
fn cancellation_and_transaction_failure_keep_original() -> Result<()> {
    let (_tmp, target, parent) = fixture()?;
    let cancel = AtomicBool::new(false);
    let albums = albums(&target)?;
    let plan = target.storage(&albums, &cancel)?.plan;
    let dest = target.choose(&parent)?;
    let result = target.prepare_move(&plan, &dest, &albums, &cancel, |_| {
        cancel.store(true, Ordering::Relaxed)
    });
    assert!(cancel.load(Ordering::Relaxed));
    assert!(result.is_err());
    assert!(!dest.root.exists());
    cancel.store(false, Ordering::Relaxed);
    let mut lib = Library::open(target.profile.clone())?;
    lib.add(target.exe.clone())?;
    let prepared = target.prepare_move(&plan, &dest, &albums, &cancel, |_| {})?;
    fs::write(
        target.profile.join("screenshot-folders.json"),
        serde_json::to_vec(&json!({(dest.exe.to_str().unwrap()):[]}))?,
    )?;
    assert!(lib.relocate(&prepared.candidate).is_err());
    assert!(prepared.finish());
    assert!(!dest.root.exists());
    assert_eq!(fs::read(&target.exe)?, b"main");
    assert_eq!(lib.data.games[0].path, target.exe);
    assert!(!target.root()?.join(install_state::LOCK).exists());
    Ok(())
}

#[test]
fn blocks_overlap_markers_changed_files_and_destination_races() -> Result<()> {
    let (_tmp, mut target, parent) = fixture()?;
    let root = target.root()?.to_owned();
    let cancel = AtomicBool::new(false);
    let albums = albums(&target)?;
    let plan = target.storage(&albums, &cancel)?.plan;
    let dest = target.choose(&parent)?;
    for path in [&root, root.parent().unwrap(), &target.profile] {
        assert!(target.choose(path).is_err());
    }
    target.others.push(parent.join("Other.exe"));
    assert!(target.choose(&parent).is_err());
    target.others.clear();
    let run = || target.prepare_move(&plan, &dest, &albums, &cancel, |_| {});
    fs::write(root.join(install_state::UPDATE), "paused")?;
    assert!(run().is_err());
    fs::remove_file(root.join(install_state::UPDATE))?;
    fs::write(root.join("new.txt"), "new")?;
    assert!(run().is_err());
    fs::remove_file(root.join("new.txt"))?;
    fs::create_dir(&dest.root)?;
    fs::write(&dest.exe, "other")?;
    assert!(run().is_err());
    assert_eq!(fs::read(&dest.exe)?, b"other");
    assert_eq!(fs::read(&target.exe)?, b"main");
    Ok(())
}

#[test]
fn busy_resource_or_extra_stream_aborts_without_removing_data() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;

    let (_tmp, target, parent) = fixture()?;
    let cancel = AtomicBool::new(false);
    let albums = albums(&target)?;
    let dest = target.choose(&parent)?;
    let resource = target.root()?.join("说明.txt");
    let run = || -> Result<Prepared> {
        let preview = target.storage(&albums, &cancel)?;
        target.prepare_move(&preview.plan, &dest, &albums, &cancel, |_| {})
    };
    let busy = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&resource)?;
    assert!(run().is_err());
    drop(busy);
    assert!(!dest.root.exists());
    assert_eq!(fs::read(&resource)?, b"note");
    let stream = target.root()?.join("说明.txt:extra");
    fs::write(&stream, b"extra")?;
    assert!(run().is_err());
    assert_eq!(fs::read(stream)?, b"extra");
    assert_eq!(fs::read(resource)?, b"note");
    assert!(!dest.root.exists());
    assert!(!target.root()?.join(install_state::LOCK).exists());
    Ok(())
}

#[test]
fn rejects_partial_installation_and_leaves_foreign_files_untouched() -> Result<()> {
    let (_tmp, target, parent) = fixture()?;
    let cancel = AtomicBool::new(false);
    let albums = albums(&target)?;
    let plan = target.storage(&albums, &cancel)?.plan;
    let dest = target.choose(&parent)?;
    let foreign = dest.root.join("用户临时加入.txt");
    let mut inserted = false;
    let result = target.prepare_move(&plan, &dest, &albums, &cancel, |_| {
        assert!(dest.root.join(install_state::INSTALL).is_file());
        if !inserted {
            fs::write(&foreign, b"keep").unwrap();
            inserted = true;
        }
    });
    assert!(inserted && result.is_err());
    assert_eq!(fs::read(&foreign)?, b"keep");
    assert!(!dest.exe.exists() && !dest.root.join(install_state::INSTALL).exists());
    assert_eq!(fs::read(&target.exe)?, b"main");
    Ok(())
}

#[test]
fn keeps_late_source_files_after_successful_commit() -> Result<()> {
    let (_tmp, target, parent) = fixture()?;
    let cancel = AtomicBool::new(false);
    let albums = albums(&target)?;
    let plan = target.storage(&albums, &cancel)?.plan;
    let dest = target.choose(&parent)?;
    let mut prepared = target.prepare_move(&plan, &dest, &albums, &cancel, |_| {})?;
    assert!(!dest.root.join(install_state::INSTALL).exists());
    let late = target.root()?.join("相册/last.jpg");
    fs::write(&late, b"late")?;
    prepared.commit();
    assert!(!prepared.finish());
    assert_eq!(fs::read(late)?, b"late");
    assert_eq!(fs::read(dest.exe)?, b"main");
    Ok(())
}

#[test]
fn interrupted_copy_resumes_or_discards_only_verified_prefixes() -> Result<()> {
    use std::process::Command;
    const CHILD: &str = "NINIX_TEST_INTERRUPT_MIGRATION";
    if let Some(base) = std::env::var_os(CHILD) {
        let root = PathBuf::from(base);
        let target = Target {
            exe: executable(&root.join("星铁 甲/StarRail.exe"))?,
            profile: root.join("data"),
            others: vec![],
        };
        let albums = albums(&target)?;
        let cancel = AtomicBool::new(false);
        let preview = target.storage(&albums, &cancel)?;
        let dest = target.choose(&root.join("新位置"))?;
        target.prepare_move(&preview.plan, &dest, &albums, &cancel, |p| {
            if p.copied >= 1024 * 1024 {
                std::process::exit(88)
            }
        })?;
        panic!("没有在文件中途停止");
    }
    for mode in ["继续", "清理", "替换", "修改", "改写标记", "外来文件"] {
        let (tmp, target, parent) = fixture()?;
        let file = "large.bin";
        let bytes = vec![9; 2 * 1024 * 1024 + 23];
        fs::write(target.root()?.join(file), &bytes)?;
        let status = Command::new(std::env::current_exe()?)
            .arg("interrupted_copy_resumes_or_discards_only_verified_prefixes")
            .env(CHILD, tmp.path())
            .status()?;
        assert_eq!(status.code(), Some(88));
        let cancel = AtomicBool::new(false);
        let albums = albums(&target)?;
        let preview = target.storage(&albums, &cancel)?;
        let dest = preview.pending?.context("未找到恢复记录")?;
        assert!(dest.resume && dest.reusable >= 1024 * 1024);
        assert_eq!(dest.root, parent.join("星铁 甲"));
        let part = dest.root.join(file);
        assert_eq!(part.metadata()?.len(), 1024 * 1024);
        match mode {
            "继续" => {
                let stop = AtomicBool::new(false);
                assert!(
                    target
                        .prepare_move(&preview.plan, &dest, &albums, &stop, |p| {
                            if p.copied >= 1024 * 1024 {
                                stop.store(true, Ordering::Relaxed);
                            }
                        })
                        .is_err()
                );
                assert!(target.pending()?.is_some() && target.exe.is_file());
                assert_eq!(part.metadata()?.len(), 1024 * 1024);
                let mut ready =
                    target.prepare_move(&preview.plan, &dest, &albums, &cancel, |_| {})?;
                ready.commit();
                assert!(ready.finish());
                assert_eq!(fs::read(part)?, bytes);
                assert!(!target.exe.exists());
            }
            "清理" => {
                target.discard_move(&preview.plan, &dest, &albums, &cancel)?;
                assert!(!dest.root.exists());
                assert_eq!(fs::read(target.root()?.join(file))?, bytes);
            }
            _ => {
                let changed = match mode {
                    "替换" => {
                        fs::rename(&part, tmp.path().join("原副本"))?;
                        fs::write(&part, &bytes[..1024])?;
                        part.clone()
                    }
                    "改写标记" => dest.root.join(install_state::INSTALL),
                    "外来文件" => dest.root.join("玩家截图.png"),
                    _ => part.clone(),
                };
                if mode != "替换" {
                    fs::write(&changed, b"changed")?;
                }
                assert!(
                    target
                        .discard_move(&preview.plan, &dest, &albums, &cancel)
                        .is_err()
                );
                assert!(
                    target
                        .prepare_move(&preview.plan, &dest, &albums, &cancel, |_| {})
                        .is_err()
                );
                target.forget_migration()?;
                assert!(part.is_file() && target.exe.is_file() && changed.is_file());
            }
        }
        assert!(target.pending()?.is_none());
    }
    Ok(())
}

#[test]
fn handles_wuwa_client_and_wrapper_as_one_game() -> Result<()> {
    let (tmp, mut target, parent) = fixture()?;
    let root = tmp.path().join("Wuthering Waves Game");
    let client = root.join(ninix_kuro_sdk::install::CLIENT);
    fs::create_dir_all(client.parent().unwrap())?;
    fs::write(&client, "client")?;
    fs::write(root.join("Wuthering Waves.exe"), "wrapper")?;
    fs::write(
        root.join("launcherDownloadConfig.json"),
        r#"{"version":"1.0.0","appId":"10003"}"#,
    )?;
    let cancel = AtomicBool::new(false);
    for path in [root.join("Wuthering Waves.exe"), client] {
        target.exe = executable(&path)?;
        let preview = target.storage(&HashSet::new(), &cancel)?;
        assert!(preview.blocked.is_none(), "{:?}", preview.blocked);
        let dest = target.choose(&parent)?;
        let prepared =
            target.prepare_move(&preview.plan, &dest, &HashSet::new(), &cancel, |_| {})?;
        assert!(dest.root.join("Wuthering Waves.exe").is_file());
        assert!(dest.root.join(ninix_kuro_sdk::install::CLIENT).is_file());
        assert!(prepared.finish());
    }
    Ok(())
}
