//! 每个下载任务独占安装器管道。进度和续传记录按安装目录隔离。
mod bandwidth;
use crate::catalog::Product;
use crate::store;
use anyhow::{Context, Result, bail, ensure};
pub(crate) use bandwidth::{Bandwidth, Tuning};
use ninix_hoyo_sdk::catalog::LauncherGame;
use ninix_kuro_sdk::{launcher::Server, resources};
use ninix_storage::{Database, Download};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    sync::{Arc, Mutex},
};

pub(crate) const INSTALLER: &str = "ninix-install.exe";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Op {
    Info,
    PluginInfo,
    Plugin,
    VoiceInfo,
    VoiceAdd,
    VoiceRemove,
    RepairInfo,
    Repair,
    Install,
    Update,
    Pre,
    Hot,
}

impl Op {
    pub fn query(self) -> bool {
        matches!(
            self,
            Self::Info | Self::RepairInfo | Self::PluginInfo | Self::VoiceInfo
        )
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Info => "检查版本",
            Self::PluginInfo => "检查插件",
            Self::Plugin => "更新插件",
            Self::VoiceInfo => "语音包管理",
            Self::VoiceAdd => "安装语音包",
            Self::VoiceRemove => "卸载语音包",
            Self::RepairInfo | Self::Repair => "修复游戏",
            Self::Install => "下载安装",
            Self::Update => "更新游戏",
            Self::Pre => "预下载",
            Self::Hot => "热更新",
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub(crate) struct Job {
    pub game: Product,
    pub global: bool,
    pub audio: u8,
    pub path: PathBuf,
    pub fresh: bool,
    pub op: Op,
    pub target: String,
}

impl Default for Job {
    fn default() -> Self {
        Self {
            game: Product::Hoyo(LauncherGame::Genshin),
            global: false,
            audio: 1,
            path: PathBuf::new(),
            fresh: true,
            op: Op::Info,
            target: String::new(),
        }
    }
}

impl Job {
    pub fn target_label(&self) -> &str {
        if matches!(self.op, Op::VoiceAdd | Op::VoiceRemove) {
            voice_name(self.audio)
        } else if self.op == Op::Plugin {
            self.target.split_once('@').map_or("游戏插件", |(v, _)| v)
        } else {
            &self.target
        }
    }

    pub fn biz(&self) -> &'static str {
        match self.game {
            Product::Hoyo(id) => id.biz(self.global),
            Product::WUWA => if self.global {
                Server::Global
            } else {
                Server::China
            }
            .biz(),
        }
    }

    pub fn select_game(&mut self, game: Product) {
        self.game = game;
        if !game.separate_audio() {
            self.audio = 0;
        } else if self.audio == 0 {
            self.audio = 1;
        }
    }

    pub fn server_label(&self, global: bool) -> &'static str {
        match (self.game, global) {
            (_, false) => "国服",
            (Product::Hoyo(LauncherGame::Honkai3), true) => "欧美服",
            (_, true) => "国际服",
        }
    }

    pub fn select_folder(&mut self, parent: &Path) {
        let name = match self.game {
            Product::WUWA => "Wuthering Waves Game",
            Product::Hoyo(LauncherGame::Genshin) => "Genshin Impact Game",
            Product::Hoyo(LauncherGame::StarRail) => "Star Rail Game",
            Product::Hoyo(LauncherGame::Zenless) => "ZenlessZoneZero Game",
            Product::Hoyo(LauncherGame::Honkai3) => "Honkai Impact 3rd Game",
            Product::Hoyo(LauncherGame::PetitPlanet) => "PetitPlanet Game",
            Product::Hoyo(LauncherGame::NexusAnima) => "NexusAnima Game",
        };
        let suffix = if self.global { " OS" } else { "" };
        self.path = parent.join(format!("{name}{suffix}"));
    }

    pub fn installed(exe: &Path) -> Result<Self> {
        if let Some(game) = ninix_kuro_sdk::install::identify(exe) {
            let config = game.root.join(resources::VERSION_FILE);
            ensure!(
                config.metadata().is_ok_and(|m| m.len() <= 65536),
                "请检查鸣潮游戏目录中的 launcherDownloadConfig.json"
            );
            let (server, _) = resources::installed(&fs::read_to_string(config)?)?;
            return Ok(Self {
                game: Product::Kuro(game.game),
                global: server == Server::Global,
                audio: 0,
                path: game.root.into(),
                fresh: false,
                ..Self::default()
            });
        }
        let path = exe.parent().context("找不到游戏目录")?;
        let config = path.join("config.ini");
        ensure!(
            config.metadata().is_ok_and(|m| m.len() <= 65536),
            "请检查游戏目录中的 config.ini"
        );
        let raw = fs::read_to_string(config)?;
        let biz = raw
            .lines()
            .filter_map(|s| s.split_once('='))
            .find(|(key, _)| key.trim().eq_ignore_ascii_case("game_biz"))
            .map(|(_, s)| s.trim())
            .context("没有识别到区服")?;
        for game in LauncherGame::ALL {
            let job = Job {
                game: Product::Hoyo(game),
                global: biz.ends_with("_global"),
                path: path.into(),
                fresh: false,
                ..Self::default()
            };
            if job.biz() == biz {
                // 修复允许缺失主程序，必须先确认它与清单要写入的程序匹配。
                let expected = match (game, job.global) {
                    (LauncherGame::Genshin, false) => "YuanShen.exe",
                    (LauncherGame::Genshin, true) => "GenshinImpact.exe",
                    (LauncherGame::StarRail, _) => "StarRail.exe",
                    (LauncherGame::Zenless, _) => "ZenlessZoneZero.exe",
                    (LauncherGame::Honkai3, _) => "BH3.exe",
                    (LauncherGame::PetitPlanet, _) => "PetitPlanet.exe",
                    (LauncherGame::NexusAnima, _) => "NexusAnima.exe",
                };
                ensure!(
                    exe.file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case(expected)),
                    "主程序与区服不匹配，请检查游戏目录和 config.ini"
                );
                return Ok(job);
            }
        }
        bail!("此游戏或渠道暂不支持更新，请检查 config.ini 中的 game_biz")
    }

    // 旧任务、重试、拖入目录和手动选择都必须遵守同一条安装限制。
    pub fn validate_new(&self, data: &store::Data) -> Result<()> {
        ensure!(self.fresh, "当前任务不是全新安装");
        ensure!(
            !data.has_product(self.game),
            "这款游戏已安装，请在游戏设置中检查更新"
        );
        Ok(())
    }

    pub fn matches(&self, exe: &Path) -> bool {
        crate::catalog::install_root(exe).is_some_and(|p| {
            p.to_string_lossy()
                .eq_ignore_ascii_case(&self.path.to_string_lossy())
        })
    }

    pub fn enqueue(&self, db: &Database, disk_bytes: Option<u64>) -> Result<()> {
        db.save_download(&Download {
            queued: true,
            disk_bytes,
            game: self.game.key().into(),
            global: self.global,
            audio: self.audio,
            path: self.path.clone(),
            fresh: self.fresh,
            target: self.target.clone(),
            op: serde_json::to_value(self.op)?
                .as_str()
                .context("无效的下载操作")?
                .into(),
        })
    }

    pub fn restore(task: Download) -> Result<Self> {
        let game = Product::all()
            .find(|g| g.key() == task.game)
            .context("未知的下载游戏")?;
        ensure!(
            task.path.is_absolute() && !task.target.is_empty(),
            "下载任务无效"
        );
        Ok(Self {
            game,
            global: task.global,
            audio: task.audio,
            path: task.path,
            fresh: task.fresh,
            op: serde_json::from_value(task.op.into())?,
            target: task.target,
        })
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct Plugin {
    pub id: String,
    pub local: String,
    pub version: String,
    pub bytes: u64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Voice {
    pub bit: u8,
    pub bytes: u64,
    pub disk: u64,
    pub local: u64,
}

pub(crate) fn voice_name(bit: u8) -> &'static str {
    match bit {
        1 => "中文",
        2 => "英语",
        4 => "日语",
        8 => "韩语",
        _ => "未知语言",
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct Info {
    #[serde(default)]
    pub voices: Vec<Voice>,
    #[serde(default)]
    pub voice_target: String,
    #[serde(default)]
    pub plugin_update: bool,
    #[serde(default)]
    pub hot_update: bool,
    #[serde(default)]
    pub hot_check_failed: bool,
    #[serde(default)]
    pub plugin_target: String,
    #[serde(default)]
    pub plugins: Vec<Plugin>,
    pub latest: String,
    pub local: String,
    pub pre: String,
    pub cached: bool,
    pub resume: bool,
    pub bytes: u64,
    pub disk: u64,
    pub free: u64,
    pub audio: u8,
}

impl Info {
    pub fn hot_available(&self) -> bool {
        self.local == self.latest
            && !self.plugin_update
            && self.hot_update
            && !self.hot_check_failed
    }

    pub fn update(&self) -> Option<&str> {
        fn version(s: &str) -> Option<[u32; 4]> {
            let mut values = [0; 4];
            if !(2..=4).contains(&s.split('.').count()) {
                return None;
            }
            for (number, part) in values.iter_mut().zip(s.split('.')) {
                if !part.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                *number = part.parse().ok()?;
            }
            Some(values)
        }
        (version(&self.local)? < version(&self.latest)?).then_some(self.latest.as_str())
    }

    // 与安装组件保留的临时文件空间一致，预下载已缓存的整包不重复占位。
    pub fn enough_space(&self) -> bool {
        self.free >= self.disk.saturating_add(256 << 20)
    }
}

pub(crate) use ninix_storage::Progress;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Reply {
    Info(Info),
    Progress(Progress),
    Error {
        message: String,
        required: Option<u64>,
    },
    Done {
        executable: PathBuf,
        #[serde(default)]
        repaired: usize,
    },
    Paused,
    Budget,
}

#[derive(Default)]
struct Input {
    pipe: Option<ChildStdin>,
    paused: bool,
}

#[derive(Default, Clone)]
pub(crate) struct Control(Arc<Mutex<Input>>);
impl Control {
    pub fn pause(&self) {
        if let Ok(mut input) = self.0.lock() {
            input.paused = true;
            if let Some(mut pipe) = input.pipe.take() {
                let _ = pipe.write_all(b"pause\n");
            }
        }
    }

    fn request(job: &Job, check_hot: bool) -> Result<(PathBuf, serde_json::Value)> {
        let exe = std::env::current_exe()?
            .parent()
            .context("找不到应用目录")?
            .join(INSTALLER);
        ensure!(exe.is_file(), "缺少 ninix-install.exe，请使用完整安装包");
        let mut request = serde_json::to_value(job)?;
        request["biz"] = job.biz().into();
        if check_hot
            && job.op == Op::Info
            && !job.fresh
            && job.game == Product::Hoyo(LauncherGame::Genshin)
        {
            request["check_hot"] = true.into();
        }
        Ok((exe, request))
    }

    /// 仅供后台检查使用。复用安装协议，不持有数据库或前台任务的控制管道。
    pub fn inspect(&self, path: &Path, game: Product, check_hot: bool) -> Result<(Job, Info)> {
        let job = Job::installed(path)?;
        ensure!(job.game == game, "游戏与配置不匹配");
        let info = self.inspect_job(&job, check_hot)?;
        Ok((job, info))
    }

    pub fn inspect_job(&self, job: &Job, check_hot: bool) -> Result<Info> {
        ensure!(job.op.query() && !job.fresh, "只能查询已安装的游戏");
        ensure!(!self.0.lock().unwrap().paused, "已停止检查");
        let (exe, request) = Self::request(job, check_hot)?;
        let (tx, _rx) = async_channel::unbounded();
        match run(&exe, request, self.0.clone(), &tx, None, None)? {
            Reply::Info(info) => Ok(info),
            Reply::Error { message, .. } => bail!("{message}"),
            _ => bail!("版本检查已中断"),
        }
    }

    pub fn start(
        job: Job,
        db: &Database,
        threads: u8,
        bandwidth: Bandwidth,
        check_hot: bool,
    ) -> Result<(Self, async_channel::Receiver<Reply>)> {
        let (exe, mut request) = Self::request(&job, check_hot)?;
        let bandwidth = (!job.op.query()).then_some(bandwidth);
        request["threads"] = threads.into();
        request["metered"] = bandwidth.is_some().into();
        let db = (!job.op.query()).then(|| (db.clone(), job.path));
        let control = Control::default();
        let input = control.0.clone();
        let (tx, rx) = async_channel::unbounded();
        std::thread::Builder::new()
            .name("ninix-installer".into())
            .spawn(move || {
                let result = run(&exe, request, input, &tx, db, bandwidth);
                let reply = result.unwrap_or_else(|e| Reply::Error {
                    message: format!("{e:#}"),
                    required: None,
                });
                let _ = tx.send_blocking(reply);
            })?;
        Ok((control, rx))
    }
}

fn run(
    exe: &Path,
    request: serde_json::Value,
    input: Arc<Mutex<Input>>,
    tx: &async_channel::Sender<Reply>,
    db: Option<(Database, PathBuf)>,
    bandwidth: Option<Bandwidth>,
) -> Result<Reply> {
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console, below-normal priority.
        cmd.creation_flags(0x08000000 | 0x00004000);
    }
    let mut child = cmd
        .current_dir(exe.parent().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("无法启动安装组件")?;
    let result = (|| {
        let mut pipe = child.stdin.take().unwrap();
        writeln!(pipe, "{request}")?;
        {
            let mut guard = input.lock().unwrap();
            if guard.paused {
                writeln!(pipe, "pause")?;
            }
            guard.pipe = Some(pipe);
        }
        let mut saved = None;
        let mut latest = None;
        for line in BufReader::new(child.stdout.take().unwrap()).lines() {
            let reply: Reply = serde_json::from_str(&line?).context("安装组件返回了无效结果")?;
            if let Reply::Budget = reply {
                let bytes = bandwidth
                    .as_ref()
                    .context("查询任务不能申请下载额度")?
                    .grant();
                let mut guard = input.lock().unwrap();
                if !guard.paused
                    && let Some(pipe) = guard.pipe.as_mut()
                {
                    writeln!(pipe, "{}", serde_json::json!({"grant": bytes}))?;
                }
                continue;
            }
            if let Reply::Progress(progress) = &reply {
                latest = Some(progress.clone());
                if let Some((db, path)) = &db
                    && saved.is_none_or(|last: std::time::Instant| last.elapsed().as_secs() >= 5)
                {
                    // 下载分块由安装组件管理，进度写盘失败不能中断正在进行的文件更新。
                    if db.save_progress(path, progress).is_ok() {
                        saved = Some(std::time::Instant::now());
                    }
                }
            } else {
                if let (Some((db, path)), Some(progress)) = (&db, &latest)
                    && !matches!(reply, Reply::Done { .. })
                {
                    db.save_progress(path, progress)?;
                }
                return Ok(reply);
            }
            if tx.send_blocking(reply).is_err() {
                break;
            }
        }
        bail!("安装组件意外退出，已保留下载进度")
    })();
    input.lock().unwrap().pipe.take();
    let status = child.wait()?;
    let reply = result?;
    ensure!(
        status.success() || matches!(reply, Reply::Error { .. }),
        "安装组件异常退出"
    );
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_installations_and_resume() {
        let dir = tempfile::tempdir().unwrap();
        let mut paths = std::collections::HashSet::new();
        for game in Product::all() {
            for global in [true, false] {
                let mut job = Job {
                    game,
                    global,
                    op: Op::Install,
                    target: "3.2.1".into(),
                    audio: if game.separate_audio() { 5 } else { 0 },
                    ..Job::default()
                };
                job.select_folder(dir.path());
                assert!(paths.insert(job.path.clone()));
                let db = Database::open(dir.path()).unwrap();
                job.enqueue(&db, Some(1024)).unwrap();
                let (task, _) = db.downloads().unwrap().pop().unwrap();
                let restored = Job::restore(task).unwrap();
                assert_eq!(restored.biz(), job.biz());
                assert_eq!(restored.audio, job.audio);
                assert_eq!(restored.op, Op::Install);
                assert!(restored.matches(&job.path.join("Game.exe")));
                assert!(!restored.matches(&dir.path().join("Game.exe")));
            }
        }
        let db = Database::open(dir.path()).unwrap();
        assert_eq!(db.downloads().unwrap().len(), paths.len());
        for path in paths {
            db.clear_download(&path).unwrap();
        }
        assert!(db.downloads().unwrap().is_empty());
    }

    #[test]
    fn kuro_client_and_wrapper_share_a_task_and_reject_other_channels() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("Wuthering Waves Game");
        fs::create_dir(&root)?;
        let config = root.join(resources::VERSION_FILE);
        let client = root.join(ninix_kuro_sdk::install::CLIENT);
        let exe = root.join("Wuthering Waves.exe");
        for server in [Server::China, Server::Global] {
            fs::write(&config, resources::version_file(server, "1.0.0", None)?)?;
            let job = Job::installed(&client)?;
            assert_eq!(job.biz(), server.biz());
            assert_eq!(job.game, Product::WUWA);
            assert!(job.matches(&exe) && job.matches(&client));
            assert_eq!(job.audio, 0);
        }
        fs::write(&config, br#"{"appId":"10004","version":"1.0.0"}"#)?;
        assert!(Job::installed(&exe).is_err());
        Ok(())
    }

    #[test]
    fn reads_exact_channel_without_guessing_server_from_the_exe() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("StarRail.exe");
        let ini = dir.path().join("config.ini");
        fs::write(&ini, "[General]\ngame_biz = hkrpg_global\r\n").unwrap();
        let job = Job::installed(&exe).unwrap();
        assert!(job.global && !job.fresh);
        assert_eq!(job.game, Product::Hoyo(LauncherGame::StarRail));
        fs::write(&ini, "[General]\ngame_biz=hk4e_global").unwrap();
        assert!(Job::installed(&dir.path().join("YuanShen.exe")).is_err());
        assert!(Job::installed(&dir.path().join("GenshinImpact.exe")).is_ok());
        fs::write(&ini, "[General]\ngame_biz=hkrpg_bilibili").unwrap();
        assert!(Job::installed(&exe).is_err());
    }

    #[test]
    fn official_products_use_distinct_executables_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        for (game, file, folder, biz) in [
            (
                LauncherGame::Honkai3,
                "BH3.exe",
                "Honkai Impact 3rd Game",
                "bh3_cn",
            ),
            (
                LauncherGame::PetitPlanet,
                "PetitPlanet.exe",
                "PetitPlanet Game",
                "hyg_cn",
            ),
            (
                LauncherGame::NexusAnima,
                "NexusAnima.exe",
                "NexusAnima Game",
                "abc_cn",
            ),
        ] {
            let mut job = Job::default();
            job.select_game(Product::Hoyo(game));
            job.select_folder(dir.path());
            assert_eq!(job.path, dir.path().join(folder));
            fs::create_dir(&job.path).unwrap();
            let exe = job.path.join(file);
            fs::write(&exe, []).unwrap();
            fs::write(
                job.path.join("config.ini"),
                format!("[General]\ngame_biz={biz}\n"),
            )
            .unwrap();
            let found = store::discover(&job.path).unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(
                ninix_storage::path_key(&found[0]),
                ninix_storage::path_key(&exe)
            );
            let installed = Job::installed(&exe).unwrap();
            assert!(!installed.fresh);
            assert_eq!(installed.game, Product::Hoyo(game));
            assert_eq!(installed.biz(), biz);
            let mut lib = store::Library::open(job.path.join("profile")).unwrap();
            lib.add(exe).unwrap();
            assert_eq!(lib.data.games[0].name, game.title());
            assert_eq!(
                lib.data.product(),
                Some(crate::catalog::Product::Hoyo(game))
            );
            assert!(lib.data.selected_game().is_none());
        }
    }

    #[test]
    fn protocol_supports_large_transfers() {
        let reply: Reply = serde_json::from_str(r#"{"kind":"progress","step":"Downloading","percent":0.5,"speed":9000000,"finished":60000000000,"total":120000000000}"#).unwrap();
        let Reply::Progress(p) = reply else { panic!() };
        assert_eq!(p.total, 120_000_000_000);
        assert_eq!(p.percent, 0.5);
    }
}
