use std::{
    borrow::Cow,
    io::Cursor,
    path::Path,
    sync::{Arc, LazyLock},
};

use anyhow::{Context as _, Result, ensure};
use gpui::{App, AssetSource, ImageSource, RenderImage, SharedString};
use image::{DynamicImage, Frame, ImageBuffer, ImageFormat, ImageReader, Rgba, RgbaImage};

pub struct Assets;

macro_rules! embed {
    ($($file:literal),+ $(,)?) => {
        const FILES: &[(&str, &[u8])] = &[$(($file, include_bytes!(concat!("../assets/", $file)))),+];
    };
}

embed!(
    "images/default_poster.jpg",
    "images/sunset_poster.jpg",
    "icons/ninix.svg",
    "icons/orbit.svg",
    "icons/apps.svg",
    "icons/moon.svg",
    "icons/house.svg",
    "icons/gamepad-2.svg",
    "icons/chart-column.svg",
    "icons/wrench.svg",
    "icons/settings.svg",
    "icons/minus.svg",
    "icons/square.svg",
    "icons/x.svg",
    "icons/copy.svg",
    "icons/check.svg",
    "icons/clock.svg",
    "icons/image.svg",
    "icons/video.svg",
    "icons/news.svg",
    "icons/bell.svg",
    "icons/trophy.svg",
    "icons/ledger.svg",
    "icons/beyond.svg",
    "icons/user.svg",
    "icons/power.svg",
    "icons/play.svg",
    "icons/pause.svg",
    "icons/plus.svg",
    "icons/arrow-right.svg",
    "icons/chevron-right.svg",
    "icons/folder-open.svg",
    "icons/upload.svg",
    "icons/download.svg",
    "icons/star.svg",
    "icons/sparkles.svg",
    "icons/trash.svg",
    "icons/refresh-cw.svg",
    "icons/info.svg",
    "icons/sliders-horizontal.svg",
    "icons/layout-grid.svg",
    "icons/sparkle.svg",
    "icons/external-link.svg",
    "icons/calendar.svg",
    "icons/wand-sparkles.svg",
    "icons/circle-dot.svg",
    "icons/constellation.svg",
    "icons/community.svg",
    "icons/switch-role.svg",
    "icons/abyss.svg",
    "icons/theater.svg",
    "icons/onslaught.svg",
    "icons/resin.svg",
    "icons/trailblaze-power.svg",
    "icons/reserved-trailblaze-power.svg",
    "icons/battery-charge.svg",
);

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(FILES
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(FILES
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| (*name).into())
            .collect())
    }
}

pub struct Art {
    pub poster: ImageSource,
    pub ambient: Arc<RenderImage>,
}

// 媒体线程只向 GPUI 传递线程安全的纹理。原图和模糊图共用同一显示时间戳，
// 切换页面时也保持同步。
pub struct FramePair {
    pub sharp: Arc<RenderImage>,
    pub blurred: Arc<RenderImage>,
}

impl FramePair {
    pub fn new(sharp: Arc<RenderImage>, blur_edge: u32) -> Result<Self> {
        let blurred = blurred_frame(&sharp, blur_edge).context("无法生成模糊背景")?;
        Ok(Self { sharp, blurred })
    }
}

impl From<FramePair> for Art {
    fn from(pair: FramePair) -> Self {
        Self {
            poster: pair.sharp.into(),
            ambient: pair.blurred,
        }
    }
}

/// 上传到 GPU 前裁去透明边缘。保留相对原画布的坐标，使官方标题图层与视频对齐。
pub struct Overlay {
    pub image: Arc<RenderImage>,
    pub bounds: [f32; 4],
}

impl Overlay {
    pub fn load(path: &Path) -> Result<Self> {
        let rgba = decode(path)?.into_rgba8();
        let (w, h) = rgba.dimensions();
        let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
        for (x, y, pixel) in rgba.enumerate_pixels() {
            if pixel[3] > 0 {
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
        }
        ensure!(right > left && bottom > top, "空白版本图层");
        let crop =
            image::imageops::crop_imm(&rgba, left, top, right - left, bottom - top).to_image();
        Ok(Self {
            image: texture(crop.into()),
            bounds: [
                left as f32 / w as f32,
                top as f32 / h as f32,
                (right - left) as f32 / w as f32,
                (bottom - top) as f32 / h as f32,
            ],
        })
    }
}

// 部分 HoYoPlay 图层在透明 WebP 画布上只有一个 ANMF 子帧。
// 直接绘制首帧等同于将其合成到透明黑色底图上，还能避免在 alpha=1 时
// 触发 image-webp 0.2.5 的调试断言。只修改解码器的输入，不改动原文件和缓存。
fn first_frame(bytes: &mut [u8]) {
    if bytes.get(8..12) != Some(b"WEBP") {
        return;
    }
    let mut pos = 12;
    let mut clear = false;
    while let Some(chunk) = bytes.get_mut(pos..)
        && chunk.len() >= 8
    {
        let len = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as usize;
        if len > chunk.len() - 8 {
            break;
        }
        match &chunk[..4] {
            b"ANIM" if len >= 6 => clear = chunk[11] == 0,
            b"ANMF" if len >= 16 => {
                if clear {
                    chunk[23] |= 2;
                }
                break;
            }
            _ => (),
        }
        pos += 8 + len + (len & 1);
    }
}

pub(crate) fn decode(path: &Path) -> Result<DynamicImage> {
    let mut reader = ImageReader::open(path)
        .context("找不到封面图片")?
        .with_guessed_format()?;
    ensure!(
        matches!(
            reader.format(),
            Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)
        ),
        "请选择 JPG、PNG 或 WebP 图片"
    );
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(160 * 1024 * 1024);
    if reader.format() == Some(ImageFormat::WebP) {
        ensure!(path.metadata()?.len() <= 160 * 1024 * 1024, "图片文件过大");
        let mut bytes = std::fs::read(path)?;
        first_frame(&mut bytes);
        let mut webp = ImageReader::with_format(Cursor::new(bytes), ImageFormat::WebP);
        webp.limits(limits);
        return webp.decode().context("无法解码 WebP 图片");
    }
    reader.limits(limits);
    reader
        .decode()
        .context("无法解码封面，请检查图片大小和格式")
}

// gen_art.py 已为两张内置背景图做过高斯模糊。每张图只需解码和调色一次，
// 离线切换游戏时也能直接复用。
fn builtin_ambient(bytes: &[u8]) -> Arc<RenderImage> {
    let blurred = image::load_from_memory_with_format(bytes, ImageFormat::Jpeg)
        .expect("invalid embedded backdrop");
    shade(bgra(blurred))
}

impl Default for Art {
    fn default() -> Self {
        static NIGHT: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
            builtin_ambient(include_bytes!("../assets/images/default_ambient.jpg"))
        });
        Self {
            poster: "images/default_poster.jpg".into(),
            ambient: NIGHT.clone(),
        }
    }
}

impl Art {
    pub fn builtin(game: Option<ninix_core::GameId>) -> Self {
        if game == Some(ninix_core::GameId::StarRail) {
            static SUNSET: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
                builtin_ambient(include_bytes!("../assets/images/sunset_ambient.jpg"))
            });
            Self {
                poster: "images/sunset_poster.jpg".into(),
                ambient: SUNSET.clone(),
            }
        } else {
            Self::default()
        }
    }

    pub fn load(path: &Path) -> Result<FramePair> {
        let decoded = decode(path)?;
        let poster = if decoded.width() > 1920 || decoded.height() > 1920 {
            decoded.thumbnail(1920, 1920)
        } else {
            decoded
        };
        FramePair::new(texture(poster), 512)
    }

    pub fn replace(&mut self, next: Self, cx: &mut App) {
        let old = self.swap_poster(next, cx);
        self.release_poster(old, cx);
    }

    /// 过渡只绘制前一张清晰海报，毛玻璃纹理可以立即回收。
    pub(super) fn swap_poster(&mut self, next: Self, cx: &mut App) -> ImageSource {
        if !Arc::ptr_eq(&self.ambient, &next.ambient) {
            cx.drop_image(std::mem::replace(&mut self.ambient, next.ambient), None);
        }
        std::mem::replace(&mut self.poster, next.poster)
    }

    pub(super) fn release_poster(&self, old: ImageSource, cx: &mut App) {
        // 两款游戏可能共用内置背景，避免清掉当前帧还在使用的资源。
        match (&old, &self.poster) {
            (ImageSource::Render(a), ImageSource::Render(b)) if Arc::ptr_eq(a, b) => return,
            (ImageSource::Resource(a), ImageSource::Resource(b)) if a == b => return,
            _ => (),
        }
        release_image(old, cx);
    }

    pub fn release(&self, cx: &mut App) {
        release_image(self.poster.clone(), cx);
        cx.drop_image(self.ambient.clone(), None);
    }
}

fn release_image(image: ImageSource, cx: &mut App) {
    match image {
        ImageSource::Render(image) => cx.drop_image(image, None),
        other => other.remove_asset(cx),
    }
}

/// 显示前在工作线程上生成模糊图，避免阻塞 UI 线程。
/// 降采样和高斯卷积都按通道独立计算，因此输入和输出纹理均保持 GPUI 的 BGRA 通道顺序。
fn blurred_frame(frame: &RenderImage, max_edge: u32) -> Option<Arc<RenderImage>> {
    let size = frame.size(0);
    let (w, h) = (
        u32::try_from(size.width.0).ok()?,
        u32::try_from(size.height.0).ok()?,
    );
    if w == 0 || h == 0 {
        return None;
    }
    let source = ImageBuffer::<Rgba<u8>, _>::from_raw(w, h, frame.as_bytes(0)?)?;
    let edge = w.max(h).min(max_edge.max(1));
    let scaled = |n: u32| ((n as f32 * edge as f32 / w.max(h) as f32).round() as u32).max(1);
    let mut small = image::imageops::thumbnail(&source, scaled(w), scaled(h));
    // 模糊前先把透明图像合成到黑色底图上，避免边缘出现杂色。
    for pixel in small.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        if alpha != 255 {
            for value in &mut pixel.0[..3] {
                *value = ((u16::from(*value) * alpha + 127) / 255) as u8;
            }
            pixel[3] = 255;
        }
    }
    // 按原图长边等比缩放，视口为 1184 px 时对应的标准差约为 30 px。
    let sigma = (edge as f32 / 40.).max(0.8);
    Some(shade(
        DynamicImage::ImageRgba8(small).blur(sigma).into_rgba8(),
    ))
}

// 略微提亮暗部并压低高光，让白色文字更易辨认。
// 每个像素的三个颜色通道共用同一增益，避免鲜艳的颜色发灰。
fn shade(mut pixels: RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.pixels_mut() {
        let [b, g, r, _] = pixel.0;
        let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        let gain = 0.18 + 55.5 / luma.max(150.);
        for value in &mut pixel.0[..3] {
            *value = (12. + f32::from(*value) * gain).round() as u8;
        }
    }
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}

/// 下载小图标时禁止携带会话请求头，解码时限制尺寸和内存用量。
pub(crate) fn official_icon(url: &str, side: u32) -> Option<Arc<RenderImage>> {
    let bytes = crate::net::get(url, &[]).ok()?;
    Some(texture(icon_thumbnail(bytes, side)?))
}

pub(crate) fn icon_thumbnail(bytes: Vec<u8>, side: u32) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(24 * 1024 * 1024);
    reader.limits(limits);
    Some(reader.decode().ok()?.thumbnail(side, side))
}

fn bgra(image: DynamicImage) -> RgbaImage {
    let mut bgra = image.into_rgba8();
    for pixel in bgra.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    bgra
}

pub(crate) fn texture(image: DynamicImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new([Frame::new(bgra(image))]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_composite_only_for_the_first_frame_over_transparent_canvas() {
        let mut data=b"RIFF....WEBPANIM\x06\0\0\0\0\0\0\0\0\0ANMF\x10\0\0\0................ANMF\x10\0\0\0................".to_vec();
        data[49] = 1;
        data[73] = 1;
        let mut opaque = data.clone();
        opaque[23] = 255;
        first_frame(&mut opaque);
        assert_eq!(opaque[49], 1);
        for n in 0..data.len() {
            first_frame(&mut data[..n].to_vec());
        }
        first_frame(&mut data);
        assert_eq!((data[49], data[73]), (3, 1));
    }

    #[test]
    fn custom_art_builds_a_smaller_ambient_texture() {
        let pair = Art::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/images/default_poster.jpg"),
        )
        .unwrap();
        assert!(pair.sharp.size(0).width > pair.blurred.size(0).width);
        assert_eq!(pair.blurred.size(0).width.0, 512);
        // 预生成的毛玻璃背景应与按原图比例实时缩放的结果一致。
        assert_eq!(Art::default().ambient.size(0), pair.blurred.size(0));
    }

    #[test]
    fn live_frame_blurs_edges_without_swapping_red_and_blue() {
        let frame = texture(
            RgbaImage::from_fn(240, 96, |x, _| {
                if x < 120 {
                    Rgba([255, 0, 0, 255])
                } else {
                    Rgba([0, 0, 255, 255])
                }
            })
            .into(),
        );
        let blur = blurred_frame(&frame, 512).unwrap();
        let bytes = blur.as_bytes(0).unwrap();
        let pixel = |x: usize| &bytes[x * 4..x * 4 + 4];
        assert_eq!(blur.size(0), frame.size(0));
        assert!(pixel(20)[2] > pixel(20)[0]);
        assert!(pixel(220)[0] > pixel(220)[2]);
        assert!(pixel(116)[0] > pixel(20)[0] && pixel(124)[2] > pixel(220)[2]);
        assert!(pixel(120)[0].abs_diff(pixel(120)[2]) < 20);
        assert_eq!(&frame.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
    }

    #[test]
    fn bright_and_transparent_art_leave_a_readable_opaque_background() {
        for (rgba, range) in [([255; 4], 100..=116), ([255, 0, 0, 0], 8..=18)] {
            let frame = texture(RgbaImage::from_pixel(64, 48, Rgba(rgba)).into());
            let blur = blurred_frame(&frame, 160).unwrap();
            assert!(
                blur.as_bytes(0)
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| { p[3] == 255 && p[..3].iter().all(|v| range.contains(v)) })
            );
        }
    }

    #[test]
    fn builtins_reuse_distinct_precomputed_backdrops() {
        let backdrop = |game| Art::builtin(game).ambient;
        let night = backdrop(None);
        let sunset = backdrop(Some(ninix_core::GameId::StarRail));
        assert!(Arc::ptr_eq(&night, &backdrop(None)));
        assert_ne!(night.as_bytes(0), sunset.as_bytes(0));
    }
}
