//! 只卸载能核对主程序、区服和资源目录的安装。预览和执行共用同一份筛选规则。
use super::{check_installation, path_key, process, relocate};
use crate::{download::Job, game_files, install_state};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::*;

/// 只有已实现文件清单校验和卸载规则的厂商才显示此入口。
pub(crate) fn supported(exe: &Path) -> bool {
    crate::catalog::hoyo_exe(exe).is_some()
}

pub(crate) struct Target {
    pub exe: PathBuf,
    pub profile: PathBuf,
    pub others: Vec<PathBuf>,
}

#[derive(PartialEq, Eq)]
pub(crate) struct Plan {
    exe: PathBuf,
    pub channel: relocate::Channel,
    program: Stamp,
    config: Stamp,
    files: BTreeMap<PathBuf, Stamp>,
    pub bytes: u64,
}

impl Plan {
    pub(crate) fn count(&self) -> usize {
        self.files.len() + 2
    }
}

#[derive(PartialEq, Eq)]
struct Stamp {
    size: u64,
    created: u64,
    written: u64,
}

impl Stamp {
    fn read(meta: fs::Metadata) -> Result<Self> {
        ensure!(
            meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "游戏文件包含链接或类型异常"
        );
        Ok(Self {
            size: meta.len(),
            created: meta.creation_time(),
            written: meta.last_write_time(),
        })
    }

    fn lock(&self, path: &Path) -> Result<File> {
        let file = File::options()
            .access_mode(DELETE | FILE_READ_ATTRIBUTES)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .with_context(|| format!("文件被占用或无法删除 · {}", path.display()))?;
        let meta = file.metadata()?;
        ensure!(
            !meta.permissions().readonly(),
            "文件只读 · {}",
            path.display()
        );
        ensure!(Self::read(meta)? == *self, "游戏文件已变化，请重新确认");
        Ok(file)
    }
}

// 不递归移除安装根目录。只处理指定资源目录和已知的顶层运行文件。
const RUNTIME: &[&str] = &[
    "UnityPlayer.dll",
    "GameAssembly.dll",
    "UnityCrashHandler64.exe",
    "mhypbase.dll",
    "pkg_version",
    "sdk_pkg_version",
];

struct Scan<'a> {
    plan: Plan,
    folders: Vec<(PathBuf, File)>,
    albums: &'a HashSet<PathBuf>,
}

fn other_install(path: &Path) -> bool {
    super::is_exe(path)
        && (super::recognized(path).is_some()
            || path
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("Ninix.exe")))
}

impl Scan<'_> {
    fn folder(&mut self, path: PathBuf, depth: usize) -> Result<()> {
        ensure!(depth <= 128, "资源目录层级异常");
        let handle = game_files::pin_dir(&path)?;
        if self.albums.contains(&path_key(&path.canonicalize()?)) {
            ensure!(depth != 0, "资源目录被设为相册，请先核对截图位置");
            return Ok(());
        }
        for entry in path.read_dir()? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().context("无法识别资源文件名")?;
            ensure!(
                !name.ends_with([' ', '.']) && !name.contains(':'),
                "资源文件名异常"
            );
            let meta = entry.metadata()?;
            if meta.is_dir() {
                if !["screenshot", "screenshots", "photoalbum"]
                    .iter()
                    .any(|v| name.eq_ignore_ascii_case(v))
                {
                    self.folder(entry.path(), depth + 1)?;
                }
            } else {
                ensure!(
                    !other_install(&entry.path()),
                    "资源目录中有其他安装，无法安全卸载"
                );
                self.plan.files.insert(entry.path(), Stamp::read(meta)?);
            }
        }
        // 子目录先于父目录释放，清理时只移除空目录。
        self.folders.push((path, handle));
        Ok(())
    }
}

impl Target {
    fn pin(&self) -> Result<Vec<File>> {
        let root = self.exe.parent().context("无效的安装位置")?;
        ensure!(
            root.parent().is_some() && !root.components().any(|c| c == Component::ParentDir),
            "请选择独立的游戏安装目录"
        );
        let pins = game_files::pin_installation(&self.exe)?;
        let key = path_key(&root.canonicalize()?);
        let original = path_key(root);
        let program = std::env::current_exe()?;
        for protected in [&self.profile, &program] {
            ensure!(
                !path_key(&protected.canonicalize()?).starts_with(&key),
                "安装目录包含 Ninix 程序或数据，无法卸载"
            );
        }
        for other in &self.others {
            if let Some(dir) = other.parent() {
                // 暂时离线的安装无法解析为带扩展前缀的路径，仍需按登记路径比较。
                let overlaps = |a: &Path, b: &Path| a.starts_with(b) || b.starts_with(a);
                ensure!(
                    !overlaps(&original, &path_key(dir))
                        && !dir
                            .canonicalize()
                            .is_ok_and(|p| overlaps(&key, &path_key(&p))),
                    "安装目录与游戏库中的其他游戏重叠"
                );
            }
        }
        check_installation(&self.exe)?;
        ensure!(
            !process::running_at(&self.exe, &self.exe)?,
            "请先退出正在运行的游戏"
        );
        Ok(pins)
    }

    fn scan<'a>(&self, albums: &'a HashSet<PathBuf>) -> Result<Scan<'a>> {
        let exe = &self.exe;
        ensure!(supported(exe), "此游戏仅支持从游戏库移除");
        let root = exe.parent().context("无效的安装位置")?;
        let program = Stamp::read(exe.symlink_metadata().context("找不到游戏主程序")?)?;
        let config = Stamp::read(
            root.join("config.ini")
                .symlink_metadata()
                .context("找不到游戏配置 config.ini")?,
        )?;
        Job::installed(exe).context("无法核对主程序与游戏区服")?;
        let channel = relocate::channel(exe)?.context("无法确认游戏配置")?;
        let mut scan = Scan {
            plan: Plan {
                exe: exe.clone(),
                channel,
                bytes: program.size + config.size,
                program,
                config,
                files: BTreeMap::new(),
            },
            folders: Vec::new(),
            albums,
        };
        let stem = exe
            .file_stem()
            .and_then(|s| s.to_str())
            .context("无效的主程序")?;
        scan.folder(root.join(format!("{stem}_Data")), 0)
            .context("无法核对游戏资源目录")?;
        for entry in root.read_dir()? {
            let entry = entry?;
            let name = entry.file_name();
            if exe
                .file_name()
                .is_some_and(|n| name.eq_ignore_ascii_case(n))
            {
                continue;
            }
            ensure!(
                !other_install(&entry.path()),
                "同一目录还有其他游戏或 Ninix，请先分开安装"
            );
            if ["chunk", "ldiff", ".ninix-parts"]
                .iter()
                .any(|v| name.eq_ignore_ascii_case(v))
            {
                scan.folder(entry.path(), 0)?;
            } else if RUNTIME.iter().any(|v| name.eq_ignore_ascii_case(v)) {
                scan.plan
                    .files
                    .insert(entry.path(), Stamp::read(entry.metadata()?)?);
            }
        }
        for stamp in scan.plan.files.values() {
            scan.plan.bytes = scan.plan.bytes.saturating_add(stamp.size);
        }
        Ok(scan)
    }

    pub(crate) fn preview(&self, albums: &HashSet<PathBuf>) -> Result<Plan> {
        let _pins = self.pin()?;
        Ok(self.scan(albums)?.plan)
    }

    pub(crate) fn uninstall(&self, approved: Plan, albums: &HashSet<PathBuf>) -> Result<()> {
        let _pins = self.pin()?;
        let _lock = File::options()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(self.exe.with_file_name(install_state::LOCK))
            .context("游戏目录正在使用或不可写")?;
        let scan = self.scan(albums)?;
        ensure!(
            approved == scan.plan,
            "游戏文件或截图目录已变化，请重新确认"
        );
        drop(approved);
        let plan = scan.plan;
        // 先独占主程序，阻止卸载期间启动。资源清理失败时保留主程序和配置供修复或重试。
        let exe = plan.program.lock(&self.exe)?;
        let config = plan.config.lock(&self.exe.with_file_name("config.ini"))?;
        ensure!(
            !process::running_at(&self.exe, &self.exe)?,
            "请先退出正在运行的游戏"
        );
        for (path, stamp) in plan.files {
            game_files::delete(&stamp.lock(&path)?)
                .with_context(|| format!("无法删除 {}", path.display()))?;
        }
        game_files::delete(&exe)?;
        game_files::delete(&config)?;
        for (path, handle) in scan.folders {
            drop(handle);
            let _ = fs::remove_dir(path);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
