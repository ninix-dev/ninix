//! 插件来自当前区服的官方清单。仅解压和校验资源，不执行包里的命令。
use super::*;
use std::collections::BTreeMap;

struct Plugin {
    id: String,
    version: String,
    local: String,
    pkg: Value,
    files: Vec<Value>,
    size: u64,
    needed: bool,
}

impl Plugin {
    fn valid(&self, root: &Path, run: &Run) -> Result<bool> {
        for item in &self.files {
            let path = disk::child(root, text(item, "path")?)?;
            if !path.is_file() {
                return Ok(false);
            }
            let len = if item["size"].is_null() {
                path.metadata()?.len()
            } else {
                number(item, "size")?
            };
            if !disk::matches(&path, len, text(item, "md5")?, run)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

struct Plan {
    plugins: Vec<Plugin>,
    target: String,
    bytes: u64,
    disk: u64,
}

impl Plan {
    fn read(root: &Path, game: &Game, ini: &disk::Ini, run: &Run, op: Op) -> Result<Self> {
        let mut plugins = Vec::new();
        let mut manifest = BTreeMap::new();
        let mut bytes = 0u64;
        let mut disk = 0u64;
        if let Some(release) = game.item(run, "getGamePlugins", "plugin_releases", false)? {
            ensure!(
                release["game"]["biz"].is_null()
                    || release["game"]["biz"] == game.config["game"]["biz"],
                "插件区服不匹配"
            );
            for item in api::array(&release, "plugins")? {
                run.check()?;
                let pkg = &item["plugin_pkg"];
                let url = text(pkg, "url")?;
                if url.to_ascii_uppercase().contains("DXSETUP") {
                    continue;
                }
                let id = text(item, "plugin_id")?;
                let version = text(item, "version")?;
                ensure!(
                    id.len() <= 128
                        && id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                        && version.len() <= 128
                        && !version.chars().any(char::is_control),
                    "插件标识或版本无效"
                );
                let hash = text(pkg, "md5")?;
                let size = number(pkg, "size")?;
                ensure!(size > 0 && sophon::valid_hash(hash), "插件包校验信息无效");
                let expanded = if pkg["decompressed_size"].is_null() {
                    size
                } else {
                    number(pkg, "decompressed_size")?
                };
                let files = match pkg["validation"].as_str().map(str::trim) {
                    Some(s) if !s.is_empty() => {
                        serde_json::from_str::<Vec<Value>>(s).context("插件校验列表无效")?
                    }
                    _ => Vec::new(),
                };
                for file in &files {
                    disk::child(root, text(file, "path")?)?;
                    ensure!(
                        sophon::valid_hash(text(file, "md5")?),
                        "插件文件校验信息无效"
                    );
                }
                let local = ini.get(&format!("plugin_{id}_version")).to_owned();
                let mut plugin = Plugin {
                    id: id.to_owned(),
                    version: version.to_owned(),
                    local,
                    pkg: pkg.clone(),
                    size,
                    files,
                    needed: false,
                };
                plugin.needed = if op == Op::Info && plugin.local == version {
                    false
                } else if plugin.files.is_empty() {
                    plugin.local != version || matches!(op, Op::Repair | Op::Install | Op::Update)
                } else {
                    !plugin.valid(root, run)?
                };
                // 不持久化临时下载链接。待更新项或包内容变化时必须重新确认。
                ensure!(
                    manifest
                        .insert(
                            id.to_ascii_lowercase(),
                            json!([version, hash, size, expanded, plugin.files, plugin.needed])
                        )
                        .is_none(),
                    "清单中存在重复插件"
                );
                if plugin.needed {
                    bytes = bytes.checked_add(size).context("插件下载大小异常")?;
                    disk = disk
                        .checked_add(size)
                        .and_then(|v| v.checked_add(expanded))
                        .context("插件磁盘用量异常")?;
                }
                plugins.push(plugin);
            }
        }
        let local = ini.get("game_version");
        let target = format!(
            "{local}@{:x}",
            md5::compute(serde_json::to_vec(&(
                &game.config["game"]["id"],
                &game.config["game"]["biz"],
                manifest
            ))?)
        );
        Ok(Self {
            plugins,
            bytes,
            disk,
            target,
        })
    }

    fn apply(
        &self,
        root: &Path,
        exe: &str,
        ini: &mut disk::Ini,
        run: &Run,
        standalone: bool,
    ) -> Result<()> {
        for p in &self.plugins {
            if p.needed || !standalone {
                ini.set(&format!("plugin_{}_version", p.id), &p.version)?;
            }
        }
        if self.bytes > 0 {
            // 在同一磁盘解压。所有待更新包通过校验后才发布，下载失败时旧插件仍然可用。
            let stage = tempfile::Builder::new()
                .prefix(".ninix-plugins-")
                .tempdir_in(root)?;
            for p in self.plugins.iter().filter(|p| p.needed) {
                package(root, stage.path(), &p.pkg, run)?;
            }
            run.step("Verifying", 0)?;
            for p in self.plugins.iter().filter(|p| p.needed) {
                ensure!(p.valid(stage.path(), run)?, "插件文件校验失败，请重试");
            }
            let mut stack = vec![stage.path().to_owned()];
            let mut files = Vec::new();
            while let Some(folder) = stack.pop() {
                for entry in folder.read_dir()? {
                    run.check()?;
                    let src = entry?.path();
                    disk::regular(&src)?;
                    if src.is_dir() {
                        stack.push(src);
                    } else {
                        let name = src
                            .strip_prefix(stage.path())?
                            .to_str()
                            .context("插件路径无效")?;
                        ensure!(!name.eq_ignore_ascii_case(exe), "插件包不能覆盖游戏主程序");
                        let dest = disk::child(root, name)?;
                        files.push((src, dest));
                    }
                }
            }
            ensure!(!files.is_empty(), "插件包没有可安装的文件");
            ensure!(ini.unchanged(root)?, "游戏配置已变化，请重新检查");
            publish(root, exe, files, run, || {
                if standalone {
                    ini.save_plugins(root, run)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}

/// 旧文件先移入同盘备份目录。独立更新时，最后一次配置写入也属于本次提交。
fn publish(
    root: &Path,
    exe: &str,
    files: Vec<(PathBuf, PathBuf)>,
    run: &Run,
    finish: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let backup = tempfile::Builder::new()
        .prefix(".ninix-originals-")
        .tempdir_in(root)?;
    let mut replaced = Vec::new();
    let result = (|| {
        for (src, dest) in files {
            run.check()?;
            fs::create_dir_all(dest.parent().context("插件路径无效")?)?;
            disk::regular(&dest)?;
            let original = if dest.try_exists()? {
                ensure!(dest.is_file(), "插件文件与已有目录冲突");
                let old = backup.path().join(dest.strip_prefix(root)?);
                fs::create_dir_all(old.parent().context("备份路径无效")?)?;
                fs::rename(&dest, &old).context("插件正在使用，请退出游戏后重试")?;
                Some(old)
            } else {
                None
            };
            replaced.push((dest.clone(), original));
            fs::rename(src, dest).context("无法写入插件，请退出游戏后重试")?;
        }
        run.check()?;
        ensure!(root.join(exe).is_file(), "游戏文件已变化，请重试");
        finish()
    })();
    if let Err(error) = result {
        // 即使收到暂停也要还原，个别被占用的文件不能妨碍其余文件恢复。
        let mut restored = true;
        for (dest, old) in replaced.into_iter().rev() {
            restored &= match old {
                Some(file) => fs::rename(file, dest).is_ok(),
                None => disk::remove(&dest).is_ok(),
            };
        }
        ensure!(
            restored,
            "部分插件无法还原，原文件保存在 {}",
            backup.keep().display()
        );
        return Err(error);
    }
    Ok(())
}

pub(crate) fn available(root: &Path, game: &Game, ini: &disk::Ini, run: &Run) -> Result<bool> {
    Ok(Plan::read(root, game, ini, run, Op::Info)?.bytes > 0)
}

pub(super) fn install(
    root: &Path,
    game: &Game,
    ini: &mut disk::Ini,
    run: &Run,
    repair: bool,
) -> Result<()> {
    run.step("Verifying", 0)?;
    let plan = Plan::read(
        root,
        game,
        ini,
        run,
        if repair { Op::Repair } else { Op::Install },
    )?;
    plan.apply(root, text(&game.config, "exe_file_name")?, ini, run, false)
}

pub(crate) fn execute(
    root: &Path,
    game: &Game,
    ini: &mut disk::Ini,
    run: &Run,
    r: &Request,
    exe: &str,
) -> Result<Value> {
    run.step("Verifying", 0)?;
    let plan = Plan::read(root, game, ini, run, r.op)?;
    let free = disk::free(root)?;
    let local = ini.get("game_version").to_owned();
    if r.op == Op::PluginInfo {
        let plugins = plan
            .plugins
            .iter()
            .filter(|p| p.needed)
            .map(|p| {
                json!({
                    "id":p.id,"local":p.local,"version":p.version,"bytes":p.size
                })
            })
            .collect::<Vec<_>>();
        return Ok(
            json!({"kind":"info","local":local,"latest":local,"pre":"","cached":false,
            "resume":false,"bytes":plan.bytes,"disk":plan.disk,"free":free,"audio":0,
            "plugin_update":!plugins.is_empty(),"plugins":plugins,"plugin_target":plan.target}),
        );
    }
    ensure!(
        r.target == plan.target,
        "插件清单或游戏版本已变化，请移除任务并重新检查"
    );
    ensure!(
        free.saturating_sub(256 << 20) >= plan.disk,
        "可用磁盘空间不足"
    );
    let _lease = disk::lock(root, exe, run)?;
    let executable = root.join(exe);
    ensure!(
        ini.unchanged(root)? && executable.is_file(),
        "游戏目录已变化，请重新检查"
    );
    plan.apply(root, exe, ini, run, true)?;
    Ok(json!({"kind":"done","executable":executable}))
}
