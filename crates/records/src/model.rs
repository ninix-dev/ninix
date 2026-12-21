//! 角色、快照及不依赖具体窗口的展示数据。按查询键隔离不同模块和周期。
use crate::{Query, Tab};
use chrono::{DateTime, Local};
use ninix_core::GameId;
use std::collections::HashMap;

#[derive(Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Identity {
    pub game: GameId,
    pub uid: String,
    pub region: String,
}

pub struct Role {
    pub id: Identity,
    pub name: String,
    pub server: String,
    pub level: String,
    pub records: HashMap<Query, Snapshot>,
    pub names: HashMap<String, String>,
}

impl Role {
    /// 首页、工具箱与竖版窗口共享有效期。没有采集时间的快照只供离线查看。
    pub fn fresh(&self, key: Query, now: DateTime<Local>) -> bool {
        let ttl = if key.tab == Tab::Notes {
            5 * 60
        } else {
            15 * 60
        };
        self.records
            .get(&key)
            .and_then(|s| s.fetched)
            .is_some_and(|at| (0..ttl).contains(&(now - at).num_seconds()))
    }

    pub fn current_month(&self, tab: Tab) -> Option<u32> {
        self.records.get(&Query::new(tab))?.months.first().copied()
    }

    /// 在线月报用 0 指代当月汇总。离线明细可能从中间页开始，选择已有的第一页。
    pub fn ledger_query(&self, tab: Tab, month: u32, currency: u8, offline: bool) -> Query {
        let latest = !offline && currency == 0 && self.current_month(tab) == Some(month);
        let mut query = Query {
            tab,
            period: if latest { 0 } else { month },
            currency,
            page: 1,
        };
        if offline
            && !self.records.contains_key(&query)
            && let (_, Some(page)) = self.adjacent_pages(query)
        {
            query.page = page;
        }
        query
    }

    pub fn preferred(&self, tab: Tab) -> Query {
        let default = Query::new(tab);
        if self.records.contains_key(&default) {
            return default;
        }
        self.records
            .keys()
            .filter(|key| key.tab == tab)
            .min_by_key(|key| (key.currency, key.page, std::cmp::Reverse(key.period)))
            .copied()
            .unwrap_or(default)
    }

    pub fn months(&self) -> Vec<u32> {
        let mut months = vec![];
        if let Some((_, latest)) = self
            .records
            .iter()
            .find(|(key, _)| key.tab.monthly() && key.period == 0 && key.currency == 0)
        {
            months.extend_from_slice(&latest.months);
        }
        let mut known: Vec<_> = self
            .records
            .keys()
            .filter(|key| key.tab.monthly() && key.period != 0)
            .map(|key| key.period)
            .collect();
        known.sort_unstable_by(|a, b| b.cmp(a));
        for month in known {
            if !months.contains(&month) {
                months.push(month);
            }
        }
        months
    }

    pub fn adjacent_pages(&self, query: Query) -> (Option<u16>, Option<u16>) {
        let pages = self
            .records
            .keys()
            .filter(|key| {
                key.tab == query.tab && key.period == query.period && key.currency == query.currency
            })
            .map(|key| key.page);
        let previous = pages.clone().filter(|&page| page < query.page).max();
        let next = pages.filter(|&page| page > query.page).min();
        (previous, next)
    }
}

// 快照只缓存展示所需的数据，不保存 Cookie、完整接口响应或链接。
#[derive(Default)]
pub struct Snapshot {
    pub fetched: Option<DateTime<Local>>,
    pub energy_recovery: Option<usize>,
    pub icons: HashMap<String, String>,
    pub months: Vec<u32>,
    pub reports: Vec<Report>,
    pub more: bool,
}

#[derive(Default)]
pub struct Report {
    pub caption: String,
    pub metrics: Vec<Metric>,
    pub groups: Vec<Group>,
    pub detail: Vec<Group>,
    pub multiplayer: Option<Box<Report>>,
    pub empty: Option<&'static str>,
}

pub const PERIOD_SCORE: &str = "周期积分";
pub const NOTE_TASKS: &str = "今日任务与资源";
pub const NOTE_EXPEDITIONS: &str = "派遣进度";

pub fn energy_label(game: GameId) -> &'static str {
    match game {
        GameId::Genshin => "原粹树脂",
        GameId::StarRail => "开拓力",
        GameId::Zenless => "电量",
    }
}

impl Snapshot {
    // 部分响应只有委托或活跃度，不能把首个进度项当作体力。
    pub fn energy(&self, game: GameId) -> Option<&Metric> {
        self.reports
            .first()?
            .metrics
            .iter()
            .find(|m| m.label == energy_label(game))
    }

    pub fn energy_time(&self, game: GameId, now: DateTime<Local>) -> Option<String> {
        let energy = self.energy(game)?;
        if energy.progress.is_some_and(|(value, max)| value >= max)
            || self.energy_recovery == Some(0)
        {
            return Some("已满".into());
        }
        let seconds = self.energy_recovery?;
        // 备份没有采集时间，只能展示保存时的剩余时长。
        let Some(start) = self.fetched else {
            return Some(format!("还需 {}", note_duration(seconds)));
        };
        let interval = chrono::TimeDelta::try_seconds(seconds.try_into().ok()?)?;
        let full = start.checked_add_signed(interval)?.with_timezone(&Local);
        if full <= now {
            return Some("预计已满".into());
        }
        let pattern = match (full.date_naive() - now.date_naive()).num_days() {
            0 => "今天 %H:%M 回满",
            1 => "明天 %H:%M 回满",
            2 => "后天 %H:%M 回满",
            _ => "%m-%d %H:%M 回满",
        };
        Some(full.format(pattern).to_string())
    }
}

pub fn note_duration(seconds: usize) -> String {
    match seconds {
        0..60 => "不足 1 分".into(),
        60..3600 => format!("{} 分", seconds / 60),
        _ if (seconds / 60).is_multiple_of(60) => format!("{} 小时", seconds / 3600),
        _ => format!("{} 小时 {} 分", seconds / 3600, seconds / 60 % 60),
    }
}

pub struct Metric {
    pub label: &'static str,
    pub value: String,
    pub progress: Option<(usize, usize)>,
}

pub struct Group {
    pub title: String,
    pub rows: Vec<Line>,
}

pub struct Line {
    pub label: String,
    pub note: String,
    pub value: String,
    pub percent: Option<usize>,
}

impl Report {
    pub fn metric(&mut self, label: &'static str, value: impl Into<String>) {
        let value = value.into();
        if !value.is_empty() {
            self.metrics.push(Metric {
                label,
                value,
                progress: None,
            });
        }
    }

    pub fn progress(&mut self, label: &'static str, current: Option<usize>, total: Option<usize>) {
        if let Some(current) = current {
            if let Some(total) = total.filter(|&n| n > 0) {
                self.metrics.push(Metric {
                    label,
                    value: format!("{current} / {total}"),
                    progress: Some((current, total)),
                });
            } else {
                self.metric(label, current.to_string());
            }
        }
    }

    pub fn group(&mut self, group: Group) {
        if !group.rows.is_empty() {
            self.groups.push(group);
        }
    }

    pub fn detail(&mut self, group: Group) {
        if !group.rows.is_empty() {
            self.detail.push(group);
        }
    }
}

impl Group {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            rows: Vec::new(),
        }
    }

    pub fn add(
        &mut self,
        label: impl Into<String>,
        note: impl Into<String>,
        value: impl Into<String>,
    ) {
        let line = Line {
            label: label.into(),
            note: note.into(),
            value: value.into(),
            percent: None,
        };
        if !line.label.is_empty() || !line.note.is_empty() || !line.value.is_empty() {
            self.rows.push(line);
        }
    }
}
