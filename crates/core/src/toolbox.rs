use serde::{Deserialize, Serialize};

use crate::rules::{GameId, rule_for};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PityInput {
    pub game: GameId,
    pub pool_code: String,
    pub current_pity: u32,
    pub pulls_available: u32,
    /// 下一个五星是否必定为所选目标。神铸定轨要求本期已有命定值，
    /// 仅能保证抽到当期两把限定武器之一时，仍应填 `false`。
    pub guaranteed: bool,
    pub target_copies: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PityPlan {
    pub game: GameId,
    pub pool_code: String,
    pub pool_label: String,
    pub hard_pity: u32,
    pub featured_chance: Option<f64>,
    /// 距离下一个五星最多还需的抽数。
    pub pulls_to_next_five: u32,
    /// 从当前状态起，首次获得目标最多还需的抽数。
    pub first_copy_cost: u32,
    /// 达到目标数量最多需要的抽数。
    pub target_cost: u32,
    /// 现有抽数 `pulls_available` 至少能获得的目标数量。
    pub guaranteed_copies: u32,
    /// 要保证获得 `target_copies` 个目标，现有抽数还差多少。
    pub shortfall: u32,
}

pub fn plan(input: &PityInput) -> Result<PityPlan, String> {
    let rule = rule_for(input.game, &input.pool_code)
        .ok_or_else(|| format!("未知卡池：{}", input.pool_code))?;
    let featured_chance = rule
        .featured_chance
        .ok_or_else(|| format!("{} 不是限定卡池，无法规划限定出货", rule.label))?;
    if !rule.targetable {
        return Err(format!("{} 暂不支持限定规划", rule.label));
    }

    let hard = rule.hard_pity;
    if input.current_pity >= hard {
        return Err(format!("已垫抽数应小于该卡池的 {hard} 抽保底"));
    }
    if input.target_copies == 0 {
        return Err("目标数量至少为 1".into());
    }
    let pulls_to_next_five = hard - input.current_pity;
    let guaranteed_next = input.guaranteed || featured_chance >= 0.999;
    let first_copy_cost = if guaranteed_next {
        pulls_to_next_five
    } else {
        pulls_to_next_five + hard
    };
    let step_cost = if featured_chance >= 0.999 {
        hard
    } else {
        hard * 2
    };
    let target_cost = (input.target_copies - 1)
        .checked_mul(step_cost)
        .and_then(|remaining| first_copy_cost.checked_add(remaining))
        .ok_or("目标过多，所需抽数超出可计算范围")?;

    let guaranteed_copies = if input.pulls_available < first_copy_cost {
        0
    } else {
        1 + (input.pulls_available - first_copy_cost) / step_cost
    };

    Ok(PityPlan {
        game: input.game,
        pool_code: input.pool_code.clone(),
        pool_label: rule.label.to_string(),
        hard_pity: hard,
        featured_chance: Some(featured_chance),
        pulls_to_next_five,
        first_copy_cost,
        target_cost,
        guaranteed_copies,
        shortfall: target_cost.saturating_sub(input.pulls_available),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_pulls_from_scratch_need_at_most_one_hundred_eighty() {
        let plan = plan(&PityInput {
            game: GameId::Genshin,
            pool_code: "301".to_string(),
            current_pity: 0,
            pulls_available: 180,
            guaranteed: false,
            target_copies: 1,
        })
        .unwrap();
        assert_eq!(plan.first_copy_cost, 180);
        assert_eq!(plan.target_cost, 180);
        assert_eq!(plan.shortfall, 0);
        assert_eq!(plan.guaranteed_copies, 1);
    }

    #[test]
    fn guarantee_halves_the_first_copy_worst_case() {
        let plan = plan(&PityInput {
            game: GameId::StarRail,
            pool_code: "11".to_string(),
            current_pity: 89,
            pulls_available: 1,
            guaranteed: true,
            target_copies: 1,
        })
        .unwrap();
        assert_eq!(plan.pulls_to_next_five, 1);
        assert_eq!(plan.first_copy_cost, 1);
        assert_eq!(plan.guaranteed_copies, 1);
    }

    #[test]
    fn weapons_use_eighty_when_guaranteed() {
        let plan = plan(&PityInput {
            game: GameId::Genshin,
            pool_code: "302".to_string(),
            current_pity: 0,
            pulls_available: 80,
            guaranteed: true,
            target_copies: 1,
        })
        .unwrap();
        assert_eq!(plan.hard_pity, 80);
        assert_eq!(plan.first_copy_cost, 80);
        assert_eq!(plan.guaranteed_copies, 1);
    }

    #[test]
    fn standard_pools_are_rejected() {
        let error = plan(&PityInput {
            game: GameId::Genshin,
            pool_code: "200".to_string(),
            current_pity: 0,
            pulls_available: 0,
            guaranteed: false,
            target_copies: 1,
        });
        assert!(error.is_err());
    }

    #[test]
    fn bangboo_has_no_fifty_fifty_step() {
        let plan = plan(&PityInput {
            game: GameId::Zenless,
            pool_code: "5".to_string(),
            current_pity: 0,
            pulls_available: 160,
            guaranteed: false,
            target_copies: 2,
        })
        .unwrap();
        assert_eq!(plan.first_copy_cost, 80);
        assert_eq!(plan.target_cost, 160);
        assert_eq!(plan.guaranteed_copies, 2);
    }
}
