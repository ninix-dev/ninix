//! 由 HoYoPlay 正式目录解析产品及分支。任何版本或渠道变化都要求重新确认。
use super::*;
use serde_json::Value;
use std::{collections::HashSet, fs, path::Path};

pub fn text<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .filter(|s| !s.is_empty())
        .with_context(|| format!("官方清单缺少 {k}"))
}
pub fn number(v: &Value, k: &str) -> Result<u64> {
    v[k].as_u64()
        .or_else(|| v[k].as_str()?.parse().ok())
        .with_context(|| format!("清单数值无效 {k}"))
}
pub fn array<'a>(v: &'a Value, k: &str) -> Result<&'a [Value]> {
    v[k].as_array()
        .map(Vec::as_slice)
        .with_context(|| format!("官方清单缺少 {k}"))
}
pub fn version(s: &str) -> Result<[u32; 4]> {
    let mut v = [0; 4];
    let n = s.split('.').count();
    ensure!((2..=4).contains(&n), "版本格式无效");
    for (target, part) in v.iter_mut().zip(s.split('.')) {
        ensure!(part.bytes().all(|b| b.is_ascii_digit()), "版本格式无效");
        *target = part.parse().context("版本格式无效")?;
    }
    Ok(v)
}

fn fetch(run: &Run, url: &str, post: bool) -> Result<Value> {
    let mut value = run.retry(|| run.json(url, post))?;
    ensure!(
        value["retcode"] == 0 && value["data"].is_object(),
        "游戏服务器未返回可用清单 {}",
        value["retcode"]
    );
    Ok(value["data"].take())
}
pub struct Game {
    pub global: bool,
    id: String,
    pub config: Value,
    branches: Value,
}
impl Game {
    fn list(run: &Run, global: bool, api: &str, channel: bool) -> Result<Value> {
        let (host, id) = if global {
            ("sg-hyp-api.hoyoverse.com", "VYTpXlbWo8")
        } else {
            ("hyp-api.mihoyo.com", "jGHBHlcOq1")
        };
        let extra = if channel {
            "&channel=1&sub_channel=1"
        } else {
            ""
        };
        fetch(
            run,
            &format!(
                "https://{host}/hyp/hyp-connect/api/{api}?launcher_id={id}&language=zh-cn{extra}"
            ),
            false,
        )
    }
    pub fn item(&self, run: &Run, api: &str, key: &str, channel: bool) -> Result<Option<Value>> {
        let list = Self::list(run, self.global, api, channel)?;
        Ok(array(&list, key)?
            .iter()
            .find(|v| v["game"]["id"] == self.id)
            .cloned())
    }
    pub fn get(run: &Run, r: &Request, ini: &mut disk::Ini, exe: &str) -> Result<Self> {
        let global = r.biz.ends_with("_global");
        let games = Self::list(run, global, "getGames", false)?;
        let product = array(&games, "games")?
            .iter()
            .find(|g| g["biz"] == r.biz)
            .context("官方目录中没有该游戏")?;
        ensure!(
            product["display_status"] == "LAUNCHER_GAME_DISPLAY_STATUS_AVAILABLE",
            "此游戏暂未开放客户端下载"
        );
        let mut id = text(product, "id")?.to_string();
        if r.biz == "bh3_global" {
            id = if r.fresh {
                "5TIVvvcwtM".into()
            } else {
                ini.get("game_id").to_string()
            };
            ensure!(
                !id.is_empty()
                    && array(product, "game_server_configs")?
                        .iter()
                        .any(|s| s["game_id"] == id),
                "无法确认崩坏3的海外服务器，请使用官方启动器更新"
            );
            ini.set("game_id", &id)?;
        }
        let mut game = Self {
            global,
            id,
            config: Value::Null,
            branches: Value::Null,
        };
        game.config = game
            .item(run, "getGameConfigs", "launch_configs", false)?
            .context("未获取到游戏配置")?;
        ensure!(
            game.config["game"]["biz"] == r.biz
                && text(&game.config, "exe_file_name")?.eq_ignore_ascii_case(exe)
                && game.config["default_download_mode"] == "DOWNLOAD_MODE_CHUNK",
            "暂不支持该安装包"
        );
        // 插件清单独立发布，不依赖游戏分支、语音和预下载补丁。
        if matches!(r.op, Op::PluginInfo | Op::Plugin) {
            return Ok(game);
        }
        game.branches = game
            .item(run, "getGameBranches", "game_branches", false)?
            .context("未获取到版本信息")?;
        ensure!(
            game.branches["game"]["biz"] == r.biz,
            "游戏分支与区服不匹配"
        );
        Ok(game)
    }
    pub fn branch(&self, pre: bool) -> &Value {
        &self.branches[if pre { "pre_download" } else { "main" }]
    }
    pub fn latest(&self) -> Result<&str> {
        text(self.branch(false), "tag")
    }
    pub fn pre(&self, local: &str) -> Result<&str> {
        let v = version(self.latest()?)?;
        if !local.is_empty() {
            ensure!(version(local)? <= v, "本地版本高于正式服，已禁止降级");
        }
        let pre = self.branch(true)["tag"].as_str().unwrap_or_default();
        Ok(
            if local == self.latest()? && version(pre).is_ok_and(|next| next > v) {
                pre
            } else {
                ""
            },
        )
    }
    pub fn has_patch(&self, pre: bool, local: &str) -> bool {
        self.branch(pre)["diff_tags"]
            .as_array()
            .is_some_and(|tags| tags.iter().any(|v| v == local))
    }
    pub fn build(&self, run: &Run, pre: bool, patch: bool, old: Option<&str>) -> Result<Value> {
        let branch = self.branch(pre);
        let host = if self.global {
            "sg-downloader-api.hoyoverse.com"
        } else {
            "downloader-api.mihoyo.com"
        };
        let api = if patch { "getPatchBuild" } else { "getBuild" };
        let mut url =
            url::Url::parse(&format!("https://{host}/downloader/sophon_chunk/api/{api}"))?;
        for key in ["branch", "package_id", "password"] {
            url.query_pairs_mut().append_pair(key, text(branch, key)?);
        }
        if let Some(tag) = old {
            url.query_pairs_mut().append_pair("tag", tag);
        }
        let data = fetch(run, url.as_str(), patch)?;
        ensure!(
            data["tag"] == old.unwrap_or(text(branch, "tag")?),
            "官方分块版本已变化，请重新检查"
        );
        Ok(data)
    }
}

pub(super) const AUDIO: [(&str, &str, &str); 4] = [
    ("zh-cn", "Chinese", "Chinese"),
    ("en-us", "English(US)", "English"),
    ("ja-jp", "Japanese", "Japanese"),
    ("ko-kr", "Korean", "Korean"),
];
pub fn audio_label(mask: u8) -> String {
    match mask {
        0 => "None".into(),
        15 => "All".into(),
        _ => AUDIO
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, a)| a.2)
            .collect::<Vec<_>>()
            .join(", "),
    }
}

pub struct Selection {
    pub audio: u8,
    scenario: &'static str,
    exclude: HashSet<String>,
    pub skip: HashSet<String>,
}
pub(super) fn configured(root: &Path, cfg: &Value, key: &str) -> Result<Option<PathBuf>> {
    cfg[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(|s| disk::child(root, s))
        .transpose()
}

pub fn json_lines(path: &Path, mut handle: impl FnMut(Value) -> Result<()>) -> Result<()> {
    if path.is_file() {
        let file = io::BufReader::new(fs::File::open(path)?);
        for value in serde_json::Deserializer::from_reader(file).into_iter::<Value>() {
            handle(value?)?;
        }
    }
    Ok(())
}

impl Selection {
    /// 只取选中语言新增的清单。按官方分类区分语音与本体，沿用场景和资源黑名单。
    pub fn voices<'a>(&mut self, branch: &Value, build: &'a Value) -> Result<[Vec<&'a Value>; 4]> {
        let installed = self.audio;
        self.audio = 0;
        let base = self.manifests(branch, build)?;
        ensure!(!base.is_empty(), "缺少本体清单，无法确认语音归属");
        let mut result: [Vec<&Value>; 4] = Default::default();
        let mut ids = HashSet::new();
        for (i, group) in result.iter_mut().enumerate() {
            self.audio = 1 << i;
            for m in self.manifests(branch, build)? {
                if !base.contains(&m) {
                    ensure!(ids.insert(text(m, "category_id")?), "语音包分类冲突");
                    group.push(m);
                }
            }
        }
        self.audio = installed;
        Ok(result)
    }

    pub fn read(root: &Path, cfg: &Value, r: &Request) -> Result<Self> {
        let mut sel = Self {
            audio: if r.fresh { r.audio } else { 0 },
            scenario: "CATEGORY_SCENARIO_FULL",
            exclude: HashSet::new(),
            skip: HashSet::new(),
        };
        if !r.fresh {
            if let Some(file) = configured(root, cfg, "audio_pkg_scan_dir")?
                && let Some(txt) = disk::small_text(&file)?
            {
                for (i, a) in AUDIO.iter().enumerate() {
                    if txt.contains(a.1) {
                        sel.audio |= 1 << i
                    }
                }
            }
            if cfg["enable_scenario_pkg"] == true
                && let Some(file) = configured(root, cfg, "local_scenario_config_path")?
                && let Some(txt) = disk::small_text(&file)?
                && serde_json::from_str::<Value>(&txt)?["packageType"] == "BASE"
            {
                sel.scenario = "CATEGORY_SCENARIO_BASE"
            }
            if let Some(file) = configured(root, cfg, "res_category_dir")? {
                json_lines(&file, |v| {
                    if v["is_delete"] == true {
                        sel.exclude.insert(text(&v, "category")?.to_owned());
                    }
                    Ok(())
                })?;
            }
        }
        let mut files = vec![];
        if cfg["enable_resource_blacklist"] == true
            && let Some(file) = configured(root, cfg, "blacklist_dir")?
        {
            files.push(file)
        }
        if r.biz.starts_with("hk4e_") {
            files.push(disk::child(root, "CutsceneBlockList.jsonl")?)
        }
        for file in files {
            json_lines(&file, |v| {
                if let Some(name) = v["fileName"].as_str() {
                    sel.skip.insert(name.to_owned());
                }
                Ok(())
            })?;
        }
        Ok(sel)
    }
    pub fn save_audio(&self, root: &Path, cfg: &Value, run: &Run) -> Result<()> {
        if let Some(file) = configured(root, cfg, "audio_pkg_scan_dir")? {
            let mut output = String::new();
            for (i, a) in AUDIO.iter().enumerate() {
                if self.audio & (1 << i) != 0 {
                    output.push_str(a.1);
                    output.push_str("\r\n");
                }
            }
            disk::commit(&file, output.as_bytes(), run)?;
        }
        Ok(())
    }
    pub fn save(&self, root: &Path, cfg: &Value, run: &Run) -> Result<()> {
        self.save_audio(root, cfg, run)?;
        if cfg["enable_scenario_pkg"] == true
            && let Some(file) = configured(root, cfg, "local_scenario_config_path")?
        {
            disk::commit(&file, br#"{"packageType":"FULL"}"#, run)?;
        }
        Ok(())
    }
    pub fn manifests<'a>(&self, branch: &Value, build: &'a Value) -> Result<Vec<&'a Value>> {
        let mut ids = HashSet::new();
        for cat in array(branch, "categories")? {
            let field = text(cat, "matching_field")?;
            if self.exclude.contains(field)
                || !array(cat, "scenarios")?.iter().any(|s| s == self.scenario)
            {
                continue;
            }
            if cat["type"] == "CATEGORY_TYPE_RESOURCE"
                || cat["type"] == "CATEGORY_TYPE_AUDIO"
                    && AUDIO
                        .iter()
                        .enumerate()
                        .any(|(i, a)| self.audio & (1 << i) != 0 && field.contains(a.0))
            {
                ids.insert(text(cat, "category_id")?);
            }
        }
        Ok(array(build, "manifests")?
            .iter()
            .filter(|m| m["category_id"].as_str().is_some_and(|id| ids.contains(id)))
            .collect())
    }
    pub fn size(&self, branch: &Value, build: &Value) -> Result<(u64, u64)> {
        let mut totals = (0u64, 0u64);
        for m in self.manifests(branch, build)? {
            let stats = &m["stats"];
            totals.0 = totals
                .0
                .checked_add(number(stats, "compressed_size")?)
                .context("下载大小异常")?;
            totals.1 = totals
                .1
                .checked_add(number(stats, "uncompressed_size")?)
                .context("安装大小异常")?;
        }
        ensure!(totals.0 > 0 && totals.1 > 0, "游戏清单为空");
        Ok(totals)
    }
}
