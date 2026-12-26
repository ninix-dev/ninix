//! 国服启动器的首页内容。网络请求会阻塞，需在工作线程上执行。

use crate::catalog::Product;
use anyhow::{Context, Result, ensure};
use ninix_hoyo_sdk::catalog::LauncherGame;
use ninix_hoyo_sdk::catalog::{
    self, LAUNCHER_JSON_LIMIT as JSON_LIMIT, Launcher, PostKind, split_https as https,
};
#[cfg(windows)]
use ninix_hoyo_sdk::catalog::{API_HOST, CDN_HOST, GLOBAL_CDN_HOST};
use ninix_kuro_sdk::launcher::{self as kuro, Server};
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
pub struct Background {
    pub image: PathBuf,
    pub theme: Option<PathBuf>,
    pub video_url: Option<String>,
    pub highlight: Option<Banner>,
}

impl Background {
    // 移动数据目录或官方调整列表顺序时，仍能找到同一组素材。
    pub fn key(&self) -> String {
        let path = self
            .video_url
            .as_deref()
            .and_then(|url| media_path(Path::new(""), url, true));
        path.as_ref()
            .unwrap_or(&self.image)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Feed {
    #[serde(default)]
    pub backgrounds: Vec<Background>,
    pub logo: Option<PathBuf>,
    pub icons: Vec<(Product, PathBuf)>,
    #[serde(default)]
    pub releases: Vec<(Product, bool)>,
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
    pub fn background(&self, key: Option<&str>, video: bool) -> Option<&Background> {
        let choices = &self.backgrounds;
        let preferred = key.and_then(|key| choices.iter().find(|b| b.key() == key));
        if video {
            preferred
                .filter(|b| b.video_url.is_some())
                .or_else(|| choices.iter().find(|b| b.video_url.is_some()))
                .or(preferred)
                .or_else(|| choices.first())
        } else {
            preferred.or_else(|| choices.first())
        }
    }

    fn kuro_icon(&mut self, client: &Client, root: &Path) {
        if let Some(path) = image_file(client, root, kuro::ICON) {
            self.icons.retain(|(id, _)| *id != Product::WUWA);
            self.icons.push((Product::WUWA, path));
        }
    }

    fn kuro(&mut self, client: &Client, root: &Path) -> Result<()> {
        let get = |url: &str| -> Result<Vec<u8>> {
            let mut data = vec![];
            client.get(url, JSON_LIMIT, &mut data)?;
            // 库洛 CDN 也会向未声明压缩支持的 WinHTTP 请求返回 gzip。
            if data.starts_with(&[0x1f, 0x8b]) {
                let mut decoded = Vec::new();
                flate2::read::GzDecoder::new(data.as_slice())
                    .take(JSON_LIMIT + 1)
                    .read_to_end(&mut decoded)?;
                ensure!(decoded.len() as u64 <= JSON_LIMIT, "鸣潮启动器内容过大");
                return Ok(decoded);
            }
            Ok(data)
        };
        let server = Server::China;
        // 背景与公告单独刷新，任一服务不可用时保留对应缓存。
        let background = get(&server.index())
            .and_then(|index| server.background(&index))
            .and_then(|url| get(&url))
            .and_then(|v| kuro::background(&v));
        let news = get(&server.information()).and_then(|v| kuro::news(&v));
        if let (Err(bg), Err(info)) = (&background, &news) {
            anyhow::bail!("鸣潮背景加载失败（{bg}），公告加载失败（{info}）")
        }
        let image = |url: &str| image_file(client, root, url);
        if let Ok(bg) = background
            && let Some(poster) = image(&bg.poster)
        {
            self.backgrounds = vec![Background {
                image: poster,
                theme: bg.slogan.as_deref().and_then(image),
                video_url: bg.video,
                highlight: None,
            }];
        }
        if let Ok(info) = news {
            self.posts = info
                .posts
                .into_iter()
                .map(|p| Post {
                    title: p.title,
                    url: p.link,
                    date: p.date,
                    category: p.category.into(),
                })
                .collect();
            let banners: Vec<_> = info
                .slides
                .iter()
                .filter_map(|s| {
                    Some(Banner {
                        title: s.title.clone(),
                        url: s.link.clone(),
                        image: image(&s.image)?,
                    })
                })
                .collect();
            if !banners.is_empty() || info.slides.is_empty() {
                self.banners = banners;
            }
        }
        Ok(())
    }

    fn current_icon(&self, game: Product) -> Option<PathBuf> {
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
                let path = image(launcher.display(id).icon)
                    .or_else(|| self.current_icon(Product::Hoyo(id)))?;
                Some((Product::Hoyo(id), path))
            })
            .collect();
        for id in LauncherGame::ALL {
            if let Some(available) = launcher.available(id) {
                self.releases.retain(|(game, _)| *game != Product::Hoyo(id));
                self.releases.push((Product::Hoyo(id), available));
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
        if !shortcuts.is_empty() {
            self.shortcuts = shortcuts;
        }
        let mut choices = Vec::new();
        for bg in launcher.backgrounds() {
            let Some(path) = image(bg.image) else {
                continue;
            };
            if choices
                .iter()
                .any(|b: &Background| b.image == path && b.video_url.as_deref() == bg.video)
            {
                continue;
            }
            let highlight = https(bg.link).and_then(|_| {
                Some(Banner {
                    image: image(bg.icon)?,
                    title: "版本亮点".into(),
                    url: bg.link.to_owned(),
                })
            });
            choices.push(Background {
                image: path,
                video_url: bg.video.map(str::to_owned),
                theme: bg.video.and_then(|_| image(bg.theme)),
                highlight,
            });
        }
        // 版本接口临时失败时保留上次可用的视频，目录封面单独作为一项。
        if choices.is_empty() {
            choices = std::mem::take(&mut self.backgrounds);
        }
        if let Some(path) = image(current.background)
            && !choices.iter().any(|bg| bg.image == path)
        {
            choices.push(Background {
                image: path,
                ..Default::default()
            });
        }
        self.backgrounds = choices;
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

fn media_ext(url: &str, video: bool) -> Option<&str> {
    catalog::media_ext(url, video).or_else(|| kuro::media_ext(url, video))
}

fn media_path(root: &Path, url: &str, video: bool) -> Option<PathBuf> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let ext = match media_ext(url, video)? {
        "ico" => "png",
        other => other,
    };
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
        if url == kuro::ICON {
            let mut bytes = vec![];
            client.get(url, 1 << 20, &mut bytes)?;
            let icon = image::load_from_memory_with_format(&bytes, image::ImageFormat::Ico)?;
            icon.write_to(&mut *file, image::ImageFormat::Png)?;
        } else {
            client.get(url, limit, file)?;
        }
        ensure!(valid_media(temp, video), "启动器资源格式无效");
        Ok(())
    })
}

fn manifest(root: &Path, game: Product) -> PathBuf {
    root.join(format!("{}.json", game.key().replace('_', "-")))
}

/// 仅读取本地缓存。按清单中的文件名在当前缓存目录查找资源，
/// 避免游戏库迁移或清单被篡改后读到目录外的文件。
pub fn cached(dir: &Path, game: Product) -> Option<Feed> {
    let root = dir.join("official-feed");
    read_feed(&root, manifest(&root, game))
}

pub fn cached_directory(dir: &Path) -> Option<Feed> {
    let root = dir.join("official-feed");
    read_feed(&root, root.join("directory.json"))
}

fn read_feed(root: &Path, file: PathBuf) -> Option<Feed> {
    let file = File::open(file).ok()?;
    if file.metadata().ok()?.len() > JSON_LIMIT {
        return None;
    }
    #[derive(Deserialize)]
    struct Manifest {
        #[serde(flatten)]
        feed: Feed,
        // 首次刷新前仍可离线使用之前的单背景缓存。
        background: Option<PathBuf>,
        theme: Option<PathBuf>,
        video_url: Option<String>,
    }
    let old: Manifest = serde_json::from_reader(BufReader::new(file.take(JSON_LIMIT))).ok()?;
    let mut feed = old.feed;
    if feed.backgrounds.is_empty()
        && let Some(image) = old.background
    {
        feed.backgrounds.push(Background {
            image,
            theme: old.theme,
            video_url: old.video_url,
            highlight: None,
        });
    }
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
    feed.logo = feed.logo.as_ref().and_then(image);
    feed.icons = feed
        .icons
        .into_iter()
        .filter_map(|(id, p)| Some((id, image(&p)?)))
        .collect();
    let validate_link = |item: &mut Banner| {
        let Some(path) = image(&item.image) else {
            return false;
        };
        item.image = path;
        https(&item.url).is_some()
    };
    feed.shortcuts.retain_mut(validate_link);
    feed.backgrounds.retain_mut(|bg| {
        let Some(path) = image(&bg.image) else {
            return false;
        };
        bg.image = path;
        bg.theme = bg.theme.as_ref().and_then(image);
        bg.video_url = bg
            .video_url
            .take()
            .filter(|url| media_ext(url, true).is_some());
        if bg
            .highlight
            .as_mut()
            .is_some_and(|item| !validate_link(item))
        {
            bg.highlight = None;
        }
        true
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
    let root = dir.join("official-feed");
    fs::create_dir_all(&root)?;
    let client = Client::new(Instant::now() + Duration::from_secs(25))?;
    let mut feed = cached_directory(dir).unwrap_or_default();
    if let Ok(launcher) = Launcher::directory(&client) {
        feed.update_directory(&launcher, |url| image_file(&client, &root, url));
    }
    feed.kuro_icon(&client, &root);
    ensure!(!feed.icons.is_empty(), "未能获取游戏图标");
    publish(&root.join("directory.json"), |file, _| {
        serde_json::to_writer(file, &feed)?;
        Ok(())
    })?;
    Ok(feed)
}

/// 只刷新当前游戏的首页。切换游戏用的图标来自共享游戏列表，
/// 无需下载其他游戏的横幅和资讯。
pub fn refresh(dir: &Path, game: Product) -> Result<Feed> {
    let root = dir.join("official-feed");
    fs::create_dir_all(&root)?;
    let client = Client::new(Instant::now() + Duration::from_secs(45))?;
    let mut feed = cached(dir, game).unwrap_or_default();
    match game {
        Product::Hoyo(id) => {
            let launcher = catalog::launcher(&client, id)?;
            feed.update(id, &launcher, |url| image_file(&client, &root, url));
        }
        Product::WUWA => feed.kuro(&client, &root)?,
    }
    feed.kuro_icon(&client, &root);
    ensure!(
        !feed.backgrounds.is_empty() || !feed.banners.is_empty() || !feed.posts.is_empty(),
        "未能获取启动器首页内容"
    );
    publish(&manifest(&root, game), |file, _| {
        serde_json::to_writer(file, &feed)?;
        Ok(())
    })?;
    Ok(feed)
}

pub fn cached_video(dir: &Path, game: Product, url: &str) -> Option<PathBuf> {
    let root = dir.join("official-feed").join(game.key().replace('_', "-"));
    let path = media_path(&root, url, true)?;
    valid_media(&path, true).then_some(path)
}

/// 背景视频可能有数十 MiB，按需单独下载，不在 `refresh` 中获取。
pub fn video(dir: &Path, game: Product, url: &str) -> Result<PathBuf> {
    if let Some(path) = cached_video(dir, game, url) {
        return Ok(path);
    }
    let root = dir.join("official-feed").join(game.key().replace('_', "-"));
    let path = media_path(&root, url, true).context("启动器视频地址无效")?;
    fs::create_dir_all(root)?;
    let client = Client::new(Instant::now() + Duration::from_secs(180))?;
    download(&client, url, &path, true).context("动态背景下载失败")?;
    Ok(path)
}

#[cfg(test)]
mod tests;
