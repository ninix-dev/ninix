use super::*;

fn fixture(name: &str, size: u64, md5: &str) -> Result<(tempfile::TempDir, Install, PathBuf)> {
    let dir = tempfile::tempdir()?;
    let exe = dir.path().join("YuanShen.exe");
    fs::write(&exe, b"test fixture")?;
    fs::write(
        dir.path().join("config.ini"),
        "game_biz=hk4e_cn\ngame_version=7.3.0\n",
    )?;
    let install = Install::open(&exe)?;
    fs::create_dir_all(install.dir())?;
    let row = serde_json::json!({"remoteName":format!("{}{name}",install.prefix()),"fileSize":size,"md5":md5});
    fs::write(dir.path().join("pkg_version"), row.to_string())?;
    let path = install.dir().join(name);
    Ok((dir, install, path))
}

#[test]
fn deletion_checks_content_version_and_cancel() -> Result<()> {
    let (dir, install, file) = fixture("Scene_1.usm", 4, &format!("{:x}", md5::compute(b"demo")))?;
    let lib = scan(&install.exe, dir.path(), false)?;
    assert_eq!(lib.movies[0].status, Status::Missing);
    let job = Job {
        files: install.package()?,
        install,
        op: Operation::Remove,
    };
    fs::write(&file, b"other")?;
    assert_eq!(
        scan(&job.install.exe, dir.path(), false)?.movies[0].status,
        Status::Changed
    );
    fs::write(&file, b"abcd")?;
    assert!(job.run(&false.into(), |_| {}).is_err());
    assert_eq!(fs::read(&file)?, b"abcd");
    fs::write(&file, b"demo")?;
    assert!(job.run(&true.into(), |_| {}).is_err());
    fs::write(dir.path().join("config.ini"), "game_version=7.4.0")?;
    assert!(job.run(&false.into(), |_| {}).is_err());
    assert_eq!(fs::read(&file)?, b"demo");
    Ok(())
}

#[test]
fn paths_are_flat_and_duplicates_are_rejected() -> Result<()> {
    for name in [
        "../bad.usm",
        "a/b.usm",
        r"a\..\b.usm",
        "test:x.usm",
        "test.txt",
        "C:/x.usm",
    ] {
        let (_dir, install, _) = fixture(name, 4, &"0".repeat(32))?;
        assert!(install.package().is_err(), "{name}");
    }
    let (dir, install, _) = fixture("scene.usm", 4, &"0".repeat(32))?;
    let manifest = dir.path().join("pkg_version");
    let content = fs::read_to_string(&manifest)?;
    fs::write(
        &manifest,
        format!("{content}\n{}", content.replace("scene", "SCENE")),
    )?;
    assert!(install.package().is_err());
    Ok(())
}

#[test]
fn remove_only_the_checked_file() -> Result<()> {
    let (_dir, install, file) = fixture("Scene_A.usm", 4, &format!("{:x}", md5::compute(b"demo")))?;
    let neighbor = install.dir().join("Scene_B.usm");
    fs::write(&file, b"demo")?;
    fs::write(&neighbor, b"keep")?;
    files::remove(
        &install.package()?[0],
        &file,
        &false.into(),
        |_| {},
        || Ok(()),
    )?;
    assert!(!file.exists());
    assert_eq!(fs::read(neighbor)?, b"keep");
    Ok(())
}

#[test]
#[ignore = "联网验证原神 7.3.0 清单和单个动画分块，只有临时目录可写"]
fn restore_in_disposable_install() -> Result<()> {
    let (dir, install, file) = fixture(
        "Cs_ShieldingResources_02.usm",
        581792,
        "ad8b9202ec28c3b02977d3d0177518c3",
    )?;
    let lib = scan(&install.exe, dir.path(), true)?;
    assert!(!lib.movies[0].label.version.is_empty());
    let job = Job {
        files: install.package()?,
        install,
        op: Operation::Restore,
    };
    job.run(&false.into(), |_| {})?;
    assert_eq!(fs::metadata(file)?.len(), 581792);
    Ok(())
}
