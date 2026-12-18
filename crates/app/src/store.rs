use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use chrono::Local;
use ninix_core::{GachaAccount, GameId};
use serde::{Deserialize, Serialize};

use crate::game_login::{Authorization, Login};

const FILE_NAME: &str = "library.json";
const SAVE_INTERVAL: Duration = Duration::from_secs(30);

pub fn data_dir(overrides: [Option<OsString>; 3], local: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(path) = overrides.into_iter().flatten().find(|s| !s.is_empty()) {
        return Ok(path.into());
    }
    let root = local.context("无法定位本地数据目录")?;
    let current = root.join("Ninix");
    // 沿用已有数据目录中的会话锁和离线资源。新版目录为空时，继续查找旧版游戏库。
    for dir in [&current, &root.join("Animula"), &root.join("Lumen")] {
        for file in [
            FILE_NAME,
            "miyoushe.bin",
            "appearance.json",
            "beyond.json",
            "screenshot-folders.json",
        ] {
            if dir.join(file).try_exists()? {
                return Ok(dir.to_owned());
            }
        }
    }
    Ok(current)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Data {
    pub games: Vec<Game>,
    pub selected: usize,
    pub accounts: Vec<GachaAccount>,
    pub wallpaper: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Game {
    pub name: String,
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<PathBuf>,
    pub seconds: u64,
    pub last_played: Option<String>,
}

impl Data {
    pub fn cover(&self) -> Option<&PathBuf> {
        match self.games.get(self.selected) {
            Some(game) => game.cover.as_ref(),
            None => self.wallpaper.as_ref(),
        }
    }

    pub fn selected_game(&self) -> Option<GameId> {
        let current = self.games.get(self.selected)?;
        GameId::ALL.into_iter().find(|g| g.title() == current.name)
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
    path: PathBuf,
    child: Process,
    started: Instant,
    pub executable: String,
    pub pid: Option<u32>,
}

impl Session {
    pub fn seconds(&self) -> u64 {
        self.started.elapsed().as_secs()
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
    Shell(std::os::windows::io::OwnedHandle),
}

impl Process {
    fn spawn(path: &Path, stdin: Stdio, auth: Option<&Authorization>) -> Result<Self> {
        let dir = path.parent().context("无法确定游戏目录")?;
        let mut command = Command::new(path);
        if let Some(auth) = auth {
            command.arg(auth.argument()?);
        }
        match command.current_dir(dir).stdin(stdin).spawn() {
            Ok(child) => Ok(Self::Direct(child)),
            #[cfg(windows)]
            Err(e)
                if e.raw_os_error()
                    == Some(windows_sys::Win32::Foundation::ERROR_ELEVATION_REQUIRED as i32) =>
            {
                Self::shell_open(path, dir, auth)
            }
            Err(e) => Err(e.into()),
        }
    }

    #[cfg(windows)]
    fn shell_open(path: &Path, dir: &Path, auth: Option<&Authorization>) -> Result<Self> {
        use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        use windows_sys::Win32::UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL};
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let (file, directory) = (wide(path), wide(dir));
        // 只允许传入一个已验证的登录票据参数，且不得含引号或空格。
        let parameter = auth
            .map(Authorization::argument)
            .transpose()?
            .map(|arg| arg.encode_utf16().chain([0]).collect::<Vec<_>>());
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
        Ok(Self::Shell(unsafe {
            std::os::windows::io::OwnedHandle::from_raw_handle(info.hProcess)
        }))
    }

    fn id(&self) -> Option<u32> {
        match self {
            Self::Direct(child) => Some(child.id()),
            #[cfg(windows)]
            Self::Shell(handle) => {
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
            Self::Shell(handle) => {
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
            Self::Shell(_) => panic!("test executable unexpectedly required elevation"),
        }
    }
}

pub struct Library {
    pub data: Data,
    pub dir: PathBuf,
    starting: std::collections::HashSet<PathBuf>,
    sessions: Vec<Session>,
    last_save: Cell<Instant>,
    // 保留上次读取或写入的原始字节，避免保存时覆盖其他程序的修改。
    saved: RefCell<Option<Vec<u8>>>,
}

impl Library {
    pub fn open(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&dir).with_context(|| format!("无法创建数据目录 {}", dir.display()))?;
        let path = dir.join(FILE_NAME);
        let saved = read_existing(&path)?;
        let data = match &saved {
            Some(bytes) => serde_json::from_slice::<Data>(bytes).with_context(|| {
                format!("数据文件损坏或版本不兼容，已保留原文件 {}", path.display())
            })?,
            None => Data::default(),
        };
        data.validate()?;
        Ok(Self {
            data,
            dir,
            starting: Default::default(),
            sessions: Vec::new(),
            last_save: Cell::new(Instant::now()),
            saved: RefCell::new(saved),
        })
    }

    pub fn save(&self) -> Result<()> {
        self.data.validate()?;
        let bytes = if self.active() {
            // 只在保存的快照中计入本次游玩时长，避免下次保存时重复累加。
            let mut snapshot = self.data.clone();
            for (index, game) in snapshot.games.iter_mut().enumerate() {
                game.seconds = self.seconds(index);
            }
            serde_json::to_vec(&snapshot)?
        } else {
            serde_json::to_vec(&self.data)?
        };
        let target = self.dir.join(FILE_NAME);
        let mut saved = self.saved.borrow_mut();
        ensure!(
            read_existing(&target)? == *saved,
            "本地数据已被其他程序修改，已停止写入，请重新打开启动器"
        );
        if saved.as_ref() != Some(&bytes) {
            replace_file(&target, &bytes)
                .with_context(|| format!("无法保存 {}", target.display()))?;
            *saved = Some(bytes);
        }
        self.last_save.set(Instant::now());
        Ok(())
    }

    pub fn add(&mut self, path: PathBuf) -> Result<usize> {
        let path = executable(&path)?;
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
        Ok(index)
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

    pub fn launch(&mut self, index: usize) -> Result<Launch> {
        self.launch_with_stdin(index, Stdio::inherit())
    }

    pub fn launch_with_login(&mut self, index: usize, login: Login) -> Result<Launch> {
        self.start(index, Stdio::inherit(), Some(login))
    }

    pub fn starting(&self, index: usize) -> bool {
        self.data
            .games
            .get(index)
            .is_some_and(|game| self.starting.contains(&game.path))
    }

    fn launch_with_stdin(&mut self, index: usize, stdin: Stdio) -> Result<Launch> {
        self.start(index, stdin, None)
    }

    fn start(&mut self, index: usize, stdin: Stdio, login: Option<Login>) -> Result<Launch> {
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
        let (tx, ready) = async_channel::bounded(1);
        // 在独立线程启动游戏，避免在 GPUI 监听器内运行 Win32 消息循环。
        // 等待 UAC 确认时，界面仍需处理排队的视频帧和窗口事件。
        std::thread::Builder::new()
            .name("ninix-launch".into())
            .spawn(move || {
                let result = executable(&original).and_then(|exe| {
                    let auth = login
                        .map(|login| login.authorize(&original, &exe))
                        .transpose()?;
                    let child = Process::spawn(&exe, stdin, auth.as_ref())
                        .with_context(|| format!("无法启动 {}", exe.display()))?;
                    Ok(Session {
                        path: original,
                        started: Instant::now(),
                        executable: exe
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        pid: child.id(),
                        child,
                    })
                });
                let _ = tx.try_send(result);
            })
            .context("无法创建游戏启动线程")?;
        self.starting.insert(path.clone());
        Ok(Launch { path, ready })
    }

    pub fn finish_launch(&mut self, outcome: Outcome) -> Result<()> {
        // 等待 Windows 启动游戏期间，用户可能切换或移除其他游戏，因此按路径查找。
        ensure!(self.starting.remove(&outcome.path), "启动请求已结束");
        let session = outcome.result?;
        let game = self
            .data
            .games
            .iter_mut()
            .find(|g| g.path == session.path)
            .context("游戏已移除")?;
        self.sessions.push(session);
        game.last_played = Some(Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
        self.save().context("游戏已启动，但无法保存启动记录")
    }

    pub fn session(&self, index: usize) -> Option<&Session> {
        let game = self.data.games.get(index)?;
        self.sessions.iter().find(|s| s.path == game.path)
    }

    pub fn running(&self, index: usize) -> bool {
        self.session(index).is_some()
    }

    pub fn active(&self) -> bool {
        !self.sessions.is_empty()
    }

    pub fn seconds(&self, index: usize) -> u64 {
        let base = self.data.games.get(index).map_or(0, |g| g.seconds);
        let elapsed = self.session(index).map_or(0, Session::seconds);
        base.saturating_add(elapsed)
    }

    pub fn tick(&mut self) -> Result<bool> {
        if !self.active() {
            return Ok(false);
        }
        let mut exited = false;
        for index in (0..self.sessions.len()).rev() {
            let session = &mut self.sessions[index];
            if session.child.exited().context("无法检查游戏进程")? {
                if let Some(game) = self.data.games.iter_mut().find(|g| g.path == session.path) {
                    game.seconds = game.seconds.saturating_add(session.seconds());
                }
                self.sessions.swap_remove(index);
                exited = true;
            }
        }
        if exited || self.last_save.get().elapsed() >= SAVE_INTERVAL {
            self.save()?;
        }
        Ok(true)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // 释放 Child 只会关闭启动器持有的句柄，不会等待或终止游戏进程。
        let _ = self.save();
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

fn read_existing(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("无法读取 {}", path.display())),
    }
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

fn is_exe(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
}

fn executable(path: &Path) -> Result<PathBuf> {
    ensure!(is_exe(path), "请选择 .exe 文件");
    let path = path
        .canonicalize()
        .with_context(|| format!("找不到游戏文件 {}", path.display()))?;
    ensure!(path.is_file() && is_exe(&path), "请选择有效的 .exe 文件");
    // 资源管理器需要常规盘符路径。长路径或特殊路径仍保留扩展路径前缀。
    #[cfg(windows)]
    if let Some(normal) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\"))
        && Path::new(normal).is_absolute()
        && normal.encode_utf16().count() < 260
        && Path::new(normal).canonicalize().is_ok_and(|p| p == path)
    {
        return Ok(PathBuf::from(normal));
    }
    Ok(path)
}

fn path_key(path: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path.to_owned()
    }
}

fn game_name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    recognized(path).unwrap_or(&stem).to_owned()
}

fn recognized(path: &Path) -> Option<&'static str> {
    let stem = path.file_stem()?.to_string_lossy();
    Some(match stem.to_ascii_lowercase().as_str() {
        "yuanshen" | "genshinimpact" => GameId::Genshin.title(),
        "starrail" | "honkaistarrail" => GameId::StarRail.title(),
        "zenlesszonezero" => GameId::Zenless.title(),
        "bh3" | "bh3oversea" | "honkaiimpact3rd" => "崩坏3",
        "wuthering waves" | "wutheringwaves" => "鸣潮",
        "client-win64-shipping"
            if path
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("wuthering waves") =>
        {
            "鸣潮"
        }
        "endfield" => "明日方舟：终末地",
        "pgr" | "punishing gray raven" => "战双帕弥什",
        "snowbreak" => "尘白禁区",
        "nikke" => "胜利女神：妮姬",
        _ => return None,
    })
}

/// 只扫描选定的安装目录，跳过游戏数据子目录和目录联接，避免沿链接跨盘扫描。
pub fn discover(root: &Path) -> Result<Vec<PathBuf>> {
    let mut pending = vec![(root.to_owned(), 0)];
    let mut found = Vec::new();
    let mut visited = 0;
    while let Some((dir, depth)) = pending.pop() {
        visited += 1;
        ensure!(visited <= 1024, "目录过大，请选择更具体的游戏安装目录");
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if depth == 0 => return Err(e.into()),
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let Ok(ty) = entry.file_type() else { continue };
            let path = entry.path();
            if ty.is_file() && is_exe(&path) && recognized(&path).is_some() {
                found.push(path);
            } else if ty.is_dir()
                && depth < 3
                && !entry
                    .file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .ends_with("_data")
            {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if !entry
                        .metadata()
                        .is_ok_and(|m| m.file_attributes() & 0x400 == 0)
                    {
                        continue;
                    }
                }
                pending.push((path, depth + 1));
            }
        }
    }
    found.sort();
    ensure!(
        !found.is_empty(),
        "没有识别到已支持的主程序，请直接添加游戏的 .exe 文件"
    );
    Ok(found)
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
            Ok(serde_json::from_slice(&fs::read(self.0.join(FILE_NAME))?)?)
        }

        // 两个平台的工具都会等待标准输入结束，测试可通过关闭输入来控制子进程退出时机。
        fn reader(&self) -> Result<PathBuf> {
            #[cfg(windows)]
            {
                Ok(
                    PathBuf::from(env::var_os("SystemRoot").context("SystemRoot 未设置")?)
                        .join("System32")
                        .join("sort.exe"),
                )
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
    fn profile_overrides_respect_new_and_legacy_launch_scripts() -> Result<()> {
        let path = |value: &str| Some(OsString::from(value));
        assert_eq!(
            data_dir([path("new"), path("prior"), path("old")], None)?,
            Path::new("new")
        );
        assert_eq!(
            data_dir([path(""), path("prior"), path("old")], None)?,
            Path::new("prior")
        );
        assert_eq!(
            data_dir([None, path(""), path("old")], None)?,
            Path::new("old")
        );
        assert!(data_dir([None, None, None], None).is_err());
        Ok(())
    }

    #[test]
    fn profile_with_only_an_authorized_account_is_preserved() -> Result<()> {
        let root = TestDir::new()?;
        let prior = root.0.join("Animula");
        fs::create_dir(&prior)?;
        fs::write(prior.join("miyoushe.bin"), b"synthetic")?;
        assert_eq!(data_dir([None, None, None], Some(root.0.clone()))?, prior);
        Ok(())
    }

    #[test]
    fn profiles_prefer_ninix_then_animula_then_lumen_without_merging() -> Result<()> {
        let root = TestDir::new()?;
        let locate = || data_dir([None, None, None], Some(root.0.clone()));
        let new = root.0.join("Ninix");
        let prior = root.0.join("Animula");
        let legacy = root.0.join("Lumen");
        fs::create_dir(&legacy)?;
        fs::create_dir(&prior)?;
        assert_eq!(locate()?, new);
        fs::create_dir(&new)?;
        let config = legacy.join("appearance.json");
        fs::write(&config, b"{}")?;
        assert_eq!(locate()?, legacy);
        let library = legacy.join(FILE_NAME);
        let bytes = serde_json::to_vec(&Data::default())?;
        fs::write(&library, &bytes)?;
        assert_eq!(Library::open(locate()?)?.dir, legacy);
        fs::write(prior.join(FILE_NAME), &bytes)?;
        assert_eq!(Library::open(locate()?)?.dir, prior);
        fs::write(new.join(FILE_NAME), b"broken")?;
        assert_eq!(locate()?, new);
        assert!(Library::open(locate()?).is_err());
        assert_eq!(fs::read(prior.join(FILE_NAME))?, bytes);
        assert_eq!(fs::read(library)?, bytes);
        Ok(())
    }

    #[test]
    fn theme_changes_preserve_legacy_media_preferences_and_restart() -> Result<()> {
        use crate::{media::Media, theme::Theme};
        let dir = TestDir::new()?;
        let path = dir.0.join("appearance.json");
        let old = serde_json::json!({"modes":{"demo.exe":"Picture"}, "offline":true});
        fs::write(&path, serde_json::to_vec(&old)?)?;
        let mut media = Media::open(&dir.0);
        assert_eq!(media.ui_theme(), Theme::Lv999);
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
            assert_eq!(saved["modes"], old["modes"]);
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
        library.data.accounts = ninix_core::uigf::parse_str(
            r#"{"hk4e":[{"uid":"DEMO-01","list":[{"id":"1","gacha_type":"301","name":"测试","rank_type":"4","time":"2026-01-01 00:00:00"}]}]}"#,
        )?;
        library.save()?;
        drop(library);

        let mut library = Library::open(dir.0.clone())?;
        assert_eq!(library.data.games[0].name, "崩坏：星穹铁道");
        assert_eq!(library.data.wallpaper, Some(dir.0.join("背景.png")));
        assert_eq!(library.data.accounts[0].records[0].name, "测试");
        library.remove(0)?;
        library.remove(0)?;
        assert!(library.remove(0).is_err());
        assert!(library.launch(0).is_err());
        assert_eq!(library.data.selected, 0);
        assert!(second.is_file() && third.is_file());
        Ok(())
    }

    #[test]
    fn corrupt_or_externally_modified_data_is_never_overwritten() -> Result<()> {
        let dir = TestDir::new()?;
        let path = dir.0.join(FILE_NAME);
        let mut library = Library::open(dir.0.clone())?;
        library.add(dir.file("Game.exe")?)?;
        fs::write(&path, b"{broken")?;
        assert!(library.remove(0).is_err());
        assert!(library.add(dir.file("Other.exe")?).is_err());
        assert_eq!(library.data.games.len(), 1);
        assert_eq!(library.data.games[0].name, "Game");
        drop(library);
        assert!(Library::open(dir.0.clone()).is_err());
        assert_eq!(fs::read(&path)?, b"{broken");
        for text in ["{}", r#"{"games":[],"selected":4,"accounts":[]}"#] {
            fs::write(&path, text)?;
            assert!(Library::open(dir.0.clone()).is_err());
            assert_eq!(fs::read_to_string(&path)?, text);
        }
        Ok(())
    }

    #[test]
    fn failed_replacement_cleans_up_only_the_temporary_file() -> Result<()> {
        let dir = TestDir::new()?;
        let target = dir.0.join(FILE_NAME);
        fs::create_dir(&target)?;
        let original = target.join("keep");
        fs::write(&original, b"original")?;
        assert!(replace_file(&target, b"replacement").is_err());
        assert_eq!(fs::read(&original)?, b"original");
        assert_eq!(fs::read_dir(&dir.0)?.count(), 1);
        Ok(())
    }

    fn finish(library: &mut Library, launch: Launch) -> Result<()> {
        library.finish_launch(Outcome {
            path: launch.path,
            result: launch.ready.recv_blocking().context("无启动结果").flatten(),
        })
    }

    #[test]
    fn pending_start_follows_path_and_rejects_duplicate_launch_or_removal() -> Result<()> {
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        library.add(dir.file("Other.exe")?)?;
        library.add(dir.reader()?)?;
        let launch = library.launch_with_stdin(1, Stdio::piped())?;
        assert!(library.starting(1) && !library.active());
        assert!(library.session(1).is_none());
        assert!(library.launch(1).is_err() && library.remove(1).is_err());
        library.remove(0)?;
        library.add(dir.file("Next.exe")?)?;
        assert!(library.starting(0) && !library.starting(1));
        assert!(dir.saved()?.games[0].last_played.is_none());
        finish(&mut library, launch)?;
        assert!(library.running(0) && !library.starting(0) && !library.running(1));
        let current = library.session(0).unwrap();
        if let Process::Direct(child) = &current.child {
            assert_eq!(current.pid, Some(child.id()));
        }
        assert_eq!(
            current.executable,
            current.path.file_name().unwrap().to_string_lossy()
        );
        assert!(library.session(1).is_none());
        assert!(dir.saved()?.games[0].last_played.is_some());
        drop(library.sessions[0].child.take_stdin());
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
        assert!(!library.tick()?);
        library.add(dir.file("Other.exe")?)?;
        library.add(dir.reader()?)?;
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
        assert!(library.tick()? && library.active());
        let checkpoint = dir.saved()?.games[0].seconds;
        assert!(checkpoint > base && library.seconds(0) >= checkpoint);
        assert!(library.session(0).unwrap().seconds() < library.seconds(0));

        drop(library.sessions[0].child.take_stdin());
        let deadline = Instant::now() + Duration::from_secs(10);
        while library.active() {
            assert!(Instant::now() < deadline, "子进程未按预期退出");
            thread::sleep(Duration::from_millis(20));
            assert!(library.tick()?);
        }
        assert!(!library.tick()?);
        assert!(library.session(0).is_none());
        let saved = dir.saved()?;
        let total = saved.games[0].seconds;
        assert!(saved.games[0].last_played.is_some());
        assert!((checkpoint..=base + before.elapsed().as_secs()).contains(&total));
        assert_eq!(library.seconds(0), total);
        Ok(())
    }

    #[test]
    fn dropping_the_launcher_saves_an_active_session() -> Result<()> {
        let dir = TestDir::new()?;
        let mut library = Library::open(dir.0.clone())?;
        library.add(dir.reader()?)?;
        let launch = library.launch_with_stdin(0, Stdio::piped())?;
        finish(&mut library, launch)?;
        let input = library.sessions[0].child.take_stdin();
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
        assert_eq!(discover(&dir.0)?, vec![exe]);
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
        let mut process = Process::shell_open(&program, program.parent().unwrap(), None)?;
        let limit = Instant::now() + Duration::from_secs(10);
        while !process.exited()? {
            assert!(Instant::now() < limit);
            thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    }
}
