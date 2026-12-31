//! 分块安装、预下载、差量更新和最终校验。只有完整校验的文件可以覆盖原文件。
use super::*;
pub(crate) mod voice;
use api::{Game, Selection};
use sophon::{self, Chunk, Diff, Entry, Manifest, Patches, Server};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::Path,
};

struct Target {
    server: Arc<Server>,
    file: Entry,
}
struct Change {
    server: Arc<Server>,
    mode: u32,
    name: String,
    size: u64,
    hash: String,
    diff: Diff,
}
struct Plan {
    changes: Vec<Change>,
    remove: Vec<sophon::Deleted>,
}

fn catalog(
    run: &Run,
    game: &Game,
    sel: &Selection,
    pre: bool,
    build: &Value,
) -> Result<Vec<Target>> {
    let list = sel.manifests(game.branch(pre), build)?;
    group_files(run, sel, &list)
}

fn group_files(run: &Run, sel: &Selection, list: &[&Value]) -> Result<Vec<Target>> {
    let groups = sophon::load::<Manifest>(run, list, "chunk_download")?;
    let mut result = Vec::new();
    let mut seen = HashMap::new();
    for (server, group) in groups {
        let server = Arc::new(server);
        for file in group.files {
            if sel.skip.contains(&file.name) {
                continue;
            }
            file.validate()?;
            if let Some(hash) = seen.insert(key(&file.name), file.md5.clone()) {
                ensure!(hash == file.md5, "游戏清单中同名文件冲突");
                continue;
            }
            result.push(Target {
                server: server.clone(),
                file,
            });
        }
    }
    ensure!(result.iter().any(|x| x.file.size > 0), "游戏清单为空");
    Ok(result)
}

fn key(name: &str) -> String {
    name.replace('\\', "/").to_lowercase()
}

fn patches(run: &Run, game: &Game, sel: &Selection, local: &str, pre: bool) -> Result<Plan> {
    let build = game.build(run, pre, true, None)?;
    let list = sel.manifests(game.branch(pre), &build)?;
    let groups = sophon::load::<Patches>(run, &list, "diff_download")?;
    let mut plan = Plan {
        changes: vec![],
        remove: vec![],
    };
    for (server, group) in groups {
        let server = Arc::new(server);
        for file in group.files {
            if sel.skip.contains(&file.name) {
                continue;
            }
            if let Some(diff) = file
                .diffs
                .into_iter()
                .find(|d| d.tag == local)
                .and_then(|d| d.data)
            {
                sophon::id(&diff.id)?;
                ensure!(
                    sophon::valid_hash(&diff.md5)
                        && diff.offset <= diff.size
                        && diff.len <= diff.size - diff.offset,
                    "补丁大小异常"
                );
                plan.changes.push(Change {
                    server: server.clone(),
                    mode: group.mode,
                    name: file.name,
                    size: file.size,
                    hash: file.md5,
                    diff,
                });
            }
        }
        for d in group.deletes {
            if d.tag == local
                && let Some(c) = d.collection
            {
                plan.remove.extend(c.files);
            }
        }
    }
    Ok(plan)
}

fn cache(root: &Path, folder: &str, id: &str) -> Result<PathBuf> {
    disk::child(root, &format!("{folder}/{}", sophon::id(id)?))
}

pub fn fetch_file(run: &Run, url: &str, path: &Path, len: u64, md5: &str) -> Result<()> {
    ensure!(sophon::valid_hash(md5), "缺少文件校验信息");
    if disk::matches(path, len, md5, run)? {
        return Ok(());
    }
    fetch_missing(run, url, path, len, md5)
}

/// 调用方已确认文件缺失或损坏。复用相同的分段续传、校验和原子替换流程。
pub fn fetch_missing(run: &Run, url: &str, path: &Path, len: u64, md5: &str) -> Result<()> {
    ensure!(sophon::valid_hash(md5), "缺少文件校验信息");
    let marker = format!(
        ".ninix-{:x}-{md5}.part",
        md5::compute(path.to_string_lossy().as_bytes())
    );
    let partial = path.with_file_name(marker);
    run.retry(|| {
        let mut tmp = disk::stage(path)?;
        let mut offset = 0;
        if partial.is_file() && partial.metadata()?.len() <= len {
            disk::regular(&partial)?;
            offset = io::copy(&mut File::open(&partial)?.take(len), &mut tmp)?;
        }
        let result = (|| {
            if offset < len {
                // 合并网络小块，减少写盘次数。暂停也要先写完缓冲，续传前缀才完整。
                let mut output = io::BufWriter::with_capacity(256 << 10, &mut tmp);
                let result = run.download(url, len, offset, &mut output);
                output.flush()?;
                result?;
            }
            disk::verify(&mut tmp, len, md5, run)
        })();
        if let Err(error) = result {
            let written = tmp.as_file().metadata()?.len();
            if (written > offset && written < len) || run.check().is_err() {
                let _ = tmp.persist(&partial);
            } else if offset > 0 {
                // 不支持 Range 或旧缓存损坏时，下一次从头下载。
                disk::remove(&partial)?;
            }
            return Err(error);
        }
        disk::publish(tmp, path, run)?;
        disk::remove(&partial)
    })
}

struct Part {
    path: PathBuf,
    url: String,
    size: u64,
    md5: String,
}

/// 预估和传输使用相同的去重结果。一个差分包可能负责成百上千个游戏文件。
pub struct Preload {
    parts: Vec<Part>,
    pub bytes: u64,
}

impl Preload {
    fn new(parts: Vec<Part>) -> Result<Self> {
        let bytes = parts.iter().try_fold(0u64, |n, part| {
            n.checked_add(part.size).context("预下载大小异常")
        })?;
        Ok(Self { parts, bytes })
    }

    fn diffs(root: &Path, plan: &Plan) -> Result<Self> {
        let mut seen = HashSet::new();
        let mut parts = Vec::new();
        for item in &plan.changes {
            let d = &item.diff;
            if seen.insert(&d.id) {
                parts.push(Part {
                    path: cache(root, "ldiff", &d.id)?,
                    url: item.server.url(&d.id)?,
                    size: d.size,
                    md5: d.md5.clone(),
                });
            }
        }
        Self::new(parts)
    }

    /// 检查版本时只读取元数据，不打开大文件。下载与更新时仍由 fetch_file 完整校验。
    pub fn disk_needed(&self) -> u64 {
        self.parts
            .iter()
            .filter(|p| {
                !p.path
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() == p.size)
            })
            .map(|p| p.size)
            .sum()
    }

    pub fn download(mut self, run: &Run) -> Result<Vec<PathBuf>> {
        self.parts
            .sort_unstable_by_key(|p| std::cmp::Reverse(p.size));
        run.step("Downloading", self.bytes)?;
        run.parallel(&self.parts, |part| {
            fetch_file(run, &part.url, &part.path, part.size, &part.md5)?;
            run.advance(part.size)
        })?;
        Ok(self.parts.into_iter().map(|p| p.path).collect())
    }
}

pub fn preload(
    root: &Path,
    game: &Game,
    sel: &Selection,
    local: &str,
    run: &Run,
) -> Result<Preload> {
    if game.has_patch(true, local) {
        let plan = patches(run, game, sel, local, true)?;
        ensure!(!plan.changes.is_empty(), "预下载补丁清单为空");
        return Preload::diffs(root, &plan);
    }

    // 未发布差分包时，排除当前版本已有的分块，只预下载新增的部分。
    let current = catalog(run, game, sel, false, &game.build(run, false, false, None)?)?;
    let mut known: HashSet<_> = current
        .into_iter()
        .flat_map(|f| f.file.chunks.into_iter().map(|c| c.id))
        .collect();
    let new = catalog(run, game, sel, true, &game.build(run, true, false, None)?)?;
    let mut parts = Vec::new();
    for item in new {
        for chunk in item.file.chunks {
            if known.insert(chunk.id.clone()) {
                parts.push(Part {
                    path: cache(root, "chunk", &chunk.id)?,
                    url: item.server.url(&chunk.id)?,
                    size: chunk.compressed,
                    md5: chunk.packed_md5,
                });
            }
        }
    }
    Preload::new(parts)
}

fn patch(root: &Path, change: &Change, run: &Run) -> Result<()> {
    let d = &change.diff;
    let dest = disk::child(root, &change.name)?;
    if disk::matches(&dest, change.size, &change.hash, run)? {
        return Ok(());
    }
    let mut source = if d.old.is_empty() {
        None
    } else {
        let file = disk::child(root, &d.old)?;
        if !disk::matches(&file, d.old_size, &d.old_md5, run)? {
            return Ok(());
        }
        Some(File::open(file)?)
    };
    let mut diff = File::open(cache(root, "ldiff", &d.id)?)?;
    diff.seek(SeekFrom::Start(d.offset))?;
    let mut slice = diff.take(d.len);
    let mut temp = disk::stage(&dest)?;
    if source.is_none() && change.mode <= 1 && d.len == change.size {
        io::copy(&mut slice, &mut temp)?;
    } else {
        // 过大的单文件补丁转入逐块修复，避免一次性申请数 GiB 内存。
        if d.len > 256 << 20 {
            return Ok(());
        }
        let mut bytes = Vec::new();
        slice.read_to_end(&mut bytes)?;
        if let Some(old) = source.as_mut() {
            hdiff::apply(&bytes, old, d.old_size, &mut temp, change.size, run)?;
        } else {
            hdiff::apply(
                &bytes,
                &mut io::Cursor::new([]),
                0,
                &mut temp,
                change.size,
                run,
            )?;
        }
    }
    drop(source);
    disk::verify(&mut temp, change.size, &change.hash, run)?;
    disk::publish(temp, &dest, run)
}

type Index = HashMap<String, (Arc<PathBuf>, u64)>;
fn reuse(path: &Path, offset: u64, c: &Chunk) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    if file.metadata().ok()?.len() < offset + c.size {
        return None;
    }
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut data = vec![0; c.size as usize];
    file.read_exact(&mut data).ok()?;
    sophon::check(&data, &c.md5).then_some(data)
}
fn part(
    root: &Path,
    dest: &Path,
    partial: &Path,
    host: &Server,
    c: &Chunk,
    index: &Index,
    run: &Run,
) -> Result<Vec<u8>> {
    for path in [partial, dest] {
        if path.is_file()
            && let Some(data) = reuse(path, c.offset, c)
        {
            return Ok(data);
        }
    }
    if let Some((source, offset)) = index.get(&c.id)
        && let Some(data) = reuse(source, *offset, c)
    {
        return Ok(data);
    }
    let saved = cache(root, "chunk", &c.id)?;
    if saved.is_file()
        && saved.metadata()?.len() == c.compressed
        && let Ok(data) = host.unpack(&fs::read(saved)?, c.size, &c.md5)
    {
        return Ok(data);
    }
    host.read(run, &c.id, c.compressed, c.size, &c.md5)
}

fn transfer(root: &Path, item: &Target, index: &Index, run: &Run, new_only: bool) -> Result<()> {
    let f = &item.file;
    let dest = disk::child(root, &f.name)?;
    let partial = root.join(".ninix-parts");
    let filename = format!("{:x}", md5::compute(&f.name));
    let partial = disk::child(&partial, &filename)?;
    let mut temp = disk::stage(&dest)?;
    for c in &f.chunks {
        let result = run
            .check()
            .and_then(|_| part(root, &dest, &partial, &item.server, c, index, run))
            .and_then(|data| {
                temp.write_all(&data)?;
                run.advance_written(c.compressed, data.len() as u64)
            });
        if let Err(e) = result {
            // 保存已验证的前缀，下次重新逐块验证。原游戏文件始终保持可用。
            if temp.as_file().metadata()?.len() > partial.metadata().map_or(0, |m| m.len()) {
                fs::create_dir_all(partial.parent().unwrap())?;
                let _ = temp.persist(&partial);
            }
            return Err(e);
        }
    }
    disk::verify(&mut temp, f.size, &f.md5, run).with_context(|| format!("校验失败 {}", f.name))?;
    if new_only {
        run.check()?;
        disk::child(root, &f.name)?;
        temp.persist_noclobber(&dest)
            .map_err(|e| e.error)
            .context("语音目标已存在或无法写入")?;
    } else {
        disk::publish(temp, &dest, run)?;
    }
    disk::remove(&partial)
}

pub fn install(
    root: &Path,
    game: &Game,
    sel: &Selection,
    local: &str,
    build: Option<Value>,
    run: &Run,
) -> Result<usize> {
    let build = match build {
        Some(build) => build,
        None => game.build(run, false, false, None)?,
    };
    let files = catalog(run, game, sel, false, &build)?;
    let mut index = Index::new();
    let mut obsolete = Vec::new();
    let mut cleanup = vec![];
    let mut names = HashSet::new();
    for item in &files {
        let f = &item.file;
        let dest = disk::child(root, f.name.trim_end_matches(['/', '\\']))?;
        if f.kind == 64 {
            fs::create_dir_all(dest)?;
        }
        names.insert(key(&f.name));
    }
    let latest = game.latest()?;
    let repair = local == latest;
    // 仅下载补丁时原安装仍可用。开始合并或校验前，先将目标版本写入安装目录。
    let plan = if !local.is_empty() && !repair && game.has_patch(false, local) {
        let plan = patches(run, game, sel, local, false)?;
        cleanup = Preload::diffs(root, &plan)?.download(run)?;
        Some(plan)
    } else {
        None
    };
    if !local.is_empty() {
        disk::commit(&root.join(install_state::UPDATE), latest.as_bytes(), run)?;
    }
    if !local.is_empty() && !repair {
        if let Some(plan) = plan {
            run.step("Patching", plan.changes.iter().map(|p| p.size).sum())?;
            for item in &plan.changes {
                run.check()?;
                if names.contains(&key(&item.name)) {
                    // 增量基线损坏或格式不支持时，在校验阶段仅补齐缺失的分块。
                    if patch(root, item, run).is_err() {
                        run.check()?;
                    }
                    if !item.diff.old.is_empty() {
                        obsolete.push(sophon::Deleted {
                            name: item.diff.old.clone(),
                            md5: item.diff.old_md5.clone(),
                            size: item.diff.old_size,
                        })
                    }
                }
                run.advance(item.size)?;
            }
            obsolete.extend(plan.remove);
        } else if let Ok(old) = game.build(run, false, false, Some(local)) {
            for item in catalog(run, game, sel, false, &old)? {
                let f = item.file;
                if f.kind == 64 {
                    continue;
                }
                let path = Arc::new(disk::child(root, &f.name)?);
                if path.is_file() {
                    for c in f.chunks {
                        index.entry(c.id).or_insert((path.clone(), c.offset));
                    }
                    obsolete.push(sophon::Deleted {
                        name: f.name,
                        size: f.size,
                        md5: f.md5,
                    });
                }
            }
        }
    }
    let mut jobs = vec![];
    if local.is_empty() {
        jobs.extend(files.iter().filter(|item| item.file.kind != 64));
    } else {
        run.step("Verifying", files.iter().map(|t| t.file.size).sum())?;
        for item in &files {
            let f = &item.file;
            if f.kind == 64 {
                continue;
            }
            let path = disk::child(root, &f.name)?;
            if !disk::matches(&path, f.size, &f.md5, run)? {
                jobs.push(item);
            }
            run.advance(f.size)?;
        }
    }
    // 先分派大文件，避免所有小文件完成后只剩单个工作线程处理超大资源。
    jobs.sort_unstable_by_key(|item| std::cmp::Reverse(item.file.size));
    // 同哈希的小文件仍可能位于不同目录。每个目标路径只有一个写入者。
    let total = jobs
        .iter()
        .flat_map(|j| &j.file.chunks)
        .map(|c| c.compressed)
        .sum();
    run.step("Downloading", total)?;
    run.parallel(&jobs, |item| {
        let f = &item.file;
        if local.is_empty() && disk::matches(&disk::child(root, &f.name)?, f.size, &f.md5, run)? {
            return run.advance(f.chunks.iter().map(|c| c.compressed).sum());
        }
        transfer(root, item, &index, run, false)
    })?;
    run.step("Cleaning", 0)?;
    for d in obsolete {
        if !names.contains(&key(&d.name))
            && !sel.skip.contains(&d.name)
            && sophon::valid_hash(&d.md5)
        {
            let path = disk::child(root, &d.name)?;
            if disk::matches(&path, d.size, &d.md5, run)? {
                disk::remove(&path)?
            }
        }
    }
    if !repair && root.join("chunk").is_dir() {
        for c in files.iter().flat_map(|f| &f.file.chunks) {
            let path = cache(root, "chunk", &c.id)?;
            if disk::matches(&path, c.compressed, &c.packed_md5, run)? {
                disk::remove(&path)?
            }
        }
    }
    for path in cleanup {
        run.check()?;
        disk::remove(&path)?;
    }
    let _ = fs::remove_dir(root.join(".ninix-parts"));
    Ok(jobs.len())
}

#[test]
#[ignore = "联网校验五款游戏已选资源的正式清单，仅读取清单，不安装游戏"]
fn official_manifests() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    let run = Run::new(Arc::new(AtomicBool::new(false)))?;
    for biz in ["hk4e_cn", "bh3_cn", "hkrpg_cn", "hyg_cn", "nap_cn"] {
        let req = Request {
            threads: 0,
            metered: false,
            check_hot: false,
            biz: biz.to_owned(),
            audio: if biz == "bh3_cn" { 0 } else { 1 },
            op: Op::Info,
            path: root.into(),
            fresh: true,
            target: String::new(),
        };
        let game = Game::get(&run, &req, &mut disk::Ini::load(root)?, req.validate()?)?;
        let sel = Selection::read(root, &game.config, &req)?;
        let build = game.build(&run, false, false, None)?;
        let files = catalog(&run, &game, &sel, false, &build).context(biz)?;
        ensure!(
            files
                .iter()
                .any(|x| x.file.name.eq_ignore_ascii_case(req.validate().unwrap())),
            "清单缺少游戏主程序 {biz}"
        );
        for f in &files {
            disk::child(root, f.file.name.trim_end_matches(['/', '\\']))
                .with_context(|| format!("{} {}", biz, f.file.name))?;
        }
        eprintln!("{} {} files", biz, files.len());
        if let Some(tag) = game.branch(false)["diff_tags"][0].as_str() {
            let plan = patches(&run, &game, &sel, tag, false)?;
            ensure!(!plan.changes.is_empty(), "增量清单为空 {biz}");
            eprintln!("{} {} patches", biz, plan.changes.len());
        }
    }
    assert_eq!(root.read_dir()?.count(), 0);
    Ok(())
}
