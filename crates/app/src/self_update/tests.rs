use super::*;
use std::os::windows::fs::OpenOptionsExt;
use zip::{ZipWriter, write::SimpleFileOptions};

fn sample(last: &str) -> Result<Vec<u8>> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for name in FILES {
        let name = if *name == "Ninix.exe" { last } else { name };
        writer.start_file(
            format!("Ninix-1.0.0-windows-x64/{name}"),
            SimpleFileOptions::default(),
        )?;
        writer.write_all(b"new")?;
    }
    Ok(writer.finish()?.into_inner())
}

fn prepare(root: &Path) -> Result<Prepared> {
    let stage = tempfile::tempdir_in(root)?;
    extract(&sample("Ninix.exe")?, "1.0.0", stage.path())?;
    for name in ["Ninix.exe", "ninix-install.exe", "config.ini", "NOTICE"] {
        fs::write(root.join(name), b"old")?;
    }
    fs::create_dir_all(root.join("data"))?;
    fs::write(root.join("data/ninix.db"), b"keep")?;
    Ok(Prepared {
        stage,
        root: root.into(),
        version: "1.0.0".into(),
    })
}

#[test]
fn selects_only_the_matching_windows_zip_with_a_digest() {
    let mut asset = Asset {
        name: "Ninix-1.0.0-windows-x64.zip".into(),
        size: 32,
        digest: Some(format!("sha256:{}", "0".repeat(64))),
    };
    assert!(Plan::select("v1.0.0", std::slice::from_ref(&asset)).is_some());
    assert!(Plan::select("v1.0.1", std::slice::from_ref(&asset)).is_none());
    assert!(Plan::select("v1.0.0/../fake", std::slice::from_ref(&asset)).is_none());
    asset.size = MAX_ZIP + 1;
    assert!(Plan::select("v1.0.0", std::slice::from_ref(&asset)).is_none());
    asset.size = 32;
    asset.digest = None;
    assert!(Plan::select("v1.0.0", &[asset]).is_none());
}

#[test]
fn wrong_hash_missing_signature_and_cancel_are_rejected() {
    let empty = "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    assert!(
        verify(b"other", b"", empty)
            .unwrap_err()
            .to_string()
            .contains("SHA-256")
    );
    assert!(
        verify(b"", b"", empty)
            .unwrap_err()
            .to_string()
            .contains("签名")
    );
    let mut data = Vec::new();
    let progress = Progress::default();
    let mut sink = Download {
        bytes: &mut data,
        progress: &progress,
    };
    sink.write_all(b"ok").unwrap();
    progress.cancel();
    assert!(sink.write_all(b"bad").is_err());
    assert_eq!(data, b"ok");
    assert_eq!(progress.bytes(), 2);
}

#[test]
fn unexpected_path_or_version_cannot_replace_files() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let stage = tempfile::tempdir_in(tmp.path())?;
    assert!(extract(&sample("../../config.ini")?, "1.0.0", stage.path()).is_err());
    assert!(!tmp.path().join("config.ini").exists());
    let stage = tempfile::tempdir_in(tmp.path())?;
    assert!(extract(&sample("Ninix.exe")?, "1.0.1", stage.path()).is_err());
    Ok(())
}

#[test]
fn locked_helper_and_failed_restart_restore_old_files() -> Result<()> {
    for locked in [false, true] {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let prepared = prepare(root)?;
        let file = if locked {
            Some(
                fs::File::options()
                    .read(true)
                    .share_mode(0)
                    .open(root.join("ninix-install.exe"))?,
            )
        } else {
            None
        };
        let mut called = false;
        let result = prepared.install(|_| {
            called = true;
            assert_eq!(fs::read(root.join("Ninix.exe"))?, b"new");
            anyhow::bail!("模拟新进程无法启动")
        });
        assert!(result.is_err());
        assert_eq!(called, !locked);
        drop(file);
        for name in ["Ninix.exe", "ninix-install.exe", "config.ini", "NOTICE"] {
            assert_eq!(fs::read(root.join(name))?, b"old");
        }
        assert_eq!(fs::read(root.join("data/ninix.db"))?, b"keep");
        assert!(!root.join("README.md").exists());
    }
    Ok(())
}

#[test]
fn only_distribution_files_are_replaced() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    prepare(root)?.install(|_| Ok(()))?;
    for name in FILES {
        assert_eq!(fs::read(root.join(name))?, b"new");
    }
    assert_eq!(fs::read(root.join("config.ini"))?, b"old");
    assert_eq!(fs::read(root.join("data/ninix.db"))?, b"keep");
    Ok(())
}

#[test]
#[ignore = "发布后联网核对官网和 GitHub 的当前版本签名包，不写入程序目录"]
fn published_packages_match() -> Result<()> {
    let tag = concat!("v", env!("CARGO_PKG_VERSION"));
    let client = Client::new(Instant::now() + Duration::from_secs(25))?;
    let mut data = Vec::new();
    client.download(HOST, "/updates.json", &[], 1024 * 1024, &mut data)?;
    let entries: Vec<serde_json::Value> = serde_json::from_slice(&data)?;
    let entry = entries
        .iter()
        .find(|r| r["tag_name"] == tag)
        .context("官网清单缺少当前版本")?;
    let assets: Vec<Asset> = serde_json::from_value(entry["assets"].clone())?;
    let plan = Plan::select(tag, &assets).context("清单缺少更新包")?;
    for github in [false, true] {
        let (archive, signature) = plan.download(github, &Progress::default())?;
        verify(&archive, &signature, plan.asset.digest.as_deref().unwrap())?;
    }
    Ok(())
}
