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
    Hall,
    Fiction,
    Shadow,
    Shiyu,
}

impl Tab {
    pub fn for_game(game: GameId) -> &'static [Self] {
        use Tab::*;
        match game {
            GameId::Genshin => &[Overview, Notes, Diary, Abyss, Theater, Onslaught],
            GameId::StarRail => &[Overview, Notes, Hall, Fiction, Shadow],
            GameId::Zenless => &[Overview, Notes, Shiyu],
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
            Self::Hall => "忘却之庭",
            Self::Fiction => "虚构叙事",
            Self::Shadow => "末日幻影",
            Self::Shiyu => "式舆防卫战",
        }
    }

    pub fn scheduled(self) -> bool {
        matches!(
            self,
            Self::Abyss | Self::Hall | Self::Fiction | Self::Shadow | Self::Shiyu
        )
    }

    pub fn bundled(self) -> bool {
        matches!(self, Self::Theater | Self::Onslaught)
    }
}

// 幻想真境剧诗和幽境危战的接口一次返回两期战绩。切换期数只更新显示内容，请求键保持不变。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Query {
    pub tab: Tab,
    pub period: u8,
    pub currency: u8,
    pub page: u16,
}

impl Query {
    pub fn new(tab: Tab) -> Self {
        Self {
            tab,
            period: u8::from(tab.scheduled()),
            currency: 0,
            page: 1,
        }
    }

    pub fn request(self) -> Request {
        let schedule = self.period;
        match self.tab {
            Tab::Overview => Request::Overview,
            Tab::Notes => Request::Notes,
            Tab::Diary if self.currency == 0 => Request::MonthInfo { month: self.period },
            Tab::Diary => Request::MonthDetail {
                month: self.period,
                currency: self.currency,
                page: self.page,
            },
            Tab::Abyss => Request::Abyss { schedule },
            Tab::Theater => Request::Theater,
            Tab::Onslaught => Request::Onslaught,
            Tab::Hall => Request::Hall { schedule },
            Tab::Fiction => Request::Fiction { schedule },
            Tab::Shadow => Request::Shadow { schedule },
            Tab::Shiyu => Request::Shiyu { schedule },
        }
    }
}

impl Default for Query {
    fn default() -> Self {
        Self::new(Tab::Overview)
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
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

    pub fn months(&self) -> Vec<u8> {
        let mut months = vec![];
        if let Some(latest) = self.records.get(&Query::new(Tab::Diary)) {
            months.extend_from_slice(&latest.months);
        }
        let mut known: Vec<_> = self
            .records
            .keys()
            .filter(|key| key.tab == Tab::Diary && key.period != 0)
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
}

// 快照只缓存展示所需的数据，不保存 Cookie、完整接口响应或链接。
#[derive(Default)]
pub(super) struct Snapshot {
    pub fetched: Option<DateTime<Local>>,
    pub months: Vec<u8>,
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
