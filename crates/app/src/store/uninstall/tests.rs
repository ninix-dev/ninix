use super::*;
use tempfile::{TempDir, tempdir};

fn fixture() -> Result<(TempDir, Target)> {
    fixture_for("StarRail", "hkrpg_cn")
}

fn fixture_for(stem: &str, biz: &str) -> Result<(TempDir, Target)> {
    let tmp = tempdir()?;
    let root = tmp.path().join("游戏 甲");
    let profile = tmp.path().join("data");
    fs::create_dir(&profile)?;
    let assets = root.join(format!("{stem}_Data/StreamingAssets"));
    fs::create_dir_all(&assets)?;
    let exe = root.join(format!("{stem}.exe"));
    fs::write(&exe, b"game")?;
    fs::write(
        root.join("config.ini"),
        format!("game_biz={biz}\ngame_version=1.0.0"),
    )?;
    fs::write(assets.join("main.bin"), b"resources")?;
    Ok((
        tmp,
        Target {
            exe,
            profile,
            others: vec![],
        },
    ))
}

#[test]
fn keeps_screenshots_other_installations_and_unrelated_files() -> Result<()> {
    let (tmp, mut target) = fixture()?;
    let root = target.exe.parent().unwrap();
    let other = tmp.path().join("星铁 乙/StarRail.exe");
    fs::create_dir(other.parent().unwrap())?;
    fs::write(&other, b"other")?;
    target.others.push(other.clone());
    for relative in [
        "StarRail_Data/ScreenShots",
        "StarRail_Data/StreamingAssets/自选相册",
        "chunk",
    ] {
        fs::create_dir(root.join(relative))?;
    }
    let photos = root.join("StarRail_Data/StreamingAssets/自选相册");
    let shots = [
        photos.join("photo.jpg"),
        root.join("StarRail_Data/ScreenShots/shot.png"),
        root.join("notes.txt"),
    ];
    for file in &shots {
        fs::write(file, b"keep")?;
    }
    fs::write(root.join("UnityPlayer.dll"), b"unity")?;
    fs::write(root.join("chunk/abc123"), b"download")?;
    let albums = HashSet::from([path_key(&photos.canonicalize()?)]);
    let plan = target.preview(&albums)?;
    assert_eq!(plan.count(), 5);
    assert_eq!(plan.channel.label(), "国服");
    assert_eq!(
        plan.bytes,
        4 + 9 + 5 + 8 + root.join("config.ini").metadata()?.len()
    );
    assert!(!root.join(install_state::LOCK).exists());
    target.uninstall(plan, &albums)?;
    for file in shots {
        assert_eq!(fs::read(file)?, b"keep");
    }
    assert_eq!(fs::read(other)?, b"other");
    for relative in [
        "StarRail.exe",
        "StarRail_Data/StreamingAssets/main.bin",
        "config.ini",
        "UnityPlayer.dll",
        "chunk",
        install_state::LOCK,
    ] {
        assert!(!root.join(relative).exists(), "{relative}");
    }
    Ok(())
}

#[test]
fn rejects_conflicts_mismatched_config_and_unrelated_programs() -> Result<()> {
    let (_tmp, mut target) = fixture()?;
    let albums = HashSet::new();
    let root = target.exe.parent().unwrap().to_owned();
    for marker in [
        install_state::LOCK,
        install_state::INSTALL,
        install_state::UPDATE,
    ] {
        fs::write(root.join(marker), b"active")?;
        assert!(target.preview(&albums).is_err());
        fs::remove_file(root.join(marker))?;
    }
    target.others.push(root.join("sub/another.exe"));
    assert!(target.preview(&albums).is_err());
    target.others.clear();
    fs::write(root.join("YuanShen.exe"), b"other")?;
    assert!(target.preview(&albums).is_err());
    fs::remove_file(root.join("YuanShen.exe"))?;
    let profile = target.profile.clone();
    target.profile = root.join("StarRail_Data");
    assert!(target.preview(&albums).is_err());
    target.profile = profile;
    fs::write(root.join("config.ini"), "game_biz=hk4e_cn")?;
    assert!(target.preview(&albums).is_err());
    target.exe = root.join("custom.exe");
    fs::write(&target.exe, b"other")?;
    assert!(target.preview(&albums).is_err());
    assert!(root.join("StarRail.exe").is_file());
    Ok(())
}

#[test]
fn game_started_after_preview_is_protected() -> Result<()> {
    use std::process::{Command, Stdio};
    // 并行的存储和清理测试都检查 StarRail.exe，模拟进程退出时不能干扰它们。
    let (_tmp, target) = fixture_for("GenshinImpact", "hk4e_global")?;
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    fs::copy(system.join("System32/sort.exe"), &target.exe)?;
    let albums = HashSet::new();
    let plan = target.preview(&albums)?;
    // 和进程检测用例一样，以等待输入的系统工具模拟从外部启动的游戏。
    let mut child = Command::new(&target.exe).stdin(Stdio::piped()).spawn()?;
    let result = target.uninstall(plan, &albums);
    child.wait()?;
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("退出正在运行的游戏")
    );
    assert!(
        target
            .exe
            .with_file_name("GenshinImpact_Data")
            .join("StreamingAssets/main.bin")
            .is_file()
    );
    Ok(())
}

#[test]
fn changes_and_file_locks_keep_the_library_target_retryable() -> Result<()> {
    let (_tmp, target) = fixture()?;
    let albums = HashSet::new();
    let root = target.exe.parent().unwrap();
    let resource = root.join("StarRail_Data/StreamingAssets/main.bin");
    let plan = target.preview(&albums)?;
    fs::write(&resource, b"new")?;
    assert!(target.uninstall(plan, &albums).is_err());
    assert_eq!(fs::read(&resource)?, b"new");
    let plan = target.preview(&albums)?;
    let busy = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&resource)?;
    assert!(target.uninstall(plan, &albums).is_err());
    assert!(target.exe.is_file() && root.join("config.ini").is_file());
    assert!(!root.join(install_state::LOCK).exists());
    drop(busy);
    target.uninstall(target.preview(&albums)?, &albums)?;
    assert!(root.read_dir()?.next().is_none());
    Ok(())
}
