//! 重新登记已移动的主程序。只写 Ninix 的数据目录，不改游戏文件。
use super::{
    Game, Library, LibraryWrite, Options, PendingSave, executable, path_key, replace_file,
};
use crate::{catalog::hoyo_exe, vault};
use anyhow::{Context, Result, ensure};
use ninix_hoyo_sdk::catalog::LauncherGame;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub(crate) type Channels = BTreeMap<PathBuf, Channel>;
pub(crate) const CHANNELS: &str = "game-channels.json";
pub(crate) const PENDING: &str = "relocation.bin";

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct Channel {
    biz: String,
    channel: Option<String>,
    sub: Option<String>,
    server: Option<String>,
    #[serde(default)]
    pub(crate) login_supported: bool,
}

impl Channel {
    pub(crate) fn label(&self) -> &'static str {
        if self.biz.ends_with("_bilibili") {
            "B 服"
        } else if self.biz.ends_with("_global") {
            "国际服"
        } else if self.biz.ends_with("_cn") {
            "国服"
        } else {
            "其他渠道"
        }
    }

    fn matches(&self, other: &Self) -> bool {
        let same = |a: &Option<String>, b: &Option<String>| a.is_none() || b.is_none() || a == b;
        self.biz == other.biz
            && same(&self.channel, &other.channel)
            && same(&self.sub, &other.sub)
            && same(&self.server, &other.server)
    }
}

// 配置缺失时保留最近一次确认的区服，不按应用语言或文件夹名称猜测。
pub(crate) fn channel(exe: &Path) -> Result<Option<Channel>> {
    let Some(product) = hoyo_exe(exe) else {
        return Ok(None);
    };
    let path = exe.with_file_name("config.ini");
    let size = match fs::metadata(&path) {
        Ok(meta) => meta.len(),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(size <= 65536, "游戏配置文件过大");
    let data = fs::read_to_string(&path)?;
    let mut fields = BTreeMap::new();
    for line in data.trim_start_matches('\u{feff}').lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        if matches!(
            key.as_str(),
            "game_biz" | "channel" | "sub_channel" | "game_id"
        ) && !v.trim().is_empty()
        {
            ensure!(
                fields.insert(key, v.trim().to_owned()).is_none(),
                "游戏配置中有重复的区服字段"
            );
        }
    }
    let Some(biz) = fields.remove("game_biz") else {
        return Ok(None);
    };
    let prefix = product.biz(false).trim_end_matches("_cn");
    ensure!(
        biz.split_once('_').is_some_and(|(p, _)| p == prefix),
        "游戏配置与主程序不匹配"
    );
    if product == LauncherGame::Genshin {
        let overseas = exe
            .file_stem()
            .is_some_and(|s| s.eq_ignore_ascii_case("GenshinImpact"));
        ensure!(
            overseas == biz.ends_with("_global"),
            "原神主程序与区服不匹配"
        );
    }
    Ok(Some(Channel {
        biz,
        channel: fields.remove("channel"),
        sub: fields.remove("sub_channel"),
        server: fields.remove("game_id"),
        login_supported: crate::game_login::official_config(exe, &data),
    }))
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Candidate {
    pub old: PathBuf,
    pub new: PathBuf,
    pub before: Option<Channel>,
    pub after: Option<Channel>,
}

impl Candidate {
    pub fn inspect(old: PathBuf, target: &Path, known: Option<Channel>) -> Result<Self> {
        let new = executable(target)?;
        ensure!(path_key(&old) != path_key(&new), "请选择移动后的主程序");
        ensure!(
            old.file_name()
                .is_some_and(|n| new.file_name().is_some_and(|m| n.eq_ignore_ascii_case(m))),
            "请选择同名游戏主程序，不能更换游戏或区服"
        );
        ensure!(
            !super::process::running_at(&old, &new)?,
            "请先退出游戏再重新定位"
        );
        let before = channel(&old)?.or(known);
        let after = channel(&new)?;
        if let Some(previous) = &before {
            let next = after
                .as_ref()
                .context("无法核对新区服，请检查目标目录的 config.ini")?;
            ensure!(
                previous.matches(next),
                "区服或渠道不一致，请将另一份安装单独添加"
            );
        }
        Ok(Self {
            old,
            new,
            before,
            after,
        })
    }
}

impl Library {
    pub(crate) fn check_location(&self, old: &Path, target: Option<&Path>) -> Result<usize> {
        let i = self
            .data
            .games
            .iter()
            .position(|g| g.path == old)
            .context("原游戏已移除，请重新选择")?;
        ensure!(
            !self.starting(i) && !self.running(i),
            "请先退出游戏再重新定位"
        );
        if let Some(new) = target {
            ensure!(
                !self
                    .data
                    .games
                    .iter()
                    .any(|g| path_key(&g.path) == path_key(new)),
                "该主程序已在游戏库中"
            );
        }
        Ok(i)
    }

    /// 返回提交后需要重试的清理错误。此时不能再回滚已经提交的数据库。
    pub(crate) fn relocate(&mut self, candidate: &Candidate) -> Result<Option<anyhow::Error>> {
        let old = &candidate.old;
        let new = &candidate.new;
        let i = self.check_location(old, Some(new))?;
        self.save()?; // 等待队列里较早的计时记录入库。
        recover(&self.dir, &self.data.games)?;
        let cover = self.data.games[i]
            .cover
            .as_ref()
            .map(|p| moved_path(p, old, new));
        let change = Change::prepare(&self.dir, old, new)?;
        let commit = (|| -> Result<()> {
            change.stage(&self.dir)?;
            let (done, pending) = async_channel::bounded(1);
            self.writes
                .send(LibraryWrite::Relocate {
                    old: old.clone(),
                    new: new.clone(),
                    cover: cover.clone(),
                    done,
                })
                .map_err(|_| anyhow::anyhow!("游戏库保存线程已停止"))?;
            PendingSave(pending).wait_blocking()
        })();
        if let Err(e) = commit {
            change
                .finish(&self.dir, false)
                .context("未能还原设置，重启后将继续恢复")?;
            return Err(e);
        }
        self.data.games[i].path = new.clone();
        self.data.games[i].cover = cover;
        Ok(change.finish(&self.dir, true).err())
    }
}

// 位于原安装目录内的相册和封面跟随游戏，外部路径保留。自定义启动程序始终保留用户选择的绝对路径。
fn moved_path(p: &Path, old: &Path, new: &Path) -> PathBuf {
    let (Some(from), Some(to)) = (
        crate::catalog::install_root(old),
        crate::catalog::install_root(new),
    ) else {
        return p.into();
    };
    if from.parent().is_none() {
        return p.into();
    }
    if path_key(p).starts_with(path_key(from)) {
        to.join(
            p.components()
                .skip(from.components().count())
                .collect::<PathBuf>(),
        )
    } else {
        p.into()
    }
}

#[derive(Serialize, Deserialize)]
struct Change {
    old: PathBuf,
    new: PathBuf,
    mode: bool,
    #[serde(default)]
    hot: bool,
    #[serde(default)]
    updates: bool,
    folders: bool,
    launch: bool,
}

// 每个文件先同时保留新旧键。以 SQLite 已提交的路径决定重启时清理哪一侧。
impl Change {
    fn prepare(dir: &Path, old: &Path, new: &Path) -> Result<Self> {
        let mode = Mapping::read(dir, Some("modes"))?.check(old, new)?;
        let hot = Mapping::read(dir, Some("hot_update_checks"))?.check(old, new)?;
        let old_key = crate::media::game_updates::key(old);
        let new_key = crate::media::game_updates::key(new);
        let updates = old_key != new_key
            && Mapping::read(dir, Some("game_updates"))?.check(&old_key, &new_key)?;
        let folders = Mapping::read(dir, None)?.check(old, new)?;
        ensure!(
            !Options::file(dir, new).try_exists()?,
            "目标路径已有独立的启动设置，请先核对目标安装"
        );
        let launch = Options::file(dir, old).try_exists()?;
        let change = Self {
            old: old.into(),
            new: new.into(),
            mode,
            hot,
            updates,
            folders,
            launch,
        };
        vault::save(&dir.join(PENDING), &serde_json::to_vec(&change)?)?;
        Ok(change)
    }

    fn mappings(&self) -> [(Option<&'static str>, bool); 3] {
        [
            (Some("modes"), self.mode),
            (Some("hot_update_checks"), self.hot),
            (None, self.folders),
        ]
    }

    fn stage(&self, dir: &Path) -> Result<()> {
        for (section, needed) in self.mappings() {
            if needed {
                Mapping::read(dir, section)?.copy(&self.old, &self.new)?;
            }
        }
        if self.updates {
            Mapping::read(dir, Some("game_updates"))?.copy(
                &crate::media::game_updates::key(&self.old),
                &crate::media::game_updates::key(&self.new),
            )?;
        }
        if self.launch {
            Options::load(dir, &self.old)?.save(dir, &self.new)?;
        }
        Ok(())
    }

    fn finish(&self, dir: &Path, committed: bool) -> Result<()> {
        let remove = if committed { &self.old } else { &self.new };
        for (section, needed) in self.mappings() {
            if needed {
                Mapping::read(dir, section)?.remove(remove)?;
            }
        }
        if self.updates {
            Mapping::read(dir, Some("game_updates"))?
                .remove(&crate::media::game_updates::key(remove))?;
        }
        if self.launch {
            vault::clear(&Options::file(dir, remove))?;
        }
        vault::clear(&dir.join(PENDING))
    }
}

pub(super) fn recover(dir: &Path, games: &[Game]) -> Result<()> {
    let Some(bytes) = vault::load(&dir.join(PENDING))? else {
        return Ok(());
    };
    let change: Change = serde_json::from_slice(&bytes)?;
    let exists = |p: &Path| games.iter().any(|g| g.path == p);
    ensure!(
        exists(&change.old) != exists(&change.new),
        "无法确定重新定位的结果，已保留两份设置"
    );
    change.finish(dir, exists(&change.new))
}

struct Mapping {
    file: PathBuf,
    value: serde_json::Value,
    section: Option<&'static str>,
}

impl Mapping {
    fn read(dir: &Path, section: Option<&'static str>) -> Result<Self> {
        let file = dir.join(if section.is_some() {
            "settings.json"
        } else {
            "screenshot-folders.json"
        });
        let value = match fs::read(&file) {
            Ok(data) => serde_json::from_slice::<serde_json::Value>(&data)
                .context("无法读取游戏或相册设置，已保留原文件")?,
            Err(e) if e.kind() == ErrorKind::NotFound => serde_json::json!({}),
            Err(e) => return Err(e.into()),
        };
        ensure!(
            value.is_object()
                && section
                    .and_then(|key| value.get(key))
                    .is_none_or(|v| v.is_object()),
            "游戏或相册配置格式异常"
        );
        Ok(Self {
            file,
            value,
            section,
        })
    }

    fn entries(&mut self) -> &mut serde_json::Map<String, serde_json::Value> {
        let root = self.value.as_object_mut().unwrap();
        if let Some(key) = self.section {
            root.entry(key)
                .or_insert_with(|| serde_json::json!({}))
                .as_object_mut()
                .unwrap()
        } else {
            root
        }
    }

    fn check(&mut self, old: &Path, new: &Path) -> Result<bool> {
        let map = self.entries();
        ensure!(
            !map.keys().any(|k| path_key(Path::new(k)) == path_key(new)),
            "目标路径已有独立的游戏或相册设置，请先核对目标安装"
        );
        Ok(map.contains_key(&*old.to_string_lossy()))
    }

    fn copy(mut self, old: &Path, new: &Path) -> Result<()> {
        let mut value = self
            .entries()
            .get(&*old.to_string_lossy())
            .context("原安装设置已变化")?
            .clone();
        if self.section.is_none() {
            let folders: Vec<PathBuf> = serde_json::from_value(value)?;
            value = serde_json::to_value(
                folders
                    .iter()
                    .map(|p| moved_path(p, old, new))
                    .collect::<Vec<_>>(),
            )?;
        }
        self.entries()
            .insert(new.to_string_lossy().into_owned(), value);
        replace_file(&self.file, &serde_json::to_vec_pretty(&self.value)?)
    }

    fn remove(mut self, path: &Path) -> Result<()> {
        if self.entries().remove(&*path.to_string_lossy()).is_some() {
            replace_file(&self.file, &serde_json::to_vec_pretty(&self.value)?)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
