//! 附加包只能写入游戏目录。忽略插件的 command 字段，不执行安装脚本。
use super::*;
use api::{Game, number, text};
use std::{
    fs::{self, File},
    io::{Read, Seek},
    path::Path,
};

fn entry(root: &Path, name: &str, dir: bool, size: u64) -> Result<PathBuf> {
    ensure!(size <= 8u64 << 30, "资源包文件过大");
    disk::child(
        root,
        if dir {
            name.trim_end_matches(['/', '\\'])
        } else {
            name
        },
    )
}
fn extract_entry(
    path: &Path,
    dir: bool,
    size: u64,
    reader: &mut dyn Read,
    run: &Run,
) -> Result<()> {
    run.check()?;
    if dir {
        fs::create_dir_all(path)?;
        return Ok(());
    }
    let mut output = disk::stage(path)?;
    let mut buf = vec![0; 128 * 1024];
    let mut written = 0;
    loop {
        run.check()?;
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        written += n as u64;
        ensure!(written <= size, "资源包解压大小异常");
        output.write_all(&buf[..n])?;
    }
    ensure!(written == size, "资源包解压不完整");
    disk::publish(output, path, run)
}
fn extract(root: &Path, archive: &Path, run: &Run) -> Result<()> {
    let mut file = File::open(archive)?;
    let mut magic = [0; 6];
    file.read_exact(&mut magic)?;
    file.rewind()?;
    if &magic == b"7z\xbc\xaf'\x1c" {
        let mut archive = sevenz_rust2::ArchiveReader::new(file, sevenz_rust2::Password::empty())?;
        for e in &archive.archive().files {
            ensure!(!e.is_anti_item(), "不支持删除型压缩包");
            entry(root, e.name(), e.is_directory(), e.size())?;
        }
        archive.for_each_entries(|e, reader| {
            let result = entry(root, e.name(), e.is_directory(), e.size())
                .and_then(|path| extract_entry(&path, e.is_directory(), e.size(), reader, run));
            result.map_err(|e| io::Error::other(e.to_string()))?;
            Ok(true)
        })?;
    } else {
        let mut archive = zip::ZipArchive::new(file)?;
        for i in 0..archive.len() {
            let e = archive.by_index_raw(i)?;
            ensure!(!e.is_symlink(), "资源包包含链接");
            entry(root, e.name(), e.is_dir(), e.size())?;
        }
        for i in 0..archive.len() {
            let mut e = archive.by_index(i)?;
            let path = entry(root, e.name(), e.is_dir(), e.size())?;
            extract_entry(&path, e.is_dir(), e.size(), &mut e, run)?;
        }
    }
    Ok(())
}

fn package(root: &Path, pkg: &Value, run: &Run) -> Result<()> {
    let size = number(pkg, "size")?;
    let hash = text(pkg, "md5")?;
    ensure!(sophon::valid_hash(hash), "扩展包校验信息无效");
    let path = root.join(format!(".ninix-{hash}.pkg"));
    run.step("Downloading", size)?;
    assets::fetch_file(run, text(pkg, "url")?, &path, size, hash)?;
    run.advance(size)?;
    run.step("Decompressing", 0)?;
    extract(root, &path, run)?;
    disk::remove(&path)
}

fn valid_plugin(root: &Path, pkg: &Value, run: &Run) -> Result<bool> {
    let Some(validation) = pkg["validation"].as_str().filter(|v| !v.is_empty()) else {
        return Ok(false);
    };
    let files: Vec<Value> = serde_json::from_str(validation)?;
    for item in &files {
        let path = disk::child(root, text(item, "path")?)?;
        if !path.is_file() {
            return Ok(false);
        }
        let size = if item["size"].is_null() {
            path.metadata()?.len()
        } else {
            number(item, "size")?
        };
        if !disk::matches(&path, size, text(item, "md5")?, run)? {
            return Ok(false);
        }
    }
    Ok(!files.is_empty())
}

fn valid_sdk(root: &Path, sdk: &Value, run: &Run) -> Result<bool> {
    let file = disk::child(root, text(sdk, "pkg_version_file_name")?)?;
    let mut valid = file.is_file();
    api::json_lines(&file, |v| {
        let dest = disk::child(root, text(&v, "remoteName")?)?;
        valid &= disk::matches(&dest, number(&v, "fileSize")?, text(&v, "md5")?, run)?;
        Ok(())
    })?;
    Ok(valid)
}
pub fn install(root: &Path, game: &Game, ini: &mut disk::Ini, run: &Run) -> Result<()> {
    if let Some(w) = game.item(run, "getWPFPackages", "wpf_packages", false)? {
        let pkg = &w["wpf_package"];
        let version = text(pkg, "version")?;
        if ini.get("wpf_version") != version {
            package(root, pkg, run)?;
            ini.set("wpf_version", version)?;
        }
    }
    if let Some(s) = game.item(run, "getGameChannelSDKs", "game_channel_sdks", true)? {
        let version = text(&s, "version")?;
        if ini.get("sdk_version") != version || !valid_sdk(root, &s, run)? {
            package(root, &s["channel_sdk_pkg"], run)?;
            ini.set("sdk_version", version)?;
        }
    }
    if let Some(p) = game.item(run, "getGamePlugins", "plugin_releases", false)? {
        for item in api::array(&p, "plugins")? {
            let pkg = &item["plugin_pkg"];
            if text(pkg, "url")?.to_ascii_uppercase().contains("DXSETUP") {
                continue;
            }
            run.step("Verifying", 0)?;
            if !valid_plugin(root, pkg, run)? {
                package(root, pkg, run)?;
            }
            ini.set(
                &format!("plugin_{}_version", text(item, "plugin_id")?),
                text(item, "version")?,
            )?;
        }
    }
    if let Some(list) = game.item(
        run,
        "getGameDeprecatedFileConfigs",
        "deprecated_file_configs",
        true,
    )? {
        run.step("Cleaning", 0)?;
        for item in api::array(&list, "deprecated_files")? {
            run.check()?;
            disk::remove(&disk::child(root, text(item, "name")?)?)?;
        }
    }
    Ok(())
}
