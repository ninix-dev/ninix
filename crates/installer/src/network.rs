use super::*;
use reqwest::{Client, redirect::Policy};
use std::{
    sync::{Mutex, atomic::AtomicUsize},
    time::{Duration, Instant},
};
use url::Url;

struct Progress {
    step: &'static str,
    total: u64,
    finished: u64,
    written: u64,
    pending: u64,
    reported: u64,
    received: u64,
    last: Instant,
    speed: u64,
}

pub struct Run {
    #[cfg(test)]
    pub fixtures: Option<std::collections::HashMap<String, Vec<u8>>>,
    pub(super) budget: Option<Mutex<bandwidth::Budget>>,
    client: Client,
    workers: usize,
    runtime: tokio::runtime::Runtime,
    cancel: Arc<AtomicBool>,
    progress: Mutex<Progress>,
}

impl Run {
    #[cfg(test)]
    pub fn new(cancel: Arc<AtomicBool>) -> Result<Self> {
        Self::configured(cancel, 0)
    }
    pub fn configured(cancel: Arc<AtomicBool>, threads: u8) -> Result<Self> {
        ensure!(threads <= 16, "下载线程数必须为 1 到 16 或自动");
        let client = Client::builder()
            .tls_backend_native()
            .https_only(true)
            .redirect(Policy::limited(4))
            .connect_timeout(Duration::from_secs(12))
            .read_timeout(Duration::from_secs(30))
            .user_agent(concat!("Ninix/", env!("CARGO_PKG_VERSION")))
            .build()?;
        // 每个安装进程各有一个有界工作池。低配置机器减少并行解压的内存峰值。
        let workers = if threads != 0 {
            usize::from(threads)
        } else {
            std::env::var("NINIX_DOWNLOAD_THREADS")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .map(|v| v.clamp(1, 16))
                .unwrap_or_else(|| {
                    std::thread::available_parallelism()
                        .map_or(4, usize::from)
                        .clamp(4, 8)
                })
        };
        Ok(Self {
            #[cfg(test)]
            fixtures: None,
            cancel,
            client,
            budget: None,
            workers,
            runtime: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(workers.min(2))
                .enable_all()
                .build()?,
            progress: Mutex::new(Progress {
                step: "Pending",
                total: 0,
                finished: 0,
                written: 0,
                pending: 0,
                reported: 0,
                received: 0,
                speed: 0,
                last: Instant::now(),
            }),
        })
    }
    pub fn check(&self) -> Result<()> {
        ensure!(!self.cancel.load(Ordering::Acquire), "下载已暂停");
        Ok(())
    }
    pub fn step(&self, step: &'static str, total: u64) -> Result<()> {
        self.check()?;
        let mut p = self.progress.lock().unwrap();
        *p = Progress {
            step,
            total,
            finished: 0,
            written: p.written,
            pending: 0,
            reported: 0,
            received: 0,
            speed: 0,
            last: Instant::now(),
        };
        p.emit()
    }
    pub fn advance(&self, n: u64) -> Result<()> {
        self.advance_written(n, 0)
    }

    // 界面进度按传输量统计。只有确认写入的资源才抵扣磁盘预估，跨阶段保留。
    pub fn advance_written(&self, n: u64, written: u64) -> Result<()> {
        self.check()?;
        let mut p = self.progress.lock().unwrap();
        p.written = p.written.saturating_add(written);
        p.finished = p.total.min(p.finished.saturating_add(n));
        if p.finished == p.total || p.last.elapsed() >= Duration::from_millis(350) {
            p.emit()?
        }
        Ok(())
    }
    pub fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>> {
        let mut buf = vec![];
        self.request(url, false, limit, &mut buf)?;
        Ok(buf)
    }
    pub fn json(&self, url: &str, post: bool) -> Result<Value> {
        let mut buf = vec![];
        self.request(url, post, 32 << 20, &mut buf)?;
        serde_json::from_slice(&buf).context("官方接口返回格式异常")
    }
    pub fn retry<T>(&self, mut f: impl FnMut() -> Result<T>) -> Result<T> {
        for attempt in 1..=3 {
            self.check()?;
            match f() {
                Ok(v) => return Ok(v),
                Err(e) if attempt == 3 => return Err(e),
                Err(_) => {
                    for _ in 0..attempt * 4 {
                        self.check()?;
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
            }
        }
        unreachable!()
    }
    fn request(&self, url: &str, post: bool, limit: u64, out: &mut impl Write) -> Result<()> {
        self.stream(url, post, limit, None, out)
    }
    pub fn download(&self, url: &str, size: u64, offset: u64, out: &mut impl Write) -> Result<()> {
        self.stream(url, false, size, Some(offset), out)
    }
    fn allowance(&self, count: usize) -> Result<usize> {
        match &self.budget {
            Some(budget) => budget.lock().unwrap().take(count, &self.cancel),
            None => Ok(count),
        }
    }
    fn stream(
        &self,
        url: &str,
        post: bool,
        limit: u64,
        resume: Option<u64>,
        out: &mut impl Write,
    ) -> Result<()> {
        let offset = resume.unwrap_or(0);
        ensure!(offset <= limit, "续传位置异常");
        self.check()?;
        let parsed = Url::parse(url)?;
        ensure!(
            parsed.scheme() == "https"
                && parsed.port().is_none()
                && parsed.username().is_empty()
                && parsed.password().is_none()
                && parsed.fragment().is_none(),
            "无效的官方资源地址"
        );
        #[cfg(test)]
        if let Some(fixtures) = &self.fixtures {
            let key = parsed
                .path_segments()
                .and_then(|mut p| p.next_back())
                .unwrap_or_default();
            let data = fixtures
                .get(key)
                .with_context(|| format!("缺少测试资源 {key}"))?;
            ensure!(data.len() as u64 <= limit, "测试资源过大");
            let mut rest = data.get(offset as usize..).context("测试资源不完整")?;
            while !rest.is_empty() {
                let n = self.allowance(rest.len())?;
                out.write_all(&rest[..n])?;
                rest = &rest[n..];
            }
            return Ok(());
        }
        let req = if post {
            self.client.post(parsed).body(Vec::new())
        } else {
            self.client.get(parsed)
        };
        let req = if offset > 0 {
            req.header(reqwest::header::RANGE, format!("bytes={offset}-"))
        } else {
            req
        };
        let mut credited = 0;
        let task = async {
            let mut response = req
                .send()
                .await
                .map_err(|e| e.without_url())
                .context("连接游戏服务器失败")?;
            if offset > 0 {
                let expected = format!("bytes {offset}-{}/{}", limit - 1, limit);
                ensure!(
                    response.status() == reqwest::StatusCode::PARTIAL_CONTENT
                        && response
                            .headers()
                            .get(reqwest::header::CONTENT_RANGE)
                            .is_some_and(|v| v == expected.as_str()),
                    "服务器未返回所需分段"
                );
            } else {
                ensure!(
                    response.status() == reqwest::StatusCode::OK,
                    "连接游戏服务器失败 {}",
                    response.status()
                );
            }
            ensure!(
                response
                    .content_length()
                    .is_none_or(|n| n <= limit - offset),
                "资源长度异常"
            );
            let mut total = offset;
            while let Some(bytes) = response.chunk().await.map_err(|e| e.without_url())? {
                ensure!(
                    bytes.len() as u64 <= limit - total,
                    "下载超过清单指定的长度"
                );
                let mut rest = bytes.as_ref();
                while !rest.is_empty() {
                    self.check()?;
                    let n = self.allowance(rest.len())?;
                    out.write_all(&rest[..n])?;
                    rest = &rest[n..];
                    total += n as u64;
                    let mut p = self.progress.lock().unwrap();
                    p.received += n as u64;
                    if resume.is_some() {
                        p.pending += total - credited;
                        credited = total;
                    }
                    if p.step == "Downloading" && p.last.elapsed() >= Duration::from_millis(350) {
                        p.emit()?;
                    }
                }
            }
            Ok(())
        };
        // 暂停时也能及时中断正在等服务器响应的请求，已收到的字节由调用方保管。
        let result = self.runtime.block_on(async {
            let mut task = std::pin::pin!(task);
            loop {
                self.check()?;
                if let Ok(r) = tokio::time::timeout(Duration::from_millis(100), task.as_mut()).await
                {
                    return r;
                }
            }
        });
        self.progress.lock().unwrap().pending -= credited;
        result
    }
    pub fn parallel<T: Sync>(&self, list: &[T], f: impl Fn(&T) -> Result<()> + Sync) -> Result<()> {
        let next = AtomicUsize::new(0);
        let failed = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let mut workers = Vec::new();
            for _ in 0..self.workers.min(list.len()) {
                workers.push(scope.spawn(|| {
                    while !failed.load(Ordering::Acquire) {
                        self.check()?;
                        let Some(item) = list.get(next.fetch_add(1, Ordering::Relaxed)) else {
                            break;
                        };
                        if let Err(e) = f(item) {
                            failed.store(true, Ordering::Release);
                            return Err(e);
                        }
                    }
                    Ok(())
                }));
            }
            for worker in workers {
                worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("下载任务中断"))??;
            }
            Ok(())
        })
    }
}
impl Progress {
    fn emit(&mut self) -> Result<()> {
        let elapsed = self.last.elapsed().as_secs_f64();
        if elapsed >= 0.25 {
            self.speed = (self.received as f64 / elapsed) as u64;
            self.received = 0;
            self.last = Instant::now();
        }
        // 并行请求结束到校验入账之间，pending 会短暂减少。阶段内进度不倒退，
        // 只有所有文件完成校验才报告 100%。
        let limit = if self.finished == self.total {
            self.total
        } else {
            self.total.saturating_sub(1)
        };
        self.reported = self
            .reported
            .max(self.finished.saturating_add(self.pending).min(limit));
        let finished = self.reported;
        let percent = finished as f64 / self.total.max(1) as f64;
        send(
            &json!({"kind":"progress","step":self.step,"total":self.total,"finished":finished,"written":self.written,"speed":self.speed,"percent":percent}),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn written_bytes_are_independent_of_steps_and_compression() -> Result<()> {
        let run = Run::new(Arc::new(AtomicBool::new(false)))?;
        run.step("Downloading", 100)?;
        run.advance_written(30, 105)?;
        run.advance(10)?;
        assert_eq!(run.progress.lock().unwrap().finished, 40);
        run.step("Cleaning", 0)?;
        assert_eq!(run.progress.lock().unwrap().written, 105);
        Ok(())
    }

    #[test]
    fn thread_override_bounds_and_metered_resume() -> Result<()> {
        let cancel = Arc::new(AtomicBool::new(false));
        assert!(Run::configured(cancel.clone(), 17).is_err());
        let mut run = Run::configured(cancel, 3)?;
        assert_eq!(run.workers, 3);
        run.fixtures = Some([("block".to_owned(), b"0123456789".to_vec())].into());
        let (gate, tx) = bandwidth::Budget::channel();
        run.budget = Some(gate);
        tx.send(3)?;
        let mut written = Vec::new();
        std::thread::scope(|scope| {
            scope.spawn(move || tx.send(2).unwrap());
            run.download("https://example.invalid/block", 10, 5, &mut written)
        })?;
        assert_eq!(written, b"56789");
        Ok(())
    }
}
