use super::*;
use chrono::{DateTime, FixedOffset, NaiveDate};

pub(super) fn date(v: &Value) -> Option<String> {
    if let Some(seconds) = number(v) {
        let timestamp = DateTime::from_timestamp(seconds.try_into().ok()?, 0)?;
        return Some(
            timestamp
                .with_timezone(&FixedOffset::east_opt(8 * 3600)?)
                .format("%Y.%m.%d")
                .to_string(),
        );
    }
    let day = NaiveDate::from_ymd_opt(
        number(&v["year"])?.try_into().ok()?,
        number(&v["month"])?.try_into().ok()?,
        number(&v["day"])?.try_into().ok()?,
    )?;
    Some(day.format("%Y.%m.%d").to_string())
}

pub(super) fn period(v: &Value) -> String {
    let start = date(first(&[
        &v["start_date_time"],
        &v["start_time"],
        &v["begin_time"],
        &v["schedule_begin"],
    ]));
    let end = date(first(&[
        &v["end_date_time"],
        &v["end_time"],
        &v["schedule_end"],
    ]));
    let dates = if let (Some(start), Some(end)) = (start, end) {
        format!("{start} – {end}")
    } else {
        String::new()
    };
    join([string(first(&[&v["name"], &v["name_mi18n"]])), dates])
}

fn ranked(group: &mut Group, label: &str, item: &Value, names: &Names) {
    if !item["value"].is_null() {
        group.add(label, hero(item, names), string(&item["value"]));
    }
}

pub(super) fn abyss(data: &Value, names: &Names) -> Report {
    let mut r = Report {
        caption: period(data),
        ..Default::default()
    };
    r.metric("最深抵达", string(&data["max_floor"]));
    r.metric("渊星", string(&data["total_star"]));
    r.metric("战斗次数", string(&data["total_battle_times"]));
    r.metric("胜利次数", string(&data["total_win_times"]));
    if data["is_unlock"] == false {
        r.empty = Some("深境螺旋尚未解锁，请先在游戏内完成解锁条件。");
        return r;
    }
    let mut ranks = Group::new("角色战斗统计");
    for (field, title) in [
        ("reveal_rank", "出战次数"),
        ("defeat_rank", "击败敌人"),
        ("damage_rank", "最强一击"),
        ("take_damage_rank", "承受伤害"),
        ("normal_skill_rank", "元素战技"),
        ("energy_skill_rank", "元素爆发"),
    ] {
        for entry in list(&data[field]).iter().take(10) {
            ranked(&mut ranks, title, entry, names);
        }
    }
    r.group(ranks);
    let mut floors = Group::new("通关楼层");
    for floor in list(&data["floors"]).iter().rev().take(20) {
        let floor_name = format!("第 {} 层", string(&floor["index"]));
        floors.add(
            &floor_name,
            "渊星",
            pair(&floor["star"], &floor["max_star"]),
        );
        for room in list(&floor["levels"]).iter().take(10) {
            let mut lineup = Group::new(format!(
                "{floor_name}  ·  第 {} 间     {} 星",
                string(&room["index"]),
                pair(&room["star"], &room["max_star"])
            ));
            for battle in list(&room["battles"]).iter().take(2) {
                let top = number(&battle["index"]) == Some(1);
                let foes = if top {
                    &room["top_half_floor_monster"]
                } else {
                    &room["bottom_half_floor_monster"]
                };
                lineup.add(
                    if top { "上半" } else { "下半" },
                    team(&battle["avatars"], names),
                    "",
                );
                if !list(foes).is_empty() {
                    lineup.add("敌人", team(foes, names), "");
                }
            }
            r.detail(lineup);
        }
    }
    r.group(floors);
    if r.groups.is_empty() && number(&data["total_battle_times"]) == Some(0) {
        r.empty = Some("本期还没有深境螺旋挑战记录，可查看另一周期。");
    }
    r
}

pub(super) fn bundled(tab: Tab, item: &Value, names: &Names) -> Report {
    let caption = period(&item["schedule"]);
    if tab == Tab::Theater {
        let mut r = theater(item, names);
        r.caption = caption;
        return r;
    }
    let mut single = onslaught(&item["single"], names);
    let mut multi = onslaught(&item["mp"], names);
    multi.caption = caption.clone();
    single.caption = caption;
    single.multiplayer = Some(Box::new(multi));
    single
}

fn theater(item: &Value, names: &Names) -> Report {
    let mut r = Report::default();
    if item["has_data"] == false {
        r.empty = Some("本期还没有演出记录，完成演出后再来查看。");
        return r;
    }
    let stat = &item["stat"];
    let detail = &item["detail"];
    let fight = &detail["fight_statisic"];
    let difficulty = number(&stat["difficulty_id"]);
    let (title, limit) = match difficulty {
        Some(1) => ("轻简", Some(3)),
        Some(2) => ("普通", Some(6)),
        Some(3) => ("困难", Some(8)),
        Some(4) => ("卓越", Some(10)),
        Some(5) => ("月谕", Some(12)),
        _ => ("", None),
    };
    r.metric("演出难度", title);
    let rounds = number(&stat["max_round_id"])
        .map(|n| n.saturating_add(number(&stat["tarot_finished_cnt"]).unwrap_or(0)));
    r.progress("抵达幕数", rounds, limit);
    let medals = list(&stat["get_medal_round_list"]);
    let count = if medals.is_empty() {
        number(&stat["medal_num"])
    } else {
        Some(medals.iter().filter(|v| number(v) == Some(1)).count())
    };
    r.progress("明星挑战星章", count, limit);
    r.metric("幻剧之花", string(&stat["coin_num"]));
    let mut honors = Group::new("演出记录");
    for (field, label) in [
        ("avatar_bonus_num", "场外声援"),
        ("rent_cnt", "助演支援"),
        ("tarot_finished_cnt", "圣牌挑战"),
    ] {
        if stat[field].is_number() {
            honors.add(label, "", suffix(&stat[field], " 次"));
        }
    }
    if fight["is_show_battle_stats"] != false {
        for (field, label) in [
            ("max_defeat_avatar", "击败最多敌人"),
            ("max_damage_avatar", "最高伤害"),
            ("max_take_damage_avatar", "承受伤害"),
        ] {
            ranked(&mut honors, label, &fight[field], names);
        }
        if !fight["total_use_time"].is_null() {
            honors.add("演出总时长", "", suffix(&fight["total_use_time"], " 秒"));
        }
    }
    r.group(honors);
    let mut backups = Group::new("候选角色");
    for entry in list(&detail["backup_avatars"]).iter().take(80) {
        backups.add(
            hero(entry, names),
            string(&entry["element"]),
            suffix(&entry["level"], " 级"),
        );
    }
    r.group(backups);
    for act in list(&detail["rounds_data"]).iter().take(20) {
        let title = if act["is_tarot"] == true {
            format!("圣牌挑战 {}", string(&act["tarot_serial_no"]))
        } else {
            format!("第 {} 幕", string(&act["round_id"]))
        };
        let mut group = Group::new(title);
        let medal = if act["is_get_medal"] == true || number(&act["is_get_medal"]) == Some(1) {
            "获得星章"
        } else {
            ""
        };
        group.add("出战", team(&act["avatars"], names), medal);
        if !list(&act["enemies"]).is_empty() {
            group.add("敌人", team(&act["enemies"], names), "");
        }
        let perks = join(list(&act["buffs"]).iter().take(12).map(display_name));
        if !perks.is_empty() {
            group.add("增益", perks, "");
        }
        r.detail(group);
    }
    r
}

fn onslaught(battle: &Value, names: &Names) -> Report {
    let mut r = Report::default();
    let runs = list(&battle["challenge"]);
    if battle["has_data"] == false || (runs.is_empty() && battle["best"].is_null()) {
        r.empty = Some("当前模式没有挑战记录，请切换单人、多人或其他周期。");
        return r;
    }
    r.metric("最高难度", string(&battle["best"]["difficulty"]));
    r.metric("最佳用时", suffix(&battle["best"]["second"], " 秒"));
    let mut best = Group::new("挑战成绩");
    for run in runs.iter().take(20) {
        let title = string(first(&[&run["name"], &run["monster"]["name"]]));
        let time = suffix(&run["second"], " 秒");
        let lineup = team(&run["teams"], names);
        best.add(&title, &lineup, &time);
        let mut group = Group::new(title);
        group.add("队伍", lineup, time);
        for entry in list(&run["best_avatar"]).iter().take(10) {
            let label = match number(&entry["type"]) {
                Some(1) => "最强一击",
                Some(2) => "最高总伤害",
                _ => "伤害",
            };
            let target = avatar_id(entry);
            let name = list(&run["teams"])
                .iter()
                .find(|member| avatar_id(member) == target)
                .map_or_else(|| hero(entry, names), |member| hero(member, names));
            group.add(label, name, string(&entry["dps"]));
        }
        r.detail(group);
    }
    r.group(best);
    r
}

pub(super) fn challenge(raw: &Value, key: Query, names: &Names) -> Report {
    let data = first(&[&raw["hadal_info_v2"], &raw["hadal_info_v1"], raw]);
    let mut r = Report::default();
    let meta = list(&data["groups"])
        .get(key.period.saturating_sub(1) as usize)
        .unwrap_or(data);
    r.caption = period(meta);
    if data["has_data"] == false {
        r.empty = Some("当前周期还没有挑战记录。");
        return r;
    }
    if key.tab == Tab::Shiyu {
        let brief = &data["brief"];
        r.metric(
            "最高层数",
            string(first(&[
                &data["max_layer"],
                &brief["cur_period_zone_layer_count"],
            ])),
        );
        r.metric("得分", string(&brief["score"]));
        r.metric("评级", string(&brief["rating"]));
        r.metric("战斗用时", suffix(&brief["battle_time"], " 秒"));
        for (field, title) in [
            ("fitfh_layer_detail", "第五层"),
            ("fourth_layer_detail", "第四层"),
        ] {
            let mut group = Group::new(title);
            for entry in list(&data[field]["layer_challenge_info_list"])
                .iter()
                .take(12)
            {
                group.add(
                    string(&entry["rating"]),
                    team(&entry["avatar_list"], names),
                    suffix(&entry["battle_time"], " 秒"),
                );
            }
            r.group(group);
        }
    } else {
        r.metric("最高关卡", string(&data["max_floor"]));
        r.metric("获得星数", string(&data["star_num"]));
        r.metric("额外星数", string(&data["extra_star_num"]));
        r.metric("挑战次数", string(&data["battle_num"]));
    }
    for floor in list(&data["all_floor_detail"]).iter().take(24) {
        let title = join([
            string(first(&[&floor["name"], &floor["zone_name"]])),
            suffix(&floor["star_num"], " 星"),
            string(&floor["rating"]),
            suffix(&floor["round_num"], " 轮"),
        ]);
        let mut group = Group::new(title);
        for (field, name) in [
            ("node_1", "队伍一"),
            ("node_2", "队伍二"),
            ("node_3", "队伍三"),
        ] {
            let node = &floor[field];
            if !node.is_object() {
                continue;
            }
            group.add(
                name,
                team(&node["avatars"], names),
                join([
                    suffix(&node["score"], " 分"),
                    suffix(&node["battle_time"], " 秒"),
                ]),
            );
        }
        r.group(group);
    }
    r
}
