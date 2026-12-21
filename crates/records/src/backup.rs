//! 备份只接受和在线查询对应的游戏、模块与周期。绝不根据备份里的字段发起网络请求。
use crate::{Query, Role, Tab, parse};
use anyhow::{Context, Result, ensure};
use ninix_core::GameId;
use ninix_hoyo_sdk::records;
use serde_json::Value;

pub const BACKUP_LIMIT: u64 = 16 * 1024 * 1024;

pub struct Backup(Vec<Role>);

impl Backup {
    /// 调用方负责在读取文件时限制大小。
    pub fn parse(doc: &Value) -> Result<Self> {
        let roles = read_roles(&doc["roles"])?;
        ensure!(!roles.is_empty(), "战绩文件里没有角色");
        Ok(Self(roles))
    }

    pub fn into_roles(self) -> Vec<Role> {
        self.0
    }
}

// 只有导入本地备份时，才允许随角色列表一同载入战绩快照。
pub(super) fn read_roles(value: &Value) -> Result<Vec<Role>> {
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
            role.names = records::roster(&item["data"]);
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

pub(super) fn import_query(game: GameId, item: &Value) -> Result<Query> {
    let name = item["api"].as_str().context("战绩缺少 api 字段")?;
    let detail = matches!(name, "monthDetail" | "month_detail");
    let tab = Tab::for_game(game)
        .iter()
        .copied()
        .find(|&tab| {
            let mut candidate = Query::new(tab);
            candidate.currency = u8::from(detail);
            candidate.request().api(crate::game(game)) == Ok(name)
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
