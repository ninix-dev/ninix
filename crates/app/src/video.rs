//! 静音播放本地视频，线程间仅传递处理完成的 BGRA 图像。

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

use crate::art::FramePair;
use anyhow::{Context as _, Result, ensure};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use windows::{
    Win32::{
        Graphics::{Direct3D::D3D_DRIVER_TYPE_HARDWARE, Direct3D11::*, Dxgi::IDXGIDevice3},
        Media::MediaFoundation::*,
        System::Com::{
            COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, StructuredStorage::PROPVARIANT,
        },
    },
    core::{GUID, HSTRING, Interface as _},
};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const MAX_EDGE: u32 = 1920;
// 在此分辨率下，高斯模糊的标准差为 4，对应窗口中的约 30 个逻辑像素。
const BLUR_EDGE: u32 = 160;
const MIN_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 30);

pub struct Player {
    // 释放这两个通道端点后，无论解码线程在等待显示时间还是因队列已满而阻塞，都能被唤醒。
    _stop: Sender<()>,
    frames: async_channel::Receiver<Result<FramePair>>,
}

struct Request {
    path: PathBuf,
    max_edge: u32,
    tx: async_channel::Sender<Result<FramePair>>,
    stopped: Receiver<()>,
}

// 切游戏和调整窗口时复用同一个解码线程与设备，释放上一个读取器后再打开新文件。
#[derive(Default)]
pub struct Decoder {
    requests: Option<Sender<Request>>,
}

impl Decoder {
    pub fn start(&mut self, path: PathBuf, max_edge: u32) -> Result<Player> {
        let requests = match &self.requests {
            Some(requests) => requests,
            None => {
                let (send, recv) = mpsc::channel();
                thread::Builder::new()
                    .name("ninix-video".into())
                    .spawn(move || decode_requests(recv))
                    .context("无法启动视频解码线程")?;
                self.requests.insert(send)
            }
        };
        let (tx, frames) = async_channel::bounded(1);
        let (stop, stopped) = mpsc::channel();
        requests
            .send(Request {
                path,
                max_edge: max_edge.clamp(2, MAX_EDGE),
                tx,
                stopped,
            })
            .map_err(|_| anyhow::anyhow!("视频解码线程已停止"))?;
        Ok(Player {
            _stop: stop,
            frames,
        })
    }
}

fn decode_requests(requests: Receiver<Request>) {
    let media = MediaFoundation::init();
    let mut device = None;
    for request in requests {
        if request.tx.is_closed() {
            continue;
        }
        let result = match &media {
            Ok(_) => request.play(&mut device),
            Err(error) => Err(anyhow::anyhow!("无法初始化 Windows 媒体组件 · {error}")),
        };
        if let Err(error) = result {
            let _ = request.tx.send_blocking(Err(error));
        }
    }
}

impl Player {
    pub async fn next_frame(&self) -> Result<FramePair> {
        self.frames.recv().await.context("视频解码线程已停止")?
    }
}

struct MediaFoundation;

impl MediaFoundation {
    fn init() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_LITE) {
                CoUninitialize();
                return Err(error.into());
            }
        }
        Ok(Self)
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

fn dimensions(media: &IMFMediaType) -> Result<(u32, u32)> {
    let size = unsafe { media.GetUINT64(&MF_MT_FRAME_SIZE)? };
    let (width, height) = ((size >> 32) as u32, size as u32);
    ensure!(width > 0 && height > 0, "视频尺寸无效");
    Ok((width, height))
}

struct VideoDevice {
    manager: IMFDXGIDeviceManager,
    context: ID3D11DeviceContext,
}

impl Drop for VideoDevice {
    fn drop(&mut self) {
        // 最后一个视频读取器已释放。通知驱动回收回读缓冲区，仅清理解码器自己的设备。
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            if let Ok(device) = self
                .context
                .GetDevice()
                .and_then(|d| d.cast::<IDXGIDevice3>())
            {
                device.Trim();
            }
        }
    }
}

fn video_device() -> Result<VideoDevice> {
    unsafe {
        // 与主窗口一样使用系统默认的 D3D11 适配器，避免强制唤醒另一块显卡。
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            Default::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let device = device.context("无法创建视频设备")?;
        let context = context.context("无法创建视频上下文")?;
        // Media Foundation 会从多个工作线程访问同一即时上下文。
        let _ = context
            .cast::<ID3D11Multithread>()?
            .SetMultithreadProtected(true);
        let (mut token, mut manager) = (0, None);
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager = manager.context("无法创建视频设备管理器")?;
        manager.ResetDevice(&device, token)?;
        Ok(VideoDevice { manager, context })
    }
}

fn open(
    path: &Path,
    max_edge: u32,
    device: Option<&IMFDXGIDeviceManager>,
) -> Result<IMFSourceReader> {
    let path = std::path::absolute(path)?;
    ensure!(path.is_file(), "找不到视频文件");
    unsafe {
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 4)?;
        let attrs = attrs.context("无法初始化视频属性")?;
        // 在 CPU 回读前，由高级视频处理器按元数据旋转画面并完成缩放。
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        if let Some(manager) = device {
            attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, manager)?;
            attrs.SetUINT32(&MF_READWRITE_D3D_OPTIONAL, 1)?;
            attrs.SetUINT32(&MF_LOW_LATENCY, 1)?;
        }
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &attrs)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(VIDEO, true)?;

        let native = reader.GetNativeMediaType(VIDEO, 0)?;
        let target = MFCreateMediaType()?;
        target.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        // ARGB32 在小端内存中按 BGRA 排列。RGB32 的透明度字节未定义。
        target.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_ARGB32)?;
        let (mut w, mut h) = dimensions(&native)?;
        let edge = w.max(h);
        if edge > max_edge {
            if matches!(native.GetUINT32(&MF_MT_VIDEO_ROTATION), Ok(90 | 270)) {
                std::mem::swap(&mut w, &mut h);
            }
            let scale = |n: u32| {
                let scaled = u64::from(n) * u64::from(max_edge) / u64::from(edge);
                (scaled & !1).max(2)
            };
            target.SetUINT64(&MF_MT_FRAME_SIZE, (scale(w) << 32) | scale(h))?;
        }
        if let Ok(rate) = native.GetUINT64(&MF_MT_FRAME_RATE)
            && rate >> 32 > 30 * u64::from(rate as u32)
        {
            target.SetUINT64(&MF_MT_FRAME_RATE, (30 << 32) | 1)?;
        }
        reader.SetCurrentMediaType(VIDEO, None, &target)?;
        Ok(reader)
    }
}

impl Request {
    fn play(&self, device: &mut Option<VideoDevice>) -> Result<()> {
        if device.is_none() {
            *device = video_device().ok();
        }
        // 驱动可能在协商格式、读取样本或回读纹理时失败。释放硬件读取器后只重试一次。
        if let Some(video) = device.as_ref() {
            if self.decode(Some(&video.manager)).is_ok() {
                return Ok(());
            }
            *device = None;
        }
        self.decode(None)
    }

    fn decode(&self, device: Option<&IMFDXGIDeviceManager>) -> Result<()> {
        if self.tx.is_closed() {
            return Ok(());
        }
        let reader = open(&self.path, self.max_edge, device)
            .context("无法打开视频，请检查文件和 Windows 解码器")?;
        stream(reader, &self.tx, &self.stopped)
    }
}

fn stream(
    reader: IMFSourceReader,
    tx: &async_channel::Sender<Result<FramePair>>,
    stop: &Receiver<()>,
) -> Result<()> {
    let mut format = Format::current(&reader)?;
    let mut previous = None;
    let mut deadline = None;
    let mut last_duration = MIN_INTERVAL;
    while matches!(stop.try_recv(), Err(TryRecvError::Empty)) {
        let (mut flags, mut timestamp, mut sample) = (0, 0, None);
        unsafe {
            reader.ReadSample(
                VIDEO,
                0,
                None,
                Some(&mut flags),
                Some(&mut timestamp),
                Some(&mut sample),
            )?;
        }
        ensure!(
            flags & MF_SOURCE_READERF_ERROR.0 as u32 == 0,
            "视频解码失败"
        );
        if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
            format = Format::current(&reader)?;
        }
        if let Some(sample) = sample {
            let frame = format.frame(&sample)?;
            // 首帧就绪后再计时，排除解码器预热耗时。
            let due = deadline.get_or_insert_with(Instant::now);
            if let Some(last) = previous {
                // Media Foundation 时间戳以 100 纳秒为单位。按绝对时间安排每帧的显示，
                // 防止解码、上传和定时器精度造成的误差在循环播放时累积。
                let ticks = timestamp.saturating_sub(last);
                let delta = if ticks > 0 {
                    interval(ticks)
                } else {
                    last_duration
                };
                *due += delta;
            }
            previous = Some(timestamp);
            last_duration = interval(unsafe { sample.GetSampleDuration() }.unwrap_or_default());
            drop(sample);
            // 在同一显示时刻前生成低分辨率模糊帧。两帧共用一个有界队列，避免画面不同步。
            let frame = FramePair::new(frame, BLUR_EDGE)?;
            let delay = due.saturating_duration_since(Instant::now());
            if !matches!(stop.recv_timeout(delay), Err(RecvTimeoutError::Timeout))
                || tx.send_blocking(Ok(frame)).is_err()
            {
                return Ok(());
            }
            // UI 长时间暂停轮询后重置计时，避免短时间内连续补帧。
            if due.elapsed() > MIN_INTERVAL {
                *due = Instant::now();
            }
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            ensure!(previous.take().is_some(), "视频没有可播放的画面");
            deadline = deadline.map(|due| due + last_duration);
            unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(0i64))? };
        }
    }
    Ok(())
}

fn interval(ticks: i64) -> Duration {
    Duration::from_nanos((ticks.max(0) as u64).saturating_mul(100)).max(MIN_INTERVAL)
}

struct Format {
    width: u32,
    height: u32,
    stride: i32,
}

impl Format {
    fn current(reader: &IMFSourceReader) -> Result<Self> {
        unsafe {
            let media = reader.GetCurrentMediaType(VIDEO)?;
            let (width, height) = dimensions(&media)?;
            ensure!(
                width.max(height) <= MAX_EDGE
                    && media.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_ARGB32,
                "不支持的视频输出格式"
            );
            let stride = match media.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
                Ok(value) => value as i32,
                Err(_) => MFGetStrideForBitmapInfoHeader(MFVideoFormat_ARGB32.data1, width)?,
            };
            Ok(Self {
                width,
                height,
                stride,
            })
        }
    }

    fn frame(&self, sample: &IMFSample) -> Result<Arc<RenderImage>> {
        let mut pixels = RgbaImage::new(self.width, self.height);
        let (mut base, mut len) = (std::ptr::null_mut(), 0);
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            if let Ok(surface) = buffer.cast::<IMF2DBuffer2>() {
                let (mut top, mut pitch) = (std::ptr::null_mut(), 0);
                surface.Lock2DSize(
                    MF2DBuffer_LockFlags_Read,
                    &mut top,
                    &mut pitch,
                    &mut base,
                    &mut len,
                )?;
                let copied = copy_rows(&mut pixels, base, len, top, pitch);
                surface.Unlock2D()?;
                copied?;
            } else {
                buffer.Lock(&mut base, None, Some(&mut len))?;
                let top = if self.stride < 0 {
                    base.wrapping_add(
                        (self.height - 1) as usize * self.stride.unsigned_abs() as usize,
                    )
                } else {
                    base
                };
                let copied = copy_rows(&mut pixels, base, len, top, self.stride);
                buffer.Unlock()?;
                copied?;
            }
        }
        Ok(Arc::new(RenderImage::new([Frame::new(pixels)])))
    }
}

/// 调用方必须持有覆盖 `base..base+len` 的读锁，直到函数返回。
unsafe fn copy_rows(
    dst: &mut RgbaImage,
    base: *const u8,
    len: u32,
    top: *const u8,
    pitch: i32,
) -> Result<()> {
    let bytes = dst.width() * 4;
    let first = top
        .addr()
        .checked_sub(base.addr())
        .context("无效的视频首行地址")?;
    let last = first
        .checked_add_signed((dst.height() - 1) as isize * pitch as isize)
        .context("无效的视频末行地址")?;
    ensure!(
        !base.is_null()
            && pitch.unsigned_abs() >= bytes
            && first.max(last) <= len.checked_sub(bytes).context("视频帧过短")? as usize,
        "无效的视频行跨度"
    );
    // 实际行跨度可能为负，也可能包含可见画面之外的填充字节。
    unsafe {
        MFCopyImage(
            dst.as_mut_ptr(),
            bytes as i32,
            top,
            pitch,
            bytes,
            dst.height(),
        )?
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receive(player: &Player) -> Result<FramePair> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while player.frames.is_empty() && !player.frames.is_closed() {
            ensure!(Instant::now() < deadline, "等待解码超时");
            thread::sleep(Duration::from_millis(5));
        }
        player.frames.try_recv().context("解码线程没有返回帧")?
    }

    #[test]
    fn copies_padded_rows_in_display_order() {
        let bytes = [255, 0, 0, 255, 42, 42, 42, 42, 0, 0, 255, 255];
        let base = bytes.as_ptr();
        let mut image = RgbaImage::new(1, 2);
        unsafe {
            copy_rows(&mut image, base, 12, base.add(8), -8).unwrap();
            assert_eq!(image.as_raw(), &[0, 0, 255, 255, 255, 0, 0, 255]);
            copy_rows(&mut image, base, 12, base, 8).unwrap();
            assert_eq!(image.as_raw(), &[255, 0, 0, 255, 0, 0, 255, 255]);
            assert!(copy_rows(&mut image, base, 11, base, 8).is_err());
            assert!(copy_rows(&mut image, base, 12, base, -8).is_err());
        }
    }

    #[test]
    #[ignore = "需将 NINIX_TEST_VIDEO 设为本地 MP4 或 WebM 视频的路径"]
    fn decodes_local_video() -> Result<()> {
        let path = std::env::var_os("NINIX_TEST_VIDEO").context("请设置 NINIX_TEST_VIDEO")?;
        let mut decoder = Decoder::default();
        let player = decoder.start(path.clone().into(), 1280)?;
        for _ in 0..3 {
            let frame = receive(&player)?;
            let data = frame.sharp.as_bytes(0).unwrap();
            assert!(!data.is_empty());
            assert!(data.len() <= 1280 * 1280 * 4);
            assert!(data.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
            let blurred = frame.blurred.as_bytes(0).unwrap();
            assert!(!blurred.is_empty() && blurred.len() <= (BLUR_EDGE * BLUR_EDGE * 4) as usize);
            assert!(blurred.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        }
        // 消费者暂停时替换视频，旧队列不能堵住下一次解码。
        thread::sleep(Duration::from_millis(160));
        drop(player);
        let next = decoder.start(path.into(), 640)?;
        let frame = receive(&next)?;
        let size = frame.sharp.size(0);
        assert!(size.width.0.max(size.height.0) <= 640);
        Ok(())
    }
}
