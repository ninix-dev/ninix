//! 所有下载线程共用一份字节额度。进程暂停或父进程关闭管道时，唤醒等待中的下载线程。
use super::*;
use std::{
    io::Read,
    sync::{Mutex, mpsc},
    time::Duration,
};

#[derive(Deserialize)]
struct Grant {
    grant: usize,
}

pub(super) struct Budget {
    remaining: usize,
    grants: mpsc::Receiver<usize>,
}

impl Budget {
    pub(super) fn channel() -> (Mutex<Self>, mpsc::SyncSender<usize>) {
        let (tx, grants) = mpsc::sync_channel(1);
        (
            Mutex::new(Self {
                remaining: 0,
                grants,
            }),
            tx,
        )
    }

    // 只有一条线程会向父进程申请下一笔额度。写入目标文件时不再持锁。
    pub(super) fn take(&mut self, count: usize, cancel: &AtomicBool) -> Result<usize> {
        ensure!(!cancel.load(Ordering::Acquire), "下载已暂停");
        if self.remaining == 0 {
            send(&json!({"kind":"budget"}))?;
            loop {
                ensure!(!cancel.load(Ordering::Acquire), "下载已暂停");
                match self.grants.recv_timeout(Duration::from_millis(100)) {
                    Ok(bytes) => {
                        self.remaining = bytes;
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => (),
                    Err(_) => bail!("下载控制管道已关闭"),
                }
            }
        }
        let n = self.remaining.min(count);
        self.remaining -= n;
        Ok(n)
    }
}

pub(super) fn listen(
    mut input: impl BufRead,
    tx: Option<mpsc::SyncSender<usize>>,
    cancel: &AtomicBool,
    info: bool,
) {
    let mut line = String::new();
    loop {
        line.clear();
        match (&mut input).take(128).read_line(&mut line) {
            Ok(0) if info => return,
            Ok(1..128) if line.trim() != "pause" => {
                if let Some(tx) = &tx
                    && let Ok(Grant {
                        grant: n @ 1..=524288,
                    }) = serde_json::from_str(&line)
                    && tx.try_send(n).is_ok()
                {
                    continue;
                }
            }
            _ => (),
        }
        cancel.store(true, Ordering::Release);
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_grants_across_readers_and_interrupt_when_parent_stops() -> Result<()> {
        let cancel = AtomicBool::new(false);
        let (gate, tx) = Budget::channel();
        tx.send(64)?;
        let mut b = gate.lock().unwrap();
        assert_eq!(b.take(15, &cancel)?, 15);
        assert_eq!(b.take(90, &cancel)?, 49);
        tx.send(17)?;
        assert_eq!(b.take(40, &cancel)?, 17);
        drop(tx);
        assert!(b.take(1, &cancel).is_err());
        Ok(())
    }

    #[test]
    fn protocol_handles_grants_pause_invalid_grants_and_eof() {
        for command in [
            "pause\n",
            "",
            "{\"grant\":0}\n",
            "{\"grant\":524289}\n",
            "invalid\n",
        ] {
            let cancel = AtomicBool::new(false);
            let (gate, tx) = Budget::channel();
            listen(
                format!("{{\"grant\":512}}\n{command}").as_bytes(),
                Some(tx),
                &cancel,
                false,
            );
            assert!(cancel.load(Ordering::Acquire));
            assert_eq!(gate.lock().unwrap().grants.try_recv().unwrap(), 512);
        }
        let cancel = AtomicBool::new(false);
        listen("".as_bytes(), None, &cancel, true);
        assert!(!cancel.load(Ordering::Acquire));
        listen("pause\n".as_bytes(), None, &cancel, true);
        assert!(cancel.load(Ordering::Acquire));
    }
}
