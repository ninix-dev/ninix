use serde::{Deserialize, Serialize};

/// Ninix 已收录卡池规则的游戏。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameId {
    Genshin,
    StarRail,
    Zenless,
}

impl GameId {
    pub const ALL: [GameId; 3] = [GameId::Genshin, GameId::StarRail, GameId::Zenless];

    pub fn key(self) -> &'static str {
        match self {
            GameId::Genshin => "genshin",
            GameId::StarRail => "star_rail",
            GameId::Zenless => "zenless",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            GameId::Genshin => "原神",
            GameId::StarRail => "崩坏：星穹铁道",
            GameId::Zenless => "绝区零",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "genshin" => Some(GameId::Genshin),
            "star_rail" => Some(GameId::StarRail),
            "zenless" => Some(GameId::Zenless),
            _ => None,
        }
    }
}

/// 单个卡池的固定规则。
///
/// 规划和分析只按五星保底上限计算，忽略随抽数增加而提升的五星概率，
/// 让最坏情况下的抽数估算保持保守、易懂。
#[derive(Clone, Copy, Debug)]
pub struct PoolRule {
    pub code: &'static str,
    pub label: &'static str,
    /// 五星保底抽数，0 表示没有五星保底。
    pub hard_pity: u32,
    /// 不计保底时，抽到的五星是指定目标的概率。
    pub featured_chance: Option<f64>,
    /// 本次五星未命中目标时，下次五星是否必定命中。
    pub has_featured_guarantee: bool,
    /// 该卡池是否支持离线保底规划。
    pub targetable: bool,
}

const GENSHIN_RULES: &[PoolRule] = &[
    PoolRule {
        code: "301",
        label: "角色活动祈愿",
        hard_pity: 90,
        featured_chance: Some(0.5),
        has_featured_guarantee: true,
        targetable: true,
    },
    PoolRule {
        code: "302",
        label: "武器活动祈愿",
        hard_pity: 80,
        // 两把当期限定武器等概率出现，定轨只选其中一把。
        featured_chance: Some(0.75 / 2.0),
        has_featured_guarantee: true,
        targetable: true,
    },
    PoolRule {
        code: "200",
        label: "常驻祈愿",
        hard_pity: 90,
        featured_chance: None,
        has_featured_guarantee: false,
        targetable: false,
    },
    PoolRule {
        code: "500",
        label: "集录祈愿",
        hard_pity: 90,
        featured_chance: Some(0.5),
        has_featured_guarantee: true,
        targetable: true,
    },
    PoolRule {
        code: "100",
        label: "新手祈愿",
        // 新手祈愿最多抽 20 次，抽满也不保证获得五星。
        hard_pity: 0,
        featured_chance: None,
        has_featured_guarantee: false,
        targetable: false,
    },
];

const STAR_RAIL_RULES: &[PoolRule] = &[
    PoolRule {
        code: "11",
        label: "角色活动跃迁",
        hard_pity: 90,
        featured_chance: Some(0.5),
        has_featured_guarantee: true,
        targetable: true,
    },
    PoolRule {
        code: "12",
        label: "光锥活动跃迁",
        hard_pity: 80,
        featured_chance: Some(0.75),
        has_featured_guarantee: true,
        targetable: true,
    },
    PoolRule {
        code: "1",
        label: "群星跃迁",
        hard_pity: 90,
        featured_chance: None,
        has_featured_guarantee: false,
        targetable: false,
    },
    PoolRule {
        code: "2",
        label: "始发跃迁",
        hard_pity: 50,
        featured_chance: None,
        has_featured_guarantee: false,
        targetable: false,
    },
    PoolRule {
        code: "21",
        label: "角色联动跃迁",
        hard_pity: 90,
        featured_chance: Some(0.5),
        has_featured_guarantee: true,
        targetable: true,
    },
    PoolRule {
        code: "22",
        label: "光锥联动跃迁",
        hard_pity: 80,
        featured_chance: Some(0.75),
        has_featured_guarantee: true,
        targetable: true,
    },
];

const ZENLESS_RULES: &[PoolRule] = &[
    PoolRule {
        code: "2",
        label: "独家频段",
        hard_pity: 90,
        featured_chance: Some(0.5),
        has_featured_guarantee: true,
        targetable: true,
    },
    PoolRule {
        code: "3",
        label: "音擎频段",
        hard_pity: 80,
        featured_chance: Some(0.75),
        has_featured_guarantee: true,
        targetable: true,
    },
    PoolRule {
        code: "5",
        label: "邦布频段",
        hard_pity: 80,
        featured_chance: Some(1.0),
        has_featured_guarantee: false,
        targetable: true,
    },
    PoolRule {
        code: "1",
        label: "常驻频段",
        hard_pity: 90,
        featured_chance: None,
        has_featured_guarantee: false,
        targetable: false,
    },
    PoolRule {
        code: "102",
        label: "独家重映",
        hard_pity: 90,
        featured_chance: Some(0.5),
        has_featured_guarantee: true,
        targetable: true,
    },
    PoolRule {
        code: "103",
        label: "音擎回响",
        hard_pity: 80,
        featured_chance: Some(0.75),
        has_featured_guarantee: true,
        targetable: true,
    },
];

pub fn rules(game: GameId) -> &'static [PoolRule] {
    match game {
        GameId::Genshin => GENSHIN_RULES,
        GameId::StarRail => STAR_RAIL_RULES,
        GameId::Zenless => ZENLESS_RULES,
    }
}

pub(crate) fn normalize_pool(game: GameId, pool: &str) -> &str {
    match (game, pool) {
        (GameId::Genshin, "400") => "301",
        _ => pool,
    }
}

pub fn rule_for(game: GameId, pool: &str) -> Option<&'static PoolRule> {
    let pool = normalize_pool(game, pool);
    rules(game).iter().find(|rule| rule.code == pool)
}

/// 规则表中尚未收录的卡池用编号显示。
pub fn pool_label(game: GameId, pool: &str) -> String {
    rule_for(game, pool)
        .map(|rule| rule.label.to_string())
        .unwrap_or_else(|| format!("卡池 {pool}"))
}

/// 规则表中尚未收录的卡池按无五星保底处理。
pub fn hard_pity(game: GameId, pool: &str) -> u32 {
    rule_for(game, pool).map(|rule| rule.hard_pity).unwrap_or(0)
}

pub fn targetable_pools(game: GameId) -> Vec<&'static PoolRule> {
    rules(game).iter().filter(|rule| rule.targetable).collect()
}

pub fn default_target_pool(game: GameId) -> &'static PoolRule {
    rules(game)
        .iter()
        .find(|rule| rule.targetable)
        .expect("every supported game has at least one targetable pool")
}

pub fn featured_rule_label(chance: f64) -> String {
    if chance >= 0.999 {
        "100%".to_string()
    } else if chance > 0.0 && (chance * 100.0).fract().abs() > 1e-9 {
        format!("{:.1}%", chance * 100.0)
    } else if chance > 0.0 {
        format!("{:.0}%", chance * 100.0)
    } else {
        "—".to_string()
    }
}
