pub(crate) mod cleanup;
pub(crate) mod discovery;
pub(crate) mod installation;
pub(crate) mod migration;
pub(crate) mod process;
pub(crate) mod relocate;
pub(crate) mod uninstall;
pub(crate) mod volumes;
pub use discovery::discover;

use std::cell::Cell;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local, NaiveDateTime};
use ninix_core::{GachaAccount, GameId};
#[cfg(test)]
use ninix_hoyo_sdk::catalog::LauncherGame;
pub use ninix_storage::Game;
use ninix_storage::{Database, LibraryState, PlaySession, path_key};

use crate::catalog::Product;
use crate::game_login::{Authorization, Login};
use crate::launch_options::{After, Options};

const SAVE_INTERVAL: Duration = Duration::from_secs(30);
const PLAY_TIME: &str = "%Y-%m-%d %H:%M:%S";

#[derive(Clone, Debug, Default)]
pub struct Data {
    pub games: Vec<Game>,
    pub selected: usize,
    /// 预览尚未安装的游戏。持久化的索引只指向有主程序的游戏。
    pub preview: Option<Product>,
    pub accounts: Vec<GachaAccount>,
    pub wallpaper: Option<PathBuf>,
}

pub trait GameExt {
    fn product(&self) -> Option<Product>;
}

impl GameExt for Game {
    fn product(&self) -> Option<Product> {
        Product::installed(&self.path, &self.name)
    }
}

impl Data {
    pub fn current(&self) -> Option<&Game> {
        self.games
            .get(self.selected)
            .filter(|_| self.preview.is_none())
    }

    pub fn product(&self) -> Option<Product> {
        self.preview.or_else(|| self.current()?.product())
    }

    pub fn current_name(&self) -> Option<&str> {
        self.preview
            .map(Product::title)
            .or_else(|| self.current().map(|g| g.name.as_str()))
    }

    pub fn has_product(&self, product: Product) -> bool {
        self.games
            .iter()
            .any(|game| game.product() == Some(product))
    }

    pub fn cover(&self) -> Option<&PathBuf> {
        if self.preview.is_some() {
            return None;
        }
        match self.current() {
            Some(game) => game.cover.as_ref(),
            None => self.wallpaper.as_ref(),
        }
    }

    pub fn selected_game(&self) -> Option<GameId> {
        self.product()?.records()
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.selected < self.games.len().max(1),
            "首页游戏索引无效，已保留原文件"
        );
        let mut paths = std::collections::HashSet::new();
        for game in &self.games {
            // 只校验路径格式，避免某个驱动器暂时不可用时影响其他游戏。
            ensure!(
                game.path.is_absolute() && is_exe(&game.path),
                "无效的游戏路径，已保留原文件"
            );
            ensure!(
                paths.insert(path_key(&game.path)),
                "游戏路径重复，已保留原文件"
            );
        }
        Ok(())
    }
}

pub struct Session {
    id: String,
    started_at: String,
    path: PathBuf,
    process: Process,
    after: After,
    free_cursor: bool,
    started: Instant,
    elapsed: Duration,
    pub executable: String,
    pub pid: Option<u32>,
}

pub(crate) struct Detected {
    session: Session,
    saved: u64,
}

impl Session {
    fn new(path: &Path, target: &Path, process: Process) -> Self {
        use sha2::{Digest, Sha256};
        let pid = process.id();
        let created = match &process {
            Process::Direct(child) => process::created(child),
            Process::Handle(handle) => process::created(handle),
        };
        // 同一进程在重开 Ninix 后仍对应原记录。PID 可能复用，需同时核对创建时间和安装路径。
        let id = match (
            pid,
            created.and_then(|time| time.duration_since(UNIX_EPOCH).ok()),
        ) {
            (Some(pid), Some(time)) => Sha256::new()
                .chain_update(pid.to_le_bytes())
                .chain_update(time.as_nanos().to_le_bytes())
                .chain_update(path_key(path).as_os_str().as_encoded_bytes())
                .finalize()[..16]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
            _ => format!("{:032x}", rand::random::<u128>()),
        };
        let now = SystemTime::now();
        let start = created.unwrap_or(now).min(now);
        Self {
            id,
            started_at: DateTime::<Local>::from(start).format(PLAY_TIME).to_string(),
            path: path.to_owned(),
            process,
            after: After::Keep,
            free_cursor: false,
            started: Instant::now(),
            elapsed: now.duration_since(start).unwrap_or_default(),
            executable: target
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            pid,
        }
    }

    /// 同一进程复用会话并返回已入库的秒数。若同一安装有多个进程，只补计未覆盖的时间。
    fn resume(&mut self, previous: &PlaySession) -> u64 {
        let same = self.id == previous.id;
        let saved = if same { previous.seconds } else { 0 };
        if let (Ok(start), Ok(last)) = (
            NaiveDateTime::parse_from_str(&self.started_at, PLAY_TIME),
            NaiveDateTime::parse_from_str(&previous.started_at, PLAY_TIME),
        ) {
            let boundary = if same { 0 } else { previous.seconds };
            let covered = (last - start)
                .num_seconds()
                .saturating_add_unsigned(boundary)
                .clamp(0, self.elapsed.as_secs() as i64);
            if covered > 0 {
                self.elapsed = self
                    .elapsed
                    .saturating_sub(Duration::from_secs(covered as u64));
                self.started_at = (start + chrono::Duration::seconds(covered))
                    .format(PLAY_TIME)
                    .to_string();
            }
        }
        self.elapsed = self.elapsed.max(Duration::from_secs(saved));
        saved
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }
    pub(crate) fn record(&self, finished: bool) -> PlaySession {
        PlaySession {
            id: self.id.clone(),
            path: self.path.clone(),
            started_at: self.started_at.clone(),
            seconds: self.seconds(),
            finished,
        }
    }

    pub fn seconds(&self) -> u64 {
        self.elapsed
            .saturating_add(self.started.elapsed())
            .as_secs()
    }
}

pub struct Launch {
    path: PathBuf,
    ready: async_channel::Receiver<Result<Session>>,
}

pub struct Outcome {
    path: PathBuf,
    result: Result<Session>,
}

impl Outcome {
    pub fn after(&self, current: Option<&Game>) -> After {
        // 授权期间若已切换游戏，不要把用户正在操作的窗口收起来。
        if current.is_none_or(|game| game.path != self.path) {
            return After::Keep;
        }
        self.result.as_ref().map(|s| s.after).unwrap_or_default()
    }
}

impl Launch {
    pub async fn wait(self) -> Outcome {
        Outcome {
            result: self
                .ready
                .recv()
                .await
                .context("启动线程未返回结果")
                .flatten(),
            path: self.path,
        }
    }
}

enum Process {
    Direct(Child),
    #[cfg(windows)]
    Handle(std::os::windows::io::OwnedHandle),
}

impl Process {
    fn spawn(path: &Path, stdin: Stdio, auth: Option<&Authorization>, args: &str) -> Result<Self> {
        let dir = path.parent().context("无法确定游戏目录")?;
        // 画质资源分级后，鸣潮客户端需要选择已安装的档位。用户明确指定的启动参数优先。
        let tier_args;
        let args = if let Some(i) = ninix_kuro_sdk::install::identify(path)
            && !args.to_ascii_lowercase().contains("-krqlv=")
            && let Some(tier) = ninix_kuro_sdk::resources::TIERS
                .iter()
                .find(|tier| i.root.join("Client/Content").join(tier).is_dir())
        {
            tier_args = format!("-krqlv={} {args}", tier.to_ascii_lowercase());
            tier_args.trim_end()
        } else {
            args
        };
        let mut command = Command::new(path);
        if let Some(auth) = auth {
            command.args(auth.arguments(args)?);
        }
        if !args.is_empty() {
            use std::os::windows::process::CommandExt;
            // 仅传入 CreateProcess 的参数区，程序路径独立指定，不经命令解释器。
            command.raw_arg(args);
        }
        match command.current_dir(dir).stdin(stdin).spawn() {
            Ok(child) => Ok(Self::Direct(child)),
            #[cfg(windows)]
            Err(e)
                if e.raw_os_error()
                    == Some(windows_sys::Win32::Foundation::ERROR_ELEVATION_REQUIRED as i32) =>
            {
                Self::shell_open(path, dir, auth, args)
            }
            Err(e) => Err(e.into()),
        }
    }

    #[cfg(windows)]
    fn shell_open(
        path: &Path,
        dir: &Path,
        auth: Option<&Authorization>,
        args: &str,
    ) -> Result<Self> {
        use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        use windows_sys::Win32::UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL};
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let (file, directory) = (wide(path), wide(dir));
        let mut parameters = String::new();
        if let Some(login) = auth {
            for argument in login.arguments(args)? {
                parameters.push_str(argument);
                parameters.push(' ');
            }
        }
        parameters.push_str(args);
        let parameter = (!parameters.is_empty())
            .then(|| parameters.encode_utf16().chain([0]).collect::<Vec<_>>());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: if auth.is_some() {
                windows_sys::w!("runas")
            } else {
                windows_sys::w!("open")
            },
            lpFile: file.as_ptr(),
            lpParameters: parameter.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
            lpDirectory: directory.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        // Shell 扩展可能进入嵌套消息循环，因此由新线程维护独立的 STA，直至同步调用返回。
        // 清理 COM 环境前先读取 GetLastError，防止错误码被覆盖。
        let result = unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let ok = ShellExecuteExW(&mut info);
            let error = (ok == 0).then(std::io::Error::last_os_error);
            CoUninitialize();
            error
        };
        if let Some(error) = result {
            if error.raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_CANCELLED as i32)
            {
                anyhow::bail!("已取消系统权限确认");
            }
            return Err(error.into());
        }
        ensure!(!info.hProcess.is_null(), "系统未返回进程句柄，无法计时");
        // 指定 SEE_MASK_NOCLOSEPROCESS 后，调用方接管返回的进程句柄。
        Ok(Self::Handle(unsafe {
            std::os::windows::io::OwnedHandle::from_raw_handle(info.hProcess)
        }))
    }

    fn id(&self) -> Option<u32> {
        match self {
            Self::Direct(child) => Some(child.id()),
            #[cfg(windows)]
            Self::Handle(handle) => {
                use std::os::windows::io::AsRawHandle;
                use windows_sys::Win32::System::Threading::GetProcessId;
                // 提权后的子进程可能允许等待退出，却不允许查询进程 ID。
                let pid = unsafe { GetProcessId(handle.as_raw_handle()) };
                (pid != 0).then_some(pid)
            }
        }
    }

    fn exited(&mut self) -> std::io::Result<bool> {
        match self {
            Self::Direct(child) => Ok(child.try_wait()?.is_some()),
            #[cfg(windows)]
            Self::Handle(handle) => {
                use std::os::windows::io::AsRawHandle;
                use windows_sys::Win32::{
                    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
                    System::Threading::WaitForSingleObject,
                };
                // 以零超时检查退出状态时，进程句柄始终有效。
                match unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } {
                    WAIT_OBJECT_0 => Ok(true),
                    WAIT_TIMEOUT => Ok(false),
                    _ => Err(std::io::Error::last_os_error()),
                }
            }
        }
    }

    #[cfg(test)]
    fn take_stdin(&mut self) -> Option<std::process::ChildStdin> {
        match self {
            Self::Direct(child) => child.stdin.take(),
            #[cfg(windows)]
            Self::Handle(_) => panic!("该进程没有可用的标准输入"),
        }
    }
}

struct Save {
    state: LibraryState,
    sessions: Vec<PlaySession>,
    done: async_channel::Sender<Result<()>>,
}

enum LibraryWrite {
    Save(Save),
    Relocate {
        old: PathBuf,
        new: PathBuf,
        cover: Option<PathBuf>,
        done: async_channel::Sender<Result<()>>,
    },
}

pub struct Library {
    pub db: Database,
    pub restored: bool,
    pub data: Data,
    pub dir: PathBuf,
    pub cache: PathBuf,
    starting: std::collections::HashSet<PathBuf>,
    sessions: Vec<Session>,
    last_save: Cell<Instant>,
    writes: mpsc::Sender<LibraryWrite>,
}

pub struct PendingSave(async_channel::Receiver<Result<()>>);

impl PendingSave {
    pub async fn wait(self) -> Result<()> {
        self.0.recv().await.context("游戏库保存线程已停止")?
    }

    fn wait_blocking(self) -> Result<()> {
        self.0.recv_blocking().context("游戏库保存线程已停止")?
    }
}

impl Library {
    pub fn open(dir: PathBuf) -> Result<Self> {
        let db = Database::open(&dir)?;
        let mut saved = db.library()?;
        relocate::recover(&dir, &saved.games)?;
        let data = Data {
            games: saved.games.clone(),
            selected: saved.selected,
            wallpaper: saved.wallpaper.clone(),
            accounts: db.accounts()?,
            preview: None,
        };
        data.validate()?;
        let (writes, queued) = mpsc::channel::<LibraryWrite>();
        let writer = db.clone();
        std::thread::Builder::new()
            .name("ninix-library".into())
            .spawn(move || {
                let mut pending = Vec::new();
                for write in queued {
                    let Save {
                        state,
                        sessions,
                        done,
                    } = match write {
                        LibraryWrite::Save(save) => save,
                        LibraryWrite::Relocate {
                            old,
                            new,
                            cover,
                            done,
                        } => {
                            let result = (|| {
                                let game = saved
                                    .games
                                    .iter_mut()
                                    .find(|g| g.path == old)
                                    .context("游戏已移除")?;
                                writer.relocate_game(&old, &new, cover.as_deref())?;
                                game.path = new;
                                game.cover = cover;
                                Ok(())
                            })();
                            let _ = done.try_send(result);
                            continue;
                        }
                    };
                    pending.extend(sessions);
                    pending.retain(|row| state.games.iter().any(|g| g.path == row.path));
                    let result = writer.save_library(&saved, &state, &pending);
                    if result.is_ok() {
                        saved = state;
                        pending.clear();
                    } else {
                        pending.retain(|row| row.finished);
                    }
                    let _ = done.try_send(result);
                }
            })
            .context("无法启动游戏库保存线程")?;
        Ok(Self {
            db,
            restored: false,
            data,
            cache: crate::profile::cache(&dir),
            dir,
            starting: Default::default(),
            sessions: Vec::new(),
            last_save: Cell::new(Instant::now()),
            writes,
        })
    }

    pub fn save(&self) -> Result<()> {
        self.checkpoint()?.wait_blocking()
    }

    pub(crate) fn checkpoint(&self) -> Result<PendingSave> {
        self.save_sessions(Vec::new())
    }

    fn save_sessions(&self, mut sessions: Vec<PlaySession>) -> Result<PendingSave> {
        self.data.validate()?;
        let mut state = LibraryState {
            games: self.data.games.clone(),
            selected: self.data.selected,
            wallpaper: self.data.wallpaper.clone(),
        };
        // 用同一个时间采样更新累计时长和游玩历史，内存基数只在进程退出时增加。
        for live in &self.sessions {
            let row = live.record(false);
            if let Some(game) = state.games.iter_mut().find(|g| g.path == live.path) {
                game.seconds = game.seconds.saturating_add(row.seconds);
            }
            sessions.push(row);
        }
        let (done, pending) = async_channel::bounded(1);
        self.writes
            .send(LibraryWrite::Save(Save {
                state,
                sessions,
                done,
            }))
            .map_err(|_| anyhow::anyhow!("游戏库保存线程已停止"))?;
        self.last_save.set(Instant::now());
        Ok(PendingSave(pending))
    }

    pub fn add(&mut self, path: PathBuf) -> Result<usize> {
        self.select_executable(executable(&path)?)
    }

    pub fn locate(&mut self, product: Product, path: PathBuf) -> Result<usize> {
        ensure!(
            self.data.preview == Some(product),
            "当前游戏已切换，请重新选择"
        );
        let path = executable(&path)?;
        ensure!(
            Product::from_exe(&path) == Some(product),
            "请选择《{}》的游戏主程序",
            product.title()
        );
        self.select_executable(path)
    }

    fn select_executable(&mut self, path: PathBuf) -> Result<usize> {
        let previous = self.data.selected;
        let (index, added) = self.register(path);
        self.data.selected = index;
        if let Err(error) = self.save() {
            self.data.selected = previous;
            if added {
                self.data.games.pop();
            }
            return Err(error);
        }
        self.data.preview = None;
        Ok(index)
    }

    /// 在后台完成的安装只登记到游戏库，避免打断用户已经切换到的游戏。
    pub fn finish_install(&mut self, game: Product, path: PathBuf) -> Result<bool> {
        let select = self.data.preview == Some(game)
            || (self.data.preview.is_none() && self.data.games.is_empty());
        if select {
            self.add(path)?;
        } else {
            self.add_folder(vec![path])?;
        }
        Ok(select)
    }

    pub fn add_folder(&mut self, paths: Vec<PathBuf>) -> Result<usize> {
        let before = self.data.games.len();
        for path in paths
            .into_iter()
            .map(|p| executable(&p))
            .collect::<Result<Vec<_>>>()?
        {
            self.register(path);
        }
        if let Err(e) = self.save() {
            self.data.games.truncate(before);
            return Err(e);
        }
        Ok(self.data.games.len() - before)
    }

    pub fn set_cover(&mut self, path: Option<PathBuf>) -> Result<()> {
        ensure!(self.data.preview.is_none(), "安装完成后可设置自定义背景");
        let update = |data: &mut Data, path| {
            let slot = if let Some(game) = data.games.get_mut(data.selected) {
                &mut game.cover
            } else {
                &mut data.wallpaper
            };
            std::mem::replace(slot, path)
        };
        let old = update(&mut self.data, path);
        if let Err(e) = self.save() {
            update(&mut self.data, old);
            return Err(e);
        }
        Ok(())
    }

    fn register(&mut self, path: PathBuf) -> (usize, bool) {
        let games = &mut self.data.games;
        let key = path_key(&path);
        let found = games.iter().position(|g| path_key(&g.path) == key);
        let index = found.unwrap_or_else(|| {
            games.push(Game {
                name: game_name(&path),
                path,
                cover: if games.is_empty() {
                    self.data.wallpaper.clone()
                } else {
                    None
                },
                seconds: 0,
                last_played: None,
            });
            games.len() - 1
        });
        (index, found.is_none())
    }

    pub fn reorder(&mut self, index: usize, up: bool) -> Result<()> {
        let other = if up {
            index.checked_sub(1)
        } else {
            index.checked_add(1)
        }
        .context("无法继续移动")?;
        self.move_game(index, other)
    }

    /// 目标下标是松手后的最终位置。一次保存整个顺序，选中的安装随条目移动。
    pub fn move_game(&mut self, index: usize, other: usize) -> Result<()> {
        ensure!(
            index < self.data.games.len() && other < self.data.games.len(),
            "无法继续移动"
        );
        if index == other {
            return Ok(());
        }
        let previous = self.data.selected;
        let game = self.data.games.remove(index);
        self.data.games.insert(other, game);
        self.data.selected = if previous == index {
            other
        } else if index < previous && previous <= other {
            previous - 1
        } else if other <= previous && previous < index {
            previous + 1
        } else {
            previous
        };
        if let Err(e) = self.save() {
            let game = self.data.games.remove(other);
            self.data.games.insert(index, game);
            self.data.selected = previous;
            return Err(e);
        }
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Result<()> {
        ensure!(index < self.data.games.len(), "游戏不存在");
        ensure!(!self.starting(index), "请等待游戏启动完成");
        ensure!(!self.running(index), "请先退出正在运行的游戏");
        let previous = self.data.selected;
        let game = self.data.games.remove(index);
        self.data.selected = if previous > index {
            previous - 1
        } else {
            previous.min(self.data.games.len().saturating_sub(1))
        };
        if let Err(error) = self.save() {
            self.data.games.insert(index, game);
            self.data.selected = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn launch_configured(
        &mut self,
        index: usize,
        shortcut: Option<String>,
        login: impl FnOnce(Option<&str>) -> Result<Option<Login>> + Send + 'static,
    ) -> Result<Launch> {
        self.start(index, Stdio::inherit(), shortcut, login)
    }

    #[cfg(test)]
    pub fn launch(&mut self, index: usize) -> Result<Launch> {
        self.launch_with_stdin(index, Stdio::inherit())
    }

    #[cfg(test)]
    pub fn launch_with_login(&mut self, index: usize, login: Login) -> Result<Launch> {
        self.launch_configured(index, None, move |_| Ok(Some(login)))
    }

    pub fn starting(&self, index: usize) -> bool {
        self.data
            .games
            .get(index)
            .is_some_and(|game| self.starting.contains(&game.path))
    }

    #[cfg(test)]
    fn launch_with_stdin(&mut self, index: usize, stdin: Stdio) -> Result<Launch> {
        self.start(index, stdin, None, |_| Ok(None))
    }

    fn start(
        &mut self,
        index: usize,
        stdin: Stdio,
        shortcut: Option<String>,
        login: impl FnOnce(Option<&str>) -> Result<Option<Login>> + Send + 'static,
    ) -> Result<Launch> {
        ensure!(!self.starting(index), "游戏正在启动");
        ensure!(!self.running(index), "游戏已在运行");
        let path = self
            .data
            .games
            .get(index)
            .context("游戏不存在")?
            .path
            .clone();
        let original = path.clone();
        let dir = self.dir.clone();
        let (tx, ready) = async_channel::bounded(1);
        // 在独立线程启动游戏，避免在 GPUI 监听器内运行 Win32 消息循环。
        // 等待 UAC 确认时，界面仍需处理排队的视频帧和窗口事件。
        std::thread::Builder::new()
            .name("ninix-launch".into())
            .spawn(move || {
                let result = executable(&original).and_then(|exe| {
                    check_installation(&exe)?;
                    let options = Options::load(&dir, &original)
                        .context("启动设置不可用，请在游戏设置中重置")?;
                    if let Some(id) = shortcut {
                        ensure!(
                            options.shortcut_id.as_ref() == Some(&id),
                            "快捷方式已失效，请重新创建"
                        );
                        ensure!(!process::running_at(&exe, &exe)?, "游戏已在运行");
                        if let Some(program) = &options.program {
                            ensure!(
                                !process::running_at(program, program)?,
                                "自定义程序已在运行"
                            );
                        }
                    } else {
                        // 点击可能早于首次检测。只拦截已核对的安装，忽略刚退出的同名进程。
                        ensure!(
                            process::find_games(vec![original.clone()])?.is_empty(),
                            "游戏已在运行"
                        );
                    }
                    let (target, auth) = if let Some(program) = &options.program {
                        (executable(program)?, None)
                    } else {
                        let auth = login(options.account.as_deref())?
                            .map(|login| login.authorize(&original, &exe, &dir))
                            .transpose();
                        let auth = if options.account.is_some() {
                            auth.context("默认账号登录失败，请重新登录或在「启动设置」重选账号")?
                        } else {
                            auth?
                        };
                        (exe.clone(), auth)
                    };
                    // 授权可能耗时。启动前重新检查，并覆盖指向其他安装的自定义程序。
                    check_installation(&exe)?;
                    if target != exe {
                        check_installation(&target)?;
                    }
                    let args = options.prepare(&exe)?;
                    let changes = crate::launch_options::graphics::apply(&exe, &options)?;
                    let child = Process::spawn(&target, stdin, auth.as_ref(), &args)
                        .with_context(|| format!("无法启动 {}", target.display()))?;
                    if let Some(changes) = changes {
                        changes.commit();
                    }
                    let mut session = Session::new(&original, &target, child);
                    session.after = options.after;
                    session.free_cursor = options.free_cursor && options.program.is_none();
                    Ok(session)
                });
                let _ = tx.try_send(result);
            })
            .context("无法创建游戏启动线程")?;
        self.starting.insert(path.clone());
        Ok(Launch { path, ready })
    }

    pub fn finish_launch(&mut self, outcome: Outcome) -> Result<PendingSave> {
        // 等待 Windows 启动游戏期间，用户可能切换或移除其他游戏，因此按路径查找。
        ensure!(self.starting.remove(&outcome.path), "启动请求已结束");
        let session = outcome.result?;
        self.begin_session(session, 0).context("游戏已移除")?;
        self.checkpoint().context("游戏已启动，但无法保存启动记录")
    }

    fn begin_session(&mut self, session: Session, saved: u64) -> Option<usize> {
        let index = self
            .data
            .games
            .iter()
            .position(|g| g.path == session.path)?;
        let game = &mut self.data.games[index];
        // 保存和展示时会再加上完整的实时会话，先从内存基数中扣除上次快照。
        game.seconds = game.seconds.saturating_sub(saved);
        game.last_played = Some(session.started_at.clone());
        self.sessions.push(session);
        Some(index)
    }

    pub(crate) fn idle_paths(&self) -> Vec<PathBuf> {
        self.data
            .games
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.starting(*i) && !self.running(*i))
            .map(|(_, game)| game.path.clone())
            .collect()
    }

    pub(crate) fn detect(paths: Vec<PathBuf>, db: &Database) -> Result<Vec<Detected>> {
        process::find_games(paths)?
            .into_iter()
            .map(|mut session| {
                let previous = db.last_play_session(&session.path)?;
                let saved = previous.map_or(0, |row| session.resume(&row));
                Ok(Detected { session, saved })
            })
            .collect()
    }

    pub(crate) fn attach(&mut self, detected: Detected) -> Option<usize> {
        let Detected { mut session, saved } = detected;
        // 快照返回时安装可能已移除、重新定位或通过 Ninix 启动。
        if self.restored
            || self.starting.contains(&session.path)
            || self
                .sessions
                .iter()
                .any(|s| s.path == session.path || s.pid.is_some() && s.pid == session.pid)
            || session.process.exited().ok()?
        {
            return None;
        }
        self.begin_session(session, saved)
    }

    pub fn session(&self, index: usize) -> Option<&Session> {
        let game = self.data.games.get(index)?;
        self.sessions.iter().find(|s| s.path == game.path)
    }

    pub fn running(&self, index: usize) -> bool {
        self.session(index).is_some()
    }

    pub fn launching(&self) -> bool {
        !self.starting.is_empty()
    }

    pub fn active(&self) -> bool {
        !self.sessions.is_empty()
    }

    pub fn seconds(&self, index: usize) -> u64 {
        let base = self.data.games.get(index).map_or(0, |g| g.seconds);
        let elapsed = self.session(index).map_or(0, Session::seconds);
        base.saturating_add(elapsed)
    }

    pub fn tick(&mut self) -> Result<Option<PendingSave>> {
        if !self.active() {
            return Ok(None);
        }
        let mut exited = Vec::new();
        for index in (0..self.sessions.len()).rev() {
            let session = &mut self.sessions[index];
            if session.free_cursor
                && let Some(pid) = session.pid
            {
                use windows_sys::Win32::UI::WindowsAndMessaging::*;
                unsafe {
                    let mut foreground = 0;
                    GetWindowThreadProcessId(GetForegroundWindow(), &mut foreground);
                    if foreground == pid {
                        ClipCursor(std::ptr::null());
                    }
                }
            }
            if session.process.exited().context("无法检查游戏进程")? {
                let record = session.record(true);
                if let Some(game) = self.data.games.iter_mut().find(|g| g.path == session.path) {
                    game.seconds = game.seconds.saturating_add(record.seconds);
                }
                self.sessions.swap_remove(index);
                exited.push(record);
            }
        }
        if !exited.is_empty() || self.last_save.get().elapsed() >= SAVE_INTERVAL {
            return self.save_sessions(exited).map(Some);
        }
        Ok(None)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // 释放进程句柄不会等待或终止游戏。
        if !self.restored {
            let _ = self.save();
        }
    }
}

pub fn write_export(mut path: PathBuf, json: &[u8]) -> Result<()> {
    if path.extension().is_none() {
        path.set_extension("json");
    }
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("json")),
        "请使用 .json 扩展名"
    );
    let mut file = File::create_new(&path).context("请使用新的文件名并检查目录权限")?;
    file.write_all(json)?;
    file.sync_all()?;
    Ok(())
}

pub(crate) fn replace_file(target: &Path, bytes: &[u8]) -> Result<()> {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let temp = target.with_extension(format!("{}.{}.tmp", std::process::id(), nonce));
    let mut file = File::create_new(&temp)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    Ok(result?)
}

pub(crate) fn is_exe(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
}

fn check_installation(exe: &Path) -> Result<()> {
    use crate::install_state::{INSTALL, LOCK, UPDATE};
    let root = crate::catalog::install_root(exe).context("找不到游戏目录")?;
    for (name, message) in [
        (LOCK, "安装组件正在使用游戏目录，请稍后再试"),
        (
            UPDATE,
            if ninix_kuro_sdk::install::identify(exe).is_some() {
                "鸣潮更新未完成，请继续任务或在游戏设置中选择「检查更新」"
            } else {
                "游戏更新或修复未完成，请继续任务或在游戏设置中选择「修复游戏」"
            },
        ),
        (INSTALL, "游戏尚未安装完成，请继续下载或修复游戏"),
    ] {
        match root.join(name).symlink_metadata() {
            Ok(_) => anyhow::bail!(message),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e).context("无法确认游戏安装状态，请检查目录权限"),
        }
    }
    Ok(())
}

fn executable(path: &Path) -> Result<PathBuf> {
    ensure!(is_exe(path), "请选择 .exe 文件");
    let path = path
        .canonicalize()
        .with_context(|| format!("找不到游戏文件 {}", path.display()))?;
    ensure!(path.is_file() && is_exe(&path), "请选择有效的 .exe 文件");
    Ok(normal_path(path))
}

fn normal_path(path: PathBuf) -> PathBuf {
    // 资源管理器需要常规盘符路径。长路径或特殊路径仍保留扩展路径前缀。
    #[cfg(windows)]
    if let Some(normal) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\"))
        && Path::new(normal).is_absolute()
        && normal.encode_utf16().count() < 260
        && Path::new(normal).canonicalize().is_ok_and(|p| p == path)
    {
        return PathBuf::from(normal);
    }
    path
}

pub(crate) fn game_name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    recognized(path).unwrap_or(&stem).to_owned()
}

fn recognized(path: &Path) -> Option<&'static str> {
    if let Some(game) = Product::from_exe(path) {
        return Some(game.title());
    }
    let stem = path.file_stem()?.to_string_lossy();
    Some(match stem.to_ascii_lowercase().as_str() {
        "endfield" => "明日方舟：终末地",
        "pgr" | "punishing gray raven" => "战双帕弥什",
        "snowbreak" => "尘白禁区",
        "nikke" => "胜利女神：妮姬",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Result<Self> {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let path = env::temp_dir().join(format!(
                "ninix-test-{}-{}-{}",
                std::process::id(),
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path)?;
            Ok(Self(path))
        }

        fn file(&self, name: &str) -> Result<PathBuf> {
            let path = self.0.join(name);
            File::create_new(&path)?;
            Ok(path)
        }

        fn saved(&self) -> Result<Data> {
            let db = Database::open(&self.0)?;
            let library = db.library()?;
            let mut accounts = db.accounts()?;
            for a in &mut accounts {
                a.records = db.pulls(&a.id)?;
            }
            Ok(Data {
                games: library.games,
                selected: library.selected,
                wallpaper: library.wallpaper,
                accounts,
                preview: None,
            })
        }

        // 两个平台的工具都会等待标准输入结束，测试可通过关闭输入来控制子进程退出时机。
        fn reader(&self) -> Result<PathBuf> {
            #[cfg(windows)]
            {
                let program =
                    PathBuf::from(env::var_os("SystemRoot").context("SystemRoot 未设置")?)
                        .join("System32/sort.exe");
                let path = self.0.join("reader.exe");
                fs::copy(program, &path)?;
                Ok(path)
            }
            #[cfg(unix)]
            {
                let path = self.0.join("cat.exe");
                fs::copy("/bin/cat", &path)?;
                Ok(path)
            }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn theme_changes_preserve_media_settings_on_restart() -> Result<()> {
        use crate::{media::Media, theme::Theme};
        let dir = TestDir::new()?;
        let path = dir.0.join("settings.json");
        let prefs = serde_json::json!({"modes":{"demo.exe":"Picture"}, "offline":true, "theme":"LV.999", "records_collapsed":true});
        fs::write(&path, serde_json::to_vec(&prefs)?)?;
        let mut media = Media::open(&dir.0);
        assert_eq!(media.ui_theme(), Theme::Lv999);
        assert!(!media.news_collapsed());
        media.toggle_news(&dir.0)?;
        for (theme, name, _) in Theme::ALL
            .into_iter()
            .cycle()
            .skip(1)
            .take(Theme::ALL.len())
        {
            media.set_ui_theme(&dir.0, theme)?;
            media = Media::open(&dir.0);
            assert_eq!(media.ui_theme(), theme);
            assert!(media.offline());
            let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
            assert_eq!(saved["theme"], name);
            assert_eq!(saved["modes"], prefs["modes"]);
            assert!(media.records_collapsed());
            assert!(media.news_collapsed());
        }
        fs::write(&path, br#"{"theme":"future", "offline":true}"#)?;
        let mut media = Media::open(&dir.0);
        assert_eq!(media.ui_theme(), Theme::Lv999);
        assert!(media.offline());
        assert!(media.set_ui_theme(&path, Theme::Philia093).is_err());
        assert_eq!(media.ui_theme(), Theme::Lv999);
        Ok(())
    }

    #[test]
    fn kuro_preview_and_locating_are_scoped_to_the_requested_product() -> Result<()> {
        let dir = TestDir::new()?;
        let mut lib = Library::open(dir.0.clone())?;
        let star = dir.file("StarRail.exe")?;
        lib.add(star.clone())?;
        let exe = dir.file("Wuthering Waves.exe")?;
        let wuwa = Product::Kuro(ninix_kuro_sdk::catalog::Game::WutheringWaves);
        assert!(lib.locate(wuwa, exe.clone()).is_err());
        lib.data.preview = Some(wuwa);
        assert_eq!(lib.data.current_name(), Some("鸣潮"));
        assert!(lib.data.current().is_none() && lib.data.cover().is_none());
        assert!(lib.data.selected_game().is_none() && lib.data.product() == Some(wuwa));
        assert!(lib.locate(wuwa, star).is_err());
        assert_eq!(dir.saved()?.games.len(), 1);
        assert!(!lib.finish_install(
            Product::Hoyo(LauncherGame::Zenless),
            dir.file("ZenlessZoneZero.exe")?
        )?);
        assert_eq!(lib.data.preview, Some(wuwa));
        assert_eq!(dir.saved()?.selected, 0);
        lib.locate(wuwa, exe)?;
        let saved = dir.saved()?;
        assert_eq!(saved.current_name(), Some("鸣潮"));
        assert!(!uninstall::supported(&saved.current().unwrap().path));
        assert!(saved.selected_game().is_none() && saved.product() == Some(wuwa));
        assert!(saved.has_product(Product::Hoyo(LauncherGame::StarRail)));
        Ok(())
    }

    #[test]
    fn discovery_pairs_kuro_processes_without_merging_installations() -> Result<()> {
        let dir = TestDir::new()?;
        let root = dir.0.join("Wuthering Waves Game");
        fs::create_dir_all(root.join("Client/Binaries/Win64"))?;
        let client = root.join("Client/Binaries/Win64/Client-Win64-Shipping.exe");
        fs::write(&client, [])?;
        let first = root.join("Wuthering Waves.exe");
        fs::write(&first, [])?;
        let second = dir.file("WutheringWaves.exe")?;
        let star = dir.file("StarRail.exe")?;
        let mut found = discover(&root)?;
        assert_eq!(found.len(), 1);
        assert_eq!(path_key(&found[0]), path_key(&first));
        found = discover(&dir.0)?;
        assert_eq!(found.len(), 3);
        let mut lib = Library::open(dir.0.clone())?;
        lib.add_folder(found)?;
        for exe in [first, second, star] {
            assert!(
                lib.data
                    .games
                    .iter()
                    .any(|g| path_key(&g.path) == path_key(&exe))
            );
        }
        assert_eq!(
            lib.data.games.iter().filter(|g| g.name == "鸣潮").count(),
            2
        );
        assert_eq!(
            Product::from_exe(&client),
            Product::from_exe(&root.join("Wuthering Waves.exe"))
        );
        Ok(())
    }

    #[test]
    fn finishing_install_only_selects_the_previewed_game() -> Result<()> {
        let dir = TestDir::new()?;
        let mut lib = Library::open(dir.0.clone())?;
        lib.add(dir.file("YuanShen.exe")?)?;
        let zenless = dir.file("ZenlessZoneZero.exe")?;
        assert!(!lib.finish_install(Product::Hoyo(LauncherGame::Zenless), zenless.clone())?);
        assert_eq!(lib.data.current_name(), Some("原神"));
        lib.data.preview = Some(Product::Hoyo(LauncherGame::StarRail));
        assert!(!lib.finish_install(Product::Hoyo(LauncherGame::Zenless), zenless)?);
        assert_eq!(
            lib.data.preview,
            Some(Product::Hoyo(LauncherGame::StarRail))
        );
        assert_eq!(lib.data.games.len(), 2);
        assert!(lib.finish_install(
            Product::Hoyo(LauncherGame::StarRail),
            dir.file("StarRail.exe")?
        )?);
        assert_eq!(lib.data.preview, None);
        assert_eq!(lib.data.current_name(), Some("崩坏：星穹铁道"));
        Ok(())
    }

    #[test]
    fn games_selection_and_import_round_trip() -> Result<()> {
        let dir = TestDir::new()?;
        let first = dir.file("YuanShen.EXE")?;
        let second = dir.file("StarRail.exe")?;
        let third = dir.file("本地 游戏.exe")?;
        let mut library = Library::open(dir.0.clone())?;
        assert!(library.add(dir.file("not-executable.txt")?).is_err());
        assert!(library.add(dir.0.join("missing.exe")).is_err());
        assert_eq!(library.add(first.clone())?, 0);
        assert_eq!(library.add(second.clone())?, 1);
        assert_eq!(library.add(third.clone())?, 2);
        assert_eq!(library.add(dir.0.join(".").join("StarRail.exe"))?, 1);
        assert_eq!(library.data.games.len(), 3);
        assert_eq!(library.data.selected, 1);
        assert_eq!(library.data.games[0].name, "原神");
        assert_eq!(library.data.games[1].name, "崩坏：星穹铁道");
        assert_eq!(library.data.games[2].name, "本地 游戏");
        library.remove(0)?;
        assert_eq!(library.data.selected, 0);
        assert!(first.is_file());
        library.data.wallpaper = Some(dir.file("背景.png")?);
        library.db.merge_gacha(ninix_core::uigf::parse_str(
            r#"{"hk4e":[{"uid":"DEMO-01","list":[{"id":"1","gacha_type":"301","name":"测试","rank_type":"4","time":"2026-01-01 00:00:00"}]}]}"#,
        )?)?;
        library.save()?;
        drop(library);

        let mut library = Library::open(dir.0.clone())?;
        assert_eq!(library.data.games[0].name, "崩坏：星穹铁道");
        assert_eq!(library.data.wallpaper, Some(dir.0.join("背景.png")));
        assert!(library.data.accounts[0].records.is_empty());
        assert_eq!(
            library.db.pulls(&library.data.accounts[0].id)?[0].name,
            "测试"
        );
        library.remove(0)?;
        library.remove(0)?;
        assert!(library.remove(0).is_err());
        assert!(library.launch(0).is_err());
        assert_eq!(library.data.selected, 0);
        assert!(second.is_file() && third.is_file());
        Ok(())
    }

    #[test]
    fn invalid_database_is_never_overwritten() -> Result<()> {
        let dir = TestDir::new()?;
        let path = dir.0.join(ninix_storage::FILE_NAME);
        fs::write(&path, b"not a database")?;
        assert!(Library::open(dir.0.clone()).is_err());
        assert_eq!(fs::read(&path)?, b"not a database");
        Ok(())
    }

    #[test]
    fn queued_checkpoints_cannot_overwrite_a_newer_edit_on_exit() -> Result<()> {
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        library.add(dir.file("Game.exe")?)?;
        library.data.games[0].seconds = 30;
        let first = library.checkpoint()?;
        library.data.games[0].seconds = 60;
        drop(library.checkpoint()?);
        let cover = dir.file("cover.jpg")?;
        library.set_cover(Some(cover.clone()))?;
        first.wait_blocking()?;
        let saved = dir.saved()?;
        assert_eq!(saved.games[0].seconds, 60);
        assert_eq!(saved.cover(), Some(&cover));
        library.data.games[0].seconds = 90;
        drop(library);
        assert_eq!(dir.saved()?.games[0].seconds, 90);
        Ok(())
    }

    #[test]
    fn moving_games_preserves_selection_preview_and_saved_order() -> Result<()> {
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        for i in 0..5 {
            library.add(dir.file(&format!("Game{i}.exe"))?)?;
        }
        library.data.selected = 2;
        let selected = library.data.games[2].path.clone();
        let paths = |data: &Data| {
            data.games
                .iter()
                .map(|g| g.path.clone())
                .collect::<Vec<_>>()
        };
        let mut expected = paths(&library.data);
        library.data.preview = Some(Product::Hoyo(LauncherGame::StarRail));
        for (from, to) in [(0, 4), (4, 1), (2, 0), (0, 4), (4, 4)] {
            let moved = expected.remove(from);
            expected.insert(to, moved);
            library.move_game(from, to)?;
            let saved = dir.saved()?;
            assert_eq!(paths(&saved), expected);
            assert_eq!(saved.games[saved.selected].path, selected);
            assert_eq!(
                library.data.preview,
                Some(Product::Hoyo(LauncherGame::StarRail))
            );
        }
        assert!(library.move_game(5, 0).is_err());
        assert!(library.move_game(0, 5).is_err());
        library.data.games[0].seconds = u64::MAX;
        assert!(library.move_game(4, 0).is_err());
        assert_eq!(paths(&library.data), expected);
        assert_eq!(library.data.games[library.data.selected].path, selected);
        assert_eq!(paths(&dir.saved()?), expected);
        Ok(())
    }

    #[test]
    fn failed_transaction_leaves_library_intact() -> Result<()> {
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        library.add(dir.file("Game.exe")?)?;
        library.data.games[0].seconds = u64::MAX;
        assert!(library.add(dir.file("Other.exe")?).is_err());
        assert_eq!(library.data.games.len(), 1);
        assert_eq!(dir.saved()?.games[0].seconds, 0);
        Ok(())
    }

    #[test]
    fn failed_replacement_cleans_up_only_the_temporary_file() -> Result<()> {
        let dir = TestDir::new()?;
        let target = dir.0.join("settings.json");
        fs::create_dir(&target)?;
        let original = target.join("keep");
        fs::write(&original, b"original")?;
        assert!(replace_file(&target, b"replacement").is_err());
        assert_eq!(fs::read(&original)?, b"original");
        assert_eq!(fs::read_dir(&dir.0)?.count(), 1);
        Ok(())
    }

    fn finish(library: &mut Library, launch: Launch) -> Result<()> {
        library
            .finish_launch(Outcome {
                path: launch.path,
                result: launch.ready.recv_blocking().context("无启动结果").flatten(),
            })?
            .wait_blocking()
    }

    #[test]
    fn pending_start_follows_path_and_rejects_duplicate_launch_or_removal() -> Result<()> {
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        library.add(dir.file("Other.exe")?)?;
        library.add(dir.reader()?)?;
        let launch = library.launch_with_stdin(1, Stdio::piped())?;
        assert!(library.starting(1) && !library.active());
        assert!(library.check_location(&launch.path, None).is_err());
        assert!(library.session(1).is_none());
        assert!(library.launch(1).is_err() && library.remove(1).is_err());
        library.remove(0)?;
        library.add(dir.file("Next.exe")?)?;
        assert!(library.starting(0) && !library.starting(1));
        assert!(dir.saved()?.games[0].last_played.is_none());
        finish(&mut library, launch)?;
        assert!(library.running(0) && !library.starting(0) && !library.running(1));
        assert!(
            library
                .check_location(&library.data.games[0].path, None)
                .is_err()
        );
        assert!(
            library
                .check_location(&library.data.games[1].path, None)
                .is_ok()
        );
        let current = library.session(0).unwrap();
        if let Process::Direct(child) = &current.process {
            assert_eq!(current.pid, Some(child.id()));
        }
        assert_eq!(
            current.executable,
            current.path.file_name().unwrap().to_string_lossy()
        );
        assert!(library.session(1).is_none());
        assert!(dir.saved()?.games[0].last_played.is_some());
        drop(library.sessions[0].process.take_stdin());
        Ok(())
    }

    #[test]
    fn an_unsigned_game_never_starts_or_updates_playtime_and_can_be_retried() -> Result<()> {
        use std::sync::{Arc, atomic::AtomicBool};
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        library.add(dir.file("StarRail.exe")?)?;
        fs::write(
            dir.0.join("config.ini"),
            "[General]\nchannel=1\nsub_channel=1\ngame_biz=hkrpg_cn\ncps=hyp_mihoyo",
        )?;
        for _ in 0..2 {
            let login = Login::new(
                Arc::new("stoken=synthetic;mid=sample".into()),
                "42".into(),
                |_| panic!("must not make an authenticated request"),
                Arc::new(AtomicBool::new(true)),
            );
            let launch = library.launch_with_login(0, login)?;
            assert!(library.starting(0));
            let err = finish(&mut library, launch).unwrap_err();
            assert!(err.to_string().contains("数字签名"), "{err:#}");
            assert!(!library.starting(0) && !library.active());
            assert_eq!(library.seconds(0), 0);
            assert!(dir.saved()?.games[0].last_played.is_none());
        }
        Ok(())
    }

    #[test]
    fn unfinished_installation_blocks_launch_before_login_without_a_task() -> Result<()> {
        use crate::install_state::{INSTALL, LOCK, UPDATE};
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        let exe = dir.file("StarRail.exe")?;
        library.add(exe.clone())?;
        let other = dir.0.join("另一份安装");
        fs::create_dir(&other)?;
        let other_exe = other.join("StarRail.exe");
        fs::write(&other_exe, [])?;
        for marker in [INSTALL, UPDATE, LOCK] {
            let file = dir.file(marker)?;
            let launch = library.launch_configured(0, None, |_| anyhow::bail!("不应请求登录"))?;
            let err = finish(&mut library, launch).unwrap_err();
            assert!(err.to_string().contains("游戏"), "{err:#}");
            assert!(!library.starting(0) && !library.active());
            assert!(dir.saved()?.games[0].last_played.is_none());
            check_installation(&other_exe)?;
            fs::remove_file(file)?;
            check_installation(&exe)?;
        }
        Ok(())
    }

    #[test]
    fn missing_executable_releases_pending_and_allows_retry() -> Result<()> {
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        let path = dir.file("Missing.exe")?;
        library.add(path.clone())?;
        fs::remove_file(path)?;
        for _ in 0..2 {
            let launch = library.launch(0)?;
            assert!(finish(&mut library, launch).is_err());
            assert!(library.starting.is_empty() && !library.active());
            assert_eq!(library.seconds(0), 0);
            assert!(dir.saved()?.games[0].last_played.is_none());
        }
        library.remove(0)
    }

    #[test]
    fn live_time_checkpoints_and_exit_are_counted_once() -> Result<()> {
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        assert!(library.tick()?.is_none());
        library.add(dir.file("Other.exe")?)?;
        library.add(dir.reader()?)?;
        let accounts = ninix_core::uigf::parse_str(include_str!("../../../samples/demo.json"))?;
        library.db.merge_gacha(accounts.clone())?;
        let base = 17;
        library.data.games[1].seconds = base;
        let before = Instant::now();
        let launch = library.launch_with_stdin(1, Stdio::piped())?;
        finish(&mut library, launch)?;
        assert!(library.running(1));
        assert!(library.launch(1).is_err());
        assert!(library.remove(1).is_err());
        library.remove(0)?;
        assert!(library.running(0));
        thread::sleep(Duration::from_millis(1100));
        library.last_save.set(Instant::now() - SAVE_INTERVAL);
        library.tick()?.expect("应保存定时快照").wait_blocking()?;
        assert!(library.active());
        let saved = dir.saved()?;
        assert_eq!(
            serde_json::to_value(saved.accounts)?,
            serde_json::to_value(accounts)?
        );
        let checkpoint = saved.games[0].seconds;
        assert!(checkpoint > base && library.seconds(0) >= checkpoint);
        assert!(library.session(0).unwrap().seconds() < library.seconds(0));

        drop(library.sessions[0].process.take_stdin());
        let deadline = Instant::now() + Duration::from_secs(10);
        while library.active() {
            assert!(Instant::now() < deadline, "子进程未按预期退出");
            thread::sleep(Duration::from_millis(20));
            if let Some(save) = library.tick()? {
                save.wait_blocking()?;
            }
        }
        assert!(library.tick()?.is_none());
        assert!(library.session(0).is_none());
        let saved = dir.saved()?;
        let total = saved.games[0].seconds;
        assert!(saved.games[0].last_played.is_some());
        assert!((checkpoint..=base + before.elapsed().as_secs()).contains(&total));
        assert_eq!(library.seconds(0), total);
        Ok(())
    }

    #[test]
    fn external_process_follows_its_path_and_rejects_stale_detection() -> Result<()> {
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        let path = dir.reader()?;
        library.add(path.clone())?;
        fs::create_dir(dir.0.join("副本"))?;
        library.add(dir.file("副本/reader.exe")?)?;
        let mut child = Command::new(&path).stdin(Stdio::piped()).spawn()?;
        let scan = |lib: &Library| -> Result<_> {
            let mut found = Library::detect(lib.idle_paths(), &lib.db)?;
            assert_eq!(found.len(), 1);
            Ok(found.pop().unwrap())
        };
        let stale = scan(&library)?;
        library.remove(0)?;
        assert!(library.attach(stale).is_none());
        assert!(Library::detect(library.idle_paths(), &library.db)?.is_empty());
        library.add(path.clone())?;
        let session = scan(&library)?;
        let launch = library.launch(1)?;
        assert!(library.attach(session).is_none());
        assert!(
            finish(&mut library, launch)
                .unwrap_err()
                .to_string()
                .contains("已在运行")
        );
        let session = scan(&library)?;
        let duplicate = scan(&library)?;
        library.move_game(1, 0)?;
        assert_eq!(library.attach(session), Some(0));
        assert!(library.attach(duplicate).is_none());
        assert_eq!(library.session(0).unwrap().pid, Some(child.id()));
        assert!(!library.running(1));
        assert!(library.launch(0).is_err() && library.remove(0).is_err());
        library.save()?;
        child.wait()?;
        library.tick()?.unwrap().wait_blocking()?;
        assert!(!library.active());
        let rows = library.db.play_sessions(&path)?;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].finished);
        Ok(())
    }

    #[test]
    fn overlapping_instances_only_add_time_after_the_previous_session() -> Result<()> {
        let dir = TestDir::new()?;
        let path = dir.reader()?;
        let mut child = Command::new(&path).stdin(Stdio::piped()).spawn()?;
        let mut session = process::find_games(vec![path.clone()])?.pop().unwrap();
        let previous = PlaySession {
            path,
            id: "first".into(),
            started_at: "2026-05-01 23:59:40".into(),
            seconds: 30,
            finished: true,
        };
        session.started_at = "2026-05-01 23:59:55".into();
        session.elapsed = Duration::from_secs(20);
        assert_eq!(session.resume(&previous), 0);
        assert_eq!(session.started_at, "2026-05-02 00:00:10");
        assert_eq!(session.elapsed, Duration::from_secs(5));
        // 重开时仍从扣除重叠区间后的起点续计。
        let snapshot = session.record(false);
        session.started_at = "2026-05-01 23:59:55".into();
        session.elapsed = Duration::from_secs(23);
        assert_eq!(session.resume(&snapshot), snapshot.seconds);
        assert_eq!(session.started_at, snapshot.started_at);
        assert_eq!(session.elapsed, Duration::from_secs(8));
        child.wait()?;
        Ok(())
    }

    #[test]
    fn restart_resumes_a_direct_launch_without_adding_its_checkpoint_twice() -> Result<()> {
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        let path = dir.reader()?;
        library.add(path.clone())?;
        library.data.games[0].seconds = 123;
        let launch = library.launch_with_stdin(0, Stdio::piped())?;
        finish(&mut library, launch)?;
        let session = &mut library.sessions[0];
        let input = session.process.take_stdin();
        let id = session.id.clone();
        session.started -= Duration::from_secs(5);
        drop(library);

        let mut reopened = Library::open(dir.0.clone())?;
        let mut found = Library::detect(reopened.idle_paths(), &reopened.db)?
            .pop()
            .unwrap();
        assert_eq!(found.session.id, id);
        assert_eq!(found.session.after, After::Keep);
        assert!(!found.session.free_cursor);
        found.session.elapsed = Duration::from_secs(12);
        assert_eq!(reopened.attach(found), Some(0));
        assert_eq!(reopened.data.games[0].seconds, 123);
        reopened.save()?;
        assert_eq!(dir.saved()?.games[0].seconds, 135);
        assert_eq!(reopened.db.play_sessions(&path)?.len(), 1);
        drop(input);
        Ok(())
    }

    #[test]
    fn dropping_the_launcher_saves_an_active_session() -> Result<()> {
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        library.add(dir.reader()?)?;
        let launch = library.launch_with_stdin(0, Stdio::piped())?;
        finish(&mut library, launch)?;
        let input = library.sessions[0].process.take_stdin();
        library.sessions[0].started -= Duration::from_secs(3);
        drop(library);
        assert!(dir.saved()?.games[0].seconds >= 3);
        drop(input);
        Ok(())
    }

    #[test]
    fn discover_only_known_main_executables() -> Result<()> {
        let dir = TestDir::new()?;
        fs::create_dir_all(dir.0.join("miHoYo/Star Rail Game/StarRail_Data"))?;
        let exe = dir.file("miHoYo/Star Rail Game/StarRail.exe")?;
        dir.file("miHoYo/Star Rail Game/UnityCrashHandler64.exe")?;
        dir.file("miHoYo/Star Rail Game/StarRail_Data/StarRail.exe")?;
        dir.file("update.exe")?;
        assert_eq!(discover(&dir.0)?, vec![executable(&exe)?]);
        Ok(())
    }

    #[test]
    fn export_to_disk_can_be_reopened_and_never_overwrites_a_backup() -> Result<()> {
        use ninix_core::uigf;
        let dir = TestDir::new()?;
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../samples/demo.json");
        let accounts = uigf::parse_file(&sample)?;
        assert_eq!(accounts.len(), 3);
        for account in accounts {
            let json = serde_json::to_vec_pretty(&uigf::export_v4(&account)?)?;
            let base = dir.0.join(account.game.key());
            write_export(base.clone(), &json)?;
            let path = base.with_extension("json");
            assert!(write_export(path.clone(), b"{}").is_err());
            assert!(write_export(base.with_extension("exe"), &json).is_err());
            let reloaded = uigf::parse_file(&path)?;
            assert_eq!(reloaded[0].id, account.id);
            assert_eq!(reloaded[0].records.len(), account.records.len());
            assert_eq!(fs::read(path)?, json);
        }
        Ok(())
    }

    #[test]
    fn scanning_preserves_selection_and_per_game_covers() -> Result<()> {
        let dir = TestDir::new()?;
        let a = dir.file("StarRail.exe")?;
        let b = dir.file("YuanShen.exe")?;
        let cover = dir.file("sunset.jpg")?;
        let mut lib = Library::open(dir.0.clone())?;
        lib.add(a.clone())?;
        lib.set_cover(Some(cover.clone()))?;
        assert_eq!(lib.add_folder(vec![a.clone(), b.clone()])?, 1);
        assert_eq!(lib.data.selected_game(), Some(GameId::StarRail));
        assert_eq!(lib.data.cover(), Some(&cover));
        lib.add(b)?;
        assert_eq!(lib.data.cover(), None);
        lib.add(a)?;
        assert_eq!(dir.saved()?.cover(), Some(&cover));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn shell_process_handle_reports_exit_without_elevation() -> Result<()> {
        let program = PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32/whoami.exe");
        let mut process = Process::shell_open(&program, program.parent().unwrap(), None, "")?;
        let limit = Instant::now() + Duration::from_secs(10);
        while !process.exited()? {
            assert!(Instant::now() < limit);
            thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    }
}
