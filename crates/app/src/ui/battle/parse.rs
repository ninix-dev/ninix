use super::model::*;
use anyhow::{Result, ensure};
use ninix_core::GameId;
use serde_json::Value;
use std::collections::HashMap;

mod challenges;
mod combat;
mod genshin;
mod income;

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

fn time_left(value: &Value) -> String {
    match number(value) {
        Some(0) => "已完成".into(),
        Some(n) if n >= 3600 => format!("{} 小时 {} 分", n / 3600, n / 60 % 60),
        Some(n) => format!("{} 分 {} 秒", n / 60, n % 60),
        None => String::new(),
    }
}

fn avatars(raw: &Value) -> &[Value] {
    list(first(&[
        &raw["avatars"],
        &raw["avatar_list"],
        &raw["avatar_info_list"],
    ]))
}

fn hero_name(item: &Value) -> String {
    string(first(&[
        &item["name"],
        &item["name_mi18n"],
        &item["full_name_mi18n"],
        &item["avatar_name"],
    ]))
}

fn id(item: &Value) -> String {
    string(first(&[&item["avatar_id"], &item["id"]]))
}

fn icon_code(value: &Value) -> Option<&str> {
    let name = value
        .as_str()?
        .split('?')
        .next()?
        .rsplit('/')
        .next()?
        .split('.')
        .next()?;
    let role = name
        .strip_prefix("UI_AvatarIcon_Side_")
        .or_else(|| name.strip_prefix("UI_AvatarIcon_"))?;
    (!role.is_empty()
        && role.len() <= 48
        && role.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
    .then_some(role)
}

pub(super) fn roster(data: &Value) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for hero in avatars(data).iter().take(512) {
        let name = hero_name(hero);
        if name.is_empty() {
            continue;
        }
        if !id(hero).is_empty() {
            out.insert(id(hero), name.clone());
        }
        if let Some(code) = icon_code(&hero["icon"]) {
            out.insert(code.into(), name);
        }
    }
    out
}

fn hero(item: &Value, names: &Names) -> String {
    let name = hero_name(item);
    if !name.is_empty() {
        return name;
    }
    let key = id(item);
    if let Some(name) = names.roster.get(&key) {
        return name.clone();
    }
    let icon = first(&[
        &item["avatar_icon"],
        &item["icon"],
        &item["avatar_side_icon"],
        &item["side_icon"],
    ]);
    let code = icon_code(icon);
    if let Some(name) = code.and_then(|c| names.roster.get(c)) {
        return name.clone();
    }
    // 总览只含展示角色，直接打开深渊时也可能完全没有总览。
    if names.game == GameId::Genshin
        && let Some(name) = genshin::name(&key)
    {
        return name.to_owned();
    }
    if let Some(code) = code {
        return code.to_owned();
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
                        let url = super::api::avatar_url(obj.get(*key)?.as_str()?)?;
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
            Tab::Overview => overview(data, names),
            Tab::Notes => notes(data, role.game, names),
            Tab::Assault => challenges::assault(data, names),
            Tab::Abyss => combat::abyss(data, names),
            _ => combat::challenge(data, key, names),
        };
        result.reports.push(report);
    }
    Ok(result)
}

fn overview(data: &Value, names: &Names) -> Report {
    let game = names.game;
    let mut report = Report::default();
    let stats = &data["stats"];
    let active = first(&[
        &stats["active_day_number"],
        &stats["active_days"],
        &stats["activeDays"],
    ]);
    report.metric("活跃天数", string(active));
    report.metric(
        "获得角色",
        string(first(&[
            &stats["avatar_number"],
            &stats["avatar_num"],
            &stats["avatarCount"],
        ])),
    );
    report.metric(
        "达成成就",
        string(first(&[
            &stats["achievement_number"],
            &stats["achievement_num"],
            &stats["achievement_count"],
            &stats["achieve_count"],
            &stats["achievementCount"],
        ])),
    );
    let mut general = Group::new("探索进度");
    let extra: &[(&str, &str)] = match game {
        GameId::Genshin => {
            report.metric("深境螺旋", string(&stats["spiral_abyss"]));
            &[
                ("解锁传送点", "way_point_number"),
                ("解锁秘境", "domain_number"),
                ("华丽宝箱", "luxurious_chest_number"),
                ("珍贵宝箱", "precious_chest_number"),
                ("精致宝箱", "exquisite_chest_number"),
                ("普通宝箱", "common_chest_number"),
                ("奇馈宝箱", "magic_chest_number"),
            ]
        }
        GameId::StarRail => {
            report.metric("宝箱", string(&stats["chest_num"]));
            &[
                ("忘却之庭", "abyss_process"),
                ("阅读物", "book_num"),
                ("光锥", "light_cone_num"),
            ]
        }
        GameId::Zenless => {
            report.metric(
                "邦布",
                string(first(&[&stats["buddy_num"], &stats["buddyCount"]])),
            );
            &[
                ("绳网等级", "interknot_level"),
                ("式舆防卫战", "abyss_process"),
                ("委托完成数", "commission_count"),
            ]
        }
    };
    for (name, field) in extra {
        let v = string(&stats[*field]);
        if !v.is_empty() {
            general.add(*name, "", v);
        }
    }
    let mut areas = Group::new("世界探索");
    for area in list(&data["world_explorations"]).iter().take(100) {
        let name = string(&area["name"]);
        let percent = number(&area["exploration_percentage"]);
        let level = number(&area["level"])
            .filter(|&x| x > 0)
            .map_or(String::new(), |lv| format!("Lv.{lv}"));
        areas.add(
            name,
            level,
            percent.map_or(String::new(), |p| format!("{:.1}%", p as f64 / 10.)),
        );
        if let Some(row) = areas.rows.last_mut() {
            row.percent = percent.map(|p| p / 10);
        }
    }
    report.group(areas);
    report.group(general);
    let mut characters = Group::new("展示角色");
    for item in avatars(data).iter().take(512) {
        let name = hero(item, names);
        let level = number(&item["level"]).map_or(String::new(), |n| format!("Lv.{n}"));
        let rank = first(&[&item["actived_constellation_num"], &item["rank"]]);
        let unit = match game {
            GameId::Genshin => " 命",
            GameId::StarRail => " 星魂",
            GameId::Zenless => " 影画",
        };
        let weapon = &item["weapon"];
        let mut gear = string(&weapon["name"]);
        if !gear.is_empty()
            && let Some(level) = number(&weapon["level"])
        {
            gear.push_str(&format!(" Lv.{level}"));
        }
        let relics = list(&item["reliquaries"])
            .iter()
            .take(5)
            .filter_map(|item| number(&item["level"]).map(|n| format!("+{n}")))
            .collect::<Vec<_>>()
            .join("  ");
        characters.add(
            name,
            join([string(&item["element"]), suffix(rank, unit), gear, relics]),
            level,
        );
    }
    report.detail(characters);
    report
}

fn notes(data: &Value, game: GameId, names: &Names) -> Report {
    let mut r = Report::default();
    let mut tasks = Group::new("今日任务与资源");
    match game {
        GameId::Genshin => {
            let daily = &data["daily_task"];
            r.progress(
                "原粹树脂",
                number(&data["current_resin"]),
                number(&data["max_resin"]),
            );
            r.progress(
                "每日委托",
                number(first(&[&daily["finished_num"], &data["finished_task_num"]])),
                number(first(&[&daily["total_num"], &data["total_task_num"]])),
            );
            r.progress(
                "洞天宝钱",
                number(&data["current_home_coin"]),
                number(&data["max_home_coin"]),
            );
            r.progress(
                "探索派遣",
                number(&data["current_expedition_num"]),
                number(&data["max_expedition_num"]),
            );
            for (name, field) in [
                ("原粹树脂", "resin_recovery_time"),
                ("洞天宝钱", "home_coin_recovery_time"),
            ] {
                if let Some(seconds) = number(&data[field]) {
                    tasks.add(
                        name,
                        "距回满",
                        if seconds == 0 {
                            "已满".into()
                        } else {
                            time_left(&data[field])
                        },
                    );
                }
            }
            if let Some(claimed) = first(&[
                &daily["is_extra_task_reward_received"],
                &data["is_extra_task_reward_received"],
            ])
            .as_bool()
            {
                tasks.add(
                    "每日委托",
                    "额外奖励",
                    if claimed { "已领取" } else { "未领取" },
                );
            }
            let stored = string(&daily["stored_attendance"]);
            if !stored.is_empty() {
                tasks.add("长效历练点", "", stored);
            }
            if data["remain_resin_discount_num"].is_number() {
                tasks.add(
                    "征讨领域",
                    "本周树脂减半剩余次数",
                    pair(
                        &data["remain_resin_discount_num"],
                        &data["resin_discount_num_limit"],
                    ),
                );
            }
            let week = &data["week_active_progress"];
            if week["unlock"] == true {
                tasks.add(
                    "每周活跃度",
                    "",
                    pair(&week["progress_current"], &week["progress_total"]),
                );
            }
            let trans = &data["transformer"];
            if trans["obtained"] == true {
                let left = &trans["recovery_time"];
                let remaining = if left["reached"] == true {
                    "可使用".into()
                } else {
                    join([
                        suffix(&left["Day"], " 天"),
                        suffix(&left["Hour"], " 小时"),
                        suffix(&left["Minute"], " 分"),
                    ])
                };
                tasks.add("参量质变仪", "", remaining);
            }
        }
        GameId::StarRail => {
            r.progress(
                "开拓力",
                number(&data["current_stamina"]),
                number(&data["max_stamina"]),
            );
            r.progress(
                "每日实训",
                number(&data["current_train_score"]),
                number(&data["max_train_score"]),
            );
            r.metric("后备开拓力", string(&data["current_reserve_stamina"]));
            r.progress(
                "委托",
                number(&data["accepted_epedition_num"]),
                number(&data["total_expedition_num"]),
            );
            if let Some(sec) = number(&data["stamina_recover_time"]) {
                tasks.add(
                    "开拓力",
                    "距回满",
                    if sec == 0 {
                        "已满".into()
                    } else {
                        time_left(&data["stamina_recover_time"])
                    },
                );
            }
            if data["weekly_cocoon_cnt"].is_number() {
                tasks.add(
                    "历战余响",
                    "剩余次数",
                    pair(&data["weekly_cocoon_cnt"], &data["weekly_cocoon_limit"]),
                );
            }
            if data["rogue_tourn_weekly_unlocked"] == true {
                tasks.add(
                    "差分宇宙",
                    "本周积分",
                    pair(
                        &data["rogue_tourn_weekly_cur"],
                        &data["rogue_tourn_weekly_max"],
                    ),
                );
            }
        }
        GameId::Zenless => {
            for (label, item) in [
                ("电量", &data["energy"]["progress"]),
                ("今日活跃度", &data["vitality"]),
            ] {
                r.progress(label, number(&item["current"]), number(&item["max"]));
            }
            let weekly = &data["weekly_task"];
            r.progress(
                "每周任务",
                number(&weekly["cur_point"]),
                number(&weekly["max_point"]),
            );
            let bounty = &data["bounty_commission"];
            r.progress("悬赏委托", number(&bounty["num"]), number(&bounty["total"]));
            let restore = &data["energy"]["restore"];
            if let Some(seconds) = number(restore) {
                tasks.add(
                    "电量",
                    "距回满",
                    if seconds == 0 {
                        "已满".into()
                    } else {
                        time_left(restore)
                    },
                );
            }
            match data["card_sign"].as_str() {
                Some("CardSignDone") => tasks.add("报刊亭", "每日刮刮卡", "已领取"),
                Some("CardSignNo") => tasks.add("报刊亭", "每日刮刮卡", "未领取"),
                _ => (),
            }
            match data["vhs_sale"]["sale_state"].as_str() {
                Some("SaleStateNo") => tasks.add("录像店", "经营状态", "未营业"),
                Some("SaleStateDoing") => tasks.add("录像店", "经营状态", "营业中"),
                Some("SaleStateDone") => tasks.add("录像店", "经营状态", "营业结束"),
                _ => (),
            }
        }
    }
    r.group(tasks);
    let mut expeditions = Group::new("派遣进度");
    for (i, item) in list(&data["expeditions"]).iter().take(40).enumerate() {
        let mut label = hero(item, names);
        if label.is_empty() {
            label = format!("派遣 {}", i + 1);
        }
        let left = first(&[&item["remained_time"], &item["remaining_time"]]);
        let complete = matches!(
            item["status"].as_str(),
            Some("Finished" | "Finish" | "ExpeditionFinished")
        ) || number(left) == Some(0);
        expeditions.add(
            label,
            if complete { "已完成" } else { "进行中" },
            if complete {
                "可领取".into()
            } else {
                time_left(left)
            },
        );
    }
    r.group(expeditions);
    let archon = &data["archon_quest_progress"];
    if game == GameId::Genshin && archon["is_open_archon_quest"] == true {
        let mut quests = Group::new("魔神任务");
        for entry in list(&archon["list"]).iter().take(60) {
            let state = match entry["status"].as_str() {
                Some("StatusFinished") => "已完成",
                Some("StatusOngoing") => "进行中",
                Some("StatusNotOpen") => "未开启",
                _ => "",
            };
            quests.add(
                string(&entry["chapter_num"]),
                string(&entry["chapter_title"]),
                state,
            );
        }
        r.group(quests);
    }
    r
}
