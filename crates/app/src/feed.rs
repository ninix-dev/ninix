//! 国服启动器的首页内容。网络请求会阻塞，需在工作线程上执行。

use anyhow::{Context, Result, ensure};
use ninix_hoyo_sdk::catalog::LauncherGame;
use ninix_hoyo_sdk::catalog::{
    self, LAUNCHER_JSON_LIMIT as JSON_LIMIT, Launcher, PostKind, media_ext, split_https as https,
};
#[cfg(windows)]
use ninix_hoyo_sdk::catalog::{API_HOST, CDN_HOST, GLOBAL_CDN_HOST};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[cfg(windows)]
pub(crate) mod http;
#[cfg(windows)]
use http::Client;

#[cfg(not(windows))]
struct Client;
#[cfg(not(windows))]
impl Client {
    fn new(_: Instant) -> Result<Self> {
        anyhow::bail!("此平台暂不支持启动器联网更新")
    }

    fn get(&self, _: &str, _: u64, _: &mut impl std::io::Write) -> Result<()> {
        anyhow::bail!("此平台暂不支持启动器联网更新")
    }
}

impl ninix_hoyo_sdk::Transport for Client {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> std::io::Result<Vec<u8>> {
        if !headers.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "启动器公开接口不接受额外请求头",
            ));
        }
        let mut bytes = Vec::new();
        self.get(url, JSON_LIMIT, &mut bytes)
            .map_err(std::io::Error::other)?;
        Ok(bytes)
    }
}

const IMAGE_LIMIT: u64 = 16 * 1024 * 1024;
const VIDEO_LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Feed {
    pub background: Option<PathBuf>,
    pub theme: Option<PathBuf>,
    pub video_url: Option<String>,
    pub logo: Option<PathBuf>,
    pub icons: Vec<(LauncherGame, PathBuf)>,
    #[serde(default)]
    pub releases: Vec<(LauncherGame, bool)>,
    #[serde(default)]
    pub shortcuts: Vec<Banner>,
    pub banners: Vec<Banner>,
    pub posts: Vec<Post>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Banner {
    pub image: PathBuf,
    pub title: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Post {
    pub title: String,
    pub url: String,
    pub date: String,
    pub category: String,
}

fn posts(launcher: &Launcher) -> Vec<Post> {
    launcher
        .posts()
        .filter_map(|p| {
            https(p.link)?;
            let category = match p.kind {
                PostKind::Activity => "活动",
                PostKind::Announcement => "公告",
                PostKind::News => "资讯",
            };
            (!p.title.is_empty()).then(|| Post {
                title: p.title.to_owned(),
                url: p.link.to_owned(),
                date: p.date.to_owned(),
                category: category.to_owned(),
            })
        })
        .take(100)
        .collect()
}

impl Feed {
    fn current_icon(&self, game: LauncherGame) -> Option<PathBuf> {
        self.icons
            .iter()
            .find(|(id, _)| *id == game)
            .map(|(_, p)| p.clone())
    }

    fn update_directory(
        &mut self,
        launcher: &Launcher,
        mut image: impl FnMut(&str) -> Option<PathBuf>,
    ) {
        self.icons = LauncherGame::ALL
            .into_iter()
            .filter_map(|id| {
                let path = image(launcher.display(id).icon).or_else(|| self.current_icon(id))?;
                Some((id, path))
            })
            .collect();
        for id in LauncherGame::ALL {
            if let Some(available) = launcher.available(id) {
                self.releases.retain(|(game, _)| *game != id);
                self.releases.push((id, available));
            }
        }
    }

    fn update(
        &mut self,
        game: LauncherGame,
        launcher: &Launcher,
        mut image: impl FnMut(&str) -> Option<PathBuf>,
    ) {
        self.update_directory(launcher, &mut image);
        let current = launcher.display(game);
        if let Some(logo) = image(current.top_left_logo).or_else(|| image(current.logo)) {
            self.logo = Some(logo);
        }
        let mut shortcuts = Vec::new();
        for (icon, url) in launcher.community_links() {
            if let Some(path) = image(icon) {
                shortcuts.push(Banner {
                    image: path,
                    title: "米游社".into(),
                    url: url.to_owned(),
                });
                break;
            }
        }
        if let Some(bg) = launcher.background()
            && let Some(path) = image(bg.image)
        {
            if https(bg.link).is_some()
                && let Some(path) = image(bg.icon)
            {
                shortcuts.push(Banner {
                    image: path,
                    title: "版本亮点".into(),
                    url: bg.link.to_owned(),
                });
            }
            self.background = Some(path);
            self.video_url = bg.video.map(str::to_owned);
            self.theme = bg.video.and_then(|_| image(bg.theme));
        }
        if !shortcuts.is_empty() {
            self.shortcuts = shortcuts;
        }
        if self.background.is_none() {
            self.background = image(current.background);
        }
        let news = posts(launcher);
        if !news.is_empty() {
            self.posts = news;
        }
        let banners = launcher
            .banners()
            .take(20)
            .filter_map(|banner| {
                let path = image(banner.image)?;
                let link = banner.link;
                let title = self
                    .posts
                    .iter()
                    .find(|p| p.url == link)
                    .map_or_else(|| banner.title.to_owned(), |p| p.title.clone());
                Some(Banner {
                    image: path,
                    title,
                    url: if https(link).is_some() {
                        link.to_owned()
                    } else {
                        String::new()
                    },
                })
            })
            .collect::<Vec<_>>();
        if !banners.is_empty() {
            self.banners = banners;
        }
    }
}

fn media_path(root: &Path, url: &str, video: bool) -> Option<PathBuf> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let ext = media_ext(url, video)?;
    let mut hash = DefaultHasher::new();
    url.hash(&mut hash);
    // 用 URL 的哈希值命名，避免把远程路径片段当作本地文件名。
    Some(root.join(format!("media-{:016x}.{ext}", hash.finish())))
}

fn valid_media(path: &Path, video: bool) -> bool {
    let limit = if video { VIDEO_LIMIT } else { IMAGE_LIMIT };
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && (1..=limit).contains(&m.len())) {
        return false;
    }
    if video {
        let mut header = [0; 64];
        return File::open(path)
            .and_then(|mut f| f.read_exact(&mut header))
            .is_ok()
            && (header.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) || &header[4..8] == b"ftyp");
    }
    image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .ok()
        .filter(|reader| {
            matches!(
                reader.format(),
                Some(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP)
            )
        })
        .and_then(|reader| reader.into_dimensions().ok())
        .is_some_and(|(w, h)| {
            (1..=8192).contains(&w) && (1..=8192).contains(&h) && w * h <= 24_000_000
        })
}

/// 写入成功后才替换缓存，避免把下载中断留下的文件当作有效缓存。
fn publish(path: &Path, write: impl FnOnce(&mut File, &Path) -> Result<()>) -> Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let serial = SEQ.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_extension(format!("{}-{serial}.part", std::process::id()));
    let mut file = File::create_new(&temp)?;
    let result = (|| {
        write(&mut file, &temp)?;
        file.sync_data()?;
        drop(file);
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn download(client: &Client, url: &str, path: &Path, video: bool) -> Result<()> {
    let limit = if video { VIDEO_LIMIT } else { IMAGE_LIMIT };
    publish(path, |file, temp| {
        client.get(url, limit, file)?;
        ensure!(valid_media(temp, video), "启动器资源格式无效");
        Ok(())
    })
}

fn manifest(root: &Path, game: LauncherGame) -> PathBuf {
    root.join(format!("{}.json", game.key()))
}

/// 仅读取本地缓存。按清单中的文件名在当前缓存目录查找资源，
/// 避免游戏库迁移或清单被篡改后读到目录外的文件。
pub fn cached(dir: &Path, game: LauncherGame) -> Option<Feed> {
    let root = dir.join("feed");
    read_feed(&root, manifest(&root, game))
}

pub fn cached_directory(dir: &Path) -> Option<Feed> {
    let root = dir.join("feed");
    read_feed(&root, root.join("directory.json"))
}

fn read_feed(root: &Path, file: PathBuf) -> Option<Feed> {
    let file = File::open(file).ok()?;
    if file.metadata().ok()?.len() > JSON_LIMIT {
        return None;
    }
    let mut feed: Feed = serde_json::from_reader(BufReader::new(file.take(JSON_LIMIT))).ok()?;
    let image = |p: &PathBuf| {
        let name = p.file_name()?.to_str()?;
        let (stem, ext) = name.strip_prefix("media-")?.split_once('.')?;
        if stem.len() != 16
            || !stem.bytes().all(|b| b.is_ascii_hexdigit())
            || !matches!(ext, "webp" | "png" | "jpeg" | "jpg")
        {
            return None;
        }
        let path = root.join(name);
        valid_media(&path, false).then_some(path)
    };
    feed.background = feed.background.as_ref().and_then(image);
    feed.theme = feed.theme.as_ref().and_then(image);
    feed.logo = feed.logo.as_ref().and_then(image);
    feed.video_url = feed.video_url.filter(|url| media_ext(url, true).is_some());
    feed.icons = feed
        .icons
        .into_iter()
        .filter_map(|(id, p)| Some((id, image(&p)?)))
        .collect();
    feed.shortcuts.retain_mut(|item| {
        let Some(path) = image(&item.image) else {
            return false;
        };
        item.image = path;
        https(&item.url).is_some()
    });
    feed.posts
        .retain(|p| https(&p.url).is_some() && !p.title.is_empty());
    feed.banners.retain_mut(|b| {
        let Some(path) = image(&b.image) else {
            return false;
        };
        b.image = path;
        if https(&b.url).is_none() {
            b.url.clear();
        }
        true
    });
    Some(feed)
}

fn image_file(client: &Client, root: &Path, url: &str) -> Option<PathBuf> {
    let path = media_path(root, url, false)?;
    if !valid_media(&path, false) {
        download(client, url, &path, false).ok()?;
    }
    Some(path)
}

// 空游戏库也能浏览官方图标。只读取公开目录，沿用首页图片缓存。
pub fn directory(dir: &Path) -> Result<Feed> {
    let root = dir.join("feed");
    fs::create_dir_all(&root)?;
    let client = Client::new(Instant::now() + Duration::from_secs(25))?;
    let launcher = Launcher::directory(&client)?;
    let mut feed = cached_directory(dir).unwrap_or_default();
    feed.update_directory(&launcher, |url| image_file(&client, &root, url));
    publish(&root.join("directory.json"), |file, _| {
        serde_json::to_writer(file, &feed)?;
        Ok(())
    })?;
    Ok(feed)
}

/// 只刷新当前游戏的首页。切换游戏用的图标来自共享游戏列表，
/// 无需下载其他游戏的横幅和资讯。
pub fn refresh(dir: &Path, game: LauncherGame) -> Result<Feed> {
    let root = dir.join("feed");
    fs::create_dir_all(&root)?;
    let client = Client::new(Instant::now() + Duration::from_secs(45))?;
    let launcher = catalog::launcher(&client, game)?;
    let mut feed = cached(dir, game).unwrap_or_default();
    feed.update(game, &launcher, |url| image_file(&client, &root, url));
    ensure!(
        feed.background.is_some() || !feed.banners.is_empty() || !feed.posts.is_empty(),
        "未能获取启动器首页内容"
    );
    publish(&manifest(&root, game), |file, _| {
        serde_json::to_writer(file, &feed)?;
        Ok(())
    })?;
    Ok(feed)
}

pub fn cached_video(dir: &Path, game: LauncherGame, feed: &Feed) -> Option<PathBuf> {
    let root = dir.join("feed").join(game.key());
    let path = media_path(&root, feed.video_url.as_deref()?, true)?;
    valid_media(&path, true).then_some(path)
}

/// 背景视频可能有数十 MiB，按需单独下载，不在 `refresh` 中获取。
pub fn video(dir: &Path, game: LauncherGame, feed: &Feed) -> Result<PathBuf> {
    if let Some(path) = cached_video(dir, game, feed) {
        return Ok(path);
    }
    let root = dir.join("feed").join(game.key());
    let url = feed.video_url.as_deref().context("该版本暂无动态背景")?;
    let path = media_path(&root, url, true).context("启动器视频地址无效")?;
    fs::create_dir_all(root)?;
    let client = Client::new(Instant::now() + Duration::from_secs(180))?;
    download(&client, url, &path, true).context("动态背景下载失败")?;
    Ok(path)
}

#[cfg(test)]
mod tests;
