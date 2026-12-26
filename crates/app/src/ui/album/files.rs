use crate::{art, store};
use anyhow::{Context as _, Result, ensure};
use chrono::{DateTime, Local, NaiveDateTime};
use image::{
    DynamicImage,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
};
use ninix_hoyo_sdk::catalog::LauncherGame;
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{ErrorKind, Write},
    ops::Range,
    path::{Path, PathBuf},
};

const CONFIG: &str = "screenshot-folders.json";
type Folders = BTreeMap<PathBuf, Vec<PathBuf>>;

pub(super) struct Folder {
    pub path: PathBuf,
    pub builtin: bool,
    pub available: bool,
}

pub(super) struct Shot {
    pub path: PathBuf,
    pub time: NaiveDateTime,
}

#[derive(Default)]
pub(super) struct Index {
    pub folders: Vec<Folder>,
    pub shots: Vec<Shot>,
    pub days: Vec<Range<usize>>,
    pub warning: Option<String>,
}

fn default_folder(exe: &Path, game: Option<LauncherGame>) -> Option<PathBuf> {
    let root = exe.parent()?;
    Some(match game? {
        LauncherGame::Honkai3 | LauncherGame::Genshin | LauncherGame::Zenless => {
            root.join("ScreenShot")
        }
        LauncherGame::PetitPlanet => root.join("PhotoAlbum"),
        LauncherGame::NexusAnima => root.join("NexusAnima_Data").join("Screenshots"),
        LauncherGame::StarRail => root.join("StarRail_Data").join("ScreenShots"),
    })
}

fn preferences(dir: &Path) -> Result<Folders> {
    let path = dir.join(CONFIG);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Folders::new()),
        Err(e) => return Err(e).context("无法读取截图文件夹配置"),
    };
    let data: Folders = serde_json::from_slice(&bytes)
        .with_context(|| format!("截图文件夹配置损坏，已保留 {}", path.display()))?;
    ensure!(
        data.values().flatten().all(|p| p.is_absolute()),
        "截图文件夹路径无效，已保留原配置"
    );
    Ok(data)
}

fn folder_key(path: &Path) -> PathBuf {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path
    }
}

/// 其他安装也可能把截图存到这个游戏目录中。配置损坏时不能当成空相册。
pub(in crate::ui) fn protected_folders(dir: &Path, exe: &Path) -> Result<HashSet<PathBuf>> {
    Ok(preferences(dir)?
        .into_values()
        .flatten()
        .chain(default_folder(exe, store::launcher_exe(exe)))
        .map(|p| folder_key(&p))
        .collect())
}

// 与背景图设置一样，按已登记的游戏可执行文件路径区分不同安装。
// 移除截图来源只更新文件夹列表，保留所有原文件。
pub(super) fn update_folder(
    dir: &Path,
    exe: &Path,
    game: Option<LauncherGame>,
    path: &Path,
    add: bool,
) -> Result<()> {
    let mut data = preferences(dir)?;
    let paths = data.entry(exe.to_owned()).or_default();
    if add {
        ensure!(
            path.is_absolute() && path.is_dir(),
            "请选择有效的截图文件夹"
        );
        let key = folder_key(path);
        ensure!(
            default_folder(exe, game)
                .iter()
                .chain(paths.iter())
                .all(|p| folder_key(p) != key),
            "已在读取此文件夹"
        );
        paths.push(path.to_owned());
    } else {
        let previous_len = paths.len();
        paths.retain(|p| p != path);
        ensure!(paths.len() < previous_len, "文件夹列表已变化，请刷新后重试");
        if paths.is_empty() {
            data.remove(exe);
        }
    }
    store::replace_file(&dir.join(CONFIG), &serde_json::to_vec_pretty(&data)?)
        .context("无法保存截图文件夹配置")
}

fn filename_time(name: &str) -> Option<NaiveDateTime> {
    if let Some(seconds) = name.strip_prefix("StarRail_Image_") {
        let stamp = DateTime::from_timestamp(seconds.parse::<u32>().ok()?.into(), 0)?;
        return Some(stamp.with_timezone(&Local).naive_local());
    }
    if name.len() == 14 && name.bytes().all(|b| b.is_ascii_digit()) {
        return NaiveDateTime::parse_from_str(name, "%Y%m%d%H%M%S").ok();
    }
    // Starward 截图文件名的时间戳在秒后还有两位，表示百分之一秒。
    name.as_bytes().windows(17).find_map(|part| {
        if part[8] != b'_' {
            return None;
        }
        let text = std::str::from_utf8(part).ok()?;
        let time = NaiveDateTime::parse_from_str(text.get(..15)?, "%Y%m%d_%H%M%S").ok()?;
        let hundredths: u8 = text.get(15..)?.parse().ok()?;
        time.checked_add_signed(chrono::Duration::milliseconds(i64::from(hundredths) * 10))
    })
}

fn shot(entry: fs::DirEntry) -> std::io::Result<Option<Shot>> {
    let path = entry.path();
    if !path.extension().is_some_and(|ext| {
        ["jpg", "jpeg", "png", "webp"]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
    }) {
        return Ok(None);
    }
    let meta = entry.metadata()?;
    if !meta.is_file() {
        return Ok(None);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // 跳过仅存于云端的占位文件，避免浏览本地相册时触发下载。
        if meta.file_attributes() & 0x0044_1000 != 0 {
            return Ok(None);
        }
    }
    let time = match path
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(filename_time)
    {
        Some(time) => time,
        None => DateTime::<Local>::from(meta.created().or_else(|_| meta.modified())?).naive_local(),
    };
    Ok(Some(Shot { path, time }))
}

pub(super) fn scan(dir: &Path, exe: &Path, game: Option<LauncherGame>) -> Index {
    let mut index = Index::default();
    let custom = match preferences(dir) {
        Ok(mut data) => data.remove(exe).unwrap_or_default(),
        Err(e) => {
            index.warning = Some(format!("{e:#}"));
            Vec::new()
        }
    };
    let builtin = default_folder(exe, game).map(|p| (p, true));
    let mut visited = HashSet::new();
    for (path, builtin) in builtin
        .into_iter()
        .chain(custom.into_iter().map(|p| (p, false)))
    {
        let entries = fs::read_dir(&path);
        let available = entries.is_ok();
        if let Ok(entries) = entries {
            if visited.insert(folder_key(&path)) {
                for entry in entries {
                    match entry.and_then(shot) {
                        Ok(Some(photo)) => index.shots.push(photo),
                        Ok(None) => (),
                        Err(_) => {
                            index
                                .warning
                                .get_or_insert_with(|| "部分文件无法读取，已跳过".into());
                        }
                    }
                }
            }
        } else if !builtin || entries.is_err_and(|e| e.kind() != ErrorKind::NotFound) {
            index
                .warning
                .get_or_insert_with(|| format!("无法访问截图文件夹 {}", path.display()));
        }
        index.folders.push(Folder {
            path,
            builtin,
            available,
        });
    }
    index
        .shots
        .sort_unstable_by(|a, b| b.time.cmp(&a.time).then_with(|| a.path.cmp(&b.path)));
    let mut start = 0;
    for day in index.shots.chunk_by(|a, b| a.time.date() == b.time.date()) {
        index.days.push(start..start + day.len());
        start += day.len();
    }
    index
}

pub(super) fn decode(path: &Path) -> Result<DynamicImage> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 160 * 1024 * 1024,
        "图片过大或已失效"
    );
    art::decode(path)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Format {
    Jpg,
    Png,
}

impl Format {
    pub(super) fn extension(self) -> &'static str {
        match self {
            Self::Jpg => "jpg",
            Self::Png => "png",
        }
    }

    pub(super) fn new_folder(self, parent: &Path) -> Result<PathBuf> {
        let prefix = format!(
            "Ninix-{}-{}",
            self.extension(),
            Local::now().format("%Y%m%d-%H%M%S")
        );
        let (path, ()) = create_unique(parent, &prefix, "", |path| fs::create_dir(path))?;
        Ok(path)
    }

    pub(super) fn convert(self, source: &Path, output: &Path) -> Result<PathBuf> {
        let image = decode(source)?;
        let mut bytes = Vec::new();
        match self {
            Self::Jpg => image.write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 92))?,
            Self::Png => image.write_with_encoder(PngEncoder::new(&mut bytes))?,
        }
        let stem = source.file_stem().context("文件名无效")?.to_string_lossy();
        let ext = format!(".{}", self.extension());
        let (path, mut file) = create_unique(output, &stem, &ext, |p| File::create_new(p))?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(path)
    }
}

// 以原子方式创建文件或目录，避免不同来源的同名截图互相覆盖。
fn create_unique<T>(
    dir: &Path,
    stem: &str,
    ext: &str,
    create: impl Fn(&Path) -> std::io::Result<T>,
) -> Result<(PathBuf, T)> {
    for n in 1_u32.. {
        let name = if n == 1 {
            format!("{stem}{ext}")
        } else {
            format!("{stem} ({n}){ext}")
        };
        let path = dir.join(name);
        match create(&path) {
            Ok(created) => return Ok((path, created)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("无法创建 {}", path.display())),
        }
    }
    anyhow::bail!("同名文件过多")
}

#[cfg(test)]
mod tests;
