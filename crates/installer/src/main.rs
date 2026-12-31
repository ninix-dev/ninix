//! Windows 游戏安装进程。只从父进程的管道接收一个请求，不启动游戏或插件。
mod api;
mod assets;
mod bandwidth;
mod disk;
#[path = "../../game_files.rs"]
mod game_files;
mod hdiff;
mod hot;
#[path = "../../install_state.rs"]
mod install_state;
mod kuro;
mod network;
mod packages;
mod sophon;

use anyhow::{Context, Result, bail, ensure};
use network::Run;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    path::PathBuf,
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum Op {
    Info,
    RepairInfo,
    PluginInfo,
    Plugin,
    VoiceInfo,
    VoiceAdd,
    VoiceRemove,
    Repair,
    Install,
    Update,
    Pre,
    Hot,
}

#[derive(Deserialize)]
struct Request {
    op: Op,
    #[serde(default)]
    threads: u8,
    #[serde(default)]
    metered: bool,
    #[serde(default)]
    check_hot: bool,
    biz: String,
    audio: u8,
    fresh: bool,
    target: String,
    path: PathBuf,
}

impl Request {
    fn validate(&self) -> Result<&'static str> {
        let exe = match self.biz.as_str() {
            "hk4e_cn" => "YuanShen.exe",
            "hk4e_global" => "GenshinImpact.exe",
            "hkrpg_cn" | "hkrpg_global" => "StarRail.exe",
            "nap_cn" | "nap_global" => "ZenlessZoneZero.exe",
            "bh3_cn" | "bh3_global" => "BH3.exe",
            "hyg_cn" | "hyg_global" => "PetitPlanet.exe",
            "abc_cn" | "abc_global" => "NexusAnima.exe",
            _ => bail!("不支持此游戏或渠道"),
        };
        if self.fresh {
            ensure!(
                matches!(self.op, Op::Info | Op::Install),
                "此游戏不支持该任务"
            );
            if self.biz.starts_with("bh3_") {
                ensure!(self.audio == 0, "崩坏3 使用游戏内置语音");
            } else {
                ensure!((1..=15).contains(&self.audio), "请至少选择一种语音");
            }
        } else {
            ensure!(
                self.op != Op::Install && (self.op != Op::Hot || self.biz.starts_with("hk4e_")),
                "此游戏不支持该任务"
            );
        }
        Ok(exe)
    }
}

#[cfg(test)]
mod tests;

fn execute(r: Request, run: Run) -> Result<Value> {
    if let Some(server) = ninix_kuro_sdk::launcher::Server::from_biz(&r.biz) {
        return kuro::execute(r, run, server);
    }
    let exe = r.validate()?;
    let voice = matches!(r.op, Op::VoiceInfo | Op::VoiceAdd | Op::VoiceRemove);
    if voice {
        ensure!(
            matches!(
                exe,
                "YuanShen.exe" | "GenshinImpact.exe" | "StarRail.exe" | "ZenlessZoneZero.exe"
            ),
            "该游戏不支持独立语音包管理"
        );
    }
    let root = disk::root(&r.path)?;
    let executable = root.join(exe);
    let signature = format!("{}/{}", r.biz, r.audio);
    let marker = root.join(install_state::INSTALL);
    let resume = disk::small_text(&marker)?.as_deref() == Some(&signature);
    let mut ini = disk::Ini::load(&root)?;
    if r.fresh {
        ensure!(
            !root.exists()
                || root.read_dir()?.next().is_none()
                || (resume && ini.get("game_version").is_empty()),
            "目标目录非空，请换个位置或添加已安装游戏"
        );
        ini.set("game_biz", &r.biz)?;
        ini.set("channel", "1")?;
        ini.set("sub_channel", "1")?;
    } else {
        ensure!(
            (executable.is_file() || matches!(r.op, Op::RepairInfo | Op::Repair | Op::Update))
                && ini.get("game_biz") == r.biz
                && ini.get("channel") == "1"
                && ini.get("sub_channel") == "1"
                && api::version(ini.get("game_version")).is_ok(),
            "请检查游戏目录、官服渠道和 config.ini 中的版本与区服"
        );
    }
    let game = api::Game::get(&run, &r, &mut ini, exe)?;
    if voice {
        return assets::voice::execute(&root, &game, &mut ini, &run, &r, exe);
    }
    if matches!(r.op, Op::PluginInfo | Op::Plugin) {
        return packages::plugins::execute(&root, &game, &mut ini, &run, &r, exe);
    }
    let latest = game.latest()?;
    let local = ini.get("game_version").to_owned();
    let pre = game.pre(&local)?;
    let mut prefs = api::Selection::read(&root, &game.config, &r)?;
    let audio = prefs.audio;
    if r.op == Op::Repair {
        ensure!(
            r.audio <= 15 && (r.audio == 0 || !r.biz.starts_with("bh3_")),
            "修复语音选项无效"
        );
        prefs.audio |= r.audio;
    }
    let key = format!("{local},{pre},{}", api::audio_label(audio));
    let mut cached = !pre.is_empty() && ini.get("predownload") == key;
    let free = disk::free(&root)?;
    let mut build = None;
    let mut preload = None;
    let (bytes, disk) = if r.fresh {
        let main = game.build(&run, false, false, None)?;
        let size = prefs.size(game.branch(false), &main)?;
        build = Some(main);
        size
    } else if !pre.is_empty() && (r.op == Op::Info || (r.op == Op::Pre && r.target == pre)) {
        let plan = assets::preload(&root, &game, &prefs, &local, &run)?;
        let required = plan.disk_needed();
        // 清理补丁目录后，旧的完成标记不能挡住重新预下载的入口。
        cached &= required == 0;
        let size = (plan.bytes, required);
        preload = Some(plan);
        size
    } else {
        (0, 0)
    };
    if matches!(r.op, Op::Info | Op::RepairInfo) {
        // 附加检查失败不能丢掉主版本和预下载信息。查询不加写锁，也不创建 Persistent。
        let current = r.op == Op::Info && !r.fresh && local == latest;
        let plugin_update =
            current && packages::plugins::available(&root, &game, &ini, &run).unwrap_or(false);
        let hot = if current
            && !plugin_update
            && r.check_hot
            && r.biz.starts_with("hk4e_")
            && disk::idle(exe, &run).is_ok()
        {
            hot::check(&root, &game, &run).map(|update| update.is_some())
        } else {
            Ok(false)
        };
        run.check()?;
        return Ok(
            json!({"kind":"info","plugin_update":plugin_update,"hot_update":matches!(hot, Ok(true)),
          "hot_check_failed":hot.is_err(),"latest":latest,"local":local,"pre":pre,"resume":resume,"cached":cached,
          "bytes":bytes,"disk":disk,"free":free,"audio":audio}),
        );
    }
    ensure!(
        !r.target.is_empty()
            && r.target == if r.op == Op::Pre { pre } else { latest }
            && (!matches!(r.op, Op::Pre | Op::Hot | Op::Repair) || local == latest)
            && (r.op != Op::Update || local != latest),
        "可用版本已变化，请重新检查"
    );
    let needed = if r.fresh && resume { 0 } else { disk };
    disk::require_space(free, needed.saturating_add(256 << 20))?;
    run.check()?;
    let _lease = disk::lock(&root, exe, &run)?;
    ensure!(
        ini.unchanged(&root)?
            && (r.fresh || executable.is_file() || matches!(r.op, Op::Repair | Op::Update)),
        "游戏目录已变化，请重新检查"
    );
    if r.fresh {
        if resume {
            ensure!(
                disk::small_text(&marker)?.as_deref() == Some(&signature),
                "下载任务已变化"
            );
        } else {
            for item in root.read_dir()? {
                ensure!(item?.file_name() == install_state::LOCK, "游戏目录不再为空");
            }
            disk::commit(&marker, signature.as_bytes(), &run)?;
        }
        prefs.save(&root, &game.config, &run)?;
    }
    let mut repaired = 0;
    match r.op {
        Op::Info
        | Op::RepairInfo
        | Op::PluginInfo
        | Op::Plugin
        | Op::VoiceInfo
        | Op::VoiceAdd
        | Op::VoiceRemove => unreachable!(),
        Op::Repair => {
            repaired = assets::install(&root, &game, &prefs, &local, None, &run)?;
            packages::install(&root, &game, &mut ini, &run, true)?;
            if prefs.audio != audio {
                prefs.save_audio(&root, &game.config, &run)?;
                ini.remove("predownload");
            }
        }
        Op::Hot => {
            if let Some(update) = hot::check(&root, &game, &run)? {
                hot::synchronize(update, &run)?;
            }
        }
        Op::Pre => {
            preload
                .context("预下载版本已变化，请重新检查")?
                .download(&run)?;
            ini.set("predownload", &key)?;
        }
        Op::Update | Op::Install => {
            assets::install(&root, &game, &prefs, &local, build, &run)?;
            packages::install(&root, &game, &mut ini, &run, false)?;
            ini.remove("predownload");
            ini.set("game_version", latest)?;
        }
    }
    run.check()?;
    if r.op != Op::Hot {
        ensure!(
            executable.is_file() && ini.get("game_version") == latest,
            "游戏文件不完整，请重试"
        );
        ini.save(&root, &run)?;
    }
    // 主清单、附加包和版本配置都已提交。只读查询、预下载和独立插件任务不能解除保护。
    if matches!(r.op, Op::Install | Op::Update | Op::Repair) {
        disk::remove(&marker).context("无法清除安装标记，请解除文件占用后修复游戏")?;
        disk::remove(&root.join(install_state::UPDATE))
            .context("无法清除更新标记，请解除文件占用后修复游戏")?;
    }
    Ok(json!({"kind":"done","executable":executable,"repaired":repaired}))
}

fn send(msg: &Value) -> io::Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    let mut out = io::stdout().lock();
    writeln!(out, "{msg}")?;
    out.flush()
}

fn receive(cancel: Arc<AtomicBool>) -> Result<Value> {
    use std::io::Read;
    let mut line = String::new();
    io::stdin().lock().take(131073).read_line(&mut line)?;
    ensure!(line.len() <= 131072, "安装任务过长");
    let request: Request = serde_json::from_str(&line).context("安装任务无效")?;
    let info = matches!(
        request.op,
        Op::Info | Op::RepairInfo | Op::PluginInfo | Op::VoiceInfo
    );
    let mut run = Run::configured(cancel.clone(), request.threads)?;
    let tx = if request.metered && !info {
        let (budget, tx) = bandwidth::Budget::channel();
        run.budget = Some(budget);
        Some(tx)
    } else {
        None
    };
    std::thread::spawn(move || bandwidth::listen(io::stdin().lock(), tx, &cancel, info));
    execute(request, run)
}

fn main() -> ExitCode {
    let cancel = Arc::new(AtomicBool::new(false));
    let reply = match receive(cancel.clone()) {
        Ok(msg) => msg,
        Err(_) if cancel.load(Ordering::Acquire) => json!({"kind":"paused"}),
        Err(e) => {
            let message = if e
                .downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::PermissionDenied)
            {
                "目录没有写入权限，请选择其他位置".to_string()
            } else {
                format!("{e:#}")
            };
            let mut error = json!({"kind":"error","message":message});
            if let Some(space) = e.downcast_ref::<disk::SpaceNeeded>() {
                error["required"] = space.0.into();
            }
            let _ = send(&error);
            return ExitCode::FAILURE;
        }
    };
    let _ = send(&reply);
    ExitCode::SUCCESS
}
