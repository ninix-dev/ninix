use chrono::{DateTime, Local};
use ninix_core::GameId;
use ninix_hoyo_sdk::records::Query as Request;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum Tab {
    #[default]
    Overview,
    Notes,
    Diary,
    Abyss,
    Theater,
    Onslaught,
    Calendar,
    Universe,
    Hall,
    Fiction,
    Shadow,
    Peak,
    Monthly,
    Shiyu,
    Assault,
}

impl Tab {
    pub fn for_game(game: GameId) -> &'static [Self] {
        use Tab::*;
        match game {
            GameId::Genshin => &[Overview, Notes, Diary, Abyss, Theater, Onslaught],
            GameId::StarRail => &[
                Overview, Notes, Calendar, Universe, Hall, Fiction, Shadow, Peak,
            ],
            GameId::Zenless => &[Overview, Notes, Monthly, Shiyu, Assault],
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Overview => "战绩总览",
            Self::Notes => "实时便笺",
            Self::Diary => "旅行者札记",
            Self::Abyss => "深境螺旋",
            Self::Theater => "幻想真境剧诗",
            Self::Onslaught => "幽境危战",
            Self::Calendar => "开拓月历",
            Self::Universe => "模拟宇宙",
            Self::Hall => "忘却之庭",
            Self::Fiction => "虚构叙事",
            Self::Shadow => "末日幻影",
            Self::Peak => "异相仲裁",
            Self::Monthly => "绳网月报",
            Self::Shiyu => "式舆防卫战",
            Self::Assault => "危局强袭战",
        }
    }

    pub fn monthly(self) -> bool {
        matches!(self, Self::Diary | Self::Calendar | Self::Monthly)
    }

    pub fn currencies(self) -> &'static [&'static str] {
        match self {
            Self::Diary => &["原石", "摩拉"],
            Self::Calendar => &["星琼", "星轨票"],
            Self::Monthly => &["菲林", "母带", "邦布券"],
            _ => &[],
        }
    }

    pub fn scheduled(self) -> bool {
        matches!(
            self,
            Self::Abyss | Self::Hall | Self::Fiction | Self::Shadow | Self::Shiyu | Self::Assault
        )
    }

    pub fn bundled(self) -> bool {
        matches!(
            self,
            Self::Theater | Self::Onslaught | Self::Universe | Self::Peak
        )
    }
}

// 合并返回多期的玩法只切换显示内容。月报用 0 表示最新，札记用月号，其余月报用 YYYYMM。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Query {
    pub tab: Tab,
    pub period: u32,
    pub currency: u8,
    pub page: u16,
}

impl Query {
    pub fn new(tab: Tab) -> Self {
        Self {
            tab,
            period: u32::from(tab.scheduled()),
            currency: 0,
            page: 1,
        }
    }

    pub fn request(self) -> Request {
        let schedule = u8::try_from(self.period).unwrap_or(u8::MAX);
        match self.tab {
            Tab::Overview => Request::Overview,
            Tab::Notes => Request::Notes,
            Tab::Diary if self.currency == 0 => Request::MonthInfo { month: schedule },
            Tab::Diary => Request::MonthDetail {
                month: schedule,
                currency: self.currency,
                page: self.page,
            },
            Tab::Calendar if self.currency == 0 => Request::Calendar { month: self.period },
            Tab::Calendar => Request::CalendarDetail {
                month: self.period,
                currency: self.currency,
                page: self.page,
            },
            Tab::Monthly if self.currency == 0 => Request::Monthly { month: self.period },
            Tab::Monthly => Request::MonthlyDetail {
                month: self.period,
                currency: self.currency,
                page: self.page,
            },
            Tab::Abyss => Request::Abyss { schedule },
            Tab::Theater => Request::Theater,
            Tab::Onslaught => Request::Onslaught,
            Tab::Universe => Request::Universe,
            Tab::Hall => Request::Hall { schedule },
            Tab::Fiction => Request::Fiction { schedule },
            Tab::Shadow => Request::Shadow { schedule },
            Tab::Peak => Request::Peak,
            Tab::Shiyu => Request::Shiyu { schedule },
            Tab::Assault => Request::Assault { schedule },
        }
    }
}

impl Default for Query {
    fn default() -> Self {
        Self::new(Tab::Overview)
    }
}

#[derive(Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct Identity {
    pub game: GameId,
    pub uid: String,
    pub region: String,
}

pub(super) struct Role {
    pub id: Identity,
    pub name: String,
    pub server: String,
    pub level: String,
    pub records: HashMap<Query, Snapshot>,
    pub names: HashMap<String, String>,
}

impl Role {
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
pub(super) struct Snapshot {
    pub fetched: Option<DateTime<Local>>,
    pub energy_recovery: Option<usize>,
    pub icons: HashMap<String, String>,
    pub months: Vec<u32>,
    pub reports: Vec<Report>,
    pub more: bool,
}

#[derive(Default)]
pub(super) struct Report {
    pub caption: String,
    pub metrics: Vec<Metric>,
    pub groups: Vec<Group>,
    pub detail: Vec<Group>,
    pub multiplayer: Option<Box<Report>>,
    pub empty: Option<&'static str>,
}

pub(super) const NOTE_TASKS: &str = "今日任务与资源";
pub(super) const NOTE_EXPEDITIONS: &str = "派遣进度";

pub(super) fn energy_label(game: GameId) -> &'static str {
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

pub(super) fn note_duration(seconds: usize) -> String {
    match seconds {
        0..60 => "不足 1 分".into(),
        60..3600 => format!("{} 分", seconds / 60),
        _ if (seconds / 60).is_multiple_of(60) => format!("{} 小时", seconds / 3600),
        _ => format!("{} 小时 {} 分", seconds / 3600, seconds / 60 % 60),
    }
}

pub(super) struct Metric {
    pub label: &'static str,
    pub value: String,
    pub progress: Option<(usize, usize)>,
}

pub(super) struct Group {
    pub title: String,
    pub rows: Vec<Line>,
}

pub(super) struct Line {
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
