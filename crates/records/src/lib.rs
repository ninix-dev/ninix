//! 从米游社响应或本地备份生成战绩快照。此层不依赖 GPUI、Windows 目录或登录状态。
//! 在线请求使用宿主传入的传输实现，备份只走本地解析。两条路径都先校验角色再生成报告。
use anyhow::Result;
use chrono::Local;
use ninix_core::GameId;
use ninix_hoyo_sdk::{Game, records};
use std::collections::HashMap;

mod backup;
mod model;
mod parse;
mod query;

pub use backup::{BACKUP_LIMIT, Backup};
pub use model::*;
pub use query::{Query, Tab};

#[cfg(test)]
mod tests;

/// 本地游戏标识保留已有存储格式，调用 SDK 时统一转换。
pub const fn game(id: GameId) -> Game {
    match id {
        GameId::Genshin => Game::Genshin,
        GameId::StarRail => Game::StarRail,
        GameId::Zenless => Game::Zenless,
    }
}

pub const fn game_id(game: Game) -> GameId {
    match game {
        Game::Genshin => GameId::Genshin,
        Game::StarRail => GameId::StarRail,
        Game::Zenless => GameId::Zenless,
    }
}

impl From<records::Role> for Role {
    fn from(role: records::Role) -> Self {
        Self {
            id: Identity {
                game: game_id(role.game),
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

/// 查询键和角色身份随结果一起传回，避免回调按当前窗口选择的标签或角色写入。
pub struct Record {
    identity: Identity,
    query: Query,
    snapshot: Snapshot,
    avatar: Option<String>,
    names: Option<HashMap<String, String>>,
}

impl Role {
    /// 主窗口和竖版窗口都在核对会话后调用此方法。仅总览包含角色索引和头像。
    pub fn cache_record(&mut self, record: Record) -> Option<String> {
        if record.identity != self.id {
            return None;
        }
        if let Some(names) = record.names {
            self.names = names;
        }
        self.records.insert(record.query, record.snapshot);
        record.avatar
    }
}

/// 同步查询战绩。宿主应在后台调用，并在写入缓存前核对当前账号和角色。
pub fn record(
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
        game(role.game),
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
    let overview = query.tab == Tab::Overview;
    Ok(Record {
        identity: role.clone(),
        query,
        snapshot,
        avatar: if overview {
            records::role_avatar(&raw)
        } else {
            None
        },
        names: overview.then(|| records::roster(&raw)),
    })
}
