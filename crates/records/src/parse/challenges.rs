use super::{
    combat::{date, period},
    *,
};

pub(super) fn universe(data: &Value, names: &Names) -> Vec<Report> {
    let mut reports = vec![universe_period(
        &data["basic_info"],
        &data["current_record"],
        names,
    )];
    if data["last_record"].is_object() {
        reports.push(universe_period(
            &data["basic_info"],
            &data["last_record"],
            names,
        ));
    }
    reports
}

fn universe_period(info: &Value, record: &Value, names: &Names) -> Report {
    let basic = &record["basic"];
    let mut report = Report {
        caption: period(basic),
        ..Default::default()
    };
    report.metric("通关次数", string(&basic["finish_cnt"]));
    report.metric("解锁祝福", string(&info["unlocked_buff_num"]));
    report.metric("解锁奇物", string(&info["unlocked_miracle_num"]));
    report.metric("能力树强化", string(&info["unlocked_skill_points"]));
    let runs = list(&record["records"]);
    if record["has_data"] == false || runs.is_empty() {
        report.empty = Some("这一期暂无模拟宇宙通关明细。");
        return report;
    }
    for run in runs.iter().take(32) {
        let mut world = string(&run["name"]);
        if world.is_empty()
            && let Some(n) = number(&run["progress"])
        {
            world = format!("第 {n} 世界");
        }
        let title = join([
            world,
            number(&run["difficulty"]).map_or(String::new(), |n| format!("难度 {n}")),
            date(&run["finish_time"]).unwrap_or_default(),
        ]);
        let mut group = Group::new(&title);
        group.add(
            "出战",
            team(&run["final_lineup"], names),
            suffix(&run["score"], " 分"),
        );
        let cached = team(&run["cached_avatars"], names);
        if !cached.is_empty() {
            group.add("缓存角色", cached, "");
        }
        let paths = join(list(&run["base_type_list"]).iter().take(16).map(|path| {
            format!("{} {}", string(&path["name"]), string(&path["cnt"]))
                .trim()
                .to_owned()
        }));
        if !paths.is_empty() {
            group.add("祝福", paths, "");
        }
        report.group(group);
        let mut items = Group::new(title);
        for category in list(&run["buffs"]).iter().take(16) {
            let path = string(&category["base_type"]["name"]);
            for buff in list(&category["items"]).iter().take(32) {
                let upgraded = if buff["is_evoluted"] == true {
                    "已强化"
                } else {
                    ""
                };
                items.add(&path, string(&buff["name"]), upgraded);
            }
        }
        for item in list(&run["miracles"]).iter().take(64) {
            items.add("奇物", string(&item["name"]), "");
        }
        report.detail(items);
    }
    report
}

pub(super) fn peak(data: &Value, names: &Names) -> Vec<Report> {
    let mut periods: Vec<_> = list(&data["challenge_peak_records"])
        .iter()
        .take(3)
        .collect();
    periods.sort_by_key(|entry| std::cmp::Reverse(number(&entry["group"]["group_id"])));
    if periods.is_empty() {
        return vec![Report {
            empty: Some("暂无异相仲裁战绩。"),
            ..Default::default()
        }];
    }
    // 单期响应的最佳成绩摘要可以补全本期统计，多期响应不能把同一个摘要重复算到每一期。
    let brief = if periods.len() == 1 {
        &data["challenge_peak_best_record_brief"]
    } else {
        &Value::Null
    };
    let mut reports = Vec::new();
    for entry in periods {
        let group = &entry["group"];
        let mut report = Report {
            caption: join([string(&group["game_version"]), period(group)]),
            ..Default::default()
        };
        report.metric(
            "王棋星数",
            string(first(&[&entry["boss_stars"], &brief["boss_stars"]])),
        );
        report.metric(
            "骑士星数",
            string(first(&[&entry["mob_stars"], &brief["mob_stars"]])),
        );
        report.metric(
            "挑战次数",
            string(first(&[&entry["battle_num"], &brief["total_battle_num"]])),
        );
        let boss = &entry["boss_record"];
        let info = &entry["boss_info"];
        if info.is_object() || boss.is_object() {
            let mut title = vec!["王棋".to_owned(), string(&info["name_mi18n"])];
            if boss["hard_mode"] == true {
                title.push(string(&info["hard_mode_name_mi18n"]));
            }
            report.group(peak_stage(join(title), boss, names));
        }
        let records = list(&entry["mob_records"]);
        let infos = list(&entry["mob_infos"]);
        for (i, info) in infos.iter().take(12).enumerate() {
            let title = join([string(&info["name"]), string(&info["monster_name"])]);
            let stage = if let Some(id) = number(&info["maze_id"]) {
                records
                    .iter()
                    .take(12)
                    .find(|row| number(&row["maze_id"]) == Some(id))
            } else {
                records.get(i)
            };
            report.group(peak_stage(title, stage.unwrap_or(&Value::Null), names));
        }
        if infos.is_empty() {
            for (i, stage) in records.iter().take(12).enumerate() {
                report.group(peak_stage(format!("骑士 {}", i + 1), stage, names));
            }
        }
        if entry["has_challenge_record"] == false
            || (report.groups.is_empty() && report.metrics.is_empty())
        {
            report.empty = Some("这一期还没有异相仲裁挑战记录。");
        }
        reports.push(report);
    }
    reports
}

fn peak_stage(title: String, stage: &Value, names: &Names) -> Group {
    let mut group = Group::new(title);
    if !stage.is_object() || stage["has_challenge_record"] == false {
        group.add("暂未通关", "", "");
        return group;
    }
    let stars = suffix(&stage["star_num"], " 星");
    if stage["is_fast"] == true {
        group.add("快速通关", "", stars);
    } else {
        group.add(
            "队伍",
            team(&stage["avatars"], names),
            join([suffix(&stage["round_num"], " 轮"), stars]),
        );
        if let Some(day) = date(&stage["challenge_time"]) {
            group.add("通关时间", day, "");
        }
    }
    let buff = string(&stage["buff"]["name_mi18n"]);
    if !buff.is_empty() {
        group.add("增益", buff, "");
    }
    group
}

fn rank(value: &Value) -> String {
    number(value)
        .filter(|&x| x <= 10000)
        .map_or(String::new(), |x| format!("前 {}.{:02}%", x / 100, x % 100))
}

pub(super) fn assault(data: &Value, names: &Names) -> Report {
    let mut report = Report {
        caption: period(data),
        ..Default::default()
    };
    let hard = list(&data["hard_list"]);
    if data["has_data"] == false && hard.is_empty() {
        report.empty = Some("这一期还没有危局强袭战记录。");
        return report;
    }
    report.metric("试炼总分", string(&data["total_score"]));
    report.metric("试炼星数", string(&data["total_star"]));
    report.metric("试炼排名", rank(&data["rank_percent"]));
    if !hard.is_empty() {
        let total = |field: &str| {
            hard.iter()
                .take(12)
                .filter_map(|n| number(&n[field]))
                .reduce(usize::saturating_add)
                .map(|n| n.to_string())
                .unwrap_or_default()
        };
        report.metric("绝境总分", total("score"));
        report.metric("绝境星数", total("star"));
        report.metric("绝境排名", rank(&data["hard_rank_percent"]));
    }
    for (mode, nodes) in [("试炼", list(&data["list"])), ("绝境", hard)] {
        for (index, node) in nodes.iter().take(12).enumerate() {
            let bosses = join(list(&node["boss"]).iter().take(8).map(display_name));
            let mut group = Group::new(join([
                format!("{mode} {}", index + 1),
                bosses,
                date(&node["challenge_time"]).unwrap_or_default(),
            ]));
            let mut stars = pair(&node["star"], &node["total_star"]);
            if !stars.is_empty() {
                stars.push_str(" 星");
            }
            group.add(
                "代理人",
                team(&node["avatar_list"], names),
                join([suffix(&node["score"], " 分"), stars]),
            );
            let buddy = &node["buddy"];
            if buddy.is_object() && number(&buddy["id"]) != Some(0) {
                group.add("邦布", hero(buddy, names), suffix(&buddy["level"], " 级"));
            }
            for buff in list(&node["buffer"]).iter().take(8) {
                group.add("增益", string(&buff["name"]), "");
            }
            report.group(group);
        }
    }
    if report.groups.is_empty() && report.metrics.is_empty() {
        report.empty = Some("这一期还没有危局强袭战记录。");
    }
    report
}
