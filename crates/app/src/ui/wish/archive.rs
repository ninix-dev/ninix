use anyhow::{Context as _, Result, ensure};
use chrono::{NaiveDateTime, TimeDelta, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::HashMap, fs, io::ErrorKind, path::Path};

const KEY: &str = concat!("hk4e", "_ugc");
const FORMAT: &str = "%Y-%m-%d %H:%M:%S";

#[derive(Clone, Serialize, PartialEq, Eq)]
pub(super) struct Archive {
    pub uid: String,
    pub timezone: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    pub list: Vec<Ode>,
}

#[derive(Clone, Serialize, PartialEq, Eq)]
pub(super) struct Ode {
    pub id: String,
    pub time: String,
    pub schedule_id: String,
    pub item_id: String,
    pub item_name: String,
    pub item_type: String,
    pub rank_type: String,
    pub op_gacha_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_up: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
}

pub(super) fn field(value: &Value, key: &str) -> Option<String> {
    match &value[key] {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        _ => None,
    }
}

pub(super) fn language(value: &str) -> Option<String> {
    let lang = value.to_ascii_lowercase();
    matches!(
        lang.as_str(),
        "de-de"
            | "en-us"
            | "es-es"
            | "fr-fr"
            | "id-id"
            | "it-it"
            | "ja-jp"
            | "ko-kr"
            | "pt-pt"
            | "ru-ru"
            | "th-th"
            | "tr-tr"
            | "vi-vn"
            | "zh-cn"
            | "zh-tw"
    )
    .then_some(lang)
}

pub(super) fn valid_time(time: &str) -> bool {
    time.len() == 19
        && NaiveDateTime::parse_from_str(time, FORMAT)
            .is_ok_and(|date| date.format(FORMAT).to_string() == time)
}

impl Ode {
    pub(super) fn pool(&self) -> usize {
        // 活动颂愿池共用保底计数，导出时保留原始卡池编号。
        usize::from(self.op_gacha_type != "1000")
    }

    pub(super) fn rank(&self) -> usize {
        self.rank_type.parse().unwrap_or(0)
    }

    fn parse(row: &Value, uid: &str) -> Result<Self> {
        if !row["uid"].is_null() {
            ensure!(
                field(row, "uid").as_deref() == Some(uid),
                "颂愿记录与账号 UID 不一致"
            );
        }
        let digits = |key| {
            field(row, key)
                .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
                .with_context(|| format!("缺少有效的 {key}"))
        };
        let id = digits("id")?;
        ensure!(
            id.len() <= 19 && id.bytes().any(|b| b != b'0'),
            "颂愿记录 ID 无效"
        );
        let op_gacha_type = digits("op_gacha_type")?;
        ensure!(
            matches!(
                op_gacha_type.as_str(),
                "1000" | "2000" | "20011" | "20012" | "20021" | "20022"
            ),
            "无法识别颂愿池，请核对 UIGF v4.2 文件"
        );
        let rank_type = digits("rank_type")?;
        ensure!(
            matches!(rank_type.as_str(), "2" | "3" | "4" | "5"),
            "颂愿星级应为 2 至 5"
        );
        let time = field(row, "time")
            .filter(|t| valid_time(t))
            .context("颂愿时间无效")?;
        let is_up = match row["is_up"].as_bool() {
            Some(b) => Some(u8::from(b).to_string()),
            None => field(row, "is_up"),
        };
        Ok(Self {
            id,
            time,
            op_gacha_type,
            rank_type,
            is_up,
            schedule_id: digits("schedule_id")?,
            item_id: digits("item_id")?,
            item_name: field(row, "item_name").unwrap_or_default(),
            item_type: field(row, "item_type").unwrap_or_default(),
            region: field(row, "region"),
        })
    }
}

impl Archive {
    pub(super) fn parse(entry: &Value) -> Result<Self> {
        let uid = field(entry, "uid").context("颂愿账号缺少 UID")?;
        let timezone = field(entry, "timezone")
            .and_then(|v| v.parse::<i32>().ok())
            .filter(|v| (-12..=14).contains(v))
            .context("颂愿账号缺少有效的 timezone")?;
        let lang = entry["lang"].as_str().and_then(language);
        let list = entry["list"]
            .as_array()
            .context("颂愿账号缺少 list 数组")?
            .iter()
            .enumerate()
            .map(|(i, row)| {
                Ode::parse(row, &uid).with_context(|| format!("第 {} 条记录无效", i + 1))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            uid,
            timezone,
            lang,
            list,
        })
    }
}

#[derive(Default)]
pub(super) struct Stats<'a> {
    pub total: usize,
    pub counts: [usize; 6],
    pub pity: [usize; 6],
    pub history: Vec<(&'a Ode, usize)>,
    pub first: &'a str,
    pub last: &'a str,
}

impl<'a> Stats<'a> {
    pub(super) fn new(archive: &'a Archive, pool: usize, filter: usize) -> Self {
        let mut stats = Self::default();
        for item in archive.list.iter().filter(|row| row.pool() == pool) {
            if stats.total == 0 {
                stats.first = &item.time;
            }
            stats.last = &item.time;
            stats.total += 1;
            let rank = item.rank();
            stats.counts[rank] += 1;
            for pity in &mut stats.pity {
                *pity += 1;
            }
            let interval = std::mem::take(&mut stats.pity[rank]);
            if filter == 0 || filter == rank {
                stats.history.push((item, interval));
            }
        }
        stats
    }

    pub(super) fn average(&self, rank: usize) -> Option<f64> {
        (self.counts[rank] > 0)
            .then(|| (self.total - self.pity[rank]) as f64 / self.counts[rank] as f64)
    }
}

fn document(bytes: &[u8]) -> Result<Value> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    serde_json::from_slice(bytes).context("无法解析 JSON 文件")
}

pub(crate) fn has_beyond(v: &Value) -> bool {
    v[KEY].as_array().is_some_and(|a| !a.is_empty())
}

pub(crate) fn only_beyond(v: &Value) -> bool {
    has_beyond(v)
        && ["hk4e", "hkrpg", "nap"].iter().all(|key| {
            v[*key].is_null()
                || v[*key].as_array().is_some_and(|accounts| {
                    accounts
                        .iter()
                        .all(|a| a["list"].as_array().is_some_and(Vec::is_empty))
                })
        })
}

pub(super) fn parse(bytes: &[u8]) -> Result<Vec<Archive>> {
    parse_document(&document(bytes)?)
}

pub(super) fn parse_document(root: &Value) -> Result<Vec<Archive>> {
    let entries = root[KEY]
        .as_array()
        .context("未找到千星奇域颂愿，请选择含颂愿记录的 UIGF v4.2 文件")?;
    let mut result = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let archive =
            Archive::parse(entry).with_context(|| format!("第 {} 个颂愿账号无效", i + 1))?;
        if !archive.list.is_empty() {
            result.push(archive);
        }
    }
    ensure!(!result.is_empty(), "文件中没有颂愿记录");
    Ok(result)
}

pub(super) fn export(archives: &[Archive]) -> Result<Vec<u8>> {
    let doc = json!({
        "info": {
            "export_timestamp": Utc::now().timestamp(),
            "export_app": "Ninix",
            "export_app_version": env!("CARGO_PKG_VERSION"),
            "version": "v4.2"
        },
        (KEY): archives,
    });
    Ok(serde_json::to_vec_pretty(&doc)?)
}

fn merge(accounts: &mut Vec<Archive>, incoming: Vec<Archive>) -> Result<usize> {
    let mut added = 0;
    for mut source in incoming {
        let rows = std::mem::take(&mut source.list);
        let offset = source.timezone;
        let target = if let Some(target) = accounts.iter_mut().find(|a| a.uid == source.uid) {
            if target.lang.is_none() {
                target.lang = source.lang;
            }
            target
        } else {
            accounts.push_mut(source)
        };
        let mut ids: HashMap<_, _> = target
            .list
            .iter()
            .enumerate()
            .map(|(i, row)| (row.id.clone(), i))
            .collect();
        for mut item in rows {
            if let Some(&index) = ids.get(&item.id) {
                let existing = &mut target.list[index];
                if existing.item_name.is_empty() {
                    existing.item_name = item.item_name;
                }
                if existing.item_type.is_empty() {
                    existing.item_type = item.item_type;
                }
                existing.region = existing.region.take().or(item.region);
                existing.is_up = existing.is_up.take().or(item.is_up);
                continue;
            }
            if offset != target.timezone {
                let delta = TimeDelta::hours(i64::from(target.timezone - offset));
                item.time = NaiveDateTime::parse_from_str(&item.time, FORMAT)?
                    .checked_add_signed(delta)
                    .context("转换颂愿时区失败")?
                    .format(FORMAT)
                    .to_string();
                ensure!(valid_time(&item.time), "转换颂愿时区后时间超出范围");
            }
            ids.insert(item.id.clone(), target.list.len());
            target.list.push(item);
            added += 1;
        }
        target.list.sort_by(|a, b| {
            a.time
                .cmp(&b.time)
                .then_with(|| a.id.len().cmp(&b.id.len()))
                .then_with(|| a.id.cmp(&b.id))
        });
    }
    Ok(added)
}

fn read_existing(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("读取本地颂愿记录失败"),
    }
}

/// 颂愿记录单独存放，保持 v0.1 游戏库的严格格式不变。
/// 不覆盖已损坏或被外部修改的存档，写盘成功后才更新内存副本。
#[derive(Default)]
pub(super) struct Store {
    pub accounts: Vec<Archive>,
    saved: Option<Vec<u8>>,
}

impl Store {
    pub(super) fn load(path: &Path) -> Result<Self> {
        let saved = read_existing(path)?;
        let mut accounts = Vec::new();
        if let Some(bytes) = &saved {
            let rows = parse(bytes).context("本地颂愿记录损坏或不兼容，已保留原文件")?;
            merge(&mut accounts, rows)?;
        }
        Ok(Self { accounts, saved })
    }

    pub(super) fn save(&mut self, path: &Path, incoming: Vec<Archive>) -> Result<(usize, String)> {
        let uid = incoming
            .first()
            .context("没有可合并的颂愿账号")?
            .uid
            .clone();
        let total: usize = incoming.iter().map(|a| a.list.len()).sum();
        let mut accounts = self.accounts.clone();
        let added = merge(&mut accounts, incoming)?;
        let selected = accounts
            .iter()
            .position(|a| a.uid == uid)
            .context("找不到颂愿账号")?;
        ensure!(
            read_existing(path)? == self.saved,
            "本地颂愿记录已被其他程序修改，请重新打开启动器"
        );
        if accounts != self.accounts {
            let bytes = export(&accounts)?;
            crate::store::replace_file(path, &bytes).context("保存颂愿记录失败")?;
            self.accounts = accounts;
            self.saved = Some(bytes);
        }
        Ok((
            selected,
            format!("颂愿新增 {added} 抽，跳过 {} 条重复记录", total - added),
        ))
    }
}
