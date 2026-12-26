//! 鸣潮按完整文件更新。复用公共安装锁、暂停续传、进度和限速，最后提交版本。
use super::*;
use ninix_kuro_sdk::{
    catalog::Game,
    install::CLIENT,
    launcher::Server,
    resources::{self, TIERS, VERSION_FILE},
};
use std::path::Path;

const EXE: &str = Game::WutheringWaves.executable();

fn tiers(root: &Path) -> Result<Vec<&'static str>> {
    let mut result = vec![];
    for tier in TIERS {
        let dir = disk::child(root, &format!("Client/Content/{tier}"))?;
        if dir.is_dir() && dir.read_dir()?.next().is_some() {
            result.push(tier);
        }
    }
    if result.is_empty() {
        result.push("HD");
    }
    Ok(result)
}

fn from_cdn<T>(
    cdns: &[String],
    remote: &str,
    run: &Run,
    mut fetch: impl FnMut(&str) -> Result<T>,
) -> Result<T> {
    let mut error = anyhow::anyhow!("没有可用的鸣潮资源站点");
    for cdn in cdns {
        run.check()?;
        match fetch(&format!("{cdn}{remote}")) {
            Ok(data) => return Ok(data),
            Err(e) => error = e,
        }
    }
    Err(error)
}

pub(super) fn execute(r: Request, run: Run, server: Server) -> Result<Value> {
    ensure!(
        r.audio == 0
            && !r.check_hot
            && matches!(
                (r.op, r.fresh),
                (Op::Info, _) | (Op::Install, true) | (Op::Update, false)
            ),
        "鸣潮仅支持检查版本、安装与更新"
    );
    let root = disk::root(&r.path)?;
    let executable = disk::child(&root, EXE)?;
    let config = root.join(VERSION_FILE);
    let previous = disk::small_text(&config)?;
    let marker = root.join(if r.fresh {
        install_state::INSTALL
    } else {
        install_state::UPDATE
    });
    let saved = disk::small_text(&marker)?;
    let resume = saved.as_deref() == Some(server.biz());
    ensure!(saved.is_none() || resume, "目录中存在其他未完成的安装任务");
    let local = if r.fresh {
        ensure!(
            previous.is_none() && (!root.exists() || root.read_dir()?.next().is_none() || resume),
            "目标目录非空，请换个位置或添加已安装游戏"
        );
        String::new()
    } else {
        ensure!(
            executable.is_file() && !root.join(install_state::INSTALL).try_exists()?,
            "请检查鸣潮游戏目录"
        );
        let (current, local) =
            resources::installed(previous.as_deref().context("未找到鸣潮版本文件")?)?;
        ensure!(server == current, "鸣潮区服与目录不匹配");
        local
    };
    let quality = if r.fresh { vec!["HD"] } else { tiers(&root)? };
    let index = run.retry(|| run.get(&server.index(), 4 << 20))?;
    let release = resources::release(server, &index, &quality)?;
    let latest = &release.version;
    let version = api::version(latest)?;
    if !r.fresh {
        ensure!(
            api::version(&local)? <= version,
            "本地版本高于正式服，已禁止降级"
        );
    }
    let free = disk::free(&root)?;
    // 后台检查只读版本。新安装的容量和实际下载使用同一份去重清单。
    let fetch = |path: &str| from_cdn(&release.cdns, path, &run, |url| run.get(url, 32 << 20));
    let files = if r.fresh || r.op == Op::Update {
        release.files(fetch)?
    } else {
        vec![]
    };
    let total = files.iter().try_fold(0u64, |size, f| {
        disk::child(&root, &f.resource.dest)?;
        size.checked_add(f.resource.size).context("安装大小异常")
    })?;
    if r.op == Op::Info {
        return Ok(
            json!({"kind":"info","latest":latest,"local":local,"pre":"","resume":resume,"cached":false,"bytes":total,"disk":total,"free":free,"audio":0}),
        );
    }
    ensure!(
        r.target == *latest && (r.fresh || api::version(&local)? < version || resume),
        "可用版本已变化，请重新检查"
    );
    let obsolete = if r.fresh {
        vec![]
    } else {
        release.obsolete(&local, &files, fetch)?
    };
    let _lease = disk::lock(&root, EXE, &run)?;
    disk::idle("Client-Win64-Shipping.exe", &run)?;
    ensure!(
        disk::small_text(&marker)? == saved && disk::small_text(&config)? == previous,
        "下载任务或游戏版本已变化"
    );
    if r.fresh && !resume {
        for item in root.read_dir()? {
            ensure!(item?.file_name() == install_state::LOCK, "游戏目录不再为空");
        }
    } else if !r.fresh {
        ensure!(
            executable.is_file() && tiers(&root)? == quality,
            "游戏安装已变化"
        );
    }
    let mut changes = Vec::new();
    let mut bytes = 0;
    run.step("Verifying", total)?;
    for file in files {
        let item = &file.resource;
        let path = disk::child(&root, &item.dest)?;
        let size = item.size;
        if !disk::matches(&path, item.size, &item.md5, &run)? {
            bytes += item.size;
            changes.push(file);
        }
        run.advance(size)?;
    }
    ensure!(
        disk::free(&root)? >= bytes.saturating_add(256 << 20),
        "可用磁盘空间不足"
    );
    run.check()?;
    if !resume {
        disk::commit(&marker, server.biz().as_bytes(), &run)?;
    }
    run.step("Downloading", bytes)?;
    run.parallel(&changes, |file| {
        let item = &file.resource;
        let path = disk::child(&root, &item.dest)?;
        from_cdn(&release.cdns, &file.remote, &run, |url| {
            assets::fetch_missing(&run, url, &path, item.size, &item.md5)
        })
        .with_context(|| format!("鸣潮下载失败 · {}", item.dest))?;
        run.advance(item.size)
    })?;
    ensure!(
        executable.is_file()
            && disk::child(&root, CLIENT)?.is_file()
            && disk::small_text(&config)? == previous,
        "游戏文件缺失或版本配置已变化"
    );
    if !obsolete.is_empty() {
        run.step("Cleaning", 0)?;
        for file in obsolete {
            run.check()?;
            let path = disk::child(&root, &file.dest)?;
            if disk::matches(&path, file.size, &file.md5, &run)? {
                disk::remove(&path)?;
            }
        }
    }
    let bytes = resources::version_file(server, latest, previous.as_deref())?;
    disk::commit(&config, &bytes, &run)?;
    disk::remove(&marker)?;
    Ok(json!({"kind":"done","executable":executable,"repaired":0}))
}
