//! 记录本次迁移实际创建的对象。路径只用作索引，恢复时从已固定的目录重新枚举。
use super::{
    installation::{Id, file_info},
    *,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Seek, SeekFrom, Write},
    os::windows::fs::OpenOptionsExt,
};

fn identity(file: &File) -> Result<Id> {
    Id::read(&file_info(file)?)
}

fn marker_identity(marker: &File) -> Result<Id> {
    ensure!(
        Stamp::read(marker.metadata()?)?.size == 0,
        "迁移标记已被改写，已保留目标目录"
    );
    game_files::check_stream(marker)?;
    identity(marker)
}

#[derive(Serialize, Deserialize)]
struct Header {
    source: PathBuf,
    target: PathBuf,
    original: Id,
    folder: Id,
    marker: Id,
}

pub(super) struct Journal {
    file: File,
    entries: BTreeMap<PathBuf, Id>,
}

impl Target {
    fn log_path(&self) -> PathBuf {
        let hash = Sha256::digest(path_key(&self.exe).to_string_lossy().as_bytes());
        let id: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        self.profile.join("migrations").join(format!("{id}.jsonl"))
    }

    fn header(&self) -> Result<Option<Header>> {
        let path = self.log_path();
        if !path.try_exists()? {
            return Ok(None);
        }
        let _pin = game_files::pin_dir(path.parent().unwrap())?;
        let file = File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        Stamp::read(file.metadata()?)?;
        let line = BufReader::new(file)
            .lines()
            .next()
            .context("迁移记录为空")??;
        let h: Header = serde_json::from_str(&line).context("迁移记录损坏")?;
        ensure!(h.source == self.exe, "迁移记录不属于当前安装");
        Ok(Some(h))
    }

    // 清理缓存只关心有无迁移记录，不需要访问可能已断开的目标磁盘。
    pub(in crate::store) fn ensure_no_migration(&self) -> Result<()> {
        let path = self.log_path();
        let folder = path.parent().unwrap();
        if folder.try_exists()? {
            let _pin = game_files::pin_dir(folder).context("无法检查迁移记录目录")?;
            ensure!(
                matches!(path.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
                "请先处理未完成的游戏迁移"
            );
        }
        Ok(())
    }

    pub(super) fn pending(&self) -> Result<Option<Destination>> {
        let Some(h) = self.header()? else {
            return Ok(None);
        };
        let parent = h.target.parent().context("迁移位置无效")?;
        Ok(Some(self.destination(parent, true)?.0))
    }

    pub(super) fn resume_size(&self, root: &Path) -> Result<u64> {
        let h = self.header()?.context("没有对应的迁移记录")?;
        let pin = game_files::pin_dir(root)?;
        ensure!(
            root == h.target
                && h.original == identity(&game_files::pin_dir(self.root()?)?)?
                && h.folder == identity(&pin)?,
            "迁移目录已被替换"
        );
        let marker = File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(root.join(install_state::INSTALL))
            .context("找不到未完成的迁移标记")?;
        ensure!(marker_identity(&marker)? == h.marker, "迁移标记已被替换");
        let plan = Plan::scan(root, &HashSet::new(), &AtomicBool::new(false))?;
        Ok(plan.usage.total())
    }

    pub(crate) fn forget_migration(&self) -> Result<()> {
        let path = self.log_path();
        let _pin = game_files::pin_dir(path.parent().unwrap())?;
        fs::remove_file(path)?;
        Ok(())
    }
}

impl Journal {
    pub(super) fn open(target: &Target, dest: &Destination, marker: &File) -> Result<Self> {
        let path = target.log_path();
        let folder = path.parent().unwrap();
        fs::create_dir_all(folder)?;
        let _pin = game_files::pin_dir(folder)?;
        let mut file = File::options()
            .write(true)
            .access_mode(
                windows_sys::Win32::Foundation::GENERIC_READ
                    | windows_sys::Win32::Foundation::GENERIC_WRITE
                    | DELETE,
            )
            .create_new(!dest.resume)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path)
            .context("无法打开迁移记录，请重新进入存储管理")?;
        Stamp::read(file.metadata()?)?;
        let original = identity(&game_files::pin_dir(target.root()?)?)?;
        let folder = identity(&game_files::pin_dir(&dest.root)?)?;
        let marker = marker_identity(marker)?;
        let mut entries = BTreeMap::new();
        if dest.resume {
            let mut lines = BufReader::new(&file).lines();
            let h: Header = serde_json::from_str(&lines.next().context("迁移记录为空")??)?;
            ensure!(
                h.source == target.exe
                    && h.target == dest.root
                    && h.original == original
                    && h.folder == folder
                    && h.marker == marker,
                "迁移目录或标记已变化"
            );
            for line in lines {
                let (name, id): (PathBuf, Id) =
                    serde_json::from_str(&line?).context("迁移文件记录损坏")?;
                entries.insert(name, id);
            }
            file.seek(SeekFrom::End(0))?;
        } else {
            let h = Header {
                source: target.exe.clone(),
                target: dest.root.clone(),
                original,
                folder,
                marker,
            };
            writeln!(file, "{}", serde_json::to_string(&h)?)?;
            file.sync_all()?;
        }
        Ok(Self { file, entries })
    }

    pub(super) fn record(&mut self, rel: &Path, file: &File) -> Result<()> {
        let id = identity(file)?;
        writeln!(self.file, "{}", serde_json::to_string(&(rel, id))?)?;
        self.file.sync_data()?;
        Ok(())
    }

    pub(super) fn check(&self, rel: &Path, file: &File) -> Result<()> {
        ensure!(
            self.entries.get(rel) == Some(&identity(file)?),
            "目标中有未登记或被替换的文件 · {}",
            rel.display()
        );
        Ok(())
    }

    pub(super) fn remove(self) {
        let _ = game_files::delete(&self.file);
    }
}
