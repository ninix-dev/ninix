use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use ninix_core::{
    GachaAccount, GameId, MergeStats, PullRecord,
    beyond::{self, Archive, Ode},
    uigf,
};
use rusqlite::{Connection, params};

use crate::Database;

fn accounts(db: &Connection) -> Result<Vec<GachaAccount>> {
    let mut stmt = db.prepare(
        "SELECT id,game,uid,uid_is_number,timezone,lang FROM gacha_accounts ORDER BY id",
    )?;
    let mut rows = stmt.query([])?;
    let mut result = Vec::new();
    while let Some(r) = rows.next()? {
        let key: String = r.get(1)?;
        result.push(GachaAccount {
            id: r.get(0)?,
            game: GameId::ALL
                .into_iter()
                .find(|g| g.key() == key)
                .context("未知的抽卡游戏")?,
            uid: r.get(2)?,
            uid_is_number: r.get(3)?,
            timezone: r.get(4)?,
            lang: r.get(5)?,
            records: Vec::new(),
        });
    }
    Ok(result)
}

fn pulls(db: &Connection, id: &str) -> Result<Vec<PullRecord>> {
    let mut records = db.prepare_cached("SELECT id,pool,name,rank,time,item_type,raw_pool,item_id,gacha_id,count,raw_rank,name_is_fallback
        FROM gacha_records WHERE account_id=?1 ORDER BY rowid")?
        .query_map([id], |r| Ok(PullRecord {
            id:r.get(0)?, pool:r.get(1)?, name:r.get(2)?, rank:r.get(3)?, time:r.get(4)?,
            item_type:r.get(5)?, raw_pool:r.get(6)?, item_id:r.get(7)?, gacha_id:r.get(8)?,
            count:r.get(9)?, raw_rank:r.get(10)?, name_is_fallback:r.get(11)?,
        }))?.collect::<rusqlite::Result<Vec<_>>>()?;
    records.sort_by(uigf::record_order);
    Ok(records)
}

pub struct GachaUpdate {
    pub sources: Vec<(GameId, String)>,
    pub stats: MergeStats,
    pub accounts: Vec<GachaAccount>,
}

pub struct BeyondUpdate {
    pub accounts: Vec<Archive>,
    pub selected: usize,
    pub added: usize,
    pub total: usize,
}

pub struct Updates {
    pub gacha: Option<GachaUpdate>,
    pub beyond: Option<BeyondUpdate>,
}

impl Database {
    /// 首页只需要账号索引，抽卡明细在访问对应账号时再读。
    pub fn accounts(&self) -> Result<Vec<GachaAccount>> {
        let db = self.lock()?;
        accounts(&db)
    }

    pub fn pulls(&self, id: &str) -> Result<Vec<PullRecord>> {
        let db = self.lock()?;
        pulls(&db, id)
    }

    /// 授权链接可能还没确定 UID。增量翻页只需要每个账号的卡池和 ID。
    pub fn pull_ids(&self, account_id: &str) -> Result<Vec<(String, String)>> {
        let db = self.lock()?;
        Ok(db
            .prepare_cached("SELECT pool,id FROM gacha_records WHERE account_id=?1")?
            .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn beyond(&self) -> Result<Vec<Archive>> {
        let db = self.lock()?;
        read_beyond(&db)
    }

    /// 一个 UIGF 文件只提交一次，避免混合导入时只写入一部分记录。
    pub fn import(&self, regular: Vec<GachaAccount>, beyond: Vec<Archive>) -> Result<Updates> {
        let mut db = self.lock()?;
        let tx = db.transaction()?;
        let gacha = (!regular.is_empty())
            .then(|| write_gacha(&tx, regular))
            .transpose()?;
        let beyond = (!beyond.is_empty())
            .then(|| write_beyond(&tx, beyond))
            .transpose()?;
        tx.commit()?;
        Ok(Updates { gacha, beyond })
    }

    pub fn merge_gacha(&self, accounts: Vec<GachaAccount>) -> Result<GachaUpdate> {
        self.import(accounts, Vec::new())?
            .gacha
            .context("文件中没有账号")
    }

    pub fn merge_beyond(&self, accounts: Vec<Archive>) -> Result<BeyondUpdate> {
        self.import(Vec::new(), accounts)?
            .beyond
            .context("没有可合并的颂愿账号")
    }
}

fn write_gacha(tx: &Connection, incoming: Vec<GachaAccount>) -> Result<GachaUpdate> {
    let sources = incoming.iter().map(|a| (a.game, a.uid.clone())).collect();
    let mut existing = accounts(tx)?;
    let affected: HashSet<_> = incoming.iter().map(|a| &a.id).collect();
    for a in &mut existing {
        if affected.contains(&a.id) {
            a.records = pulls(tx, &a.id)?;
        }
    }
    let mut merged = existing.clone();
    let stats = uigf::merge_accounts(&mut merged, incoming);
    let mut insert = tx.prepare_cached("INSERT INTO gacha_records(account_id,id,pool,name,rank,time,item_type,raw_pool,item_id,gacha_id,count,raw_rank,name_is_fallback)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
            ON CONFLICT(account_id,id) DO UPDATE SET pool=excluded.pool,name=excluded.name,
            rank=excluded.rank,item_type=excluded.item_type,raw_pool=excluded.raw_pool,
            item_id=excluded.item_id,gacha_id=excluded.gacha_id,count=excluded.count,
            raw_rank=excluded.raw_rank,name_is_fallback=excluded.name_is_fallback")?;
    for a in &merged {
        let old = existing.iter().find(|prev| prev.id == a.id);
        if old.is_none_or(|prev| prev.lang != a.lang || prev.timezone != a.timezone) {
            tx.execute("INSERT INTO gacha_accounts(id,game,uid,uid_is_number,timezone,lang)
                    VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET timezone=excluded.timezone,lang=excluded.lang",
                    params![a.id, a.game.key(), a.uid, a.uid_is_number, a.timezone, a.lang])?;
        }
        let previous: HashMap<_, _> = old
            .into_iter()
            .flat_map(|a| &a.records)
            .map(|r| (&r.id, r))
            .collect();
        for r in &a.records {
            if previous.get(&r.id) != Some(&r) {
                insert.execute(params![
                    a.id,
                    r.id,
                    r.pool,
                    r.name,
                    r.rank,
                    r.time,
                    r.item_type,
                    r.raw_pool,
                    r.item_id,
                    r.gacha_id,
                    r.count,
                    r.raw_rank,
                    r.name_is_fallback
                ])?;
            }
        }
    }
    for a in &mut merged {
        a.records = Vec::new();
    }
    Ok(GachaUpdate {
        stats,
        accounts: merged,
        sources,
    })
}

fn read_beyond(db: &Connection) -> Result<Vec<Archive>> {
    let mut archives = db
        .prepare("SELECT uid,timezone,lang FROM beyond_accounts ORDER BY rowid")?
        .query_map([], |r| {
            Ok(Archive {
                uid: r.get(0)?,
                timezone: r.get(1)?,
                lang: r.get(2)?,
                list: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut rows = db.prepare("SELECT id,time,schedule_id,item_id,item_name,item_type,rank_type,op_gacha_type,is_up,region
            FROM beyond_records WHERE uid=?1 ORDER BY time,length(id),id")?;
    for a in &mut archives {
        a.list = rows
            .query_map([&a.uid], |r| {
                Ok(Ode {
                    id: r.get(0)?,
                    time: r.get(1)?,
                    schedule_id: r.get(2)?,
                    item_id: r.get(3)?,
                    item_name: r.get(4)?,
                    item_type: r.get(5)?,
                    rank_type: r.get(6)?,
                    op_gacha_type: r.get(7)?,
                    is_up: r.get(8)?,
                    region: r.get(9)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(archives)
}

fn write_beyond(tx: &Connection, incoming: Vec<Archive>) -> Result<BeyondUpdate> {
    let uid = incoming
        .first()
        .context("没有可合并的颂愿账号")?
        .uid
        .clone();
    let total = incoming.iter().map(|a| a.list.len()).sum();
    let current = read_beyond(tx)?;
    let mut next = current.clone();
    let added = beyond::merge(&mut next, incoming)?;
    let selected = next
        .iter()
        .position(|a| a.uid == uid)
        .context("找不到颂愿账号")?;
    let mut insert = tx.prepare_cached("INSERT INTO beyond_records(uid,id,time,schedule_id,item_id,item_name,item_type,rank_type,op_gacha_type,is_up,region)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
            ON CONFLICT(uid,id) DO UPDATE SET item_name=excluded.item_name,item_type=excluded.item_type,
            is_up=excluded.is_up,region=excluded.region")?;
    for a in &next {
        let old = current.iter().find(|prev| prev.uid == a.uid);
        if old.is_none_or(|prev| prev.lang != a.lang) {
            tx.execute(
                "INSERT INTO beyond_accounts(uid,timezone,lang) VALUES(?1,?2,?3)
                    ON CONFLICT(uid) DO UPDATE SET lang=excluded.lang",
                params![a.uid, a.timezone, a.lang],
            )?;
        }
        let previous: HashMap<_, _> = old
            .into_iter()
            .flat_map(|a| &a.list)
            .map(|r| (&r.id, r))
            .collect();
        for r in &a.list {
            if previous.get(&r.id) != Some(&r) {
                insert.execute(params![
                    a.uid,
                    r.id,
                    r.time,
                    r.schedule_id,
                    r.item_id,
                    r.item_name,
                    r.item_type,
                    r.rank_type,
                    r.op_gacha_type,
                    r.is_up,
                    r.region
                ])?;
            }
        }
    }
    Ok(BeyondUpdate {
        accounts: next,
        selected,
        added,
        total,
    })
}
