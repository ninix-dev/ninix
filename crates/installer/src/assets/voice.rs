//! 使用当前正式版的官方语言清单，独立增减一种语音。目录名和扩展名不作为删除依据。
use super::*;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use windows_sys::Win32::{Foundation::GENERIC_READ, Storage::FileSystem::*};

fn read_languages(path: &Path) -> Result<u8> {
    let mut mask = 0;
    if let Some(text) = disk::small_text(path)? {
        for line in text
            .trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let i = api::AUDIO
                .iter()
                .position(|a| a.1 == line)
                .context("本地语音记录包含未知语言，已保留原文件")?;
            mask |= 1 << i;
        }
    }
    Ok(mask)
}

fn sizes(group: &[&Value]) -> Result<(u64, u64)> {
    let mut bytes = 0u64;
    let mut disk = 0u64;
    for m in group {
        let stats = &m["stats"];
        bytes = bytes
            .checked_add(api::number(stats, "compressed_size")?)
            .context("下载量异常")?;
        disk = disk
            .checked_add(api::number(stats, "uncompressed_size")?)
            .context("语音包大小异常")?;
    }
    ensure!(disk > 0 && bytes > 0, "语音清单为空");
    Ok((bytes, disk))
}

fn info(
    root: &Path,
    version: &str,
    target: &str,
    groups: &[Vec<&Value>; 4],
    prefs: &Selection,
    run: &Run,
) -> Result<Value> {
    let mut voices = vec![];
    for (i, group) in groups.iter().enumerate() {
        if group.is_empty() {
            continue;
        }
        let bit = 1u8 << i;
        let (bytes, disk) = sizes(group)?;
        let mut local = 0u64;
        if prefs.audio & bit != 0 {
            for t in group_files(run, prefs, group)? {
                run.check()?;
                if t.file.kind == 64 {
                    continue;
                }
                let path = disk::child(root, &t.file.name)?;
                if path.try_exists()? {
                    local = local
                        .checked_add(path.metadata()?.len())
                        .context("语音包大小异常")?;
                }
            }
        }
        voices.push(json!({"bit":bit,"bytes":bytes,"disk":disk,"local":local}));
    }
    ensure!(!voices.is_empty(), "该版本没有可独立管理的语音包");
    Ok(
        json!({"kind":"info","latest":version,"local":version,"pre":"","cached":false,"resume":false,
        "bytes":0,"disk":0,"free":disk::free(root)?,"audio":prefs.audio,"voices":voices,"voice_target":target}),
    )
}

// 卸载时保留其他清单使用的全部路径，安装时仍需校验并补齐共享文件。
fn shared_paths(build: &Value, group: &[&Value], run: &Run) -> Result<HashSet<String>> {
    let others: Vec<_> = api::array(build, "manifests")?
        .iter()
        .filter(|m| !group.contains(m))
        .collect();
    ensure!(!others.is_empty(), "缺少本体清单，无法确认语音归属");
    let mut shared = HashSet::new();
    for (_, manifest) in sophon::load::<Manifest>(run, &others, "chunk_download")? {
        for item in manifest.files {
            shared.insert(key(&item.name));
        }
    }
    Ok(shared)
}

fn voice_files(
    root: &Path,
    group: &[&Value],
    shared: &HashSet<String>,
    prefs: &Selection,
    scan: &Path,
    exe: &str,
    run: &Run,
) -> Result<Vec<Target>> {
    let mut files = Vec::new();
    for t in group_files(run, prefs, group)? {
        if t.file.kind == 64 || shared.contains(&key(&t.file.name)) {
            continue;
        }
        let path = disk::child(root, &t.file.name)?;
        ensure!(
            !path.as_os_str().eq_ignore_ascii_case(scan.as_os_str())
                && !t.file.name.eq_ignore_ascii_case(exe)
                && path.parent() != Some(root),
            "语音清单与游戏主文件冲突"
        );
        files.push(t);
    }
    ensure!(!files.is_empty(), "未找到此语言独有的资源");
    Ok(files)
}

fn add(root: &Path, files: &[Target], run: &Run) -> Result<()> {
    let mut jobs = vec![];
    let mut bytes = 0u64;
    let mut required = 256u64 << 20;
    run.step("Verifying", files.iter().map(|t| t.file.size).sum())?;
    for item in files {
        let f = &item.file;
        let path = disk::child(root, &f.name)?;
        if path.try_exists()? {
            ensure!(
                disk::matches(&path, f.size, &f.md5, run)?,
                "同名文件与官方清单不符，请先核对或修复游戏 · {}",
                f.name
            );
        } else {
            required = required.checked_add(f.size).context("语音包大小异常")?;
            for c in &f.chunks {
                bytes = bytes
                    .checked_add(c.compressed)
                    .context("语音包下载量异常")?;
            }
            jobs.push(item);
        }
        run.advance(f.size)?;
    }
    disk::require_space(disk::free(root)?, required)?;
    run.step("Downloading", bytes)?;
    let index = Index::new();
    run.parallel(&jobs, |t| transfer(root, t, &index, run, true))
}

fn remove(root: &Path, files: &[Target], marker: &Path, signature: &str, run: &Run) -> Result<()> {
    let mut pins = HashMap::new();
    let mut confirmed = vec![];
    run.step("Verifying", files.iter().map(|t| t.file.size).sum())?;
    for item in files {
        run.check()?;
        let f = &item.file;
        let path = disk::child(root, &f.name)?;
        if path.try_exists()? {
            let mut dir = root.to_owned();
            for part in path.strip_prefix(root)?.parent().context("语音路径无效")? {
                dir.push(part);
                if !pins.contains_key(&dir) {
                    pins.insert(dir.clone(), game_files::pin_dir(&dir)?);
                }
            }
            let mut file = File::options()
                .access_mode(GENERIC_READ | DELETE)
                .share_mode(0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&path)
                .with_context(|| format!("语音文件被占用 · {}", f.name))?;
            let meta = file.metadata()?;
            ensure!(
                meta.is_file()
                    && meta.file_attributes()
                        & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_READONLY)
                        == 0
                    && meta.len() == f.size
                    && disk::digest(&mut file, run)?.eq_ignore_ascii_case(&f.md5),
                "语音文件已变化，已停止卸载 · {}",
                f.name
            );
            game_files::check_stream(&file)?;
            confirmed.push(file);
        }
        run.advance(f.size)?;
    }
    run.check()?;
    disk::commit(marker, signature.as_bytes(), run)?;
    run.step("Cleaning", confirmed.len() as u64)?;
    for file in confirmed {
        run.check()?;
        game_files::delete(&file)?;
        run.advance(1)?;
    }
    Ok(())
}

pub(crate) fn execute(
    root: &Path,
    game: &Game,
    ini: &mut disk::Ini,
    run: &Run,
    r: &Request,
    exe: &str,
) -> Result<Value> {
    let version = game.latest()?;
    ensure!(
        ini.get("game_version") == version,
        "请先更新游戏到最新正式版"
    );
    let scan = api::configured(root, &game.config, "audio_pkg_scan_dir")?
        .context("此版本没有独立语音记录")?;
    let mut prefs = Selection::read(root, &game.config, r)?;
    let installed = read_languages(&scan)?;
    ensure!(prefs.audio == installed, "语音记录已变化，请重新检查");
    let build = game.build(run, false, false, None)?;
    let groups = prefs.voices(game.branch(false), &build)?;
    let mut keys: Vec<_> = api::array(&build, "manifests")?
        .iter()
        .map(|m| {
            Ok::<_, anyhow::Error>((
                api::text(m, "category_id")?,
                api::text(&m["manifest"], "checksum")?,
            ))
        })
        .collect::<Result<_>>()?;
    keys.sort_unstable();
    let id = format!("{:x}", md5::compute(serde_json::to_vec(&keys)?));
    let token = format!("{version}@{installed}@{id}");
    let marker = root.join(install_state::UPDATE);
    let signature = format!("voice/{}/{}", r.target, r.audio);
    let pending = disk::small_text(&marker)?;
    let resume = r.op == Op::VoiceRemove && pending.as_deref() == Some(&signature);
    ensure!(
        !root.join(install_state::INSTALL).try_exists()? && (pending.is_none() || resume),
        "游戏有未完成的任务，请先继续任务或修复游戏"
    );
    if r.op == Op::VoiceInfo {
        return info(root, version, &token, &groups, &prefs, run);
    }
    ensure!(matches!(r.audio, 1 | 2 | 4 | 8), "请选择一种语音");
    let group = &groups[r.audio.trailing_zeros() as usize];
    ensure!(!group.is_empty(), "该语音当前不可用");
    let removing = r.op == Op::VoiceRemove;
    let executable = root.join(exe);
    let _pins = game_files::pin_installation(&executable)?;
    let _lease = disk::lock(root, exe, run)?;
    ensure!(
        ini.unchanged(root)?
            && read_languages(&scan)? == installed
            && disk::small_text(&marker)? == pending
            && !root.join(install_state::INSTALL).try_exists()?,
        "游戏目录已变化，请重新检查"
    );
    let done = json!({"kind":"done","executable":executable,"repaired":0});
    if resume
        && r.target == format!("{version}@{}@{id}", installed | r.audio)
        && installed & r.audio == 0
    {
        disk::remove(&marker)?;
        return Ok(done);
    }
    ensure!(
        r.target == token && removing == (installed & r.audio != 0),
        "版本或已安装语音已变化，请重新检查"
    );
    ensure!(!removing || installed & !r.audio != 0, "请至少保留一种语音");
    let shared = if removing {
        shared_paths(&build, group, run)?
    } else {
        HashSet::new()
    };
    let files = voice_files(root, group, &shared, &prefs, &scan, exe, run)?;
    if removing {
        remove(root, &files, &marker, &signature, run)?;
    } else {
        add(root, &files, run)?;
    }
    ensure!(
        ini.unchanged(root)? && read_languages(&scan)? == installed,
        "本地配置已变化，请重新检查"
    );
    ini.remove("predownload");
    ini.save(root, run)?;
    prefs.audio ^= r.audio;
    prefs.save_audio(root, &game.config, run)?;
    if removing {
        disk::remove(&marker)?
    }
    Ok(done)
}
