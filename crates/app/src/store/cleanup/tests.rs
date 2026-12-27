use super::*;
use crate::store::executable;
use tempfile::{TempDir, tempdir};

const ID: &str = "0123456789abcdef0123456789abcdef";
const PART: &str = ".ninix-0123456789abcdef0123456789abcdef-fedcba9876543210fedcba9876543210.part";
const CONFIG: &str = "[General]\ngame_biz=hkrpg_cn\ngame_version=1.2.0\nchannel=1\nsub_channel=1\n";

fn fixture() -> Result<(TempDir, Target)> {
    let temp = tempdir()?;
    let profile = temp.path().join("data");
    fs::create_dir(&profile)?;
    let root = temp.path().join("模拟安装");
    for dir in [
        "StarRail_Data",
        "chunk",
        "ldiff",
        ".ninix-parts",
        "相册",
        "ScreenShots",
    ] {
        fs::create_dir_all(root.join(dir))?;
    }
    fs::write(root.join("StarRail.exe"), "game")?;
    fs::write(root.join("config.ini"), CONFIG)?;
    fs::write(root.join("chunk").join(ID), b"\x28\xb5\x2f\xfdchunk")?;
    fs::write(root.join("ldiff").join(ID), b"HDIFF13&zstd\0patch")?;
    fs::write(root.join(".ninix-parts").join(ID), b"asset")?;
    let exe = executable(&root.join("StarRail.exe"))?;
    Ok((
        temp,
        Target {
            exe,
            profile,
            others: vec![],
        },
    ))
}

fn preview(target: &Target, albums: &HashSet<PathBuf>) -> Result<Plan> {
    let cancel = AtomicBool::new(false);
    let storage = target.storage(albums, &cancel)?;
    target.preview_cleanup(&storage.plan, albums, &cancel)
}

#[test]
fn only_selected_verified_downloads_are_removed() -> Result<()> {
    let (_temp, t) = fixture()?;
    let r = t.root()?;
    let albums = HashSet::from([path_key(&r.join("相册").canonicalize()?)]);
    let keep = [
        "游戏截图.png",
        "StarRail_Data/voice.pck",
        "chunk/other.zip",
        "ldiff/save.tmp",
        "chunk/unrelated",
        ".ninix-parts/note.txt",
        "custom.part",
        ".ninix-123-456.part",
        "chunk/0123456789abcdef0123456789abcdef_8888",
        "StarRail_Data/0123456789abcdef0123456789abcdef",
    ];
    for file in keep {
        fs::write(r.join(file), "custom")?;
    }
    for dir in ["相册", "ScreenShots", "StarRail_Data"] {
        fs::write(r.join(dir).join(PART), "part")?;
    }
    let p = preview(&t, &albums)?;
    assert_eq!(p.group(Kind::Partial).count, 2);
    assert_eq!(p.group(Kind::Patch).count, 1);
    assert_eq!(p.group(Kind::Chunk).count, 1);
    assert_eq!(p.total([true; 3]).bytes, 18 + 9 + 5 + 4);
    assert!(r.join("ldiff").join(ID).is_file());
    assert!(t.clean_cache(&p, [false; 3], &albums).is_err());
    let removed = t.clean_cache(&p, [true, false, true], &albums)?;
    assert_eq!((removed.count, removed.bytes), (3, 27));
    assert!(!r.join("ldiff").join(ID).exists());
    assert!(!r.join(".ninix-parts").join(ID).exists());
    assert!(!r.join("StarRail_Data").join(PART).exists());
    assert!(r.join("chunk").join(ID).is_file());
    for dir in ["相册", "ScreenShots"] {
        assert!(r.join(dir).join(PART).is_file());
    }
    for file in keep {
        assert_eq!(fs::read(r.join(file))?, b"custom");
    }
    assert_eq!(fs::read_to_string(r.join("config.ini"))?, CONFIG);
    assert_eq!(fs::read(&t.exe)?, b"game");
    assert!(!r.join(install_state::LOCK).exists());
    let p = preview(&t, &albums)?;
    assert_eq!(p.total([true; 3]).count, 1);
    t.clean_cache(&p, [true; 3], &albums)?;
    assert_eq!(preview(&t, &albums)?.total([true; 3]).count, 0);
    Ok(())
}

#[test]
fn preserves_preload_unless_provably_outdated() -> Result<()> {
    let (_temp, t) = fixture()?;
    let root = t.root()?;
    let albums = HashSet::new();
    let config = root.join("config.ini");
    fs::write(root.join("ldiff").join(PART), "partial")?;
    for value in [
        "1.2.0,1.3.0,Chinese",
        "unknown",
        "1.0.0,1.2.0",
        "1.2.0,1.10.0,",
    ] {
        fs::write(&config, format!("{CONFIG} PREdownload = {value}\n"))?;
        let p = preview(&t, &albums)?;
        assert!(p.protected_preload);
        assert_eq!(p.group(Kind::Patch).count + p.group(Kind::Chunk).count, 0);
        assert_eq!(p.group(Kind::Partial).count, 1);
    }
    fs::write(
        &config,
        format!("{CONFIG}predownload=1.1.0,1.2.0,Chinese\n"),
    )?;
    let p = preview(&t, &albums)?;
    assert!(!p.protected_preload);
    assert_eq!(p.total([true; 3]).count, 4);
    fs::write(
        &config,
        format!("{CONFIG}predownload=1.2.0,1.3.0,Chinese\n"),
    )?;
    assert!(t.clean_cache(&p, [true; 3], &albums).is_err());
    assert!(root.join("ldiff").join(ID).exists());
    let p = preview(&t, &albums)?;
    t.clean_cache(&p, [true; 3], &albums)?;
    assert!(root.join("ldiff").join(PART).exists() && root.join("chunk").join(ID).exists());
    Ok(())
}

#[test]
fn rechecks_identity_occupation_albums_and_markers_before_deleting_anything() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    for reason in [
        "替换",
        "新文件",
        "占用",
        "相册",
        "安装",
        "更新",
        "锁",
        "迁移",
        "记录目录异常",
        "硬链接",
        "附加数据流",
    ] {
        let (tmp, t) = fixture()?;
        let root = t.root()?;
        let mut albums = HashSet::new();
        let p = preview(&t, &albums)?;
        let file = root.join("ldiff").join(ID);
        let mut busy = None;
        match reason {
            "替换" => {
                fs::rename(&file, tmp.path().join("原件"))?;
                fs::write(&file, b"HDIFF13&zstd\0patch")?;
            }
            "新文件" => fs::write(root.join(PART), b"part")?,
            "占用" => busy = Some(File::options().read(true).share_mode(0).open(&file)?),
            "相册" => {
                albums.insert(path_key(&root.join("ldiff").canonicalize()?));
            }
            "安装" => fs::write(root.join(install_state::INSTALL), "active")?,
            "更新" => fs::write(root.join(install_state::UPDATE), "active")?,
            "锁" => fs::write(root.join(install_state::LOCK), "active")?,
            "记录目录异常" => fs::write(t.profile.join("migrations"), "invalid")?,
            "迁移" => {
                use sha2::{Digest, Sha256};
                let key = Sha256::digest(path_key(&t.exe).to_string_lossy().as_bytes());
                let id: String = key.iter().map(|b| format!("{b:02x}")).collect();
                let records = t.profile.join("migrations");
                fs::create_dir(&records)?;
                fs::write(records.join(format!("{id}.jsonl")), "invalid")?;
            }
            "硬链接" => fs::hard_link(&file, tmp.path().join("副本"))?,
            _ => fs::write(format!("{}:custom", file.display()), "user")?,
        }
        assert!(t.clean_cache(&p, [true; 3], &albums).is_err(), "{reason}");
        drop(busy);
        assert!(
            file.is_file()
                && root.join("chunk").join(ID).is_file()
                && root.join(".ninix-parts").join(ID).is_file(),
            "{reason}"
        );
    }
    Ok(())
}

#[test]
fn wuwa_only_recognizes_ninix_download_fragments() -> Result<()> {
    let (tmp, mut t) = fixture()?;
    let root = tmp.path().join("Wuthering Waves Game");
    let client = root.join(ninix_kuro_sdk::install::CLIENT);
    let partial = client.with_file_name(PART);
    fs::create_dir_all(client.parent().unwrap())?;
    fs::write(&client, "client")?;
    fs::write(&partial, "download")?;
    fs::write(root.join("Wuthering Waves.exe"), "wrapper")?;
    fs::write(
        root.join("launcherDownloadConfig.json"),
        r#"{"version":"1.0.0","appId":"10003"}"#,
    )?;
    fs::create_dir(root.join("chunk"))?;
    let cached = root.join("chunk").join(ID);
    fs::write(&cached, b"\x28\xb5\x2f\xfdchunk")?;
    t.exe = executable(&client)?;
    let albums = HashSet::new();
    let p = preview(&t, &albums)?;
    assert_eq!(p.total([true; 3]).count, 1);
    t.clean_cache(&p, [true; 3], &albums)?;
    assert!(!partial.exists() && cached.exists() && client.is_file());
    Ok(())
}

#[test]
fn uncompressed_chunks_require_a_matching_digest() -> Result<()> {
    let (_temp, t) = fixture()?;
    let folder = t.root()?.join("chunk");
    let valid = folder.join(format!("{:x}_1", md5::compute(b"sample")));
    let unknown = folder.join(format!("{ID}_1"));
    fs::write(&valid, b"sample")?;
    fs::write(&unknown, b"custom")?;
    let albums = HashSet::new();
    let p = preview(&t, &albums)?;
    assert_eq!(p.group(Kind::Chunk).count, 2);
    t.clean_cache(&p, [false, true, false], &albums)?;
    assert!(!valid.exists() && unknown.exists());
    Ok(())
}
