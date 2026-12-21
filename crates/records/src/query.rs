//! 同一个查询键用于在线请求、角色缓存和离线备份。翻页和切换货币都需要独立的键。
use ninix_core::GameId;
use ninix_hoyo_sdk::records::Query as Request;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Tab {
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
pub struct Query {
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
