//! 在线战绩与离线备份共用同一条报告生成路径，先校验角色身份，再按模块分派。
use crate::{Query, Tab, model::*};
use anyhow::{Result, ensure};
use ninix_core::GameId;
use ninix_hoyo_sdk::records::{
    Avatar, avatar_id, avatar_url, avatars, display_name, notes::DailyNote,
};
use serde_json::Value;
use std::collections::HashMap;

mod challenges;
mod combat;
mod genshin;
mod income;
mod notes;
mod overview;

pub(super) use income::{currency, month};

// 挑战接口常省略角色名。战报和头像索引共用这份解析上下文。
struct Names<'a> {
    game: GameId,
    roster: &'a HashMap<String, String>,
}

pub(super) fn string(value: &Value) -> String {
    match value {
        Value::String(s) => s.trim().chars().take(120).collect(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

pub(super) fn number(value: &Value) -> Option<usize> {
    value
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .or_else(|| value.as_str()?.parse().ok())
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn first<'a>(values: &[&'a Value]) -> &'a Value {
    values
        .iter()
        .copied()
        .find(|v| !v.is_null() && v.as_str() != Some(""))
        .unwrap_or(&Value::Null)
}

fn join(values: impl IntoIterator<Item = String>) -> String {
    values
        .into_iter()
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join("   ·   ")
}

fn suffix(value: &Value, unit: &str) -> String {
    let value = string(value);
    if value.is_empty() {
        value
    } else {
        format!("{value}{unit}")
    }
}

fn pair(current: &Value, total: &Value) -> String {
    match (number(current), number(total)) {
        (Some(n), Some(max)) if max > 0 => format!("{n} / {max}"),
        (Some(n), _) => n.to_string(),
        _ => String::new(),
    }
}

fn hero(item: &Value, names: &Names) -> String {
    resolve(Avatar::parse(item), names)
}

fn resolve(avatar: Avatar, names: &Names) -> String {
    let Avatar {
        name,
        id: key,
        code,
    } = avatar;
    if !name.is_empty() {
        return name;
    }
    if let Some(name) = names.roster.get(&key) {
        return name.clone();
    }
    if let Some(name) = code.as_ref().and_then(|c| names.roster.get(c)) {
        return name.clone();
    }
    // 总览只含展示角色，直接打开深渊时也可能完全没有总览。
    if names.game == GameId::Genshin
        && let Some(name) = genshin::name(&key)
    {
        return name.to_owned();
    }
    if let Some(code) = code {
        return code;
    }
    if key.is_empty() {
        String::new()
    } else {
        format!("#{key}")
    }
}

// 挑战接口通常只返回角色编号和图标。只接受官方图片地址，不为补头像请求战绩总览。
pub(super) fn battle_icons(
    game: GameId,
    data: &Value,
    roster: &HashMap<String, String>,
) -> HashMap<String, String> {
    let names = &Names { game, roster };
    let mut pending = vec![data];
    let mut icons = HashMap::new();
    // 队伍、排名、候选和往期数据可能反复出现同一角色。优先使用队伍正面头像，
    // 避免后遍历到的侧脸或无效地址取代剧诗的 image。
    const FIELDS: [&str; 6] = [
        "role_square_url",
        "image",
        "avatar_icon",
        "icon",
        "avatar_side_icon",
        "side_icon",
    ];
    for _ in 0..16_384 {
        let Some(item) = pending.pop() else { break };
        match item {
            Value::Array(items) => pending.extend(items.iter().take(512)),
            Value::Object(obj) => {
                if (obj.contains_key("avatar_id")
                    || obj.contains_key("id")
                    || obj.contains_key("avatar_icon")
                    || obj.contains_key("avatar_type")
                    || obj.contains_key("role_square_url"))
                    && let Some((rank, url)) = FIELDS.iter().enumerate().find_map(|(rank, key)| {
                        let url = avatar_url(obj.get(*key)?.as_str()?)?;
                        let (_, ext) = url.rsplit_once('.')?;
                        ["png", "webp", "jpg", "jpeg"]
                            .iter()
                            .any(|suffix| ext.eq_ignore_ascii_case(suffix))
                            .then_some((rank, url))
                    })
                {
                    let name = hero(item, names);
                    if !name.is_empty() && icons.get(&name).is_none_or(|(old, _)| rank < *old) {
                        icons.insert(name, (rank, url));
                        if icons.len() == 256 {
                            break;
                        }
                    }
                }
                pending.extend(
                    obj.values()
                        .filter(|v| v.is_object() || v.is_array())
                        .take(128),
                );
            }
            _ => (),
        }
    }
    icons
        .into_iter()
        .map(|(name, (_, url))| (name, url))
        .collect()
}

fn team(items: &Value, names: &Names) -> String {
    join(list(items).iter().take(12).map(|entry| {
        let name = hero(entry, names);
        if let Some(lv) = number(&entry["level"]) {
            format!("{name} Lv.{lv}")
        } else {
            name
        }
    }))
}

pub(super) fn snapshot(
    role: &Identity,
    key: Query,
    data: &Value,
    roster: &HashMap<String, String>,
) -> Result<Snapshot> {
    let names = &Names {
        game: role.game,
        roster,
    };
    ensure!(data.is_object(), "战绩缺少有效的 data 对象");
    for uid in [&data["uid"], &data["game_uid"], &data["role_id"]] {
        ensure!(
            uid.is_null() || string(uid) == role.uid,
            "返回的战绩 UID 与所选角色不符"
        );
    }
    if matches!(key.tab, Tab::Universe | Tab::Peak) {
        let profile = &data["role"];
        ensure!(
            profile["role_id"].is_null() || string(&profile["role_id"]) == role.uid,
            "返回的战绩 UID 与所选角色不符"
        );
        ensure!(
            profile["server"].is_null() || string(&profile["server"]) == role.region,
            "战绩服务器与当前角色不符"
        );
    }
    let mut result = Snapshot::default();
    if key.tab.monthly() {
        return income::snapshot(data, role, key);
    } else if key.tab == Tab::Universe {
        result.reports = challenges::universe(data, names);
    } else if key.tab == Tab::Peak {
        result.reports = challenges::peak(data, names);
    } else if key.tab.bundled() {
        let mut periods = list(&data["data"]).iter().collect::<Vec<_>>();
        periods.sort_by_key(|r| std::cmp::Reverse(number(&r["schedule"]["schedule_id"])));
        for record in periods.into_iter().take(2) {
            result.reports.push(combat::bundled(key.tab, record, names));
        }
        if result.reports.is_empty() {
            let reason = if data["is_unlock"] == false {
                "尚未解锁此玩法，请先在游戏内完成解锁条件。"
            } else {
                "暂无挑战记录，参与本期挑战后可再次刷新。"
            };
            result.reports.push(Report {
                empty: Some(reason),
                ..Default::default()
            });
        }
    } else {
        let report = match key.tab {
            Tab::Overview => overview::report(data, names),
            Tab::Notes => {
                let note = DailyNote::parse(crate::game(role.game), data)?;
                result.energy_recovery = note.recovery_seconds;
                notes::report(note, names)
            }
            Tab::Assault => challenges::assault(data, names),
            Tab::Abyss => combat::abyss(data, names),
            _ => combat::challenge(data, key, names),
        };
        result.reports.push(report);
    }
    Ok(result)
}
