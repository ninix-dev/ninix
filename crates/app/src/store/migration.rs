//! 按已确认的目录快照迁移。游戏库提交前只清理本次新建的文件，提交后才允许清理原件。
use super::{
    installation::{self, Stamp, Target},
    normal_path, path_key,
    relocate::Candidate,
};
use crate::{
    catalog::{Product, install_root},
    download::Job,
    game_files, install_state,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{self, File},
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::Storage::FileSystem::*;

mod copy;
mod journal;
pub(crate) use copy::{Prepared, Progress};

#[derive(Default, Clone, Copy, Eq, PartialEq)]
pub(crate) struct Usage {
    pub game: u64,
    pub voice: u64,
    pub cache: u64,
    pub photos: u64,
}

impl Usage {
    pub fn total(self) -> u64 {
        self.game + self.voice + self.cache + self.photos
    }

    fn add(&mut self, path: &Path, album: bool, size: u64) -> Result<()> {
        self.total()
            .checked_add(size)
            .context("文件总大小超出范围")?;
        let matches = |part: &std::ffi::OsStr, names: &[&str]| {
            names.iter().any(|n| part.eq_ignore_ascii_case(n))
        };
        let slot = if album {
            &mut self.photos
        } else if super::cleanup::partial(path)
            || path
                .iter()
                .next()
                .is_some_and(|n| matches(n, &["chunk", "ldiff", ".ninix-parts"]))
        {
            &mut self.cache
        } else if path
            .iter()
            .any(|p| matches(p, &["AudioAssets", "Audio", "AudioPackage", "Voice"]))
            && path.iter().any(|p| {
                matches(
                    p,
                    &[
                        "Chinese",
                        "Chinese(PRC)",
                        "English",
                        "English(US)",
                        "Japanese",
                        "Korean",
                        "zh-cn",
                        "en-us",
                        "ja-jp",
                        "ko-kr",
                    ],
                )
            })
        {
            &mut self.voice
        } else {
            &mut self.game
        };
        *slot += size;
        Ok(())
    }
}

#[derive(Default, Eq, PartialEq)]
pub(crate) struct Plan {
    dirs: BTreeSet<PathBuf>,
    pub(super) files: BTreeMap<PathBuf, Stamp>,
    pub usage: Usage,
}

pub(crate) struct Preview {
    pub pending: Result<Option<Destination>>,
    pub plan: Plan,
    pub available: Option<u64>,
    pub blocked: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Destination {
    pub root: PathBuf,
    pub exe: PathBuf,
    pub free: u64,
    pub resume: bool,
    pub reusable: u64,
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "已取消迁移");
    Ok(())
}

struct Scan<'a> {
    root: &'a Path,
    albums: &'a HashSet<PathBuf>,
    cancel: &'a AtomicBool,
    plan: Plan,
}

impl Scan<'_> {
    fn folder(&mut self, dir: &Path, album: bool, depth: usize) -> Result<()> {
        ensure!(depth <= 128, "安装目录层级异常");
        let _pin = game_files::pin_dir(dir)?;
        let album = album || self.albums.contains(&path_key(&dir.canonicalize()?));
        for item in dir.read_dir()? {
            check_cancel(self.cancel)?;
            let item = item?;
            let name = item.file_name();
            if depth == 0 && name.eq_ignore_ascii_case(install_state::LOCK) {
                continue;
            }
            let name = name.to_str().context("无法识别游戏文件名")?;
            ensure!(
                !name.ends_with([' ', '.']) && !name.contains(':'),
                "文件名异常"
            );
            let path = item.path();
            let rel = path.strip_prefix(self.root)?;
            let meta = item.metadata()?;
            if meta.is_dir() {
                self.plan.dirs.insert(rel.to_owned());
                self.folder(&path, album, depth + 1)?;
            } else {
                let stamp = Stamp::read(meta)?;
                self.plan.usage.add(rel, album, stamp.size)?;
                self.plan.files.insert(rel.to_owned(), stamp);
            }
        }
        Ok(())
    }
}

impl Plan {
    pub(super) fn scan(
        root: &Path,
        albums: &HashSet<PathBuf>,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let mut scan = Scan {
            root,
            albums,
            cancel,
            plan: Plan::default(),
        };
        scan.folder(root, false, 0)?;
        Ok(scan.plan)
    }
}

impl Target {
    pub(super) fn validate(&self, plan: &Plan) -> Result<()> {
        let product = Product::from_exe(&self.exe).context("暂不支持迁移此游戏")?;
        let root = self.root()?;
        let has = |relative: &Path| {
            plan.files.contains_key(relative)
                || plan
                    .files
                    .keys()
                    .any(|p| p.as_os_str().eq_ignore_ascii_case(relative.as_os_str()))
        };
        ensure!(has(self.exe.strip_prefix(root)?), "找不到游戏主程序");
        let job = Job::installed(&self.exe).context("无法核对游戏和区服")?;
        ensure!(job.game == product, "游戏配置与主程序不匹配");
        match product {
            Product::Hoyo(_) => {
                super::relocate::channel(&self.exe)?.context("无法确认游戏配置")?;
                let data = format!(
                    "{}_Data",
                    self.exe.file_stem().unwrap_or_default().to_string_lossy()
                );
                ensure!(
                    plan.dirs
                        .iter()
                        .any(|p| p.as_os_str().eq_ignore_ascii_case(&data)),
                    "缺少游戏资源目录"
                );
            }
            Product::WUWA => {
                ensure!(
                    has(Path::new(ninix_kuro_sdk::install::CLIENT)),
                    "找不到鸣潮客户端"
                );
            }
        }
        for rel in plan.files.keys().filter(|p| super::is_exe(p)) {
            let path = root.join(rel);
            if installation::other_install(&path) && path_key(&path) != path_key(&self.exe) {
                ensure!(
                    product == Product::WUWA
                        && ninix_kuro_sdk::install::identify(&path).is_some_and(|i| i.root == root),
                    "安装目录包含其他游戏或 Ninix，请先分开安装"
                );
            }
        }
        Ok(())
    }

    pub(crate) fn storage(
        &self,
        albums: &HashSet<PathBuf>,
        cancel: &AtomicBool,
    ) -> Result<Preview> {
        let _pins = self.pin_paths()?;
        let plan = Plan::scan(self.root()?, albums, cancel)?;
        let blocked = self
            .check_idle()
            .and_then(|_| self.validate(&plan))
            .err()
            .map(|e| format!("{e:#}"));
        Ok(Preview {
            pending: self.pending(),
            plan,
            available: crate::setup::available(self.root()?),
            blocked,
        })
    }

    fn destination(&self, parent: &Path, resume: bool) -> Result<(Destination, Vec<File>)> {
        ensure!(
            parent.is_absolute() && !parent.components().any(|c| c == Component::ParentDir),
            "请指定完整的本机目录"
        );
        let pins = game_files::pin_installation(&parent.join(install_state::LOCK))?;
        let canonical = parent.canonicalize()?;
        let source = self.root()?;
        let folder = source.file_name().context("请选择独立的游戏安装目录")?;
        let key = path_key(&canonical.join(folder));
        let parent = normal_path(canonical);
        let root = parent.join(folder);
        let overlaps = |p: &Path| key.starts_with(p) || p.starts_with(&key);
        ensure!(
            !overlaps(&path_key(&source.canonicalize()?)),
            "目标目录与原安装重叠"
        );
        ensure!(
            !overlaps(&path_key(&self.profile.canonicalize()?)),
            "目标目录与 Ninix 数据重叠"
        );
        for other in self.others.iter().filter_map(|exe| install_root(exe)) {
            let other_key = path_key(other);
            let target_key = path_key(&root);
            ensure!(
                !target_key.starts_with(&other_key)
                    && !other_key.starts_with(target_key)
                    && !other.canonicalize().is_ok_and(|p| overlaps(&path_key(&p))),
                "目标目录与其他安装重叠"
            );
        }
        let reusable = if resume {
            self.resume_size(&root)?
        } else {
            ensure!(
                matches!(root.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
                "目标目录已存在或不可访问，请更换位置"
            );
            0
        };
        let exe = root.join(self.exe.strip_prefix(source)?);
        ensure!(
            Product::from_exe(&exe) == Product::from_exe(&self.exe)
                && install_root(&exe) == Some(&root),
            "新路径无法识别原游戏，请更换位置"
        );
        let free = crate::setup::available(&parent).context("无法读取目标磁盘剩余空间")?;
        Ok((
            Destination {
                root,
                exe,
                free,
                resume,
                reusable,
            },
            pins,
        ))
    }

    pub(crate) fn choose(&self, parent: &Path) -> Result<Destination> {
        let _pins = self.pin_paths()?;
        ensure!(self.pending()?.is_none(), "请先处理上次未完成的迁移");
        Ok(self.destination(parent, false)?.0)
    }
}

#[cfg(test)]
mod tests;
