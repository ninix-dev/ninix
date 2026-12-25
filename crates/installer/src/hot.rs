//! 原神 Persistent 热更新。先校验资源，再提交清单与版本标记。
pub(super) mod dispatch;
pub(super) mod pref;
use super::*;
use api::{Game, text};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    path::Path,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    remote_name: String,
    local_name: Option<String>,
    #[serde(default)]
    category: u32,
    #[serde(default)]
    is_patch: bool,
    file_size: u64,
    md5: String,
}
fn relative(name: &str) -> Result<String> {
    if name == "../svc_catalog" {
        return Ok("svc_catalog".into());
    }
    ensure!(
        !name.is_empty()
            && !name
                .split(['/', '\\'])
                .any(|p| matches!(p, "." | ".." | "")),
        "热更新路径无效"
    );
    Ok(if name.ends_with(".pck") {
        format!("AudioAssets/{name}")
    } else if name.ends_with(".blk") || name.ends_with("svc_catalog") {
        format!("AssetBundles/{name}")
    } else if name.ends_with(".usm") || name.ends_with(".cuepoint") {
        format!("VideoAssets/{name}")
    } else {
        name.to_owned()
    })
}
impl Item {
    fn name(&self) -> Result<String> {
        relative(self.local_name.as_deref().unwrap_or(&self.remote_name))
    }
    fn audio(&self, selected: &str) -> bool {
        let lang = self.remote_name.split('/').next().unwrap_or_default();
        !matches!(lang, "Chinese" | "English(US)" | "Japanese" | "Korean")
            || selected.lines().any(|l| l.trim() == lang)
    }
}
fn state(root: &Path, name: &str) -> Result<String> {
    Ok(disk::small_text(&disk::child(root, name)?)?.unwrap_or_default())
}
fn read_list(root: &Path, name: &str, mut f: impl FnMut(Item) -> Result<()>) -> Result<()> {
    let path = disk::child(root, name)?;
    if path.is_file() {
        for item in serde_json::Deserializer::from_reader(io::BufReader::new(File::open(path)?))
            .into_iter::<Item>()
        {
            f(item?)?;
        }
    }
    Ok(())
}
struct Job {
    path: PathBuf,
    url: String,
    item: Item,
}

struct Local {
    streaming: PathBuf,
    persist: PathBuf,
    hash: String,
    channel: &'static str,
    latest: String,
}

pub(super) struct Update {
    local: Local,
    reset: bool,
    preferences: Value,
    revision: Option<u64>,
    revisions: [(&'static str, String); 5],
    res_url: String,
    audio_url: String,
    data_url: String,
    silence_url: String,
}

/// 只读检查与正式任务共用判断。正式任务持有目录锁后重新检查，不复用首页的结果。
pub(super) fn check(root: &Path, game: &Game, run: &Run) -> Result<Option<Update>> {
    let (folder, channel) = if game.global {
        ("GenshinImpact_Data", "OSRELWin")
    } else {
        ("YuanShen_Data", "CNRELWin")
    };
    let dir = disk::child(root, folder)?;
    let streaming = disk::child(&dir, "StreamingAssets")?;
    let persist = disk::child(&dir, "Persistent")?;
    let base = disk::child(&streaming, "res_versions_streaming")?;
    let hash = disk::digest(&mut File::open(base).context("未找到游戏资源清单")?, run)?;
    let region = dispatch::query(game, run, channel)?;
    prepare(
        Local {
            streaming,
            persist,
            hash,
            channel,
            latest: game.latest()?.to_owned(),
        },
        region,
        run,
    )
}

fn prepare(local: Local, region: dispatch::Region, run: &Run) -> Result<Option<Update>> {
    let persist = &local.persist;
    let res = region.res.context("未找到资源版本")?;
    let res_url = format!(
        "{}/output_{}_{}/client/StandaloneWindows64",
        region.resources, res.version, res.suffix
    );
    let data_url = format!(
        "{}/output_{}_{}/client/General",
        region.data, region.data_version, region.data_suffix
    );
    let silence_url = format!(
        "{}/output_{}_{}/client_silence/General",
        region.data, region.silence_version, region.silence_suffix
    );
    let base = String::from_utf8(run.get(&format!("{res_url}/base_revision"), 2048)?)?;
    let audio = base.split_whitespace().next().context("缺少语音版本")?;
    let audio_url = format!(
        "{}/output_{}/client/StandaloneWindows64",
        region.resources,
        base.trim().replace(' ', "_")
    );
    let patches = run.get(&format!("{res_url}/patch_node_versions"), 8 << 20)?;
    let mut revision = None;
    for node in serde_json::Deserializer::from_slice(&patches).into_iter::<Value>() {
        let node = node?;
        if node["branch"] == res.branch {
            revision = Some(api::number(&node, "revision")?);
            break;
        }
    }
    let pref_path = disk::child(persist, "DownloadPref")?;
    let old = pref::read(&pref_path).ok();
    let reset = old.is_none()
        || !state(persist, "base_res_version_hash")?.eq_ignore_ascii_case(&local.hash);
    let mut preferences = old.unwrap_or_else(|| {
        json!({
            "resCategoryStatusDict": {}, "incrementVerify": true,
            "redownloadUselessAudio": false, "redownloadUselessVideo": false
        })
    });
    let mut changed = reset
        || preferences["scriptVersion"] != local.latest
        || state(persist, "ScriptVersion")? != local.latest
        || state(persist, "ChannelName")? != local.channel;
    if let Some(rev) = revision {
        changed |= state(persist, "PatchDone")?
            .parse::<u64>()
            .ok()
            .is_none_or(|n| n < rev);
    }
    preferences["scriptVersion"] = local.latest.clone().into();
    let status = preferences["resCategoryStatusDict"]
        .as_object_mut()
        .context("资源类别无效")?;
    read_list(&local.streaming, "res_versions_streaming", |i| {
        run.check()?;
        if i.category > 0 {
            for id in [i.category as u64, i.category as u64 + 1_000_000] {
                if !status.contains_key(&id.to_string()) {
                    changed = true;
                    status.insert(id.to_string(), 1.into());
                }
            }
        }
        Ok(())
    })?;
    status.insert("0".into(), 1.into());
    let revisions = [
        ("res_revision", res.version.to_string()),
        ("res_revision_eternal", res.version.to_string()),
        ("audio_revision", audio.to_owned()),
        ("data_revision", region.data_version.to_string()),
        ("silence_revision", region.silence_version.to_string()),
    ];
    for (k, v) in &revisions {
        changed |= state(persist, k)? != *v;
    }
    Ok(changed.then_some(Update {
        local,
        reset,
        preferences,
        revision,
        revisions,
        res_url,
        audio_url,
        data_url,
        silence_url,
    }))
}

pub(super) fn synchronize(update: Update, run: &Run) -> Result<()> {
    let Update {
        local,
        reset,
        preferences,
        revision,
        revisions,
        res_url,
        audio_url,
        data_url,
        silence_url,
    } = update;
    let streaming = &local.streaming;
    let persist = &local.persist;
    let mut embedded = HashMap::new();
    let mut stale = HashSet::new();
    for file in [
        "res_versions_streaming",
        "data_versions_streaming",
        "silence_versions_streaming",
    ] {
        read_list(streaming, file, |i| {
            run.check()?;
            if reset && i.is_patch {
                stale.insert(i.name()?);
            }
            embedded.insert(i.remote_name, (i.file_size, i.md5));
            Ok(())
        })?;
    }
    fs::create_dir_all(persist)?;
    let selected = state(persist, "audio_lang_14")?;
    let mut jobs = HashMap::new();
    let mut manifests = vec![];
    let mut active = HashSet::new();
    run.step("Verifying", 0)?;
    for (name, url, remote) in [
        ("res_versions_persist", &res_url, "res_versions_external"),
        (
            "data_versions_persist",
            &data_url,
            "AssetBundles/data_versions",
        ),
        (
            "silence_data_versions_persist",
            &silence_url,
            "AssetBundles/data_versions",
        ),
    ] {
        let bytes = run.retry(|| run.get(&format!("{url}/{remote}"), 256 << 20))?;
        for item in serde_json::Deserializer::from_slice(&bytes).into_iter::<Item>() {
            run.check()?;
            let item = item?;
            let rel = item.name()?;
            active.insert(rel.to_lowercase());
            if !item.audio(&selected) {
                continue;
            }
            let path = disk::child(persist, &rel)?;
            if !path.exists()
                && embedded
                    .get(&item.remote_name)
                    .is_some_and(|(n, h)| *n == item.file_size && h.eq_ignore_ascii_case(&item.md5))
            {
                continue;
            }
            if disk::matches(&path, item.file_size, &item.md5, run)? {
                continue;
            }
            if disk::matches(
                &disk::child(streaming, &rel)?,
                item.file_size,
                &item.md5,
                run,
            )? {
                disk::remove(&path)?;
                continue;
            }
            let host = if name == "res_versions_persist" && !item.is_patch {
                &audio_url
            } else {
                url
            };
            let remote_path = relative(&item.remote_name)?;
            let url = format!("{host}/{remote_path}");
            jobs.insert(rel.to_lowercase(), Job { path, url, item });
        }
        read_list(persist, name, |i| {
            stale.insert(i.name()?);
            Ok(())
        })?;
        manifests.push((name, bytes));
    }
    let jobs: Vec<_> = jobs.into_values().collect();
    run.step("Downloading", jobs.iter().map(|j| j.item.file_size).sum())?;
    run.parallel(&jobs, |job| {
        let i = &job.item;
        assets::fetch_file(run, &job.url, &job.path, i.file_size, &i.md5)?;
        run.advance(i.file_size)
    })?;
    run.step("Cleaning", 0)?;
    for rel in stale {
        run.check()?;
        if !active.contains(&rel.to_lowercase()) && (rel.contains('/') || rel == "svc_catalog") {
            disk::remove(&disk::child(persist, &rel)?)?;
        }
    }
    if reset {
        for name in [
            "res_versions_remote",
            "data_versions_remote",
            "silence_data_versions_remote",
        ] {
            disk::remove(&disk::child(persist, name)?)?;
        }
        for entry in persist.read_dir()? {
            let entry = entry?;
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with("cache_versions")
                && entry.file_type()?.is_file()
            {
                disk::remove(&entry.path())?;
            }
        }
    }
    let table = disk::child(streaming, "ctable_streaming.dat")?;
    if table.is_file() {
        let path = disk::child(persist, "ctable.dat")?;
        let mut tmp = disk::stage(&path)?;
        io::copy(&mut File::open(table)?, &mut tmp)?;
        disk::publish(tmp, &path, run)?;
    }
    let write = |name: &str, data: &[u8]| disk::commit(&disk::child(persist, name)?, data, run);
    for (name, bytes) in manifests {
        write(name, &bytes)?;
    }
    write("ChannelName", local.channel.as_bytes())?;
    write("ScriptVersion", local.latest.as_bytes())?;
    write("base_res_version_hash", local.hash.as_bytes())?;
    if let Some(rev) = revision {
        write("PatchDone", rev.to_string().as_bytes())?;
    }
    write("DownloadPref", &pref::encode(&preferences)?)?;
    for (key, value) in revisions {
        write(key, value.as_bytes())?;
    }
    Ok(())
}

#[test]
fn synchronizes_selected_audio_and_commits_revisions_last() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let streaming = dir.path().join("StreamingAssets");
    let persist = dir.path().join("Persistent");
    fs::create_dir_all(&streaming)?;
    fs::create_dir_all(&persist)?;
    fs::write(persist.join("audio_lang_14"), b"Chinese\r\n")?;
    let region = dispatch::Region {
        resources: "https://test.invalid/res".into(),
        data: "https://test.invalid/data".into(),
        data_version: 5,
        silence_version: 6,
        data_suffix: "data".into(),
        silence_suffix: "silence".into(),
        res: Some(dispatch::Version {
            version: 4,
            suffix: "suffix".into(),
            branch: "main".into(),
        }),
    };
    let mut run = Run::new(Arc::new(AtomicBool::new(false)))?;
    let item = |name: &str| json!({"remoteName":name,"isPatch":true,"fileSize":3,"category":4,"md5":format!("{:x}",md5::compute(b"abc"))});
    let manifest = format!(
        "{}\n{}\n{}\n",
        item("Chinese/test.pck"),
        item("Japanese/skip.pck"),
        item("../svc_catalog")
    );
    fs::write(
        streaming.join("res_versions_streaming"),
        item("other.blk").to_string(),
    )?;
    fs::write(persist.join("unrelated.tmp"), b"user")?;
    run.fixtures = Some(HashMap::from([
        ("base_revision".into(), b"3 audio".to_vec()),
        (
            "patch_node_versions".into(),
            br#"{"branch":"main","revision":8}"#.to_vec(),
        ),
        ("res_versions_external".into(), manifest.into_bytes()),
        ("data_versions".into(), vec![]),
        ("test.pck".into(), b"bad".to_vec()),
        ("svc_catalog".into(), b"abc".to_vec()),
    ]));
    let inspect = |run: &Run| {
        prepare(
            Local {
                streaming: streaming.clone(),
                persist: persist.clone(),
                hash: "base".into(),
                channel: "CNRELWin",
                latest: "7.3.0".into(),
            },
            region.clone(),
            run,
        )
    };
    let plan = inspect(&run)?.unwrap();
    assert_eq!(persist.read_dir()?.count(), 2);
    assert!(synchronize(plan, &run).is_err());
    assert!(!persist.join("res_revision").exists());
    run.fixtures
        .as_mut()
        .unwrap()
        .insert("test.pck".into(), b"abc".to_vec());
    synchronize(inspect(&run)?.unwrap(), &run)?;
    assert_eq!(state(&persist, "PatchDone")?, "8");
    assert_eq!(state(&persist, "data_revision")?, "5");
    assert_eq!(state(&persist, "res_revision")?, "4");
    assert_eq!(state(&persist, "svc_catalog")?, "abc");
    assert_eq!(state(&persist, "AudioAssets/Chinese/test.pck")?, "abc");
    assert!(!persist.join("AudioAssets/Japanese/skip.pck").exists());
    assert_eq!(state(&persist, "unrelated.tmp")?, "user");
    let prefs = pref::read(&persist.join("DownloadPref"))?;
    assert_eq!(prefs["resCategoryStatusDict"]["1000004"], 1);
    run.fixtures
        .as_mut()
        .unwrap()
        .remove("res_versions_external");
    assert!(inspect(&run)?.is_none());
    for (name, value) in [
        ("PatchDone", "7"),
        ("ChannelName", "OSRELWin"),
        ("ScriptVersion", "7.2.0"),
        ("base_res_version_hash", "old"),
        ("res_revision", "3"),
        ("res_revision_eternal", "3"),
        ("audio_revision", "2"),
        ("data_revision", "4"),
        ("silence_revision", "5"),
    ] {
        let path = persist.join(name);
        let original = fs::read(&path)?;
        fs::write(&path, value)?;
        assert!(inspect(&run)?.is_some(), "{name}");
        assert_eq!(fs::read_to_string(&path)?, value);
        fs::write(path, original)?;
    }
    let mut incomplete = prefs;
    incomplete["resCategoryStatusDict"]
        .as_object_mut()
        .unwrap()
        .remove("1000004");
    let bytes = pref::encode(&incomplete)?;
    fs::write(persist.join("DownloadPref"), &bytes)?;
    assert!(inspect(&run)?.is_some());
    assert_eq!(fs::read(persist.join("DownloadPref"))?, bytes);
    Ok(())
}
