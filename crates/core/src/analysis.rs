use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::rules::{GameId, hard_pity, normalize_pool, pool_label, rules};
use crate::uigf::{GachaAccount, PullRecord, record_order};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FiveStarEntry {
    pub name: String,
    pub time: String,
    /// 抽到该五星时在本卡池中的抽取序号，从 1 开始。
    pub pull_number: usize,
    /// 距上一个已知五星的抽数，首个五星从现有记录的第一抽算起。
    pub pity_used: usize,
    pub pool: String,
    pub pool_label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PullBucket {
    pub label: String,
    pub count: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PoolAnalysis {
    pub pool: String,
    pub label: String,
    pub hard_pity: u32,
    pub total_pulls: usize,
    pub five_stars: usize,
    pub four_stars: usize,
    #[serde(default)]
    pub unknown_ranks: usize,
    pub current_pity: usize,
    pub average_five: Option<f64>,
    pub best_five: Option<usize>,
    pub worst_five: Option<usize>,
    pub buckets: Vec<PullBucket>,
    /// 历史卡片按从新到旧的顺序展示五星记录。
    pub five_history: Vec<FiveStarEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AccountAnalysis {
    pub account_id: String,
    pub game: GameId,
    pub uid: String,
    pub total_pulls: usize,
    pub five_stars: usize,
    pub four_stars: usize,
    #[serde(default)]
    pub unknown_ranks: usize,
    pub average_five: Option<f64>,
    pub pools: Vec<PoolAnalysis>,
}

pub fn analyze_account(account: &GachaAccount) -> AccountAnalysis {
    let mut grouped: BTreeMap<&str, Vec<&PullRecord>> = BTreeMap::new();
    for record in &account.records {
        grouped
            .entry(normalize_pool(account.game, &record.pool))
            .or_default()
            .push(record);
    }

    let mut pools = Vec::with_capacity(grouped.len());
    let mut ordered: Vec<_> = grouped.into_iter().collect();
    ordered.sort_by_key(|(code, _)| {
        rules(account.game)
            .iter()
            .position(|rule| rule.code == *code)
            .unwrap_or(usize::MAX)
    });

    for (code, mut records) in ordered {
        records.sort_by(|left, right| record_order(left, right));
        pools.push(analyze_pool(account.game, code, &records));
    }

    let total_pulls = account.records.len();
    let five_stars: usize = pools.iter().map(|pool| pool.five_stars).sum();
    let four_stars = pools.iter().map(|pool| pool.four_stars).sum();
    let unknown_ranks = pools.iter().map(|pool| pool.unknown_ranks).sum();
    let interval_sum: usize = pools.iter().map(PoolAnalysis::interval_sum).sum();
    let average_five = (five_stars > 0).then(|| interval_sum as f64 / five_stars as f64);

    AccountAnalysis {
        account_id: account.id.clone(),
        game: account.game,
        uid: account.uid.clone(),
        total_pulls,
        five_stars,
        four_stars,
        unknown_ranks,
        average_five,
        pools,
    }
}

fn analyze_pool(game: GameId, pool: &str, records: &[&PullRecord]) -> PoolAnalysis {
    let label = pool_label(game, pool);
    let pity_limit = hard_pity(game, pool);
    let mut five_history = Vec::new();
    let mut since_five = 0usize;
    let mut four_count = 0usize;
    let mut unknown_ranks = 0;

    for (index, record) in records.iter().enumerate() {
        since_five += 1;
        match record.analysis_rank(game) {
            5 => {
                five_history.push(FiveStarEntry {
                    name: record.name.clone(),
                    time: record.time.clone(),
                    pull_number: index + 1,
                    pity_used: since_five,
                    pool: pool.to_string(),
                    pool_label: label.clone(),
                });
                since_five = 0;
            }
            4 => four_count += 1,
            3 => {}
            _ => unknown_ranks += 1,
        }
    }

    let five_count = five_history.len();
    let intervals = || five_history.iter().map(|entry| entry.pity_used);
    let average_five =
        (five_count > 0).then(|| intervals().sum::<usize>() as f64 / five_count as f64);
    let best_five = intervals().min();
    let worst_five = intervals().max();

    // 记录不全可能导致五星间隔异常偏长。限制图表范围，超出范围的抽数单独分组。
    let limit = if pity_limit == 0 {
        worst_five.unwrap_or(1).min(90)
    } else {
        pity_limit as usize
    };
    let regular = limit.div_ceil(10);
    let overflow = worst_five.is_some_and(|worst| worst > regular * 10);
    let mut bucket_counts = vec![0usize; regular + usize::from(overflow)];
    for interval in intervals() {
        let bucket = ((interval - 1) / 10).min(regular);
        bucket_counts[bucket] += 1;
    }
    let buckets = bucket_counts
        .into_iter()
        .enumerate()
        .map(|(index, count)| {
            let start = index * 10 + 1;
            let end = (index + 1) * 10;
            PullBucket {
                label: if index == regular {
                    format!("{start}+")
                } else {
                    format!("{start}-{end}")
                },
                count,
            }
        })
        .collect();

    five_history.reverse();

    PoolAnalysis {
        pool: pool.to_string(),
        label,
        hard_pity: pity_limit,
        total_pulls: records.len(),
        five_stars: five_count,
        four_stars: four_count,
        unknown_ranks,
        current_pity: since_five,
        average_five,
        best_five,
        worst_five,
        buckets,
        five_history,
    }
}

impl PoolAnalysis {
    pub fn interval_sum(&self) -> usize {
        self.five_history.iter().map(|entry| entry.pity_used).sum()
    }
}

pub fn analyses(accounts: &[GachaAccount]) -> Vec<AccountAnalysis> {
    accounts.iter().map(analyze_account).collect()
}
