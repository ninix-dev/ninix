use super::*;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path},
};
use tempfile::NamedTempFile;
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    Storage::FileSystem::*,
    System::Diagnostics::ToolHelp::*,
};

pub fn regular(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Ok(m) => ensure!(
            m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "游戏目录中包含链接，请使用实际路径"
        ),
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

pub fn root(path: &Path) -> Result<PathBuf> {
    use std::path::Prefix;
    ensure!(
        matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
            && path.is_absolute()
            && path.parent().is_some(),
        "请选择本机磁盘上的专用游戏目录"
    );
    for part in path.components().skip(2) {
        let Component::Normal(name) = part else {
            bail!("游戏目录无效，请重新选择")
        };
        validate(name.to_str().context("游戏目录无效")?)?;
    }
    for parent in path.ancestors() {
        regular(parent)?;
        ensure!(!parent.is_file(), "游戏目录无效，请重新选择");
    }
    Ok(path.components().collect())
}

fn validate(component: &str) -> Result<()> {
    let base = component
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    ensure!(
        !component.is_empty()
            && !component.ends_with(['.', ' '])
            && !component.contains(['<', '>', ':', '"', '|', '?', '*', '/', '\\'])
            && !component.chars().any(char::is_control)
            && !matches!(
                base.as_str(),
                "NUL" | "CON" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
            )
            && !["COM", "LPT"]
                .iter()
                .any(|p| base
                    .strip_prefix(p)
                    .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))),
        "资源路径无效"
    );
    Ok(())
}

pub fn child(root: &Path, name: &str) -> Result<PathBuf> {
    let mut out = root.to_owned();
    for (i, part) in name.split(['/', '\\']).enumerate() {
        validate(part)?;
        if i == 0 {
            let lower = part.to_ascii_lowercase();
            ensure!(
                !lower.starts_with(".ninix-") && lower != "config.ini",
                "资源路径与安装配置冲突"
            );
        }
        out.push(part);
        regular(&out)?;
    }
    Ok(out)
}

pub fn free(root: &Path) -> Result<u64> {
    let drive = root.ancestors().last().context("游戏目录无效")?;
    let wide: Vec<_> = drive.as_os_str().encode_wide().chain([0]).collect();
    let mut n = 0;
    if unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut n,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    Ok(n)
}

fn idle(exe: &str) -> Result<()> {
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error().into());
        }
        let mut p = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Process32FirstW(h, &mut p);
        let mut busy = false;
        while next != 0 {
            let end = p
                .szExeFile
                .iter()
                .position(|&v| v == 0)
                .unwrap_or(p.szExeFile.len());
            if String::from_utf16_lossy(&p.szExeFile[..end]).eq_ignore_ascii_case(exe) {
                busy = true;
                break;
            }
            next = Process32NextW(h, &mut p);
        }
        let err = io::Error::last_os_error();
        CloseHandle(h);
        ensure!(!busy, "请先退出游戏再继续");
        if err.raw_os_error() != Some(18) {
            return Err(err.into());
        }
    }
    Ok(())
}

pub fn lock(root: &Path, exe: &str, run: &Run) -> Result<File> {
    fs::create_dir_all(root)?;
    self::root(root)?;
    let lock = OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(root.join(".ninix-lock"))
        .context("游戏目录正在使用或不可写")?;
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in dir.read_dir()? {
            run.check()?;
            let entry = entry?;
            let info = entry.metadata()?;
            ensure!(
                info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
                "游戏目录包含链接，已停止写入"
            );
            if info.is_dir() {
                stack.push(entry.path())
            }
        }
    }
    idle(exe)?;
    Ok(lock)
}

pub fn small_text(path: &Path) -> Result<Option<String>> {
    regular(path)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    ensure!(path.metadata()?.len() <= 65536, "配置文件过大");
    Ok(Some(fs::read_to_string(path)?))
}

pub fn stage(path: &Path) -> Result<NamedTempFile> {
    let dir = path.parent().context("资源路径无效")?;
    fs::create_dir_all(dir)?;
    regular(dir)?;
    Ok(NamedTempFile::new_in(dir)?)
}
pub fn publish(mut tmp: NamedTempFile, path: &Path, run: &Run) -> Result<()> {
    tmp.flush()?;
    regular(path)?;
    run.check()?;
    tmp.persist(path)
        .map_err(|e| e.error)
        .with_context(|| format!("无法写入 {}", path.display()))?;
    Ok(())
}
pub fn commit(path: &Path, bytes: &[u8], run: &Run) -> Result<()> {
    let mut tmp = stage(path)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_data()?;
    publish(tmp, path, run)
}
pub fn digest(input: &mut impl Read, run: &Run) -> Result<String> {
    let mut hash = md5::Context::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        run.check()?;
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.consume(&buf[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
pub fn matches(path: &Path, len: u64, hash: &str, run: &Run) -> Result<bool> {
    regular(path)?;
    if !path.is_file() || path.metadata()?.len() != len {
        return Ok(false);
    }
    Ok(digest(&mut File::open(path)?, run)?.eq_ignore_ascii_case(hash))
}

pub fn verify(tmp: &mut NamedTempFile, len: u64, hash: &str, run: &Run) -> Result<()> {
    tmp.seek(SeekFrom::Start(0))?;
    ensure!(
        tmp.as_file().metadata()?.len() == len && digest(tmp, run)?.eq_ignore_ascii_case(hash),
        "游戏文件校验失败"
    );
    Ok(())
}

pub fn remove(path: &Path) -> Result<()> {
    regular(path)?;
    if path.is_file() {
        fs::remove_file(path)?
    }
    Ok(())
}

pub struct Ini {
    original: Option<String>,
    // 渠道键不区分大小写，写回时保留第三方插件标识原有的大小写。
    values: BTreeMap<String, (String, String)>,
}
impl Ini {
    pub fn load(root: &Path) -> Result<Self> {
        let original = small_text(&root.join("config.ini"))?;
        let values = original
            .as_deref()
            .unwrap_or_default()
            .trim_start_matches('\u{feff}')
            .lines()
            .filter_map(|s| s.split_once('='))
            .map(|(k, v)| {
                (
                    k.trim().to_ascii_lowercase(),
                    (k.trim().to_string(), v.trim().to_string()),
                )
            })
            .collect();
        Ok(Self { original, values })
    }
    pub fn unchanged(&self, root: &Path) -> Result<bool> {
        Ok(small_text(&root.join("config.ini"))? == self.original)
    }
    pub fn set(&mut self, k: &str, v: &str) -> Result<()> {
        ensure!(
            !k.contains(['\r', '\n', '=']) && !v.contains(['\r', '\n']),
            "无效的版本字段"
        );
        self.values
            .insert(k.to_ascii_lowercase(), (k.to_owned(), v.to_owned()));
        Ok(())
    }
    pub fn remove(&mut self, k: &str) {
        self.values.remove(&k.to_ascii_lowercase());
    }
    pub fn get(&self, k: &str) -> &str {
        self.values
            .get(&k.to_ascii_lowercase())
            .map_or("", |(_, v)| v.as_str())
    }
    pub fn save(&self, root: &Path, run: &Run) -> Result<()> {
        ensure!(self.unchanged(root)?, "配置已更改，请重新检查");
        let mut out = "[General]\r\n".to_string();
        for (k, v) in self.values.values() {
            out.push_str(&format!("{k}={v}\r\n"))
        }
        commit(&root.join("config.ini"), out.as_bytes(), run)
    }
}
