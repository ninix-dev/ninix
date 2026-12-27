//! 只清理已识别的安装缓存。预览不写入游戏目录，确认后重新扫描并锁定选中的文件。
use super::{
    installation::{self, Id, Stamp, Target, file_info},
    migration, path_key,
};
use crate::{catalog::Product, game_files, install_state};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::Read,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::{Foundation::GENERIC_READ, Storage::FileSystem::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Patch,
    Chunk,
    Partial,
}

pub(crate) const KINDS: [Kind; 3] = [Kind::Patch, Kind::Chunk, Kind::Partial];

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Total {
    pub count: usize,
    pub bytes: u64,
}

impl Total {
    fn add(&mut self, other: Self) {
        self.count += other.count;
        self.bytes += other.bytes;
    }
}

#[derive(PartialEq, Eq)]
struct Entry {
    id: Id,
    stamp: Stamp,
    kind: Kind,
}

#[derive(PartialEq, Eq)]
pub(crate) struct Plan {
    exe: PathBuf,
    program: Id,
    config: Id,
    settings: String,
    files: BTreeMap<PathBuf, Entry>,
    groups: [Total; 3],
    pub protected_preload: bool,
}

impl Plan {
    pub fn group(&self, kind: Kind) -> Total {
        self.groups[kind as usize]
    }

    pub fn total(&self, selected: [bool; 3]) -> Total {
        let mut sum = Total::default();
        for kind in KINDS {
            if selected[kind as usize] {
                sum.add(self.group(kind));
            }
        }
        sum
    }
}

fn digest(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

// 与安装器 assets::fetch_missing 的命名一致，不把普通 .part、.tmp 或压缩包当作缓存。
pub(super) fn partial(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| {
            n.strip_prefix(".ninix-")?
                .strip_suffix(".part")?
                .split_once('-')
        })
        .is_some_and(|(path, content)| digest(path) && digest(content))
}

fn version(value: &str) -> Option<[u32; 3]> {
    let mut parts = value.trim().split('.');
    let v = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some(v)
}

// 已安装到预下载版本后，旧记录不再占用补丁。遇到不明格式或重复字段时保留。
fn protected_preload(ini: &str) -> bool {
    let mut local = None;
    let mut pre = None;
    for (k, v) in ini
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|s| s.split_once('='))
    {
        let k = k.trim();
        let v = v.trim();
        if k.eq_ignore_ascii_case("game_version") && local.replace(v).is_some() {
            return true;
        }
        if k.eq_ignore_ascii_case("predownload") && !v.is_empty() && pre.replace(v).is_some() {
            return true;
        }
    }
    let Some(pre) = pre else { return false };
    let mut parts = pre.splitn(3, ',');
    let from = parts.next().and_then(version);
    let to = parts.next().and_then(version);
    !matches!((local.and_then(version), from, to, parts.next()),
        (Some(current), Some(old), Some(next), Some(_)) if old < next && next <= current)
}

fn candidate(path: &Path, hoyo: bool, protect: bool) -> Option<Kind> {
    let name = path.file_name()?.to_str()?;
    let mut parts = path.iter();
    let first = parts.next()?;
    let patch = first.eq_ignore_ascii_case("ldiff");
    let chunk = first.eq_ignore_ascii_case("chunk");
    if path.iter().any(|p| {
        ["screenshot", "screenshots", "photoalbum"]
            .iter()
            .any(|s| p.eq_ignore_ascii_case(s))
    }) || (protect && (patch || chunk))
    {
        return None;
    }
    if partial(path) {
        return Some(Kind::Partial);
    }
    if !hoyo || parts.count() != 1 {
        return None;
    }
    if first.eq_ignore_ascii_case(".ninix-parts") && digest(name) {
        return Some(Kind::Partial);
    }
    if !(patch || chunk)
        || name.len() > 200
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        || !name
            .split(['_', '-'])
            .any(|s| matches!(s.len(), 32 | 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return None;
    }
    Some(if patch { Kind::Patch } else { Kind::Chunk })
}

fn recognized(file: &mut File, kind: Kind, path: &Path, cancel: &AtomicBool) -> Result<bool> {
    if kind == Kind::Partial {
        return Ok(true);
    }
    let mut head = [0; 8];
    let len = file.read(&mut head)?;
    if (kind == Kind::Patch && &head == b"HDIFF13&")
        || (kind == Kind::Chunk && head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]))
    {
        return Ok(true);
    }
    // 某些分块直接保存未压缩内容。只有文件名中包含匹配的校验值时才认可。
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if !name.split(['_', '-']).any(digest) {
        return Ok(false);
    }
    let mut hash = md5::Context::new();
    hash.consume(&head[..len]);
    let mut buf = vec![0; 256 * 1024];
    loop {
        ensure!(!cancel.load(Ordering::Relaxed), "已取消检查");
        let len = file.read(&mut buf)?;
        if len == 0 {
            break;
        }
        hash.consume(&buf[..len]);
    }
    let hash = format!("{:x}", hash.finalize());
    Ok(name
        .split(['_', '-'])
        .any(|s| s.eq_ignore_ascii_case(&hash)))
}

fn open(path: &Path, delete: bool) -> Result<File> {
    File::options()
        .access_mode(if delete {
            GENERIC_READ | DELETE
        } else {
            GENERIC_READ
        })
        .share_mode(if delete { 0 } else { FILE_SHARE_READ })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .with_context(|| format!("文件被占用或不可访问 · {}", path.display()))
}

struct Inspection {
    plan: Plan,
    pins: BTreeMap<PathBuf, File>,
    locked: Vec<File>,
}

fn pin_parents(root: &Path, path: &Path, pins: &mut BTreeMap<PathBuf, File>) -> Result<()> {
    let mut dir = root.to_owned();
    for part in path
        .strip_prefix(root)?
        .parent()
        .context("无效的游戏文件路径")?
    {
        dir.push(part);
        if !pins.contains_key(&dir) {
            pins.insert(dir.clone(), game_files::pin_dir(&dir)?);
        }
    }
    Ok(())
}

impl Target {
    pub fn preview_cleanup(
        &self,
        preview: &migration::Plan,
        albums: &HashSet<PathBuf>,
        cancel: &AtomicBool,
    ) -> Result<Plan> {
        let _pins = self.pin_paths()?;
        self.check_idle()?;
        self.ensure_no_migration()?;
        Ok(self.inspect_cache(preview, albums, cancel, |_| false)?.plan)
    }

    fn inspect_cache(
        &self,
        scan: &migration::Plan,
        albums: &HashSet<PathBuf>,
        cancel: &AtomicBool,
        selected: impl Fn(&Path) -> bool,
    ) -> Result<Inspection> {
        let root = self.root()?;
        let hoyo = matches!(Product::from_exe(&self.exe), Some(Product::Hoyo(_)));
        let config_path = root.join(if hoyo {
            "config.ini"
        } else {
            ninix_kuro_sdk::resources::VERSION_FILE
        });
        let mut pins = BTreeMap::new();
        for path in [&self.exe, &config_path] {
            pin_parents(root, path, &mut pins)?;
            let file = open(path, false)?;
            Stamp::read(file.metadata()?)?;
            pins.insert(path.clone(), file);
        }
        self.validate(scan)?;
        let settings = fs::read_to_string(&config_path)?;
        let protect = hoyo && protected_preload(&settings);
        let mut plan = Plan {
            exe: self.exe.clone(),
            program: Id::read(&file_info(&pins[&self.exe])?)?,
            config: Id::read(&file_info(&pins[&config_path])?)?,
            settings,
            files: BTreeMap::new(),
            groups: [Total::default(); 3],
            protected_preload: protect,
        };
        let mut locked = Vec::new();
        let physical = root.canonicalize()?;
        for (rel, stamp) in &scan.files {
            ensure!(!cancel.load(Ordering::Relaxed), "已取消检查");
            let Some(kind) = candidate(rel, hoyo, protect) else {
                continue;
            };
            if !albums.is_empty()
                && path_key(&physical.join(rel))
                    .ancestors()
                    .any(|p| albums.contains(p))
            {
                continue;
            }
            let path = root.join(rel);
            pin_parents(root, &path, &mut pins)?;
            let remove = selected(rel);
            let mut file = open(&path, remove)?;
            let current = Stamp::read(file.metadata()?)?;
            ensure!(&current == stamp, "缓存已变化，请重新检查");
            let info = file_info(&file)?;
            if info.dwFileAttributes
                & (FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_ENCRYPTED)
                != 0
                || info.nNumberOfLinks != 1
                || game_files::check_stream(&file).is_err()
                || !recognized(&mut file, kind, rel, cancel)?
            {
                continue;
            }
            plan.groups[kind as usize].add(Total {
                count: 1,
                bytes: current.size,
            });
            plan.files.insert(
                rel.clone(),
                Entry {
                    id: Id::read(&info)?,
                    stamp: current,
                    kind,
                },
            );
            if remove {
                locked.push(file);
            }
        }
        Ok(Inspection { plan, pins, locked })
    }

    pub fn clean_cache(
        &self,
        approved: &Plan,
        selected: [bool; 3],
        albums: &HashSet<PathBuf>,
    ) -> Result<Total> {
        let total = approved.total(selected);
        ensure!(
            total.count > 0 && approved.exe == self.exe,
            "请重新选择要清理的资源"
        );
        let _pins = self.pin_paths()?;
        self.check_idle()?;
        let root = self.root()?;
        let _lease = installation::lock(root)?;
        self.ensure_no_migration()?;
        let cancel = AtomicBool::new(false);
        let scan = migration::Plan::scan(root, albums, &cancel)?;
        let Inspection {
            plan,
            pins: _held,
            locked,
        } = self.inspect_cache(&scan, albums, &cancel, |path| {
            approved
                .files
                .get(path)
                .is_some_and(|entry| selected[entry.kind as usize])
        })?;
        ensure!(
            &plan == approved && locked.len() == total.count,
            "缓存、预下载或相册已变化，请重新检查"
        );
        for name in [install_state::INSTALL, install_state::UPDATE] {
            ensure!(
                matches!(root.join(name).symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
                "安装状态已变化，请重新检查"
            );
        }
        ensure!(
            !super::process::running_at(&self.exe, &self.exe)?,
            "请先退出游戏"
        );
        for (count, file) in locked.into_iter().enumerate() {
            game_files::delete(&file)
                .with_context(|| format!("已清理 {count} 个文件，剩余文件请重新检查"))?;
        }
        Ok(total)
    }
}

#[cfg(test)]
mod tests;
