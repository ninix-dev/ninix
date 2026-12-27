use super::*;

fn file(f: &mut Fixtures, name: &str, data: &[u8]) -> Result<sophon::Entry> {
    let bytes = zstd::encode_all(data, 1)?;
    let id = format!("voice_{}", hash(data));
    let chunk = sophon::Chunk {
        id: id.clone(),
        md5: hash(data),
        offset: 0,
        size: data.len() as u64,
        compressed: bytes.len() as u64,
        packed_md5: hash(&bytes),
    };
    f.insert(id, bytes);
    Ok(sophon::Entry {
        name: name.into(),
        chunks: vec![chunk],
        size: data.len() as u64,
        md5: hash(data),
        kind: 0,
    })
}

fn service_files(biz: &str, exe: &str) -> Result<Fixtures> {
    let mut f = Fixtures::new();
    let game =
        json!({"id":"test","biz":biz,"display_status":"LAUNCHER_GAME_DISPLAY_STATUS_AVAILABLE"});
    service(&mut f, "getGames", json!({"games":[game]}));
    service(
        &mut f,
        "getGameConfigs",
        json!({"launch_configs":[{"game":game,"exe_file_name":exe,
        "audio_pkg_scan_dir":"Data/lang","default_download_mode":"DOWNLOAD_MODE_CHUNK"}]}),
    );
    let mut main = branch("1.0.0", false);
    let mut list = vec![];
    for (id, lang, path, data) in [
        ("1", "game", exe, "base"),
        ("2", "zh-cn", "Data/cn.pck", "chinese"),
        ("3", "ja-jp", "Data/jp.pck", "japanese"),
    ] {
        if id != "1" {
            main["categories"]
                .as_array_mut()
                .unwrap()
                .push(json!({"category_id":id,"matching_field":lang,
                "type":"CATEGORY_TYPE_AUDIO","scenarios":["CATEGORY_SCENARIO_FULL"]}));
        }
        let files = vec![
            file(&mut f, path, data.as_bytes())?,
            file(&mut f, "Data/shared.bin", b"sfx")?,
        ];
        let raw = sophon::Manifest { files }.encode_to_vec();
        let packed = zstd::encode_all(&raw[..], 1)?;
        let name = format!("manifest_{id}");
        let server =
            json!({"compression":1,"encryption":0,"url_prefix":"https://test.invalid/chunks"});
        list.push(json!({"category_id":id,"manifest_download":server,"chunk_download":server,
            "manifest":{"id":name,"compressed_size":packed.len(),"uncompressed_size":raw.len(),"checksum":hash(&raw)},
            "stats":{"compressed_size":"19","uncompressed_size":"32"}}));
        f.insert(name, packed);
    }
    service(
        &mut f,
        "getGameBranches",
        json!({"game_branches":[{"game":game,"main":main}]}),
    );
    service(&mut f, "getBuild", json!({"tag":"1.0.0","manifests":list}));
    Ok(f)
}

fn setup(root: &Path, biz: &str, exe: &str) -> Result<()> {
    fs::create_dir_all(root.join("Data"))?;
    fs::write(root.join(exe), b"custom exe")?;
    fs::write(
        root.join("config.ini"),
        format!(
            "[General]\ngame_biz={biz}\ngame_version=1.0.0\nchannel=1\nsub_channel=1\npredownload=old\n"
        ),
    )?;
    fs::write(root.join("Data/lang"), "Chinese\r\n")?;
    fs::write(root.join("Data/cn.pck"), "chinese")?;
    fs::write(root.join("Data/shared.bin"), "sfx")?;
    fs::write(root.join("Data/custom.pck"), "personal")?;
    Ok(())
}

fn job(root: &Path, biz: &str, op: Op, target: &str, bit: u8) -> Request {
    Request {
        biz: biz.into(),
        audio: bit,
        ..request(root, op, target)
    }
}

#[test]
fn independent_voice_install_and_removal_keep_shared_and_user_files() -> Result<()> {
    for (biz, exe) in [
        ("hk4e_cn", "YuanShen.exe"),
        ("hk4e_global", "GenshinImpact.exe"),
        ("hkrpg_global", "StarRail.exe"),
        ("nap_cn", "ZenlessZoneZero.exe"),
    ] {
        let tmp = tempdir()?;
        let root = tmp.path();
        setup(root, biz, exe)?;
        let f = service_files(biz, exe)?;
        let perform =
            |op, target: &str, bit| execute(job(root, biz, op, target, bit), offline(f.clone())?);
        let info = perform(Op::VoiceInfo, "", 0)?;
        assert_eq!(info["audio"], 1);
        assert_eq!(info["voices"][0]["local"], 10);
        assert_eq!(info["voices"][1]["bit"], 4);
        let token = info["voice_target"].as_str().unwrap();
        assert!(perform(Op::VoiceRemove, token, 1).is_err());
        assert!(perform(Op::VoiceAdd, "1.0.0@1@stale", 4).is_err());
        assert!(perform(Op::VoiceAdd, token, 8).is_err());
        perform(Op::VoiceAdd, token, 4)?;
        assert_eq!(fs::read(root.join("Data/jp.pck"))?, b"japanese");
        assert_eq!(
            fs::read_to_string(root.join("Data/lang"))?,
            "Chinese\r\nJapanese\r\n"
        );
        assert!(disk::Ini::load(root)?.get("predownload").is_empty());
        assert!(perform(Op::VoiceRemove, token, 4).is_err());
        let info = perform(Op::VoiceInfo, "", 0)?;
        let token = info["voice_target"].as_str().unwrap();
        fs::write(root.join("Data/jp.pck"), b"modified")?;
        assert!(perform(Op::VoiceRemove, token, 4).is_err());
        assert_eq!(fs::read(root.join("Data/jp.pck"))?, b"modified");
        fs::write(root.join("Data/jp.pck"), b"japanese")?;
        perform(Op::VoiceRemove, token, 4)?;
        assert!(!root.join("Data/jp.pck").exists());
        assert_eq!(fs::read_to_string(root.join("Data/lang"))?, "Chinese\r\n");
        assert_eq!(fs::read(root.join("Data/cn.pck"))?, b"chinese");
        assert_eq!(fs::read(root.join("Data/shared.bin"))?, b"sfx");
        assert_eq!(fs::read(root.join("Data/custom.pck"))?, b"personal");
        assert_eq!(fs::read(root.join(exe))?, b"custom exe");
        assert!(!root.join(install_state::UPDATE).exists());
    }
    Ok(())
}

#[test]
fn voice_add_restores_missing_shared_files_without_overwriting_existing_files() -> Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path();
    let biz = "nap_global";
    setup(root, biz, "ZenlessZoneZero.exe")?;
    let f = service_files(biz, "ZenlessZoneZero.exe")?;
    let info = execute(job(root, biz, Op::VoiceInfo, "", 0), offline(f.clone())?)?;
    let token = info["voice_target"].as_str().unwrap();
    let add = || job(root, biz, Op::VoiceAdd, token, 4);
    let shared = root.join("Data/shared.bin");
    fs::write(&shared, b"custom")?;
    assert!(execute(add(), offline(f.clone())?).is_err());
    assert_eq!(fs::read(&shared)?, b"custom");
    assert!(!root.join("Data/jp.pck").exists());
    fs::remove_file(&shared)?;
    execute(add(), offline(f)?)?;
    assert_eq!(fs::read(shared)?, b"sfx");
    assert_eq!(fs::read(root.join("Data/jp.pck"))?, b"japanese");
    Ok(())
}

#[test]
fn voice_checks_process_and_resumes_interrupted_removal() -> Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path();
    let biz = "hkrpg_cn";
    setup(root, biz, "StarRail.exe")?;
    let mut f = service_files(biz, "StarRail.exe")?;
    fs::write(root.join("Data/lang"), "Chinese\r\nJapanese\r\n")?;
    let info = execute(job(root, biz, Op::VoiceInfo, "", 0), offline(f.clone())?)?;
    let token = info["voice_target"].as_str().unwrap();
    let remove = || job(root, biz, Op::VoiceRemove, token, 4);
    let marker = root.join(install_state::UPDATE);
    fs::write(&marker, "1.0.0")?;
    assert!(execute(remove(), offline(f.clone())?).is_err());
    fs::write(&marker, format!("voice/{token}/4"))?;
    f.insert("game_running".into(), Vec::new());
    assert!(execute(remove(), offline(f.clone())?).is_err());
    f.remove("game_running");
    execute(remove(), offline(f)?)?;
    assert_eq!(fs::read_to_string(root.join("Data/lang"))?, "Chinese\r\n");
    assert!(!marker.exists());
    Ok(())
}
