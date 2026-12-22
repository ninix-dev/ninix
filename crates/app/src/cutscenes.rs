//! 本机 pkg_version 是文件白名单。Starward 只提供任务名称，不能指定操作目标。
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

mod download;
mod files;

const VIDEO_DIR: &str = "StreamingAssets/VideoAssets/StandaloneWindows64";
const MIB: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Install {
    exe: PathBuf,
    data: &'static str,
    pub version: String,
}

pub fn supported(path: &Path) -> bool {
    game_data(path).is_some()
}

fn game_data(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?;
    ["YuanShen", "GenshinImpact"]
        .into_iter()
        .find(|s| name.eq_ignore_ascii_case(&format!("{s}.exe")))
}

fn read_small(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "文件过大");
    Ok(bytes)
}

impl Install {
    fn open(exe: &Path) -> Result<Self> {
        let data = game_data(exe).context("暂仅支持原神正式服")?;
        ensure!(exe.is_absolute() && exe.is_file(), "找不到游戏主程序");
        let config = read_small(&exe.with_file_name("config.ini"), 256 * 1024)
            .context("无法读取游戏目录的 config.ini")?;
        let ini = String::from_utf8_lossy(&config);
        let setting = |key| {
            ini.lines()
                .filter_map(|s| s.split_once('='))
                .find(|(k, _)| k.trim() == key)
                .map(|(_, v)| v.trim())
        };
        let biz = if data == "YuanShen" {
            "hk4e_cn"
        } else {
            "hk4e_global"
        };
        ensure!(
            setting("game_biz").is_none_or(|s| s == biz),
            "游戏区服与主程序不符"
        );
        let version = setting("game_version").context("未找到游戏版本")?;
        ensure!(
            version.split('.').count() == 3
                && version
                    .split('.')
                    .all(|x| x.parse::<u16>().is_ok() && x.bytes().all(|b| b.is_ascii_digit())),
            "无法识别游戏版本"
        );
        Ok(Self {
            exe: exe.to_owned(),
            data,
            version: version.into(),
        })
    }

    fn prefix(&self) -> String {
        format!("{}_Data/{VIDEO_DIR}/", self.data)
    }

    fn key(&self) -> String {
        let region = if self.data == "YuanShen" { "CN" } else { "OS" };
        format!("{region}RELWin{}", self.version)
    }

    fn package(&self) -> Result<Vec<Asset>> {
        let content = read_small(&self.exe.with_file_name("pkg_version"), 32 * MIB)
            .context("无法读取游戏目录的 pkg_version，请用官方启动器修复")?;
        let prefix = self.prefix();
        let mut seen = HashSet::new();
        let mut list = vec![];
        for line in std::str::from_utf8(&content)?
            .trim_start_matches('\u{feff}')
            .lines()
        {
            if !line.contains(".usm") {
                continue;
            }
            let mut file: Asset = serde_json::from_str(line).context("本机资源清单格式错误")?;
            let Some(name) = file.path.strip_prefix(&prefix) else {
                continue;
            };
            if !name.ends_with(".usm") {
                continue;
            }
            ensure!(
                name.len() <= 180
                    && name.len() > 4
                    && !name.starts_with('.')
                    && !name.contains("..")
                    && name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
                    && seen.insert(name.to_ascii_lowercase())
                    && (1..=8 * 1024 * MIB).contains(&file.size)
                    && file.md5.len() == 32
                    && file.md5.bytes().all(|b| b.is_ascii_hexdigit()),
                "本机动画清单异常，已停止操作"
            );
            file.md5.make_ascii_lowercase();
            list.push(file);
            ensure!(list.len() <= 4096, "动画数量异常");
        }
        ensure!(!list.is_empty(), "当前安装清单中没有可管理的过场动画");
        Ok(list)
    }

    fn dir(&self) -> PathBuf {
        self.exe
            .with_file_name(format!("{}_Data", self.data))
            .join(VIDEO_DIR)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Asset {
    #[serde(rename = "remoteName")]
    path: String,
    #[serde(rename = "fileSize")]
    pub size: u64,
    md5: String,
}

impl Asset {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }
}

#[derive(Deserialize, Serialize, Default, Clone)]
#[serde(default)]
pub struct Label {
    pub version: String,
    pub category: String,
    pub character: Option<String>,
    pub chapter: String,
    pub act: String,
    pub quest: String,
}

#[derive(Deserialize, Serialize)]
struct Descriptor {
    path: String,
    size: u64,
    md5: String,
    #[serde(flatten)]
    label: Label,
}

#[derive(Deserialize)]
struct Catalog {
    dispatch: HashMap<String, Edition>,
}

#[derive(Deserialize)]
struct Edition {
    cutscene: Vec<Descriptor>,
}

fn request(host: &str, path: &str, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    crate::feed::http::Client::new(Instant::now() + Duration::from_secs(60))?.download(
        host,
        path,
        &[],
        limit,
        &mut bytes,
    )?;
    Ok(bytes)
}

fn json_get<T: serde::de::DeserializeOwned>(host: &str, path: &str) -> Result<T> {
    let bytes = request(host, path, 4 * MIB)?;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut json = vec![];
        flate2::read::GzDecoder::new(&bytes[..])
            .take(8 * MIB + 1)
            .read_to_end(&mut json)?;
        ensure!(json.len() as u64 <= 8 * MIB, "清单过大");
        Ok(serde_json::from_slice(&json)?)
    } else {
        Ok(serde_json::from_slice(&bytes)?)
    }
}

fn labels(dir: &Path, key: &str, online: bool) -> Result<Vec<Descriptor>> {
    let path = dir.join(format!(
        "cutscenes-{}.json",
        key.to_ascii_lowercase().replace('_', "-")
    ));
    if let Ok(bytes) = read_small(&path, 4 * MIB)
        && let Ok(items) = serde_json::from_slice(&bytes)
    {
        return Ok(items);
    }
    ensure!(online, "仅用缓存");
    let mut catalog: Catalog = json_get(
        "starward-static.scighost.com",
        "/game-assets/genshin/cutscene/cutscene.zh-cn.json",
    )?;
    let edition = catalog
        .dispatch
        .remove(key)
        .context("暂无该版本的任务名称")?;
    let _ = crate::store::replace_file(&path, &serde_json::to_vec(&edition.cutscene)?);
    Ok(edition.cutscene)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Installed,
    Missing,
    Changed,
}

pub struct Movie {
    pub asset: Asset,
    pub status: Status,
    pub label: Label,
}

pub struct Library {
    pub install: Install,
    pub movies: Vec<Movie>,
    pub running: bool,
}

pub fn scan(exe: &Path, dir: &Path, online: bool) -> Result<Library> {
    let install = Install::open(exe)?;
    let package = install.package()?;
    let _pins = files::pin(&install)?;
    let folder = install.dir();
    let mut tags: HashMap<_, _> = labels(dir, &install.key(), online)
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(i, d)| (d.path.clone(), (i, d)))
        .collect();
    let mut movies = Vec::with_capacity(package.len());
    for asset in package {
        let status = match fs::symlink_metadata(folder.join(asset.name())) {
            Ok(m) if files::regular(&m) && m.len() == asset.size => Status::Installed,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Status::Missing,
            _ => Status::Changed,
        };
        let (rank, label) = tags
            .remove(&asset.path)
            .filter(|(_, d)| d.size == asset.size && d.md5.eq_ignore_ascii_case(&asset.md5))
            .map(|(n, d)| (n, d.label))
            .unwrap_or_else(|| (usize::MAX, Label::default()));
        movies.push((
            rank,
            Movie {
                asset,
                status,
                label,
            },
        ));
    }
    movies.sort_by_key(|m| m.0);
    Ok(Library {
        running: crate::store::process::running_named(&install.exe)?,
        install,
        movies: movies.into_iter().map(|(_, m)| m).collect(),
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Operation {
    Remove,
    Restore,
}

pub struct Job {
    pub install: Install,
    pub files: Vec<Asset>,
    pub op: Operation,
}

pub fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "已停止，已完成的操作保留");
    Ok(())
}

impl Job {
    pub fn run(&self, cancel: &AtomicBool, mut progress: impl FnMut(u64)) -> Result<()> {
        ensure!(!self.files.is_empty(), "尚未选择资源");
        let _pins = files::pin(&self.install)?;
        let _config = files::lock(&self.install.exe.with_file_name("config.ini"))?;
        let _package = files::lock(&self.install.exe.with_file_name("pkg_version"))?;
        ensure!(
            Install::open(&self.install.exe)? == self.install,
            "游戏版本已变更，请刷新"
        );
        let package = self.install.package()?;
        let mut unique = HashSet::new();
        ensure!(
            self.files
                .iter()
                .all(|f| package.contains(f) && unique.insert(&f.path)),
            "安装清单已变更，请刷新"
        );
        let idle = || -> Result<()> {
            check_cancel(cancel)?;
            ensure!(
                !crate::store::process::running_named(&self.install.exe)?,
                "请先退出游戏再管理资源"
            );
            Ok(())
        };
        idle()?;
        let remote = if self.op == Operation::Restore {
            Some(download::Source::open(self)?)
        } else {
            None
        };
        let mut done = 0;
        for item in &self.files {
            idle()?;
            let file = self.install.dir().join(item.name());
            let update = |offset| progress(done + offset);
            if let Some(src) = &remote {
                src.restore(item, &file, cancel, update, idle)
            } else {
                files::remove(item, &file, cancel, update, idle)
            }
            .with_context(|| format!("{} 处理失败", item.name()))?;
            done += item.size;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
