use super::*;

pub(super) fn report(data: &Value, names: &Names) -> Report {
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
