//! 每个安装进程最多有一笔待发额度。按请求顺序发放，暂停、校验和空闲任务不占下一轮带宽。
use serde::{Deserialize, Serialize};
use std::{
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Tuning {
    pub limit_kib: u32,
    pub threads: u8,
    #[serde(
        default = "default_parallel",
        skip_serializing_if = "is_default_parallel"
    )]
    pub parallel: u8,
}

fn default_parallel() -> u8 {
    2
}
fn is_default_parallel(n: &u8) -> bool {
    *n == default_parallel()
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            limit_kib: 0,
            threads: 0,
            parallel: default_parallel(),
        }
    }
}

impl Tuning {
    pub fn bounded(self) -> Self {
        Self {
            limit_kib: self.limit_kib.min(1024 * 1024),
            threads: self.threads.min(16),
            parallel: self.parallel.clamp(1, 6),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Bandwidth(Arc<(Mutex<Schedule>, Condvar)>);

#[derive(Default)]
struct Schedule {
    rate: u64,
    next: Option<Instant>,
    issued: u64,
    serving: u64,
}

const MAX_GRANT: u64 = 512 * 1024;

impl Schedule {
    fn allocate(&mut self, now: Instant) -> Result<u64, Duration> {
        if self.rate == 0 {
            return Ok(MAX_GRANT);
        }
        // 每次最多放行约 20 毫秒的流量。补偿定时器误差，但不累积空闲期间的额度。
        let bytes = (self.rate / 50).clamp(1, MAX_GRANT);
        let slot = Duration::from_secs_f64(bytes as f64 / self.rate as f64);
        let due = self.next.unwrap_or(now);
        if due > now {
            return Err(due - now);
        }
        // 高速传输的间隔可能小于 Windows 定时器的分辨率。只补偿短延迟。
        let base = if now - due > Duration::from_millis(30) {
            now
        } else {
            due
        };
        self.next = Some(base + slot);
        Ok(bytes)
    }
}

impl Bandwidth {
    pub fn set_limit(&self, kib: u32) {
        let (queue, wake) = &*self.0;
        let mut q = queue.lock().unwrap();
        let rate = u64::from(kib) * 1024;
        if q.rate != rate {
            q.rate = rate;
            q.next = None;
            wake.notify_all();
        }
    }

    // 只由安装器管道的读取线程调用，不阻塞主窗口。等候期间不持有控制管道的锁。
    pub(super) fn grant(&self) -> u64 {
        let (queue, wake) = &*self.0;
        let mut q = queue.lock().unwrap();
        let ticket = q.issued;
        q.issued += 1;
        while ticket != q.serving {
            q = wake.wait(q).unwrap();
        }
        loop {
            match q.allocate(Instant::now()) {
                Ok(bytes) => {
                    q.serving += 1;
                    wake.notify_all();
                    return bytes;
                }
                Err(delay) => q = wake.wait_timeout(q, delay).unwrap().0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_tasks_share_one_clock_and_idle_time_does_not_accumulate() {
        let mut q = Schedule {
            rate: 1024 * 1024,
            ..Default::default()
        };
        let start = Instant::now();
        let mut sums = [0, 0];
        for n in 0..100 {
            let now = start + Duration::from_millis(20 * n);
            let task = if n < 50 { n as usize % 2 } else { 0 };
            sums[task] += q.allocate(now).unwrap();
            assert!(q.allocate(now).is_err());
        }
        assert_eq!(sums, [75 * 20971, 25 * 20971]);
        let later = start + Duration::from_secs(100);
        assert_eq!(q.allocate(later), Ok(20971));
        assert!(q.allocate(later).is_err());
    }

    #[test]
    fn changes_reach_existing_tasks_and_unlimited_does_not_wait() {
        let shared = Bandwidth::default();
        let task = shared.clone();
        shared.set_limit(1024);
        assert_eq!(task.grant(), 20971);
        shared.set_limit(512);
        assert_eq!(task.grant(), 10485);
        shared.set_limit(0);
        assert_eq!(task.grant(), MAX_GRANT);
    }
}
