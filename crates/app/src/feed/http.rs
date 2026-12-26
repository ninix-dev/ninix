//! 使用同步 WinHTTP 请求，同一次刷新共用一个会话和连接池。

use anyhow::{Context, Result, ensure};
use std::ffi::c_void;
use std::io::{self, Write};
use std::ptr::{null, null_mut};
use std::time::Instant;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::w;

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> io::Result<Self> {
        if raw.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(raw))
        }
    }

    fn header(&self, name: u32) -> io::Result<Option<u32>> {
        let mut value = 0u32;
        let mut size = size_of::<u32>() as u32;
        // 指定 WINHTTP_QUERY_FLAG_NUMBER 后，WinHTTP 会向输出缓冲区写入一个 DWORD。
        let ok = unsafe {
            WinHttpQueryHeaders(
                self.0,
                name | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut value).cast(),
                &mut size,
                null_mut(),
            )
        };
        if ok != 0 {
            return Ok(Some(value));
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_WINHTTP_HEADER_NOT_FOUND as i32) {
            Ok(None)
        } else {
            Err(err)
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // 调用方负责关闭 WinHttpOpen、WinHttpConnect 和 WinHttpOpenRequest 返回的每个句柄。
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(crate) struct Client {
    session: Handle,
    deadline: Instant,
}

impl Client {
    pub(crate) fn new(deadline: Instant) -> Result<Self> {
        let agent: Vec<u16> = concat!("Ninix/", env!("CARGO_PKG_VERSION"), "\0")
            .encode_utf16()
            .collect();
        // 同步会话沿用系统代理设置和默认的 TLS 验证规则。
        let session = Handle::new(unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            )
        })?;
        check(unsafe { WinHttpSetTimeouts(session.0, 5000, 5000, 8000, 12000) })?;
        Ok(Self { session, deadline })
    }

    pub(super) fn get(&self, url: &str, limit: u64, out: &mut impl Write) -> Result<()> {
        ensure!(Instant::now() < self.deadline, "获取启动器资源超时");
        let (host, path) = super::https(url).context("无效的资源地址")?;
        ensure!(
            matches!(
                host,
                super::API_HOST
                    | super::CDN_HOST
                    | super::GLOBAL_CDN_HOST
                    | "prod-cn-alicdn-gamestarter.kurogame.com"
            ) || super::kuro::media_ext(url, false).is_some()
                || super::kuro::media_ext(url, true).is_some(),
            "未知资源域名"
        );
        self.download(host, path, &[], limit, out)
    }

    /// 访问私有接口前，调用方须先确定目标服务及其允许的请求头。
    pub(crate) fn download(
        &self,
        host: &str,
        path: &str,
        headers: &[(&str, &str)],
        limit: u64,
        out: &mut impl Write,
    ) -> Result<()> {
        self.request(host, path, headers, None, limit, out)
    }

    /// 调用方须指定固定的服务端点，并限制可发送的字段。
    pub(crate) fn post_json(
        &self,
        host: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        self.request(host, path, headers, Some(body), 1024 * 1024, &mut out)?;
        Ok(out)
    }

    fn request(
        &self,
        host: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
        limit: u64,
        out: &mut impl Write,
    ) -> Result<()> {
        ensure!(Instant::now() < self.deadline, "服务器请求超时");
        let github_asset = host == "github.com"
            && path.starts_with("/ninix-dev/ninix/releases/download/")
            && body.is_none()
            && headers.is_empty();
        let host = host.encode_utf16().chain([0]).collect::<Vec<_>>();
        let path = path.encode_utf16().chain([0]).collect::<Vec<_>>();
        let disabled =
            WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION;
        // 所有同步调用结束前，UTF-16 缓冲区和父句柄都必须有效。
        // 禁用重定向，防止请求绕过主机校验。
        let conn = Handle::new(unsafe { WinHttpConnect(self.session.0, host.as_ptr(), 443, 0) })?;
        let req = Handle::new(unsafe {
            WinHttpOpenRequest(
                conn.0,
                if body.is_some() {
                    w!("POST")
                } else {
                    w!("GET")
                },
                path.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
            )
        })?;
        unsafe {
            check(WinHttpSetOption(
                req.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&raw const disabled).cast(),
                size_of::<u32>() as u32,
            ))?;
            let json = body.map(|_| ("Content-Type", "application/json"));
            for (key, value) in headers.iter().copied().chain(json) {
                ensure!(
                    !key.is_empty()
                        && key
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                        && value.is_ascii()
                        && !value.bytes().any(|b| b.is_ascii_control()),
                    "请求标头无效"
                );
                let line = format!("{key}: {value}\r\n")
                    .encode_utf16()
                    .collect::<Vec<_>>();
                check(WinHttpAddRequestHeaders(
                    req.0,
                    line.as_ptr(),
                    line.len() as u32,
                    WINHTTP_ADDREQ_FLAG_REPLACE | WINHTTP_ADDREQ_FLAG_ADD,
                ))?;
            }
            let size = u32::try_from(body.map_or(0, <[u8]>::len)).context("请求内容过大")?;
            let data = body.map_or(null(), |bytes| bytes.as_ptr().cast());
            check(WinHttpSendRequest(req.0, null(), 0, data, size, size, 0))?;
            check(WinHttpReceiveResponse(req.0, null_mut()))?;
        }
        let code = req.header(WINHTTP_QUERY_STATUS_CODE)?.unwrap_or(0);
        // 只有公开发行附件可以跳转一次。其他服务的请求头和凭据不会转发到下载站。
        if github_asset && matches!(code, 301 | 302 | 303 | 307 | 308) {
            let mut buf = [0u16; 8192];
            let mut size = size_of_val(&buf) as u32;
            check(unsafe {
                WinHttpQueryHeaders(
                    req.0,
                    WINHTTP_QUERY_LOCATION,
                    null(),
                    buf.as_mut_ptr().cast(),
                    &mut size,
                    null_mut(),
                )
            })?;
            let raw = String::from_utf16(&buf[..size as usize / 2])?;
            let target = url::Url::parse(&raw)?;
            let cdn = "release-assets.githubusercontent.com";
            ensure!(
                target.scheme() == "https"
                    && target.host_str() == Some(cdn)
                    && target.port().is_none()
                    && target.username().is_empty()
                    && target.password().is_none()
                    && target.fragment().is_none(),
                "发行附件地址无效"
            );
            return self.download(cdn, &target[url::Position::BeforePath..], &[], limit, out);
        }
        ensure!(code == 200, "服务器请求失败 (HTTP {code})");
        let expected = req.header(WINHTTP_QUERY_CONTENT_LENGTH)?.map(u64::from);
        ensure!(expected.is_none_or(|len| len <= limit), "启动器资源过大");

        let mut total = 0u64;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            ensure!(Instant::now() < self.deadline, "下载启动器资源超时");
            let mut count = 0;
            // 同步调用返回后，WinHTTP 不再持有缓冲区指针。
            check(unsafe {
                WinHttpReadData(
                    req.0,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut count,
                )
            })?;
            if count == 0 {
                break;
            }
            total += u64::from(count);
            ensure!(total <= limit, "启动器资源过大");
            out.write_all(&buffer[..count as usize])?;
        }
        ensure!(
            total > 0 && expected.is_none_or(|len| len == total),
            "启动器资源下载不完整"
        );
        Ok(())
    }
}
