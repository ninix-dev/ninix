//! config.ini 只负责定位数据。环境变量指定的是独立根目录，不修改发行包的选择。
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use ninix_storage::{Database, FILE_NAME};
use sha2::{Digest, Sha256};

use crate::store::replace_file;

#[cfg(test)]
mod tests;

pub fn cache(data: &Path) -> PathBuf {
    data.with_file_name("cache")
}

pub fn override_root() -> Option<PathBuf> {
    std::env::var_os("NINIX_DATA_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub struct Locations {
    pub program: PathBuf,
    local: Option<PathBuf>,
    pub portable: bool,
    config: PathBuf,
}

impl Locations {
    pub fn detect() -> Result<Self> {
        let program = std::env::current_exe()?
            .parent()
            .context("找不到程序目录")?
            .to_owned();
        Self::new(program, dirs::data_local_dir().map(|dir| dir.join("Ninix")))
    }

    fn new(program: PathBuf, local: Option<PathBuf>) -> Result<Self> {
        let portable = tempfile::tempfile_in(&program).is_ok();
        let primary = program.join("config.ini");
        let hash = Sha256::digest(program.to_string_lossy().to_lowercase());
        let key = format!("{:016x}", u64::from_be_bytes(hash[..8].try_into()?));
        // 配置入口与数据位置独立。先找已有配置，避免程序目录权限变化后重复引导。
        let profile = |dir: &Path| dir.join("profiles").join(&key).join("config.ini");
        let secondary = local.as_deref().map(profile);
        let config = if primary.try_exists()? {
            primary
        } else if let Some(path) = secondary.as_ref().filter(|p| p.is_file()) {
            path.clone()
        } else {
            let documents = dirs::document_dir().map(|dir| profile(&dir.join("Ninix")));
            if let Some(path) = documents.as_ref().filter(|p| p.is_file()) {
                path.clone()
            } else if portable {
                primary
            } else if let Some(path) = secondary.filter(|p| p.parent().is_some_and(can_store)) {
                path
            } else {
                documents.context("找不到可用的配置目录")?
            }
        };
        Ok(Self {
            program,
            local,
            portable,
            config,
        })
    }

    pub(crate) fn local(&self) -> Option<PathBuf> {
        self.local.clone()
    }

    pub fn configured(&self) -> Result<Option<PathBuf>> {
        let raw = match fs::read_to_string(&self.config) {
            Ok(s) => s,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("无法读取 {}", self.config.display())),
        };
        let name = raw
            .lines()
            .find_map(|line| line.strip_prefix("data-dir="))
            .with_context(|| format!("配置无效，已保留 {}", self.config.display()))?;
        let root = match name {
            "." => self.program.clone(),
            "local" => self
                .local
                .clone()
                .context("找不到已配置的本地应用数据目录")?,
            _ => PathBuf::from(name),
        };
        ensure!(root.is_absolute(), "配置的数据目录必须是绝对路径");
        let data = root.join("data");
        ensure!(
            data.join(FILE_NAME).is_file(),
            "找不到 {}。请检查磁盘连接或程序目录中的 config.ini，未创建空数据库。",
            data.join(FILE_NAME).display()
        );
        Ok(Some(data))
    }

    pub fn select(&self, root: &Path) -> Result<()> {
        ensure!(root.is_absolute(), "请选择绝对路径");
        let name = if root == self.program {
            "."
        } else if self.local.as_deref() == Some(root) {
            "local"
        } else {
            root.to_str().context("目录名包含无效字符")?
        };
        ensure!(!name.contains(['\r', '\n']), "无效的目录名");
        fs::create_dir_all(self.config.parent().context("无法定位配置目录")?)?;
        replace_file(
            &self.config,
            format!("[storage]\ndata-dir={name}\n").as_bytes(),
        )
        .context("无法保存数据目录设置")
    }
}

/// 仅检查创建权限，浏览欢迎页时不在用户的文档或应用数据下创建 Ninix 文件夹。
pub(crate) fn can_store(root: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_FLAG_BACKUP_SEMANTICS,
    };

    let writable = |dir: &Path, access| {
        dir.is_dir()
            && fs::OpenOptions::new()
                .access_mode(access)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(dir)
                .is_ok()
    };
    // 预设目录可能尚未创建。此时检查最近的已有父目录能否创建子目录。
    // 无权访问时停在该层，不能把上一级的写权限误当成此处可用。
    let Some(parent) = root
        .ancestors()
        .find(|p| !matches!(p.try_exists(), Ok(false)))
    else {
        return false;
    };
    if !writable(parent, FILE_ADD_SUBDIRECTORY) {
        return false;
    }
    parent != root
        || ["data", "cache", "logs"].iter().all(|name| {
            let dir = root.join(name);
            match dir.try_exists() {
                Ok(true) => writable(&dir, FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY),
                Ok(false) => true,
                Err(_) => false,
            }
        })
}

pub fn prepare(data: &Path) -> Result<()> {
    fs::create_dir_all(data.join("credentials"))?;
    fs::create_dir_all(data.join("backups"))?;
    fs::create_dir_all(cache(data))?;
    fs::create_dir_all(data.with_file_name("logs"))?;
    Ok(())
}

pub fn backup_path(dir: &Path) -> PathBuf {
    dir.join("backups").join(format!(
        "ninix-{}.db",
        chrono::Local::now().format("%Y%m%d-%H%M%S-%6f")
    ))
}

fn copy_file(from: &Path, to: &Path) -> Result<()> {
    let info = fs::symlink_metadata(from)?;
    ensure!(
        info.is_file() && !redirected(&info),
        "不能迁移链接文件 {}",
        from.display()
    );
    fs::copy(from, to)?;
    Ok(())
}

/// 目标目录的 data 必须不存在。只迁移持久化文件，缓存按需重建。
pub fn migrate(db: &Database, dir: &Path, target: &Path, locations: &Locations) -> Result<()> {
    ensure!(
        target.is_absolute() && target.is_dir(),
        "请选择有效的本地目录"
    );
    ensure!(
        !dir.join(crate::store::relocate::PENDING).try_exists()?,
        "重新定位的设置尚未清理，请先重启 Ninix 再迁移"
    );
    let dest = target.join("data");
    ensure!(!dest.try_exists()?, "目标目录已有 data，请另选目录以免覆盖");
    let source_root = dir.parent().context("找不到数据根目录")?;
    let resolved = target.canonicalize()?;
    for subdir in ["data", "cache", "logs"] {
        let source = source_root.join(subdir);
        if source.try_exists()? {
            ensure!(
                !resolved.starts_with(source.canonicalize()?),
                "不能迁移到原数据或缓存目录内"
            );
        }
    }
    let staging = tempfile::Builder::new()
        .prefix("ninix-move-")
        .tempdir_in(target)?;
    let staged = staging.path().join("data");
    fs::create_dir(&staged)?;
    db.backup(&staged.join(FILE_NAME))?;
    for name in [
        "settings.json",
        "gacha-selection.json",
        "screenshot-folders.json",
        crate::store::relocate::CHANNELS,
    ] {
        let from = dir.join(name);
        if from.try_exists()? {
            copy_file(&from, &staged.join(name))?;
        }
    }
    for name in ["credentials", "backups"] {
        let from = dir.join(name);
        if !from.try_exists()? {
            continue;
        }
        ensure!(
            !redirected(&fs::symlink_metadata(&from)?),
            "无法迁移重定向目录"
        );
        let to = staged.join(name);
        fs::create_dir(&to)?;
        for file in fs::read_dir(from)? {
            let file = file?;
            copy_file(&file.path(), &to.join(file.file_name()))?;
        }
    }
    fs::rename(staged, &dest)?;
    prepare(&dest)?;
    locations.select(target)
}

pub(crate) fn redirected(info: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    info.file_attributes() & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
        != 0
}

/// 只处理本程序生成的公开媒体。跳过网页运行时、未知文件和目录联接。
pub fn media_cache(dir: &Path, limit: Option<u64>) -> Result<(u64, u64)> {
    let mut size = 0;
    let mut managed = Vec::new();
    if redirected(&fs::symlink_metadata(dir)?) {
        return Ok((0, 0));
    }
    let mut folders = vec![dir.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder)? {
            let file = entry?;
            let path = file.path();
            let info = fs::symlink_metadata(&path)?;
            if redirected(&info) {
                continue;
            }
            let name = file.file_name();
            let name = name.to_string_lossy();
            if info.is_dir() {
                if (folder == dir && matches!(&*name, "official-feed" | "record-avatars"))
                    || (folder == dir.join("official-feed")
                        && ninix_hoyo_sdk::catalog::LauncherGame::ALL
                            .iter()
                            .any(|g| g.key().replace('_', "-") == name))
                {
                    folders.push(path);
                }
                continue;
            }
            let known = if folder == dir {
                name.starts_with("cutscenes-") && name.ends_with(".json")
            } else if folder == dir.join("record-avatars") {
                name.strip_suffix(".png").is_some_and(hex_key)
            } else {
                name.strip_prefix("media-")
                    .and_then(|s| s.split_once('.'))
                    .is_some_and(|(k, ext)| {
                        hex_key(k)
                            && matches!(ext, "jpg" | "jpeg" | "png" | "webp" | "mp4" | "webm")
                    })
                    || name == "directory.json"
                    || ninix_hoyo_sdk::catalog::LauncherGame::ALL
                        .iter()
                        .any(|g| format!("{}.json", g.key().replace('_', "-")) == name)
            };
            if known && info.is_file() {
                size += info.len();
                if limit.is_some() {
                    // 优先回收最早写入的媒体，保留清单以供离线查阅。
                    let manifest = name.ends_with(".json");
                    managed.push((manifest, info.modified()?, path, info.len()));
                }
            }
        }
    }
    let initial = size;
    if let Some(limit) = limit
        && size > limit
    {
        managed.sort_unstable();
        for (_, _, path, len) in managed {
            if size <= limit {
                break;
            }
            match fs::remove_file(path) {
                Ok(()) => size -= len,
                Err(e) if e.kind() == ErrorKind::NotFound => size -= len,
                Err(_) if limit > 0 => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }
    Ok((size, initial - size))
}

fn hex_key(key: &str) -> bool {
    key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit())
}
