use super::*;
use prost::Message;
use std::{collections::HashMap, fs, io::Cursor, path::Path};
use tempfile::tempdir;

fn worker() -> Result<Run> {
    Run::new(Arc::new(AtomicBool::new(false)))
}
fn request(root: &Path, op: Op, target: &str) -> Request {
    Request {
        path: root.into(),
        op,
        biz: "hyg_cn".into(),
        audio: 5,
        fresh: op == Op::Install,
        target: target.into(),
    }
}

#[test]
fn containment_and_cancellation() -> Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path();
    for p in [
        "../save",
        "data\\..\\system",
        "/root",
        "D:/Windows",
        "game:other",
        ".. ",
        "file.",
        "AUX.dll",
        "con",
        "config.ini",
        ".ninix-lock",
        "\\\\server\\share",
        "a//b",
    ] {
        assert!(disk::child(root, p).is_err(), "accepted {p}");
    }
    let path = disk::child(root, "中文/new.pck")?;
    disk::commit(&path, b"old", &worker()?)?;
    let cancelled = Run::new(Arc::new(AtomicBool::new(true)))?;
    assert!(disk::commit(&path, b"bad", &cancelled).is_err());
    assert_eq!(fs::read(path)?, b"old");
    let lock = disk::lock(root, "ninix-not-running-test.exe", &worker()?)?;
    assert!(disk::lock(root, "ninix-not-running-test.exe", &worker()?).is_err());
    drop(lock);
    assert!(!root.join(".ninix-lock").exists());
    Ok(())
}

#[test]
fn hdiff_zstd_and_literal_runs() -> Result<()> {
    // 两段覆盖，第二段向后引用源文件。新增三个字节，游程加法使用模 256。
    let mut patch = b"HDIFF13&zstd\0".to_vec();
    let parts = [
        &[1, 1, 2, 0x83, 1, 1][..],
        &[0, 0x81, 0, 0x40, 0],
        &[1],
        &b"XYZ"[..],
    ];
    patch.extend([6, 3, 2]);
    let mut data = Vec::new();
    for bytes in parts {
        let packed = zstd::encode_all(bytes, 1)?;
        patch.extend([bytes.len() as u8, packed.len() as u8]);
        data.extend(packed);
    }
    patch.extend(data);
    let mut out = vec![];
    hdiff::apply(&patch, &mut Cursor::new(b"ABC"), 3, &mut out, 6, &worker()?)?;
    assert_eq!(out, b"XCDY@Z");
    patch.pop();
    assert!(
        hdiff::apply(
            &patch,
            &mut Cursor::new(b"ABC"),
            3,
            &mut vec![],
            6,
            &worker()?
        )
        .is_err()
    );
    Ok(())
}
#[test]
fn preference_round_trip_and_corruption() -> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("DownloadPref");
    let value = json!({"scriptVersion":"7.3.0","resCategoryStatusDict":{"3":1},"extra":true});
    let mut bytes = hot::pref::encode(&value)?;
    fs::write(&path, &bytes)?;
    assert_eq!(hot::pref::read(&path)?, value);
    bytes[3] ^= 1;
    fs::write(&path, bytes)?;
    assert!(hot::pref::read(&path).is_err());
    Ok(())
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", md5::compute(bytes))
}
type Fixtures = HashMap<String, Vec<u8>>;
fn service(f: &mut Fixtures, key: &str, data: Value) {
    f.insert(
        key.into(),
        serde_json::to_vec(&json!({"retcode":0,"data":data})).unwrap(),
    );
}
fn branch(version: &str, patch: bool) -> Value {
    json!({"tag":version,"branch":"main","package_id":"sample","password":"fixture","diff_tags":if patch{vec!["1.0.0"]}else{vec![]},
        "categories":[{"type":"CATEGORY_TYPE_RESOURCE","category_id":"1","matching_field":"game","scenarios":["CATEGORY_SCENARIO_FULL"]}]})
}
fn manifest(f: &mut Fixtures, version: &str, bytes: &[u8], patch: bool) -> Result<()> {
    let packed = zstd::encode_all(bytes, 1)?;
    let id = if patch { "patch_list" } else { "chunks_list" };
    let endpoint =
        json!({"compression":1,"encryption":0,"url_prefix":"https://test.invalid/chunks"});
    let spec = json!({"tag":version,"manifests":[{"category_id":"1","manifest_download":endpoint,"chunk_download":endpoint,"diff_download":endpoint,
        "manifest":{"id":id,"compressed_size":packed.len(),"uncompressed_size":bytes.len(),"checksum":hash(bytes)},
        "stats":{"compressed_size":"16","uncompressed_size":"32"}}]});
    f.insert(id.into(), packed);
    service(f, if patch { "getPatchBuild" } else { "getBuild" }, spec);
    Ok(())
}
fn sample(ver: &str, data: &[u8]) -> Result<Fixtures> {
    let mut f = Fixtures::new();
    let game = json!({"id":"product","biz":"hyg_cn","display_status":"LAUNCHER_GAME_DISPLAY_STATUS_AVAILABLE"});
    service(&mut f, "getGames", json!({"games":[game]}));
    service(
        &mut f,
        "getGameConfigs",
        json!({"launch_configs":[{"game":game,"exe_file_name":"PetitPlanet.exe",
         "audio_pkg_scan_dir":"Data/voice","default_download_mode":"DOWNLOAD_MODE_CHUNK","enable_scenario_pkg":true,"local_scenario_config_path":"Data/kbase"}]}),
    );
    let pre = if ver == "1.0.0" {
        branch("2.0.0", true)
    } else {
        Value::Null
    };
    service(
        &mut f,
        "getGameBranches",
        json!({"game_branches":[{"game":game,"main":branch(ver,ver=="2.0.0"),"pre_download":pre}]}),
    );
    for (name, key) in [
        ("getWPFPackages", "wpf_packages"),
        ("getGameChannelSDKs", "game_channel_sdks"),
        ("getGamePlugins", "plugin_releases"),
        ("getGameDeprecatedFileConfigs", "deprecated_file_configs"),
    ] {
        service(&mut f, name, json!({key:[]}));
    }
    let packed = zstd::encode_all(data, 1)?;
    let c = sophon::Chunk {
        id: "chunk_a".into(),
        md5: hash(data),
        offset: 0,
        compressed: packed.len() as u64,
        size: data.len() as u64,
        packed_md5: hash(&packed),
    };
    f.insert(c.id.clone(), packed);
    let file = sophon::Entry {
        name: "PetitPlanet.exe".into(),
        chunks: vec![c],
        size: data.len() as u64,
        md5: hash(data),
        kind: 0,
    };
    manifest(
        &mut f,
        ver,
        &sophon::Manifest { files: vec![file] }.encode_to_vec(),
        false,
    )?;
    let future = b"new";
    let delta = sophon::Diff {
        id: "diff_a".into(),
        size: 5,
        len: 3,
        offset: 2,
        md5: hash(b"__new"),
        ..Default::default()
    };
    let patch = sophon::Patch {
        name: "PetitPlanet.exe".into(),
        size: 3,
        md5: hash(future),
        diffs: vec![sophon::Delta {
            tag: "1.0.0".into(),
            data: Some(delta),
        }],
    };
    f.insert("diff_a".into(), b"__new".to_vec());
    manifest(
        &mut f,
        "2.0.0",
        &sophon::Patches {
            files: vec![patch],
            ..Default::default()
        }
        .encode_to_vec(),
        true,
    )?;
    Ok(f)
}

fn offline(data: Fixtures) -> Result<Run> {
    let mut run = worker()?;
    run.fixtures = Some(data);
    Ok(run)
}
#[test]
fn full_install_preload_and_update_without_downloading_twice() -> Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path().join("测试");
    let mut files = sample("1.0.0", b"old")?;
    let mut archive = zip::ZipWriter::new(Cursor::new(vec![]));
    archive.start_file("plugin/init.txt", zip::write::SimpleFileOptions::default())?;
    archive.write_all(b"text")?;
    let zip = archive.finish()?.into_inner();
    service(
        &mut files,
        "getGamePlugins",
        json!({"plugin_releases":[{"game":{"id":"product"},"plugins":[
        {"plugin_id":"TeSt","version":"1.2","plugin_pkg":{"url":"https://test.invalid/plugin","md5":hash(&zip),"size":zip.len(),"command":"unused"}}]}]}),
    );
    files.insert("plugin".into(), zip);
    let info = execute(
        request(&root, Op::Install, "1.0.0"),
        offline(files.clone())?,
    )?;
    assert_eq!(info["kind"], "done");
    assert_eq!(fs::read(root.join("PetitPlanet.exe"))?, b"old");
    assert_eq!(fs::read(root.join("plugin/init.txt"))?, b"text");
    assert_eq!(
        fs::read(root.join("Data/voice"))?,
        b"Chinese\r\nJapanese\r\n"
    );
    assert!(!root.join(".ninix-install").exists());
    fs::write(root.join("preserve.txt"), "user")?;
    let info = execute(request(&root, Op::Info, ""), offline(files.clone())?)?;
    assert_eq!(info["pre"], "2.0.0");
    assert_eq!(info["bytes"], 5);
    assert_eq!(info["disk"], 5);
    assert!(!root.join("ldiff").exists());
    execute(request(&root, Op::Pre, "2.0.0"), offline(files.clone())?)?;
    assert_eq!(fs::read(root.join("PetitPlanet.exe"))?, b"old");
    let patch = root.join("ldiff/diff_a");
    assert_eq!(fs::read(&patch)?, b"__new");
    // 模拟用户清理补丁，旧的完成标记不能把缺失的资源算作已下载。
    fs::remove_file(&patch)?;
    let missing = execute(request(&root, Op::Info, ""), offline(files.clone())?)?;
    assert_eq!(missing["cached"], false);
    assert_eq!(missing["disk"], 5);
    execute(request(&root, Op::Pre, "2.0.0"), offline(files.clone())?)?;
    let info = execute(request(&root, Op::Info, ""), offline(files)?)?;
    assert_eq!(info["cached"], true);
    assert_eq!(info["disk"], 0);
    assert_eq!(info["audio"], 5);
    let mut new = sample("2.0.0", b"new")?;
    new.remove("diff_a");
    new.remove("chunk_a");
    execute(request(&root, Op::Update, "2.0.0"), offline(new)?)?;
    let ini = disk::Ini::load(&root)?;
    assert_eq!(ini.get("game_version"), "2.0.0");
    assert_eq!(ini.get("plugin_test_version"), "1.2");
    assert!(fs::read_to_string(root.join("config.ini"))?.contains("plugin_TeSt_version=1.2"));
    assert_eq!(ini.get("predownload"), "");
    assert_eq!(fs::read(root.join("PetitPlanet.exe"))?, b"new");
    assert_eq!(fs::read(root.join("preserve.txt"))?, b"user");
    assert!(!root.join("ldiff/diff_a").exists());
    Ok(())
}

#[test]
fn corrupted_chunk_never_commits_config() -> Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path();
    let mut files = sample("1.0.0", b"good")?;
    files.insert("chunk_a".into(), b"bad".to_vec());
    assert!(execute(request(root, Op::Install, "1.0.0"), offline(files)?).is_err());
    assert!(root.join(".ninix-install").is_file());
    for name in ["config.ini", "PetitPlanet.exe", ".ninix-lock"] {
        assert!(!root.join(name).exists());
    }
    execute(
        request(root, Op::Install, "1.0.0"),
        offline(sample("1.0.0", b"good")?)?,
    )?;
    assert_eq!(fs::read(root.join("PetitPlanet.exe"))?, b"good");
    Ok(())
}

#[test]
#[ignore = "联网只查询原神资源版本，使用临时目录，不读游戏账号"]
fn dispatch_version() -> Result<()> {
    let tmp = tempdir()?;
    let mut req = request(tmp.path(), Op::Info, "");
    req.biz = "hk4e_cn".into();
    let run = worker()?;
    let game = api::Game::get(
        &run,
        &req,
        &mut disk::Ini::load(tmp.path())?,
        "YuanShen.exe",
    )?;
    let region = hot::dispatch::query(&game, &run, "CNRELWin")?;
    assert!(region.res.is_some());
    assert!(region.resources.starts_with("https://"));
    Ok(())
}

#[test]
fn downloads_resume_and_recover_from_bad_prefix() -> Result<()> {
    let tmp = tempdir()?;
    let dest = tmp.path().join("work.zip");
    let contents = b"the complete archive".to_vec();
    let digest = hash(&contents);
    let prefix = dest.with_file_name(format!(
        ".ninix-{:x}-{digest}.part",
        md5::compute(dest.to_string_lossy().as_bytes())
    ));
    let run = offline(HashMap::from([("archive".into(), contents.clone())]))?;
    for start in [b"the".as_slice(), b"bad"] {
        fs::write(&dest, b"unmodified")?;
        fs::write(&prefix, start)?;
        assets::fetch_file(
            &run,
            "https://test.invalid/archive",
            &dest,
            contents.len() as u64,
            &digest,
        )?;
        assert_eq!(fs::read(&dest)?, contents);
        assert!(!prefix.exists());
    }
    Ok(())
}

#[test]
fn validate_all_archive_names_before_extracting() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("new");
    let mut data = sample("1.0.0", b"old")?;
    let mut archive = zip::ZipWriter::new(Cursor::new(vec![]));
    for path in ["first.bin", "config.ini"] {
        archive.start_file(path, zip::write::SimpleFileOptions::default())?;
        archive.write_all(b"test")?;
    }
    let bytes = archive.finish()?.into_inner();
    service(
        &mut data,
        "getWPFPackages",
        json!({"wpf_packages":[{"game":{"id":"product"},
          "wpf_package":{"version":"2.0","url":"https://test.invalid/a","size":bytes.len(),"md5":hash(&bytes)}}]}),
    );
    data.insert("a".into(), bytes);
    let err = execute(request(&root, Op::Install, "1.0.0"), offline(data)?).unwrap_err();
    assert!(err.to_string().contains("路径"), "{err}");
    assert!(!root.join("first.bin").exists());
    assert!(!root.join("config.ini").exists());
    Ok(())
}
