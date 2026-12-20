//! 战绩分享。只接收已通过来源检查的网页消息。图片解码、转换和下载都在工作线程执行。
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use std::{
    cell::RefCell, ffi::OsString, io::Cursor, os::windows::ffi::OsStringExt, ptr, time::Instant,
};
use windows_sys::Win32::{
    Foundation::GlobalFree,
    Graphics::Gdi::{BITMAPINFO, BITMAPINFOHEADER},
    System::{DataExchange::*, Memory::*},
    UI::{
        Controls::Dialogs::*,
        Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems},
    },
};

const MAX_IMAGE: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Sharing(RefCell<Option<Pending>>);

struct Pending {
    image: mpsc::Receiver<Result<Bitmap>>,
    callback: Option<String>,
}

impl Sharing {
    pub fn request(&self, web: &ICoreWebView2, payload: &Value, callback: Option<String>) -> bool {
        if self.0.borrow().is_some() {
            return false;
        }
        let (send, recv) = mpsc::channel();
        let decode = move |input: Input| {
            let _ = std::thread::Builder::new()
                .name("records-image".into())
                .spawn(move || {
                    let _ = send.send(input.load().and_then(Bitmap::decode));
                });
        };
        match payload["type"].as_str() {
            Some("screenshot") => {
                let complete = webview2_com::CallDevToolsProtocolMethodCompletedHandler::create(
                    Box::new(move |hr, result| {
                        if hr.is_ok() {
                            decode(Input::Capture(result));
                        }
                        Ok(())
                    }),
                );
                if unsafe {
                    web.CallDevToolsProtocolMethod(
                        w!("Page.captureScreenshot"),
                        w!(r#"{"captureBeyondViewport":true}"#),
                        &complete,
                    )
                }
                .is_err()
                {
                    return false;
                }
            }
            Some("image") => {
                let Some(data) = payload["content"]["image_base64"].as_str() else {
                    return false;
                };
                decode(Input::Encoded(data.to_owned()));
            }
            _ => {
                let Some(url) = payload["imageUrls"][0].as_str().and_then(image_url) else {
                    return false;
                };
                decode(Input::Remote(url));
            }
        }
        self.0.replace(Some(Pending {
            image: recv,
            callback,
        }));
        true
    }

    pub fn cancel(&self) {
        self.0.take();
    }

    pub fn take(&self, web: &ICoreWebView2) -> Option<Bitmap> {
        let mut pending = self.0.borrow_mut();
        let result = pending.as_ref()?.image.try_recv();
        if matches!(result, Err(mpsc::TryRecvError::Empty)) {
            return None;
        }
        // 等整页截图或图片处理结束再通知官网，防止网页提前撤下分享内容。
        let callback = pending.take()?.callback;
        drop(pending);
        if let Some(script) = callback {
            unsafe {
                let _ = web.ExecuteScript(&windows::core::HSTRING::from(script), None);
            }
        }
        result.ok()?.ok()
    }
}

fn image_url(value: &str) -> Option<url::Url> {
    let url = url::Url::parse(value).ok()?;
    (url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.host_str()?.ends_with(".mihoyo.com"))
    .then_some(url)
}

enum Input {
    Capture(String),
    Encoded(String),
    Remote(url::Url),
}
impl Input {
    fn load(self) -> Result<Vec<u8>> {
        fn decode(data: &str) -> Result<Vec<u8>> {
            ensure!(data.len() <= MAX_IMAGE * 4 / 3 + 4, "分享图片过大");
            Ok(STANDARD.decode(data)?)
        }
        match self {
            Self::Capture(json) => {
                ensure!(json.len() <= MAX_IMAGE * 4 / 3 + 1024, "分享截图过大");
                let value: Value = serde_json::from_str(&json)?;
                decode(value["data"].as_str().context("未生成截图")?)
            }
            Self::Encoded(data) => decode(&data),
            Self::Remote(url) => {
                let client =
                    crate::feed::http::Client::new(Instant::now() + Duration::from_secs(5))?;
                let mut data = Vec::new();
                client.download(
                    url.host_str().context("分享地址缺少主机")?,
                    &url[url::Position::BeforePath..url::Position::AfterQuery],
                    &[],
                    MAX_IMAGE as u64,
                    &mut data,
                )?;
                Ok(data)
            }
        }
    }
}

pub(super) struct Bitmap {
    pub info: BITMAPINFO,
    pub bgra: Vec<u8>,
    png: Vec<u8>,
}

impl Bitmap {
    pub fn decode(bytes: Vec<u8>) -> Result<Self> {
        ensure!(bytes.len() <= MAX_IMAGE, "图片过大");
        let mut reader = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(65536);
        limits.max_alloc = Some(192 * 1024 * 1024);
        reader.limits(limits);
        let png = reader.format() == Some(image::ImageFormat::Png);
        let image = reader.decode()?;
        let png = if png {
            bytes
        } else {
            let mut output = Cursor::new(Vec::new());
            image.write_to(&mut output, image::ImageFormat::Png)?;
            output.into_inner()
        };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: image.width() as i32,
                biHeight: -(image.height() as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = image.into_rgba8().into_raw();
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        Ok(Self { info, bgra, png })
    }

    pub fn save(&self, hwnd: HWND) -> Result<bool> {
        let mut buf = [0u16; 32768];
        let name = format!("{}.png", chrono::Utc::now().timestamp_millis());
        for (a, b) in buf.iter_mut().zip(name.encode_utf16()) {
            *a = b;
        }
        let mut dialog = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: hwnd.0,
            lpstrFile: buf.as_mut_ptr(),
            nMaxFile: buf.len() as u32,
            lpstrFilter: windows_sys::w!("PNG\0*.png\0"),
            lpstrDefExt: windows_sys::w!("png"),
            Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
            ..Default::default()
        };
        if unsafe { GetSaveFileNameW(&mut dialog) } == 0 {
            return Ok(false);
        }
        let end = buf.iter().position(|&u| u == 0).context("路径过长")?;
        std::fs::write(OsString::from_wide(&buf[..end]), &self.png)?;
        unsafe {
            let item = ILCreateFromPathW(buf.as_ptr());
            if !item.is_null() {
                SHOpenFolderAndSelectItems(item, 0, ptr::null(), 0);
                ILFree(item);
            }
        }
        Ok(true)
    }

    pub fn copy(&self, hwnd: HWND) -> Result<bool> {
        // CF_DIB 是一个连续的、所有权交给剪贴板的可移动内存块。失败时仍由调用者释放。
        unsafe {
            let header = size_of::<BITMAPINFOHEADER>();
            let block = GlobalAlloc(GMEM_MOVEABLE, header + self.bgra.len());
            ensure!(!block.is_null(), "无法分配图片内存");
            let data = GlobalLock(block).cast::<u8>();
            if data.is_null() {
                GlobalFree(block);
                anyhow::bail!("无法写入图片");
            }
            ptr::copy_nonoverlapping((&raw const self.info.bmiHeader).cast::<u8>(), data, header);
            ptr::copy_nonoverlapping(self.bgra.as_ptr(), data.add(header), self.bgra.len());
            GlobalUnlock(block);
            let mut copied = false;
            if OpenClipboard(hwnd.0) != 0 {
                const CF_DIB: u32 = 8;
                copied = EmptyClipboard() != 0 && !SetClipboardData(CF_DIB, block).is_null();
                CloseClipboard();
            }
            if !copied {
                GlobalFree(block);
            }
            ensure!(copied, "剪贴板暂不可用");
            Ok(true)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn share_image_is_limited_to_https_mihoyo_subdomains() {
        assert!(image_url("https://upload-bbs.mihoyo.com/a.png?size=large").is_some());
        for url in [
            "http://a.mihoyo.com/image",
            "https://a.mihoyo.com.example.org",
            "https://a.mihoyo.com:99/",
            "https://x@a.mihoyo.com/",
            "file:///C:/image.png",
        ] {
            assert!(image_url(url).is_none());
        }
    }
    #[test]
    fn screenshot_and_inline_image_produce_the_same_clipboard_pixels() -> Result<()> {
        let image = image::RgbaImage::from_pixel(2, 3, image::Rgba([10, 20, 30, 255]));
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png)?;
        let encoded = STANDARD.encode(bytes.get_ref());
        for input in [
            Input::Capture(serde_json::json!({"data":encoded}).to_string()),
            Input::Encoded(encoded),
        ] {
            let bmp = Bitmap::decode(input.load()?)?;
            assert_eq!(bmp.png, *bytes.get_ref());
            assert_eq!(bmp.info.bmiHeader.biHeight, -3);
            assert_eq!(bmp.bgra, [30, 20, 10, 255].repeat(6));
        }
        assert!(Bitmap::decode(vec![0; 32]).is_err());
        Ok(())
    }
}
