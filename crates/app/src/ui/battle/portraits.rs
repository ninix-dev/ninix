//! 战绩角色和签到奖励的公开缩略图。窗口按 URL 共用纹理，后台只缓存解码成功的图片。
use super::super::*;
use crate::art;
use gpui::{App, Asset, RenderImage, canvas};
use image::ImageFormat;
use std::{
    collections::HashMap,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    task::Poll,
    time::{Duration, Instant},
};

const SIDE: u32 = 96;
const MAX_BYTES: u64 = 64 * 1024;
const FRESH: Duration = Duration::from_secs(30 * 86400);
const RETRY: Duration = Duration::from_secs(30);

fn cache_path(root: &Path, url: &str) -> PathBuf {
    let mut hash = DefaultHasher::new();
    url.hash(&mut hash);
    root.join("record-avatars")
        .join(format!("{:016x}.png", hash.finish()))
}

fn read(path: &Path) -> Option<(Arc<RenderImage>, bool)> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || !(1..=MAX_BYTES).contains(&meta.len()) {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    let image = art::icon_thumbnail(bytes, SIDE)?;
    let fresh = meta.modified().ok()?.elapsed().is_ok_and(|age| age < FRESH);
    Some((art::texture(image), fresh))
}

fn cached(
    root: &Path,
    url: &str,
    fetch: impl FnOnce() -> Option<Vec<u8>>,
) -> Option<Arc<RenderImage>> {
    let path = cache_path(root, url);
    let stale = match read(&path) {
        Some((image, true)) => return Some(image),
        other => other.map(|(image, _)| image),
    };
    let Some(image) = fetch().and_then(|bytes| art::icon_thumbnail(bytes, SIDE)) else {
        return stale;
    };
    // 缓存只存缩略图，不存账号、请求地址或原图元数据。不可写时仍然显示图片。
    let mut png = Cursor::new(Vec::new());
    if image.write_to(&mut png, ImageFormat::Png).is_ok()
        && png.position() <= MAX_BYTES
        && fs::create_dir_all(path.parent()?).is_ok()
    {
        let _ = crate::store::replace_file(&path, &png.into_inner());
    }
    Some(art::texture(image))
}

pub(super) fn load(root: &Path, url: &str) -> Option<Arc<RenderImage>> {
    cached(root, url, || crate::net::get(url, &[]).ok())
}

pub(super) fn preview(root: &Path, url: &str) -> Option<(Arc<RenderImage>, bool)> {
    read(&cache_path(root, url))
}

async fn fetch<T>(read: impl FnOnce() -> Option<T>) -> Result<T, Instant> {
    read().ok_or_else(Instant::now)
}

struct Catalog;
impl Asset for Catalog {
    type Source = GameId;
    type Output = Result<Arc<HashMap<String, String>>, Instant>;

    fn load(game: GameId, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        fetch(move || gacha::fetch_catalog(game).map(Arc::new))
    }
}

struct Face;
impl Asset for Face {
    // 缓存未命中不能影响联网后的重试，两种模式使用不同的资源键。
    type Source = (Arc<Path>, String, bool);
    type Output = Result<Arc<RenderImage>, Instant>;

    fn load(
        (root, url, online): Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        fetch(move || {
            if online {
                load(&root, &url)
            } else {
                preview(&root, &url).map(|(image, _)| image)
            }
        })
    }
}

// GPUI 会永久缓存失败结果。只在该头像再次可见且已过退避期时重新订阅。
fn asset<A, T>(source: &A::Source, window: &mut Window, cx: &mut App) -> Poll<Option<T>>
where
    A: Asset<Output = Result<T, Instant>>,
    T: Clone + Send + 'static,
{
    let mut result = window.use_asset::<A>(source, cx);
    if matches!(&result, Some(Err(at)) if at.elapsed() >= RETRY) {
        cx.remove_asset::<A>(source);
        result = window.use_asset::<A>(source, cx);
    }
    match result {
        None => Poll::Pending,
        Some(ready) => Poll::Ready(ready.ok()),
    }
}

pub(super) fn face(
    root: Arc<Path>,
    game: GameId,
    name: String,
    url: Option<String>,
    online: bool,
) -> impl IntoElement {
    thumbnail(root, Some((game, name)), url, online)
}

pub(super) fn reward(root: Arc<Path>, url: String) -> impl IntoElement {
    thumbnail(root, None, Some(url), true)
}

fn thumbnail(
    root: Arc<Path>,
    character: Option<(GameId, String)>,
    url: Option<String>,
    online: bool,
) -> impl IntoElement {
    let direct = url.map(|url| (root.clone(), url, online));
    let reward = character.is_none();
    canvas(
        move |bounds, window, cx| {
            if !bounds.intersects(&window.content_mask().bounds) {
                return Poll::Ready(None);
            }
            if let Some(source) = &direct {
                match asset::<Face, _>(source, window, cx) {
                    Poll::Ready(None) => (),
                    state => return state,
                }
            }
            let Some((game, name)) = &character else {
                return Poll::Ready(None);
            };
            if !online || *game == GameId::Zenless || name.starts_with('#') {
                return Poll::Ready(None);
            }
            let Some(catalog) = std::task::ready!(asset::<Catalog, _>(game, window, cx)) else {
                return Poll::Ready(None);
            };
            let Some(url) = catalog.get(name) else {
                return Poll::Ready(None);
            };
            asset::<Face, _>(&(root.clone(), url.clone(), online), window, cx)
        },
        move |bounds, state, window, cx| match state {
            Poll::Ready(Some(image)) => {
                let fit = if reward {
                    ObjectFit::Contain
                } else {
                    ObjectFit::Cover
                };
                let rect = fit.get_bounds(bounds, image.size(0));
                if !reward {
                    window.paint_quad(
                        gpui::fill(bounds, rgb(colors().selection)).corner_radii(px(6.)),
                    );
                }
                let _ = window.paint_image(bounds, rect, px(6.).into(), image, 0, false);
            }
            Poll::Pending => {
                static START: LazyLock<Instant> = LazyLock::new(Instant::now);
                let pulse = if cx.reduce_motion() {
                    0.
                } else {
                    window.request_animation_frame();
                    (START.elapsed().as_secs_f32() * 4.5).sin()
                };
                window.paint_quad(gpui::fill(bounds, rgb(colors().selection)).corner_radii(px(6.)));
                let glow = fade(
                    135.,
                    tint(colors().primary, (42. + pulse * 22.) as u8),
                    tint(colors().secondary, 12),
                );
                window.paint_quad(gpui::fill(bounds, glow).corner_radii(px(6.)));
            }
            Poll::Ready(None) => (),
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_portraits_survive_reopens_and_recover_from_invalid_images() -> anyhow::Result<()> {
        let root =
            std::env::temp_dir().join(format!("ninix-avatars-{:?}", windows::core::GUID::new()?));
        let url = "https://act-webstatic.mihoyo.com/role.png";
        let path = cache_path(&root, url);
        let mut bytes = Cursor::new(Vec::new());
        image::RgbaImage::new(256, 256).write_to(&mut bytes, ImageFormat::Png)?;
        let fetch = || Some(bytes.get_ref().clone());
        assert!(cached(&root, url, || None).is_none());
        assert!(!path.exists());
        assert!(cached(&root, url, fetch).is_some());
        assert_eq!(image::image_dimensions(&path)?, (SIDE, SIDE));
        assert!(cached(&root, url, || panic!("重复下载")).is_some());
        fs::write(&path, b"broken")?;
        assert!(cached(&root, url, fetch).is_some());
        assert!(cached(&root, url, || unreachable!()).is_some());
        fs::File::options()
            .write(true)
            .open(&path)?
            .set_modified(std::time::UNIX_EPOCH)?;
        assert!(cached(&root, url, || None).is_some());
        assert!(read(&path).is_some_and(|(_, fresh)| !fresh));
        fs::remove_file(path)?;
        fs::remove_dir(root.join("record-avatars"))?;
        fs::remove_dir(root)?;
        Ok(())
    }
}
