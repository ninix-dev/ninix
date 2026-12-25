//! 两种发行方式使用同一份已签名的便携包，只替换随程序分发的文件。
use crate::feed::http::Client;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use ssh_key::{PublicKey, SshSig};
use std::{
    fs,
    io::{self, Cursor, Read, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tempfile::TempDir;
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
};
use winreg::{RegKey, enums::*};

#[cfg(test)]
mod tests;

pub(crate) const HOST: &str = "ninix.zhenxin.me";
const KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGO9BJDFY7WeX3Avv6lmt2SpkYkWxzI6WEhMgKKooG5A";
const RESTART: &str = "NINIX_UPDATE_RESTART";
const MAX_ZIP: u64 = 100 * 1024 * 1024;
// 安装包和便携版共用。最后替换主程序，不能把配置、缓存和用户目录加入清单。
pub(crate) const FILES: &[&str] = &[
    "LICENSE",
    "LICENSE-LUCIDE",
    "LICENSE-Starward",
    "NOTICE",
    "THIRD-PARTY.txt",
    "README.md",
    "docs/usage.md",
    "docs/development.md",
    "docs/images/ninix.svg",
    "docs/images/home.png",
    "ninix-install.exe",
    "Ninix.exe",
];

#[derive(Clone, Deserialize)]
pub(crate) struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Plan {
    tag: String,
    version: String,
    asset: Asset,
}

impl Plan {
    pub fn select(tag: &str, assets: &[Asset]) -> Option<Self> {
        let version = tag.strip_prefix('v').unwrap_or(tag);
        semver::Version::parse(version).ok()?;
        let name = format!("Ninix-{version}-windows-x64.zip");
        let asset = assets.iter().find(|a| a.name == name)?;
        let hash = asset.digest.as_ref()?.strip_prefix("sha256:")?;
        if !(1..=MAX_ZIP).contains(&asset.size)
            || hash.len() != 64
            || !hash.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return None;
        }
        Some(Self {
            tag: tag.into(),
            version: version.into(),
            asset: asset.clone(),
        })
    }

    pub fn size(&self) -> u64 {
        self.asset.size
    }

    pub fn prepare(&self, progress: Arc<Progress>) -> Result<Prepared> {
        let exe = std::env::current_exe()?;
        ensure!(
            exe.file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case("Ninix.exe")),
            "请将主程序恢复为 Ninix.exe 后再更新"
        );
        let root = exe.parent().context("无法定位程序目录")?;
        let stage = tempfile::Builder::new()
            .prefix(".ninix-update-")
            .rand_bytes(12)
            .tempdir_in(root)
            .context("程序目录不可写，请检查权限或从官网下载")?;
        let (archive, signature) = self
            .download(false, &progress)
            .or_else(|_| {
                progress.check()?;
                self.download(true, &progress)
            })
            .context("下载更新失败，请检查网络后重试")?;
        progress.check()?;
        verify(
            &archive,
            &signature,
            self.asset.digest.as_deref().unwrap_or_default(),
        )?;
        extract(&archive, &self.version, stage.path())?;
        Ok(Prepared {
            stage,
            root: root.to_owned(),
            version: self.version.clone(),
        })
    }

    fn download(&self, github: bool, progress: &Progress) -> Result<(Vec<u8>, Vec<u8>)> {
        let (host, base) = if github {
            ("github.com", "/ninix-dev/ninix/releases/download")
        } else {
            (HOST, "/releases")
        };
        let path = format!("{base}/{}/{}", self.tag, self.asset.name);
        let client = Client::new(Instant::now() + Duration::from_secs(180))?;
        let mut signature = Vec::new();
        client.download(host, &format!("{path}.sig"), &[], 8192, &mut signature)?;
        progress.check()?;
        let mut bytes = Vec::with_capacity(self.size() as usize);
        progress.bytes.store(0, Ordering::Relaxed);
        client.download(
            host,
            &path,
            &[],
            self.size(),
            &mut Download {
                bytes: &mut bytes,
                progress,
            },
        )?;
        ensure!(bytes.len() as u64 == self.size(), "更新包大小不符");
        Ok((bytes, signature))
    }
}

#[derive(Default)]
pub(crate) struct Progress {
    bytes: AtomicU64,
    cancelled: AtomicBool,
}
impl Progress {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed)
    }
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }
    fn check(&self) -> io::Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::other("已取消更新"));
        }
        Ok(())
    }
}

struct Download<'a> {
    bytes: &'a mut Vec<u8>,
    progress: &'a Progress,
}
impl Write for Download<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.progress.check()?;
        self.bytes.extend_from_slice(buf);
        self.progress
            .bytes
            .store(self.bytes.len() as u64, Ordering::Relaxed);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn verify(archive: &[u8], signature: &[u8], expected: &str) -> Result<()> {
    let hex: String = Sha256::digest(archive)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let actual = format!("sha256:{hex}");
    ensure!(
        actual.eq_ignore_ascii_case(expected),
        "更新包 SHA-256 校验失败"
    );
    let signature = SshSig::from_pem(signature).context("更新包签名格式无效")?;
    PublicKey::from_openssh(KEY)?
        .verify("ninix-release", archive, &signature)
        .context("更新包签名验证失败")?;
    Ok(())
}

fn extract(archive: &[u8], version: &str, stage: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(archive)).context("无法打开更新包")?;
    ensure!(zip.len() == FILES.len(), "更新包文件数量不符");
    let mut left = 256 * 1024 * 1024u64;
    for (i, name) in FILES.iter().enumerate() {
        let file = zip
            .by_name(&format!("Ninix-{version}-windows-x64/{name}"))
            .context("更新包文件不完整")?;
        let size = file.size();
        ensure!(
            file.is_file() && !file.is_symlink() && size > 0 && size <= left,
            "更新包文件无效"
        );
        left -= size;
        let mut out = fs::File::create_new(stage.join(format!("new-{i}")))?;
        ensure!(
            io::copy(&mut file.take(size + 1), &mut out)? == size,
            "更新包解压不完整"
        );
        out.sync_all()?;
    }
    Ok(())
}

pub(crate) struct Prepared {
    stage: TempDir,
    root: PathBuf,
    version: String,
}

fn check_path(path: &Path, dir: bool) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(m) => {
            ensure!(
                m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 && m.is_dir() == dir,
                "安装目录包含链接或同名文件，请手动更新"
            );
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

impl Prepared {
    pub fn restart(self) -> Result<()> {
        let root = self.root.clone();
        let version = self.version.clone();
        self.install(|stage| {
            // 新实例等旧实例退出并释放数据目录锁后才加载数据，不重复传递启动或导入参数。
            let token = stage
                .file_name()
                .and_then(|s| s.to_str())
                .context("更新目录无效")?;
            Command::new(root.join("Ninix.exe"))
                .env(RESTART, format!("{}:{token}", std::process::id()))
                .spawn()
                .context("无法启动新版本")?;
            update_registration(&root, &version);
            Ok(())
        })
    }

    fn install(self, start: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        let root = &self.root;
        let stage = self.stage.path();
        for name in ["docs", "docs/images"] {
            let dir = root.join(name);
            if !check_path(&dir, true)? {
                fs::create_dir(&dir)?
            }
        }
        let mut changed = Vec::new();
        let result = (|| -> Result<()> {
            for (i, name) in FILES.iter().enumerate() {
                let dest = root.join(name);
                let backup = stage.join(format!("old-{i}"));
                let exists = check_path(&dest, false)?;
                if exists {
                    fs::rename(&dest, &backup)
                        .with_context(|| format!("无法替换 {name}，请检查文件占用或权限"))?;
                }
                changed.push((dest.clone(), exists.then_some(backup)));
                fs::rename(stage.join(format!("new-{i}")), &dest).context("无法写入新版文件")?;
            }
            start(stage)
        })();
        if let Err(error) = result {
            let mut recovered = true;
            for (dest, backup) in changed.into_iter().rev() {
                recovered &= if let Some(path) = backup {
                    fs::rename(path, dest).is_ok()
                } else {
                    match fs::remove_file(dest) {
                        Ok(()) => true,
                        Err(e) => e.kind() == io::ErrorKind::NotFound,
                    }
                };
            }
            if !recovered {
                anyhow::bail!(
                    "无法完全还原，请保留备份并手动修复：{}",
                    self.stage.keep().display()
                );
            }
            return Err(error);
        }
        // 旧程序映像仍被本进程占用，交给新实例在退出后清理。
        let _ = self.stage.keep();
        Ok(())
    }
}

fn update_registration(root: &Path, version: &str) {
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Ninix",
        KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_64KEY,
    ) else {
        return;
    };
    let Ok(location) = key.get_value::<String, _>("InstallLocation") else {
        return;
    };
    if Path::new(&location) == root && root.join("Uninstall.exe").is_file() {
        let _ = key.set_value("DisplayVersion", &version);
    }
}

pub(crate) fn finish_restart() {
    let Ok(value) = std::env::var(RESTART) else {
        return;
    };
    let Some((pid, token)) = value.split_once(':') else {
        return;
    };
    let Ok(pid) = pid.parse::<u32>() else { return };
    let Some(suffix) = token.strip_prefix(".ninix-update-") else {
        return;
    };
    if suffix.len() != 12 || !suffix.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let stage = exe.with_file_name(token);
    if !matches!(check_path(&stage, true), Ok(true)) {
        return;
    }
    // 只等待交接进程，不请求写入或终止权限。
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !process.is_null() {
            let done = WaitForSingleObject(process, 30000);
            CloseHandle(process);
            if done != WAIT_OBJECT_0 {
                return;
            }
        }
    }
    for i in 0..FILES.len() {
        let _ = fs::remove_file(stage.join(format!("old-{i}")));
    }
    let _ = fs::remove_dir(stage);
}
