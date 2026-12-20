use super::{Recovery, model::*, parse};
use crate::{hoyo, net::Official};
use anyhow::{Context as _, Result, anyhow, ensure};
use chrono::Local;
use ninix_core::GameId;
use ninix_hoyo_sdk::records;
pub(super) use ninix_hoyo_sdk::records::avatar_url;
use serde_json::Value;
use std::{collections::HashMap, fs::File, io::Read, path::Path};

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

const BACKUP_LIMIT: u64 = 16 * 1024 * 1024;

pub(super) fn is_expired(error: &anyhow::Error) -> bool {
    error.downcast_ref::<records::Error>() == Some(&records::Error::Expired)
}

pub(super) fn verification_hint(error: &anyhow::Error) -> Option<(String, Recovery)> {
    use records::Error::*;
    let hint = match error.downcast_ref::<records::Error>()? {
        MissingDevice => (
            "米游社限制了查询（5003）。设备信息暂不可用，请稍后刷新，或点「验证账号」。".into(),
            Recovery::Official,
        ),
        Restricted => (
            "米游社限制了查询（5003）。可点「验证账号」查看，官网可能只显示风险提示。".into(),
            Recovery::Official,
        ),
        Verification => (
            "米游社要求安全检查。请点「验证账号」，按官网提示操作后刷新。".into(),
            Recovery::Official,
        ),
        _ => return None,
    };
    Some(hint)
}

pub(super) fn public_profile(id: &str) -> Option<(String, Option<String>)> {
    let profile = records::public_profile(&Official, id).ok()?;
    Some((profile.nickname, profile.avatar_url))
}

impl From<records::Role> for Role {
    fn from(role: records::Role) -> Self {
        Self {
            id: Identity {
                game: hoyo::game_id(role.game),
                uid: role.uid,
                region: role.region,
            },
            name: role.name,
            server: role.server,
            level: role.level,
            records: Default::default(),
            names: Default::default(),
        }
    }
}

pub(super) fn roles(cookie: &str, game: GameId) -> Result<Vec<Role>> {
    Ok(records::roles(&Official, cookie, hoyo::game(game))?
        .into_iter()
        .map(Role::from)
        .collect())
}

// 与 Starward 的 GetAllGameRolesAsync 相同，一次登录读取各游戏的绑定。
pub(super) fn all_roles(cookie: &str) -> Result<Vec<Role>> {
    std::thread::scope(|scope| {
        let requests = GameId::ALL.map(|game| scope.spawn(move || roles(cookie, game)));
        let mut list = Vec::new();
        for task in requests {
            list.extend(task.join().map_err(|_| anyhow!("读取游戏角色失败"))??);
        }
        Ok(list)
    })
}

// 只有导入本地备份时，才允许随角色列表一同载入战绩快照。
fn read_roles(value: &Value) -> Result<Vec<Role>> {
    let entries = value.as_array().ok_or(records::Error::MissingRoles)?;
    let mut roles = vec![];
    for (entry, identity) in entries.iter().zip(records::parse_roles(entries, None)?) {
        let mut role = Role::from(identity);
        let records = entry["records"]
            .as_array()
            .context("角色缺少 records 战绩数组")?;
        ensure!(
            (1..=512).contains(&records.len()),
            "每个角色需要 1 至 512 条战绩"
        );
        for item in records.iter().filter(|r| r["api"] == "index") {
            role.names = parse::roster(&item["data"]);
        }
        for item in records {
            if item.get("retcode").is_some() {
                records::check_response(item)?;
            }
            let key = import_query(role.id.game, item)?;
            let data = parse::snapshot(&role.id, key, &item["data"], &role.names)?;
            ensure!(
                role.records.insert(key, data).is_none(),
                "同一角色的战绩模块、周期或页码重复"
            );
        }
        roles.push(role);
    }
    Ok(roles)
}

fn import_query(game: GameId, item: &Value) -> Result<Query> {
    let name = item["api"].as_str().context("战绩缺少 api 字段")?;
    let detail = matches!(name, "monthDetail" | "month_detail");
    let tab = Tab::for_game(game)
        .iter()
        .copied()
        .find(|&tab| {
            let mut candidate = Query::new(tab);
            candidate.currency = u8::from(detail);
            candidate.request().api(hoyo::game(game)) == Ok(name)
        })
        .context("游戏与战绩 api 不匹配或暂不支持")?;
    let mut key = Query::new(tab);
    if tab.scheduled() {
        let schedule = item
            .get("schedule")
            .map_or(Some(1), Value::as_u64)
            .filter(|v| (1..=2).contains(v))
            .context("schedule 应为 1 或 2")?;
        key.period = schedule as u32;
    }
    if tab.monthly() {
        key.period = item
            .get("month")
            .or_else(|| item["data"].get("data_month"))
            .and_then(|v| parse::month(tab, v))
            .context("札记月份应为 1 至 12，月历和月报应为六位年月 YYYYMM")?;
        if detail {
            let kind = item.get("type").unwrap_or(&item["data"]["data_type"]);
            key.currency = parse::currency(tab, kind).context("明细 type 与游戏不匹配")?;
            key.page = item
                .get("page")
                .or_else(|| item.get("current_page"))
                .or_else(|| item["data"].get("current_page"))
                .map_or(Some(1), parse::number)
                .filter(|v| (1..=1000).contains(v))
                .context("明细 page 应为 1 至 1000")? as u16;
        }
    }
    Ok(key)
}

pub(super) fn backup(path: &Path) -> Result<Vec<Role>> {
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json")),
        "请选择战绩 JSON 文件"
    );
    let mut bytes = vec![];
    File::open(path)
        .and_then(|f| f.take(BACKUP_LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| anyhow!("读取战绩文件失败"))?;
    ensure!(
        bytes.len() as u64 <= BACKUP_LIMIT,
        "战绩文件不能超过 16 MiB"
    );
    let doc: Value = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
        .map_err(|_| anyhow!("无法解析战绩 JSON 文件"))?;
    backup_document(&doc)
}

pub(super) fn backup_document(doc: &Value) -> Result<Vec<Role>> {
    let roles = read_roles(&doc["roles"])?;
    ensure!(!roles.is_empty(), "战绩文件里没有角色");
    Ok(roles)
}

pub(super) struct Record {
    pub snapshot: Snapshot,
    pub avatar: Option<String>,
    pub names: HashMap<String, String>,
}

pub(super) fn record(
    request: &dyn ninix_hoyo_sdk::Transport,
    device: Option<&records::Device>,
    cookie: &str,
    role: &Identity,
    query: Query,
    names: &HashMap<String, String>,
) -> Result<Record> {
    let raw = records::record_with_device(
        request,
        cookie,
        hoyo::game(role.game),
        &role.uid,
        &role.region,
        query.request(),
        device,
    )?;
    let mut snapshot = parse::snapshot(role, query, &raw, names)?;
    if !query.tab.monthly() && query.tab != Tab::Notes {
        snapshot.icons = parse::battle_icons(role.game, &raw, names);
    }
    snapshot.fetched = Some(Local::now());
    let mut roster = Default::default();
    let mut icon = None;
    if query.tab == Tab::Overview {
        roster = parse::roster(&raw);
        icon = [
            &raw["cur_head_icon_url"],
            &raw["role"]["AvatarUrl"],
            &raw["role"]["avatar_url"],
            &raw["role"]["game_head_icon"],
        ]
        .into_iter()
        .filter_map(Value::as_str)
        .find_map(avatar_url);
    }
    Ok(Record {
        snapshot,
        avatar: icon,
        names: roster,
    })
}
