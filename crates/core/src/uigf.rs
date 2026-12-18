use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::rules::{GameId, normalize_pool};

mod export;
mod time;
pub use export::export_v4;

fn game_key(game: GameId) -> &'static str {
    match game {
        GameId::Genshin => "hk4e",
        GameId::StarRail => "hkrpg",
        GameId::Zenless => "nap",
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PullRecord {
    pub id: String,
    /// 统一后的卡池编号。例如原神的 `301` 和 `400` 共用保底，统一记为 `301`。
    pub pool: String,
    pub name: String,
    /// 分析时使用的统一星级。绝区零的 S、A、B 级分别对应 5、4、3 星，0 表示未知。
    pub rank: u8,
    pub time: String,
    pub item_type: Option<String>,
    // 接口原始字段与显示用的替代值分开保存。为兼容旧版的本地快照，允许缺少这些字段。
    pub raw_pool: Option<String>,
    pub item_id: Option<String>,
    pub gacha_id: Option<String>,
    pub count: Option<String>,
    pub raw_rank: Option<String>,
    #[serde(default)]
    pub name_is_fallback: bool,
}

impl PullRecord {
    pub fn analysis_rank(&self, game: GameId) -> u8 {
        if self.raw_rank.is_none() {
            // 旧记录保存的是接口返回的原始星级数值，分析时才转换。
            normalize_rank(game, self.rank)
        } else {
            self.rank
        }
    }

    /// 重新导入完整记录时只补齐旧记录缺失的字段，保留已知值，避免重复计数。
    fn enrich(&mut self, incoming: Self) -> bool {
        let mut changed = false;
        if self.raw_pool.is_none() && incoming.raw_pool.is_some() {
            self.pool = incoming.pool;
            self.raw_pool = incoming.raw_pool;
            changed = true;
        }
        if self.raw_rank.is_none() && incoming.raw_rank.is_some() {
            self.rank = incoming.rank;
            self.raw_rank = incoming.raw_rank;
            changed = true;
        }
        if (self.name_is_fallback || self.name == "未知物品") && !incoming.name_is_fallback {
            self.name = incoming.name;
            self.name_is_fallback = false;
            changed = true;
        }
        for (target, source) in [
            (&mut self.item_id, incoming.item_id),
            (&mut self.item_type, incoming.item_type),
            (&mut self.gacha_id, incoming.gacha_id),
            (&mut self.count, incoming.count),
        ] {
            if target.is_none() && source.is_some() {
                *target = source;
                changed = true;
            }
        }
        if changed
            && self.name_is_fallback
            && let Some(id) = &self.item_id
        {
            self.name.clone_from(id);
        }
        changed
    }
}

fn normalize_rank(game: GameId, rank: u8) -> u8 {
    match (game, rank) {
        (GameId::Zenless, 2..=4) => rank + 1,
        _ => rank,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GachaAccount {
    pub id: String,
    pub game: GameId,
    pub uid: String,
    #[serde(default)]
    pub uid_is_number: bool,
    pub timezone: Option<i32>,
    pub lang: Option<String>,
    pub records: Vec<PullRecord>,
}

impl GachaAccount {
    pub fn label(&self) -> String {
        format!("{} · {}", self.game.title(), self.uid)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MergeStats {
    pub new_accounts: usize,
    pub updated_accounts: usize,
    pub new_records: usize,
    pub duplicate_records: usize,
}

pub fn parse_file(path: &Path) -> Result<Vec<GachaAccount>> {
    normalize_accounts(parse_file_for_merge(path)?)
}

/// 读取待合并的记录，保留重复项供 `merge_accounts` 统计。直接分析请用 `parse_file`。
pub fn parse_file_for_merge(path: &Path) -> Result<Vec<GachaAccount>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("无法读取文件：{}", path.display()))?;
    parse_batch(&text)
}

/// 解析三款游戏的 UIGF v4 记录，兼容旧版 UIGF v3 和 SRGF v1.0。
pub fn parse_str(text: &str) -> Result<Vec<GachaAccount>> {
    normalize_accounts(parse_batch(text)?)
}

pub(crate) fn parse_batch(text: &str) -> Result<Vec<GachaAccount>> {
    let text = text.trim_start_matches('\u{feff}');
    let root: Value = serde_json::from_str(text).context("文件不是有效的 JSON")?;
    parse_document_for_merge(&root)
}

/// 复用已解析的 JSON，避免对含多种记录的文件重复解码。
pub fn parse_document_for_merge(root: &Value) -> Result<Vec<GachaAccount>> {
    let object = root
        .as_object()
        .context("UIGF 文件的顶层必须是 JSON 对象")?;

    let is_v4 = ["hk4e", "hkrpg", "nap", "hk4e_ugc"]
        .iter()
        .any(|key| object.contains_key(*key));

    if is_v4 {
        parse_v4(object)
    } else if object.contains_key("info") && object.contains_key("list") {
        parse_legacy(object)
    } else {
        bail!("无法识别的 UIGF 文件：需要 hk4e / hkrpg / nap 或 info + list 字段");
    }
}

fn parse_v4(object: &Map<String, Value>) -> Result<Vec<GachaAccount>> {
    let mut accounts = Vec::new();
    for game in GameId::ALL {
        let key = game_key(game);
        let Some(value) = object.get(key) else {
            continue;
        };
        let entries = value
            .as_array()
            .with_context(|| format!("{key} 字段应为数组"))?;
        for (index, entry) in entries.iter().enumerate() {
            accounts.push(
                parse_account(game, entry)
                    .with_context(|| format!("{key} 第 {} 个账号", index + 1))?,
            );
        }
    }

    if accounts.is_empty() {
        if object.contains_key("hk4e_ugc") {
            bail!("当前版本暂不支持「千星奇域」(hk4e_ugc) 抽卡记录");
        }
        bail!("没有找到原神、星穹铁道或绝区零的抽卡记录");
    }

    Ok(accounts)
}

/// 解析单个 UIGF v4 账号，也可直接处理 SDK 在内存中组装的记录。
pub fn parse_account(game: GameId, entry: &Value) -> Result<GachaAccount> {
    let uid = field_string(entry, "uid").context("账号缺少 uid")?;
    let list = entry
        .get("list")
        .and_then(Value::as_array)
        .context("账号缺少 list")?;
    let records = parse_records(game, &uid, list)?;
    Ok(GachaAccount {
        id: format!("{}:{uid}", game.key()),
        game,
        uid,
        uid_is_number: entry["uid"].is_number(),
        timezone: field_i32(entry, "timezone"),
        lang: field_string(entry, "lang"),
        records,
    })
}

fn parse_legacy(object: &Map<String, Value>) -> Result<Vec<GachaAccount>> {
    let info = object
        .get("info")
        .and_then(Value::as_object)
        .context("info 字段应为对象")?;
    let list = object
        .get("list")
        .and_then(Value::as_array)
        .context("list 字段应为数组")?;

    let game = if info.contains_key("srgf_version") {
        GameId::StarRail
    } else if info.contains_key("uigf_version") {
        GameId::Genshin
    } else {
        infer_legacy_game(list)
    };

    let value = Value::Object(info.clone());
    let uid = field_string(&value, "uid").context("旧版抽卡记录缺少有效的 info.uid")?;
    let timezone = field_i32(&value, "timezone").or_else(|| field_i32(&value, "region_time_zone"));
    let lang = field_string(&value, "lang");
    let records = parse_records(game, &uid, list)?;

    Ok(vec![GachaAccount {
        id: format!("{}:{uid}", game.key()),
        game,
        uid,
        uid_is_number: value["uid"].is_number(),
        timezone,
        lang,
        records,
    }])
}

fn infer_legacy_game(list: &[Value]) -> GameId {
    let has_star_rail_only_pool = list.iter().any(|record| {
        matches!(
            field_string(record, "gacha_type").as_deref(),
            Some("11" | "12" | "21" | "22")
        )
    });
    if has_star_rail_only_pool {
        GameId::StarRail
    } else {
        GameId::Genshin
    }
}

fn parse_records(game: GameId, uid: &str, list: &[Value]) -> Result<Vec<PullRecord>> {
    let mut records = Vec::with_capacity(list.len());

    for (index, record) in list.iter().enumerate() {
        if !record["uid"].is_null() && field_string(record, "uid").as_deref() != Some(uid) {
            bail!("第 {} 条记录与账号 UID 不一致", index + 1);
        }
        let id = field_string(record, "id")
            .with_context(|| format!("第 {} 条记录缺少 id", index + 1))?;
        let time = field_string(record, "time")
            .with_context(|| format!("第 {} 条记录缺少 time", index + 1))?;
        let item_id = field_string(record, "item_id");
        let name = field_string(record, "name").or_else(|| field_string(record, "item_name"));
        let name_is_fallback = name.is_none();
        let name = name
            .or_else(|| item_id.clone())
            .unwrap_or_else(|| "未知物品".into());

        let raw_pool = field_string(record, "gacha_type");
        let source = raw_pool
            .clone()
            .or_else(|| field_string(record, "uigf_gacha_type"))
            .with_context(|| format!("第 {} 条记录缺少 gacha_type", index + 1))?;
        let pool = normalize_pool(game, &source).to_owned();
        let raw_rank = field_string(record, "rank_type");
        let rank = match (game, raw_rank.as_deref()) {
            (GameId::Zenless, Some("S" | "s")) => 5,
            (GameId::Zenless, Some("A" | "a")) => 4,
            (GameId::Zenless, Some("B" | "b")) => 3,
            (_, rank) => {
                normalize_rank(game, rank.and_then(|value| value.parse().ok()).unwrap_or(0))
            }
        };

        records.push(PullRecord {
            id,
            pool,
            name,
            rank,
            time,
            item_type: field_string(record, "item_type"),
            raw_pool,
            item_id,
            gacha_id: field_string(record, "gacha_id"),
            count: field_string(record, "count"),
            raw_rank,
            name_is_fallback,
        });
    }

    Ok(records)
}

fn normalize_accounts(accounts: Vec<GachaAccount>) -> Result<Vec<GachaAccount>> {
    let mut merged: Vec<GachaAccount> = Vec::new();
    merge_accounts(&mut merged, accounts);
    if merged.is_empty() {
        bail!("抽卡记录为空");
    }
    Ok(merged)
}

/// 将导入的账号合并到现有列表，同一账号内按 UIGF 记录 ID 去重。
pub fn merge_accounts(existing: &mut Vec<GachaAccount>, incoming: Vec<GachaAccount>) -> MergeStats {
    let mut stats = MergeStats::default();
    let original_len = existing.len();
    let mut updated = HashSet::new();
    // 旧快照中的显示 ID 可能已过时。用游戏和 UID 共同识别账号，以免合并不同游戏中 UID 相同的记录。
    let mut index: HashMap<_, usize> = existing
        .iter()
        .enumerate()
        .map(|(ix, account)| ((account.game, account.uid.clone()), ix))
        .collect();

    for mut account in incoming {
        let records = std::mem::take(&mut account.records);
        let source_tz = account.timezone;
        let lang = account.lang.clone();
        let ix = *index
            .entry((account.game, account.uid.clone()))
            .or_insert_with(|| {
                stats.new_accounts += 1;
                existing.push(account);
                existing.len() - 1
            });
        let target = &mut existing[ix];
        let mut changed = false;
        if target.lang.is_none() && lang.is_some() {
            target.lang = lang;
            changed = true;
        }
        // 只有所有旧记录都能在导入数据中匹配到相同的 ID 和时间，才能据此补全时区。
        if target.timezone.is_none() && source_tz.is_some() {
            let known: HashSet<_> = records.iter().map(|row| (&row.id, &row.time)).collect();
            if target
                .records
                .iter()
                .all(|row| known.contains(&(&row.id, &row.time)))
            {
                target.timezone = source_tz;
                changed = true;
            }
        }
        let target_tz = target.timezone;
        let mut ids: HashMap<_, _> = target
            .records
            .iter()
            .enumerate()
            .map(|(i, row)| (row.id.clone(), i))
            .collect();
        let before = target.records.len();
        for mut row in records {
            if let Some(&i) = ids.get(&row.id) {
                stats.duplicate_records += 1;
                changed |= target.records[i].enrich(row);
                continue;
            }
            if let Some(to) = target_tz
                && source_tz != Some(to)
            {
                if let Some(local) = source_tz.and_then(|from| time::rebase(&row.time, from, to)) {
                    row.time = local;
                } else {
                    // 时间换算失败时清空时区，避免导出时误标为同一时区。
                    target.timezone = None;
                }
            }
            ids.insert(row.id.clone(), target.records.len());
            target.records.push(row);
        }
        if target.records.len() != before {
            stats.new_records += target.records.len() - before;
            target.records.sort_by(record_order);
            changed = true;
        }
        if changed && ix < original_len {
            updated.insert(ix);
        }
    }

    stats.updated_accounts = updated.len();
    existing.sort_by(|left, right| left.id.cmp(&right.id));
    stats
}

pub fn record_order(left: &PullRecord, right: &PullRecord) -> std::cmp::Ordering {
    left.time
        .cmp(&right.time)
        .then_with(|| compare_ids(&left.id, &right.id))
}

fn compare_ids(left: &str, right: &str) -> std::cmp::Ordering {
    match (left.parse::<u128>(), right.parse::<u128>()) {
        (Ok(left), Ok(right)) => left.cmp(&right),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        (Err(_), Err(_)) => left.cmp(right),
    }
}

fn field_string(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(value_to_string)
        .filter(|text| !text.trim().is_empty())
}

fn field_i32(value: &Value, key: &str) -> Option<i32> {
    let value = value.get(key)?;
    value
        .as_i64()
        .and_then(|value| i32::try_from(value).ok())
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
}

fn value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => Some(value.clone()),
        Value::Number(value) if value.is_i64() || value.is_u64() => Some(value.to_string()),
        _ => None,
    }
}
