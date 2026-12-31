use super::*;
use prost::Message;
use std::{collections::HashMap, fs, io::Cursor, path::Path};
use tempfile::tempdir;

mod kuro;
mod voice;

fn worker() -> Result<Run> {
    Run::new(Arc::new(AtomicBool::new(false)))
}
fn request(root: &Path, op: Op, target: &str) -> Request {
    Request {
        threads: 0,
        metered: false,
        check_hot: false,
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
        ".ninix-update",
        ".ninix-install",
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
fn hot_checks_are_optional_read_only_and_follow_game_and_plugin_updates() -> Result<()> {
    for (biz, exe, channel) in [
        ("hk4e_cn", "YuanShen.exe", "CNRELWin"),
        ("hk4e_global", "GenshinImpact.exe", "OSRELWin"),
    ] {
        let tmp = tempdir()?;
        let root = tmp.path();
        let data = root.join(format!("{}_Data", exe.trim_end_matches(".exe")));
        let streaming = data.join("StreamingAssets");
        fs::create_dir_all(&streaming)?;
        fs::write(streaming.join("res_versions_streaming"), [])?;
        fs::write(root.join(exe), [])?;
        let ini =
            format!("[General]\ngame_biz={biz}\nchannel=1\nsub_channel=1\ngame_version=7.3.0\n");
        fs::write(root.join("config.ini"), &ini)?;
        let mut files = Fixtures::new();
        let game = json!({"id":"product","biz":biz,"display_status":"LAUNCHER_GAME_DISPLAY_STATUS_AVAILABLE"});
        service(&mut files, "getGames", json!({"games":[game]}));
        service(
            &mut files,
            "getGameConfigs",
            json!({"launch_configs":[{"game":game,
            "exe_file_name":exe,"default_download_mode":"DOWNLOAD_MODE_CHUNK"}]}),
        );
        service(
            &mut files,
            "getGameBranches",
            json!({"game_branches":[{"game":game,"main":branch("7.3.0",false)}]}),
        );
        service(&mut files, "getGamePlugins", json!({"plugin_releases":[]}));
        let inspect = |files: &Fixtures, check_hot: bool, op| {
            let mut req = request(root, op, "");
            req.biz = biz.into();
            req.check_hot = check_hot;
            execute(req, offline(files.clone())?)
        };
        assert_eq!(inspect(&files, false, Op::Info)?["hot_check_failed"], false);
        assert_eq!(
            inspect(&files, true, Op::RepairInfo)?["hot_check_failed"],
            false
        );
        let unavailable = inspect(&files, true, Op::Info)?;
        assert_eq!(unavailable["latest"], "7.3.0");
        assert_eq!(unavailable["hot_check_failed"], true);
        assert_eq!(unavailable["hot_update"], false);
        files.insert(
            channel.into(),
            hot::dispatch::Region {
                resources: "https://test.invalid/res".into(),
                data: "https://test.invalid/data".into(),
                res: Some(hot::dispatch::Version {
                    version: 4,
                    branch: "main".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }
            .encode_to_vec(),
        );
        files.insert("base_revision".into(), b"3 audio".to_vec());
        files.insert(
            "patch_node_versions".into(),
            br#"{"branch":"main","revision":8}"#.to_vec(),
        );
        assert_eq!(inspect(&files, false, Op::Info)?["hot_update"], false);
        files.insert("game_running".into(), vec![]);
        assert_eq!(inspect(&files, true, Op::Info)?["hot_update"], false);
        files.remove("game_running");
        assert_eq!(inspect(&files, true, Op::Info)?["hot_update"], true);
        assert!(!data.join("Persistent").exists());
        let mut approved = files.clone();
        approved.insert("res_versions_external".into(), vec![]);
        approved.insert("data_versions".into(), vec![]);
        let mut update = request(root, Op::Hot, "7.3.0");
        update.biz = biz.into();
        assert_eq!(execute(update, offline(approved)?)?["kind"], "done");
        assert_eq!(
            fs::read_to_string(data.join("Persistent/ChannelName"))?,
            channel
        );
        let current = inspect(&files, true, Op::Info)?;
        assert_eq!(current["hot_update"], false);
        assert_eq!(current["hot_check_failed"], false);
        fs::write(data.join("Persistent/PatchDone"), "7")?;
        assert_eq!(inspect(&files, true, Op::Info)?["hot_update"], true);
        service(
            &mut files,
            "getGamePlugins",
            json!({"plugin_releases":[{"game":game,
            "plugins":[{"plugin_id":"test","version":"1","plugin_pkg":{
                "url":"https://test.invalid/test","md5":hash(b"x"),"size":1}}]}]}),
        );
        let plugin = inspect(&files, true, Op::Info)?;
        assert_eq!(plugin["plugin_update"], true);
        assert_eq!(plugin["hot_update"], false);
        service(
            &mut files,
            "getGameBranches",
            json!({"game_branches":[{"game":game,"main":branch("7.4.0",false)}]}),
        );
        let newer = inspect(&files, true, Op::Info)?;
        assert_eq!(newer["latest"], "7.4.0");
        assert_eq!(newer["plugin_update"], false);
        assert_eq!(newer["hot_update"], false);
        assert_eq!(fs::read_to_string(root.join("config.ini"))?, ini);
        assert_eq!(fs::read_to_string(data.join("Persistent/PatchDone"))?, "7");
        assert!(!root.join(install_state::LOCK).exists());
    }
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

#[test]
fn interrupted_update_stays_blocked_until_config_is_committed() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let temp = tempdir()?;
    let root = temp.path();
    let guard = root.join(install_state::UPDATE);
    let old = sample("1.0.0", b"old")?;
    let new = sample("2.0.0", b"new")?;
    execute(request(root, Op::Install, "1.0.0"), offline(old.clone())?)?;
    execute(request(root, Op::Pre, "2.0.0"), offline(old.clone())?)?;
    assert!(!guard.exists());

    // 补丁已写入，但模拟其他进程占用版本文件。错误退出应释放临时锁，保留更新标记。
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(root.join("config.ini"))?;
    let update = || execute(request(root, Op::Update, "2.0.0"), offline(new.clone())?);
    let err = update().unwrap_err();
    assert!(err.to_string().contains("config.ini"), "{err}");
    assert_eq!(fs::read(root.join("PetitPlanet.exe"))?, b"new");
    assert_eq!(disk::Ini::load(root)?.get("game_version"), "1.0.0");
    assert!(!root.join(install_state::LOCK).exists());
    assert_eq!(fs::read_to_string(&guard)?, "2.0.0");
    drop(lock);

    for op in [Op::Info, Op::RepairInfo] {
        execute(request(root, op, ""), offline(new.clone())?)?;
    }
    execute(request(root, Op::Pre, "2.0.0"), offline(old)?)?;
    assert!(guard.is_file());
    assert_eq!(update()?["kind"], "done");
    assert_eq!(disk::Ini::load(root)?.get("game_version"), "2.0.0");
    assert!(!guard.exists());
    Ok(())
}

#[test]
fn cannot_replace_game_files_without_update_marker() -> Result<()> {
    let temp = tempdir()?;
    let root = temp.path();
    execute(
        request(root, Op::Install, "1.0.0"),
        offline(sample("1.0.0", b"old")?)?,
    )?;
    fs::create_dir(root.join(install_state::UPDATE))?;
    let update = execute(
        request(root, Op::Update, "2.0.0"),
        offline(sample("2.0.0", b"new")?)?,
    );
    assert!(update.is_err());
    assert_eq!(fs::read(root.join("PetitPlanet.exe"))?, b"old");
    assert_eq!(disk::Ini::load(root)?.get("game_version"), "1.0.0");
    Ok(())
}

#[test]
fn repair_checks_published_files_preserves_preload_and_never_downgrades() -> Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path();
    let mut files = sample("1.0.0", b"valid")?;
    execute(request(root, Op::Install, "1.0.0"), offline(files.clone())?)?;
    execute(request(root, Op::Pre, "2.0.0"), offline(files.clone())?)?;
    let exe = root.join("PetitPlanet.exe");
    let mut marker = fs::read(root.join("config.ini"))?;
    marker.extend_from_slice(b"; keep comments\r\n");
    fs::write(root.join("config.ini"), &marker)?;
    let chunk = files.remove("chunk_a").unwrap();
    let repair = |f| execute(request(root, Op::Repair, "1.0.0"), offline(f)?);
    assert_eq!(repair(files.clone())?["repaired"], 0);
    fs::write(&exe, b"wrong")?;
    assert!(repair(files.clone()).is_err());
    assert!(root.join(install_state::UPDATE).is_file());
    assert_eq!(fs::read(&exe)?, b"wrong");
    files.insert("chunk_a".into(), chunk);
    assert_eq!(repair(files.clone())?["repaired"], 1);
    assert!(!root.join(install_state::UPDATE).exists());
    assert_eq!(fs::read(&exe)?, b"valid");
    fs::remove_file(&exe)?;
    assert_eq!(
        execute(request(root, Op::RepairInfo, ""), offline(files.clone())?)?["local"],
        "1.0.0"
    );
    assert_eq!(repair(files)?["repaired"], 1);
    assert_eq!(fs::read(&exe)?, b"valid");
    assert_eq!(fs::read(root.join("config.ini"))?, marker);
    assert!(root.join("ldiff/diff_a").is_file());
    assert!(repair(sample("2.0.0", b"new")?).is_err());
    assert_eq!(fs::read(&exe)?, b"valid");
    Ok(())
}

#[test]
fn repair_only_adds_voice_packs_after_success() -> Result<()> {
    let temp = tempdir()?;
    let root = temp.path();
    let files = sample("1.0.0", b"valid")?;
    execute(request(root, Op::Install, "1.0.0"), offline(files.clone())?)?;
    execute(request(root, Op::Pre, "2.0.0"), offline(files.clone())?)?;
    let repair = |data| {
        let mut job = request(root, Op::Repair, "1.0.0");
        // 即使任务只带新增语音，也不能丢失检测到的已有语音。
        job.audio = 2;
        execute(job, offline(data)?)
    };
    let check = || execute(request(root, Op::RepairInfo, ""), offline(files.clone())?);
    fs::write(root.join("PetitPlanet.exe"), b"broken")?;
    let mut missing = files.clone();
    missing.remove("chunk_a");
    assert!(repair(missing).is_err());
    assert_eq!(check()?["audio"], 5);
    assert!(!disk::Ini::load(root)?.get("predownload").is_empty());
    repair(files.clone())?;
    assert_eq!(check()?["audio"], 7);
    assert!(disk::Ini::load(root)?.get("predownload").is_empty());
    assert!(root.join("ldiff/diff_a").is_file());
    Ok(())
}

fn plugin_fixture(
    files: &mut Fixtures,
    name: &str,
    contents: &[u8],
    expected: Option<&[u8]>,
) -> Result<()> {
    let mut archive = zip::ZipWriter::new(Cursor::new(vec![]));
    archive.start_file(name, zip::write::SimpleFileOptions::default())?;
    archive.write_all(contents)?;
    let zip = archive.finish()?.into_inner();
    let validation = expected.map(|data| {
        json!([{"path":name,"md5":hash(data),"size":data.len().to_string()}]).to_string()
    });
    service(
        files,
        "getGamePlugins",
        json!({"plugin_releases":[{"game":{"id":"product","biz":"hyg_cn"},"plugins":[
            {"plugin_pkg":{"url":"https://test.invalid/dxsetup.zip"}},
            {"plugin_id":"TeSt","version":"2.0","plugin_pkg":{"url":"https://test.invalid/plugin","md5":hash(&zip),
              "size":zip.len().to_string(),"decompressed_size":contents.len(),"validation":validation,"command":"unused"}}
        ]}]}),
    );
    files.insert("plugin".into(), zip);
    Ok(())
}

#[test]
fn plugins_are_checked_and_updated_without_game_packages() -> Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path();
    let mut f = sample("1.0.0", b"old")?;
    let run = |op, target: &str, files: &Fixtures| {
        execute(request(root, op, target), offline(files.clone())?)
    };
    run(Op::Install, "1.0.0", &f)?;
    run(Op::Pre, "2.0.0", &f)?;
    let path = "plugin/init.txt";
    let config = root.join("config.ini");
    let original = format!(
        "{}; 保留这一行\r\nplugin_TeSt_version=1.9\r\n[Extra]\r\nsetting = x\r\n",
        fs::read_to_string(&config)?
    );
    fs::write(&config, &original)?;
    plugin_fixture(&mut f, path, b"hello", Some(b"hello"))?;
    let home = run(Op::Info, "", &f)?;
    assert_eq!(home["plugin_update"], true);
    assert_eq!(home["cached"], true);
    f.retain(|k, _| {
        matches!(
            k.as_str(),
            "getGames" | "getGameConfigs" | "getGamePlugins" | "plugin"
        )
    });
    let info = run(Op::PluginInfo, "", &f)?;
    assert_eq!(
        info["plugins"],
        json!([{"id":"TeSt","local":"1.9","version":"2.0","bytes":f["plugin"].len()}])
    );
    assert_eq!(info["disk"], f["plugin"].len() + 5);
    let target = info["plugin_target"].as_str().unwrap();
    assert!(!root.join(path).exists());
    assert_eq!(fs::read_to_string(&config)?, original);
    let mut changed = f.clone();
    plugin_fixture(&mut changed, path, b"changed", None)?;
    assert!(run(Op::Plugin, target, &changed).is_err());
    assert!(!root.join(path).exists());
    assert_eq!(run(Op::Plugin, target, &f)?["kind"], "done");
    assert_eq!(fs::read(root.join(path))?, b"hello");
    assert_eq!(fs::read(root.join("PetitPlanet.exe"))?, b"old");
    assert_eq!(
        fs::read_to_string(&config)?,
        original.replace("version=1.9", "version=2.0")
    );
    assert_eq!(run(Op::PluginInfo, "", &f)?["plugins"], json!([]));
    // 手动检查会核对同版本文件，缺少校验列表时只比较已记录的版本。
    fs::write(root.join(path), b"wrong")?;
    let damaged = run(Op::PluginInfo, "", &f)?;
    assert_eq!(damaged["plugin_update"], true);
    run(Op::Plugin, damaged["plugin_target"].as_str().unwrap(), &f)?;
    assert_eq!(fs::read(root.join(path))?, b"hello");
    assert_eq!(run(Op::PluginInfo, "", &changed)?["plugin_update"], false);
    Ok(())
}

#[test]
fn rejected_plugins_keep_original_files_and_version() -> Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path();
    let mut files = sample("1.0.0", b"game")?;
    execute(request(root, Op::Install, "1.0.0"), offline(files.clone())?)?;
    let config = root.join("config.ini");
    let original = fs::read(&config)?;
    fs::write(root.join("old.txt"), b"original")?;
    for path in ["old.txt", "PetitPlanet.exe", "../outside.txt", "config.ini"] {
        plugin_fixture(
            &mut files,
            path,
            b"bad",
            (path == "old.txt").then_some(b"ok"),
        )?;
        let info = execute(request(root, Op::PluginInfo, ""), offline(files.clone())?)?;
        let job = request(root, Op::Plugin, info["plugin_target"].as_str().unwrap());
        assert!(execute(job, offline(files.clone())?).is_err());
        assert_eq!(fs::read(root.join("old.txt"))?, b"original");
        assert_eq!(fs::read(root.join("PetitPlanet.exe"))?, b"game");
        assert_eq!(fs::read(&config)?, original);
    }
    // 首页的可选插件接口异常不会吞掉游戏版本和预下载结果。
    service(
        &mut files,
        "getGamePlugins",
        json!({"plugin_releases":false}),
    );
    assert!(execute(request(root, Op::PluginInfo, ""), offline(files.clone())?).is_err());
    let home = execute(request(root, Op::Info, ""), offline(files)?)?;
    assert_eq!(home["pre"], "2.0.0");
    assert_eq!(home["plugin_update"], false);
    Ok(())
}

#[test]
fn locked_config_rolls_back_published_plugins() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
    let temp = tempdir()?;
    let root = temp.path();
    let mut files = sample("1.0.0", b"game")?;
    execute(request(root, Op::Install, "1.0.0"), offline(files.clone())?)?;
    let config = root.join("config.ini");
    let original = fs::read(&config)?;
    fs::write(root.join("existing.txt"), b"old")?;
    plugin_fixture(&mut files, "existing.txt", b"new", Some(b"new"))?;
    let info = execute(request(root, Op::PluginInfo, ""), offline(files.clone())?)?;
    let target = info["plugin_target"].as_str().unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&config)?;
    let err = execute(request(root, Op::Plugin, target), offline(files.clone())?).unwrap_err();
    assert!(err.to_string().contains("config.ini"), "{err}");
    assert_eq!(fs::read(root.join("existing.txt"))?, b"old");
    assert_eq!(fs::read(&config)?, original);
    drop(lock);
    execute(request(root, Op::Plugin, target), offline(files)?)?;
    assert_eq!(fs::read(root.join("existing.txt"))?, b"new");
    Ok(())
}

#[test]
fn space_failure_reports_required_bytes_for_the_queue() -> Result<()> {
    disk::require_space(512, 512)?;
    let err = disk::require_space(511, 512).unwrap_err();
    assert_eq!(err.downcast_ref::<disk::SpaceNeeded>().unwrap().0, 512);
    Ok(())
}
