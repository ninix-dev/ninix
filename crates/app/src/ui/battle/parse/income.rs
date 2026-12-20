use super::*;
use chrono::{DateTime, FixedOffset, NaiveDate};
use ninix_hoyo_sdk::records::{MONTHLY_TYPES, valid_year_month};
use std::collections::BTreeMap;

pub(in super::super) fn month(tab: Tab, value: &Value) -> Option<u32> {
    let m = u32::try_from(number(value)?).ok()?;
    match tab {
        Tab::Diary if (1..=12).contains(&m) => Some(m),
        Tab::Calendar | Tab::Monthly if valid_year_month(m) => Some(m),
        _ => None,
    }
}

pub(in super::super) fn currency(tab: Tab, value: &Value) -> Option<u8> {
    if let Some(n) = number(value).filter(|n| (1..=tab.currencies().len()).contains(n)) {
        return Some(n as u8);
    }
    if tab != Tab::Monthly {
        return None;
    }
    MONTHLY_TYPES
        .iter()
        .position(|kind| value == *kind)
        .map(|i| i as u8 + 1)
}

pub(super) fn snapshot(data: &Value, role: &Identity, key: Query) -> Result<Snapshot> {
    ensure!(
        data["region"].is_null() || string(&data["region"]) == role.region,
        "月度收入服务器与当前角色不符"
    );
    if !data["data_month"].is_null() {
        ensure!(
            month(key.tab, &data["data_month"]).is_some_and(|m| key.period == 0 || key.period == m),
            "收入月份与请求不符"
        );
    }
    let mut result = Snapshot::default();
    for value in [&data["data_month"], &data["month"], &data["current_month"]]
        .into_iter()
        .chain(list(&data["optional_month"]).iter().rev().take(24))
    {
        if let Some(m) = month(key.tab, value)
            && !result.months.contains(&m)
        {
            result.months.push(m);
        }
    }
    let mut report = if key.currency == 0 {
        summary(data, key.tab)
    } else {
        detail(data, role, key, &mut result)?
    };
    if let Some(&m) = result.months.first()
        && key.tab != Tab::Diary
    {
        report.caption = format!("{} 年 {} 月", m / 100, m % 100);
    }
    result.reports.push(report);
    Ok(result)
}

fn action(entry: &Value) -> String {
    let name = first(&[&entry["action_name"], &entry["action"]]);
    match name.as_str() {
        Some("daily_activity_rewards") => "日常活跃奖励".into(),
        Some("growth_rewards") => "养成奖励".into(),
        Some("event_rewards") => "活动奖励".into(),
        Some("hollow_rewards") => "零号空洞奖励".into(),
        Some("shiyu_rewards") => "式舆防卫战奖励".into(),
        Some("mail_rewards") => "邮件奖励".into(),
        Some("other_rewards") => "其他奖励".into(),
        _ => string(name),
    }
}

fn entry_time(tab: Tab, value: &Value) -> String {
    if tab == Tab::Monthly
        && let Some(seconds) = number(value).and_then(|n| i64::try_from(n).ok())
        && let Some(timestamp) = DateTime::from_timestamp(seconds, 0)
        && let Some(zone) = FixedOffset::east_opt(8 * 3600)
    {
        return timestamp
            .with_timezone(&zone)
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
    }
    string(value)
}

fn detail(data: &Value, role: &Identity, key: Query, result: &mut Snapshot) -> Result<Report> {
    ensure!(
        data["current_page"].is_null() || number(&data["current_page"]) == Some(key.page.into()),
        "明细页码与请求不符"
    );
    if key.tab == Tab::Monthly && !data["data_type"].is_null() {
        ensure!(
            currency(key.tab, &data["data_type"]) == Some(key.currency),
            "明细币种与请求不符"
        );
    }
    let mut r = Report::default();
    let entries = list(&data["list"]);
    result.more = key.page < 1000
        && number(&data["total"])
            .filter(|&total| total > 0)
            .map_or(entries.len() >= 100, |total| {
                !entries.is_empty() && usize::from(key.page) * 100 < total
            });
    let unit = key
        .tab
        .currencies()
        .get(usize::from(key.currency - 1))
        .ok_or_else(|| anyhow::anyhow!("明细币种无效"))?;
    let mut history = Group::new(format!("{unit}收入明细"));
    let mut daily = BTreeMap::<NaiveDate, usize>::new();
    for entry in entries.iter().take(100) {
        ensure!(
            entry["uid"].is_null() || string(&entry["uid"]) == role.uid,
            "收入明细 UID 与所选角色不符"
        );
        let time = entry_time(key.tab, &entry["time"]);
        if let Some(date) = time
            .get(..10)
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            && let Some(value) = number(&entry["num"])
        {
            let sum = daily.entry(date).or_default();
            *sum = sum.saturating_add(value);
        }
        history.add(action(entry), time, string(&entry["num"]));
    }
    r.group(history);
    let mut days = Group::new(format!("本页每日{unit}收入"));
    for (date, sum) in daily.into_iter().rev() {
        days.add(date.format("%m-%d").to_string(), "", sum.to_string());
    }
    r.group(days);
    if entries.is_empty() {
        r.empty = Some("这一页没有收入记录，可切换月份或返回上一页。");
    }
    Ok(r)
}

fn summary(data: &Value, tab: Tab) -> Report {
    let mut r = Report::default();
    let month = &data["month_data"];
    let mut recent = Group::new(join(["每日收入".into(), string(&data["date"])]));
    if tab == Tab::Monthly {
        for (i, label) in tab.currencies().iter().enumerate() {
            if let Some(item) = list(&month["list"])
                .iter()
                .take(32)
                .find(|v| v["data_type"] == MONTHLY_TYPES[i])
            {
                r.metric(label, string(&item["count"]));
            }
        }
    } else {
        let fields = if tab == Tab::Calendar {
            [
                ("当月星琼", "前月星琼", "current_hcoin", "last_hcoin"),
                (
                    "当月星轨票",
                    "前月星轨票",
                    "current_rails_pass",
                    "last_rails_pass",
                ),
            ]
        } else {
            [
                (
                    "当月原石",
                    "前月原石",
                    "current_primogems",
                    "last_primogems",
                ),
                ("当月摩拉", "前月摩拉", "current_mora", "last_mora"),
            ]
        };
        for (label, _, current, _) in fields {
            r.metric(label, string(&month[current]));
        }
        let day = &data["day_data"];
        for (title, (_, label, now, prev)) in tab.currencies().iter().zip(fields) {
            r.metric(label, string(&month[prev]));
            if !day[now].is_null() {
                let note = if day[prev].is_null() {
                    String::new()
                } else {
                    format!("昨日 {}", string(&day[prev]))
                };
                recent.add(*title, note, string(&day[now]));
            }
        }
    }
    let mut income = Group::new(format!("{}来源", tab.currencies()[0]));
    let components = if tab == Tab::Monthly {
        "income_components"
    } else {
        "group_by"
    };
    for entry in list(&month[components]).iter().take(50) {
        let percent = number(&entry["percent"]).filter(|&n| n <= 100);
        income.add(
            action(entry),
            percent.map_or(String::new(), |n| format!("{n}%")),
            string(&entry["num"]),
        );
        if percent.is_some()
            && let Some(row) = income.rows.last_mut()
        {
            row.percent = percent;
        }
    }
    r.group(income);
    r.group(recent);
    if r.metrics.is_empty() && r.groups.is_empty() {
        r.empty = Some("本月暂无收入记录，可尝试切换月份。");
    }
    r
}
