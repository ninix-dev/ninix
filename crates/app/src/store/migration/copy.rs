use super::journal::Journal;
use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs::FileTimes,
    io::{Read, Seek, Write},
    os::windows::fs::{FileTimesExt, OpenOptionsExt},
};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};

#[derive(Default, Clone, Copy)]
pub(crate) struct Progress {
    pub copied: u64,
    pub verified: u64,
}

// 以句柄固定刚复制和校验的每个文件。失败时同名替换、外来文件均不能成为清理目标。
#[derive(Default)]
struct Tree {
    files: Vec<File>,
    lock: Option<File>,
    marker: Option<File>,
    dirs: Vec<(PathBuf, File)>,
    pins: Vec<File>,
}

impl Tree {
    fn add_dir(&mut self, path: PathBuf, create: bool) -> Result<()> {
        if create {
            fs::create_dir(&path).with_context(|| format!("无法新建目录 · {}", path.display()))?;
        }
        let pin = game_files::pin_dir(&path)?;
        self.dirs.push((path, pin));
        Ok(())
    }

    fn clean(&mut self) -> bool {
        let mut complete = true;
        for file in self.files.drain(..) {
            complete &= game_files::delete(&file).is_ok();
        }
        if let Some(marker) = self.marker.take() {
            complete &= game_files::delete(&marker).is_ok();
        }
        self.lock.take();
        for (dir, pin) in self.dirs.drain(..).rev() {
            drop(pin);
            complete &= fs::remove_dir(&dir).is_ok();
        }
        complete
    }
}

pub(crate) struct Prepared {
    pub candidate: Candidate,
    original: Tree,
    copy: Tree,
    committed: bool,
    journal: Option<Journal>,
    resuming: bool,
}

impl Prepared {
    /// 仅在游戏库事务提交后调用。此后即使回收旧文件失败也保留新安装。
    pub fn commit(&mut self) {
        self.committed = true;
    }

    pub fn finish(mut self) -> bool {
        let complete = if self.committed {
            self.original.clean()
        } else {
            self.copy.clean()
        };
        if let Some(log) = self.journal.take() {
            log.remove();
        }
        complete
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if !self.committed && !self.resuming {
            self.copy.clean();
            if let Some(log) = self.journal.take() {
                log.remove();
            }
        }
    }
}

struct Copier<'a, F> {
    discard: bool,
    cancel: &'a AtomicBool,
    report: F,
    progress: Progress,
    buf: Vec<u8>,
}

impl<F: FnMut(Progress)> Copier<'_, F> {
    fn stream(&mut self, input: &mut File, mut output: Option<&mut File>) -> Result<[u8; 32]> {
        let mut hash = Sha256::new();
        loop {
            check_cancel(self.cancel)?;
            let len = input.read(&mut self.buf)?;
            if len == 0 {
                return Ok(hash.finalize().into());
            }
            hash.update(&self.buf[..len]);
            if let Some(out) = output.as_mut() {
                out.write_all(&self.buf[..len])?;
                self.progress.copied += len as u64;
            } else {
                self.progress.verified += len as u64;
            }
            (self.report)(self.progress);
        }
    }

    fn file(
        &mut self,
        prepared: &mut Prepared,
        from: &Path,
        to: &Path,
        stamp: &Stamp,
    ) -> Result<()> {
        let share = if super::super::is_exe(from) {
            0
        } else {
            FILE_SHARE_READ
        };
        let mut input = File::options()
            .access_mode(GENERIC_READ | DELETE)
            .share_mode(share)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_SEQUENTIAL_SCAN)
            .open(from)
            .context("文件被占用或无法移动")?;
        let meta = input.metadata()?;
        ensure!(
            meta.file_attributes() & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_ENCRYPTED) == 0,
            "无法迁移只读或加密文件"
        );
        let times = FileTimes::new()
            .set_modified(meta.modified()?)
            .set_created(meta.created()?);
        ensure!(Stamp::read(meta)? == *stamp, "文件已变化，请重新确认");
        game_files::check_stream(&input)?;
        let rel = to.strip_prefix(&prepared.copy.dirs[0].0)?;
        let existing = prepared.resuming && to.try_exists()?;
        if self.discard && !existing {
            return Ok(());
        }
        let output = File::options()
            .write(true)
            .create_new(!existing)
            .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
            .share_mode(share)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_SEQUENTIAL_SCAN)
            .open(to)
            .context("无法新建目标文件")?;
        prepared.copy.files.push(output);
        let output = prepared.copy.files.last_mut().unwrap();
        let journal = prepared.journal.as_mut().unwrap();
        if existing {
            journal.check(rel, output)?;
            let meta = output.metadata()?;
            let mut remaining = Stamp::read(meta)?.size;
            ensure!(remaining <= stamp.size, "副本大小超过原文件");
            game_files::check_stream(output)?;
            let mut buf = vec![0u8; self.buf.len().min(remaining as usize)];
            while remaining > 0 {
                check_cancel(self.cancel)?;
                let n = buf.len().min(remaining as usize);
                input.read_exact(&mut self.buf[..n])?;
                output.read_exact(&mut buf[..n])?;
                ensure!(
                    buf[..n] == self.buf[..n],
                    "已有副本和原文件内容不符，已保留两份文件"
                );
                remaining -= n as u64;
                self.progress.copied += n as u64;
                self.progress.verified += n as u64;
                (self.report)(self.progress);
            }
            if self.discard || input.stream_position()? == stamp.size {
                if !self.discard {
                    output.set_times(times)?;
                }
                prepared.original.files.push(input);
                return Ok(());
            }
        } else {
            journal.record(rel, output)?;
        }
        let offset = input.stream_position()?;
        let expected = self.stream(&mut input, Some(output))?;
        output.sync_all()?;
        ensure!(output.metadata()?.len() == stamp.size, "复制长度不一致");
        output.seek(std::io::SeekFrom::Start(offset))?;
        ensure!(
            self.stream(output, None)? == expected,
            "文件 SHA-256 校验失败"
        );
        output.set_times(times)?;
        prepared.original.files.push(input);
        Ok(())
    }
}

impl Target {
    pub(crate) fn prepare_move(
        &self,
        approved: &Plan,
        dest: &Destination,
        albums: &HashSet<PathBuf>,
        cancel: &AtomicBool,
        report: impl FnMut(Progress),
    ) -> Result<Prepared> {
        self.prepare(approved, dest, albums, cancel, report, false)
    }

    pub(crate) fn discard_move(
        &self,
        approved: &Plan,
        dest: &Destination,
        albums: &HashSet<PathBuf>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        ensure!(dest.resume, "没有可清理的迁移副本");
        let prepared = self.prepare(approved, dest, albums, cancel, |_| {}, true)?;
        ensure!(prepared.finish(), "有文件未能清理，请手动核对目标目录");
        Ok(())
    }

    fn prepare(
        &self,
        approved: &Plan,
        dest: &Destination,
        albums: &HashSet<PathBuf>,
        cancel: &AtomicBool,
        report: impl FnMut(Progress),
        discard: bool,
    ) -> Result<Prepared> {
        check_cancel(cancel)?;
        let root = self.root()?;
        let mut pins = self.pin_paths()?;
        self.check_idle()?;
        let (next, dest_pins) =
            self.destination(dest.root.parent().context("无效的迁移位置")?, dest.resume)?;
        ensure!(
            next.exe == dest.exe && next.root == dest.root,
            "迁移位置已发生变化"
        );
        ensure!(
            discard || next.free >= approved.usage.total().saturating_sub(next.reusable),
            "目标磁盘剩余空间不足"
        );
        let lock = installation::lock(root)?;
        ensure!(
            Plan::scan(root, albums, cancel)? == *approved,
            "游戏目录已变化，请重新确认"
        );
        self.validate(approved)?;
        let mut original = Tree {
            lock: Some(lock),
            ..Tree::default()
        };
        original
            .dirs
            .push((root.to_owned(), pins.pop().context("无法锁定游戏目录")?));
        original.pins = pins;
        let mut prepared = Prepared {
            candidate: Candidate {
                old: self.exe.clone(),
                new: dest.exe.clone(),
                before: None,
                after: None,
            },
            original,
            copy: Tree {
                pins: dest_pins,
                ..Tree::default()
            },
            committed: false,
            resuming: dest.resume,
            journal: None,
        };
        prepared.copy.add_dir(dest.root.clone(), !dest.resume)?;
        prepared.copy.lock = Some(installation::lock(&dest.root)?);
        // 意外退出会释放占用锁，但未复制完的副本仍须阻止启动。
        prepared.copy.marker = Some(
            File::options()
                .create_new(!dest.resume)
                .write(true)
                .access_mode(GENERIC_READ | GENERIC_WRITE | DELETE)
                .share_mode(0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(dest.root.join(install_state::INSTALL))?,
        );
        prepared.journal = Some(Journal::open(
            self,
            dest,
            prepared.copy.marker.as_ref().unwrap(),
        )?);
        let journal = prepared.journal.as_mut().unwrap();
        let mut prior = Plan::scan(&dest.root, &HashSet::new(), cancel)?;
        prior.files.remove(Path::new(install_state::INSTALL));
        ensure!(
            prior.dirs.is_subset(&approved.dirs)
                && prior.files.keys().all(|p| approved.files.contains_key(p)),
            "目标目录含有其他文件，已停止操作"
        );
        for rel in &approved.dirs {
            check_cancel(cancel)?;
            prepared.original.add_dir(root.join(rel), false)?;
            let existing = prior.dirs.contains(rel);
            if discard && !existing {
                continue;
            }
            prepared.copy.add_dir(dest.root.join(rel), !existing)?;
            let dir = &prepared.copy.dirs.last().unwrap().1;
            if existing {
                journal.check(rel, dir)?
            } else {
                journal.record(rel, dir)?
            }
        }
        let mut copier = Copier {
            discard,
            cancel,
            report,
            progress: Progress::default(),
            buf: vec![0; 1024 * 1024],
        };
        // 先锁住原主程序，目标主程序在所有文件通过校验后才允许启动。
        let (programs, resources): (Vec<_>, Vec<_>) = approved
            .files
            .iter()
            .partition(|(p, _)| super::super::is_exe(p));
        for (rel, stamp) in programs.into_iter().chain(resources) {
            check_cancel(cancel)?;
            copier
                .file(&mut prepared, &root.join(rel), &dest.root.join(rel), stamp)
                .with_context(|| format!("迁移失败 · {}", rel.display()))?;
        }
        ensure!(
            Plan::scan(root, albums, cancel)? == *approved,
            "原目录有新文件或内容已变化，请重新确认"
        );
        if discard {
            check_cancel(cancel)?;
            return Ok(prepared);
        }
        let mut copied = Plan::scan(&dest.root, &HashSet::new(), cancel)?;
        copied.files.remove(Path::new(install_state::INSTALL));
        ensure!(
            copied.dirs == approved.dirs && copied.files.keys().eq(approved.files.keys()),
            "目标目录内容已变化，请检查后重试"
        );
        prepared.candidate = Candidate::inspect(self.exe.clone(), &dest.exe, None)?;
        ensure!(prepared.candidate.new == dest.exe, "新主程序路径已变化");
        check_cancel(cancel)?;
        game_files::delete(prepared.copy.marker.as_ref().unwrap())?;
        prepared.copy.marker.take();
        Ok(prepared)
    }
}
