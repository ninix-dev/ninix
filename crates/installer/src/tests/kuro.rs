use super::*;
use ninix_kuro_sdk::{install::CLIENT, resources::VERSION_FILE};

fn cmd(path: &Path, op: Op, version: &str) -> Request {
    Request {
        biz: "wuwa_cn".into(),
        audio: 0,
        ..request(path, op, version)
    }
}

fn fixture(version: &str, quality: &str) -> Result<Fixtures> {
    let mut files = Fixtures::new();
    let mut packs = json!({});
    let base = "launcher/game/G152/10003/";
    let tier = quality.to_ascii_lowercase();
    let content = format!("Client/Content/{quality}/sample.pak");
    for (key, items) in [
        (
            "common",
            vec![
                ("Wuthering Waves.exe", b"wrapper".as_slice()),
                (CLIENT, b"client".as_slice()),
            ],
        ),
        (tier.as_str(), vec![(content.as_str(), version.as_bytes())]),
    ] {
        let mut list = vec![];
        let mut size = 0;
        for (dest, data) in items {
            size += data.len();
            list.push(json!({"dest":dest,"md5":hash(data),"size":data.len()}));
            files.insert(
                dest.rsplit('/').next().unwrap().replace(' ', "%20"),
                data.to_vec(),
            );
        }
        let index = serde_json::to_vec(&json!({"resource":list}))?;
        packs[key] = json!({"version":version,"indexFile":format!("{base}{key}.json"),"indexFileMd5":hash(&index),"baseUrl":format!("{base}files/"),"size":size});
        files.insert(format!("{key}.json"), index);
    }
    let removed = ["Client/Content/SD/old.pak", "Client/Content/SD/changed.pak"];
    let sources = removed.map(|dest| json!({"dest":dest,"size":3,"md5":hash(b"old")}));
    let patch =
        serde_json::to_vec(&json!({"deleteFiles":removed,"groupInfos":[{"srcFiles":sources}]}))?;
    packs["common"]["patchConfig"] = json!([{"version":"1.0.0","indexFile":format!("{base}patch.json"),"indexFileMd5":hash(&patch)}]);
    files.insert("patch.json".into(), patch);
    files.insert(
        "index.json".into(),
        serde_json::to_vec(&json!({
            "cdnList":[{"url":"https://pcdownload-qcloud.aki-game.com/"}],
            "resourcePacks":packs,"bundles":{(quality):{"resourcePacks":["common",tier]}}
        }))?,
    );
    Ok(files)
}

#[test]
fn installation_resume_and_incremental_update() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("鸣潮");
    let v1 = fixture("1.0.0", "HD")?;
    let info = execute(
        Request {
            fresh: true,
            ..cmd(&root, Op::Info, "")
        },
        offline(v1.clone())?,
    )?;
    assert_eq!(info["bytes"], 18);
    assert!(!root.exists());
    let mut corrupt = v1.clone();
    corrupt.insert("sample.pak".into(), b"wrong".to_vec());
    assert!(execute(cmd(&root, Op::Install, "1.0.0"), offline(corrupt)?).is_err());
    assert!(root.join(install_state::INSTALL).is_file());
    let version = root.join(VERSION_FILE);
    assert!(!version.exists());
    assert_eq!(
        execute(cmd(&root, Op::Install, "1.0.0"), offline(v1)?)?["kind"],
        "done"
    );
    assert!(!root.join(install_state::INSTALL).exists());
    assert!(!root.join("config.ini").exists());
    let original = fs::read(&version)?;
    let mut v2 = fixture("2.0.0", "HD")?;
    // 未改变的程序不应再次下载。
    v2.remove("Wuthering%20Waves.exe");
    v2.remove("Client-Win64-Shipping.exe");
    let info = execute(cmd(&root, Op::Info, ""), offline(v2.clone())?)?;
    assert_eq!(info["latest"], "2.0.0");
    assert_eq!(info["local"], "1.0.0");
    assert!(execute(cmd(&root, Op::Update, "3.0.0"), offline(v2.clone())?).is_err());
    assert!(!root.join(install_state::UPDATE).exists());
    let mut broken = v2.clone();
    broken.insert("sample.pak".into(), b"bad".to_vec());
    assert!(execute(cmd(&root, Op::Update, "2.0.0"), offline(broken)?).is_err());
    let asset = root.join("Client/Content/HD/sample.pak");
    assert_eq!(fs::read(&asset)?, b"1.0.0");
    assert_eq!(fs::read(&version)?, original);
    assert!(root.join(install_state::UPDATE).exists());
    execute(cmd(&root, Op::Update, "2.0.0"), offline(v2)?)?;
    assert!(!root.join(install_state::UPDATE).exists());
    assert_eq!(fs::read(asset)?, b"2.0.0");
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(version)?)?["version"],
        "2.0.0"
    );
    Ok(())
}

#[test]
fn official_install_preserves_tier_and_settings() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("Wuthering Waves.exe"), b"old")?;
    fs::create_dir_all(root.join("Client/Content/SD"))?;
    fs::write(root.join("Client/Content/SD/settings.txt"), b"keep")?;
    fs::write(root.join("Client/Content/SD/old.pak"), b"old")?;
    fs::write(root.join("Client/Content/SD/changed.pak"), b"new")?;
    let version = root.join(VERSION_FILE);
    fs::write(
        &version,
        br#"{"appId":"10003","version":"1.0.0","extra":42}"#,
    )?;
    let mut wrong = cmd(root, Op::Update, "2.0.0");
    wrong.biz = "wuwa_global".into();
    assert!(execute(wrong, offline(Fixtures::new())?).is_err());
    let files = fixture("2.0.0", "SD")?;
    execute(cmd(root, Op::Update, "2.0.0"), offline(files)?)?;
    assert_eq!(
        fs::read(root.join("Client/Content/SD/settings.txt"))?,
        b"keep"
    );
    assert!(!root.join("Client/Content/HD").exists());
    assert!(!root.join("Client/Content/SD/old.pak").exists());
    assert_eq!(
        fs::read(root.join("Client/Content/SD/changed.pak"))?,
        b"new"
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(version)?)?["extra"],
        42
    );
    Ok(())
}
