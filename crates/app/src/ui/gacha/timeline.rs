//! 记录按池、稀有度倒序索引。最高稀有度的间隔和保底沿用 core 的分析结果。
use ninix_core::{GachaAccount, PoolAnalysis, uigf};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Rank {
    #[default]
    High,
    Mid,
    Low,
    Unknown,
}

impl Rank {
    pub const ALL: [Self; 4] = [Self::High, Self::Mid, Self::Low, Self::Unknown];
}

#[derive(Default)]
pub(super) struct Timeline {
    pub period: String,
    pub since_four: usize,
    pub four_scale: usize,
    four: Vec<(usize, usize)>,
    // 低稀有度和未知记录只显示池内序号。
    three: Vec<(usize, usize)>,
    unknown: Vec<(usize, usize)>,
}

impl Timeline {
    pub fn first_rank(&self, pool: &PoolAnalysis) -> Rank {
        Rank::ALL
            .into_iter()
            .find(|&rank| self.count(pool, rank) > 0)
            .unwrap_or_default()
    }

    pub fn count(&self, pool: &PoolAnalysis, rank: Rank) -> usize {
        match rank {
            Rank::High => pool.five_stars,
            Rank::Mid => self.four.len(),
            Rank::Low => self.three.len(),
            Rank::Unknown => self.unknown.len(),
        }
    }

    pub fn entry<'a>(
        &self,
        source: &'a GachaAccount,
        pool: &'a PoolAnalysis,
        rank: Rank,
        row: usize,
    ) -> Option<(&'a str, &'a str, usize)> {
        let &(index, value) = match rank {
            Rank::High => {
                let hit = pool.five_history.get(row)?;
                return Some((&hit.name, &hit.time, hit.pity_used));
            }
            Rank::Mid => self.four.get(row)?,
            Rank::Low => self.three.get(row)?,
            Rank::Unknown => self.unknown.get(row)?,
        };
        let hit = source.records.get(index)?;
        Some((&hit.name, &hit.time, value))
    }
}

pub(super) fn timelines(account: &GachaAccount, pools: &[PoolAnalysis]) -> Vec<Timeline> {
    let records = &account.records;
    let mut grouped: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, record) in records.iter().enumerate() {
        grouped.entry(&record.pool).or_default().push(index);
    }
    pools
        .iter()
        .map(|pool| {
            let Some(mut indices) = grouped.remove(pool.pool.as_str()) else {
                return Timeline::default();
            };
            indices.sort_by(|&a, &b| uigf::record_order(&records[a], &records[b]));
            let date = |index: usize| {
                let time = &records[index].time;
                time.split_whitespace()
                    .next()
                    .unwrap_or(time)
                    .replacen('-', "/", 2)
            };
            let first = date(indices[0]);
            let last = date(*indices.last().unwrap());
            let mut timeline = Timeline {
                period: if first == last {
                    first
                } else {
                    format!("{first}  –  {last}")
                },
                four: Vec::with_capacity(pool.four_stars),
                three: Vec::with_capacity(
                    pool.total_pulls
                        .saturating_sub(pool.five_stars + pool.four_stars + pool.unknown_ranks),
                ),
                unknown: Vec::with_capacity(pool.unknown_ranks),
                ..Default::default()
            };
            for (n, index) in indices.into_iter().enumerate() {
                timeline.since_four += 1;
                timeline.four_scale = timeline.four_scale.max(timeline.since_four);
                match records[index].rank {
                    5 => {}
                    4 => {
                        timeline.four.push((index, timeline.since_four));
                        timeline.since_four = 0;
                    }
                    3 => timeline.three.push((index, n + 1)),
                    _ => timeline.unknown.push((index, n + 1)),
                }
            }
            timeline.four.reverse();
            timeline.three.reverse();
            timeline.unknown.reverse();
            timeline
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ninix_core::analysis::analyze_account;

    #[test]
    fn demo_timelines_cover_all_three_games_and_match_the_analysis() {
        let accounts = uigf::parse_str(include_str!("../../../../../samples/demo.json")).unwrap();
        assert_eq!(accounts.len(), 3);
        for account in accounts {
            let stats = analyze_account(&account);
            let histories = timelines(&account, &stats.pools);
            assert_eq!(histories.len(), stats.pools.len());
            for (history, pool) in histories.into_iter().zip(stats.pools) {
                assert!(!history.period.is_empty());
                assert_eq!(history.four.len(), pool.four_stars);
                let completed: usize = history.four.iter().map(|(_, interval)| interval).sum();
                assert_eq!(completed + history.since_four, pool.total_pulls);
                assert!(
                    history
                        .four
                        .iter()
                        .all(|&(index, _)| account.records[index].rank == 4)
                );
                let mut count = 0;
                for rank in Rank::ALL {
                    let hits = history.count(&pool, rank);
                    count += hits;
                    assert!(history.entry(&account, &pool, rank, hits).is_none());
                    for row in 0..hits {
                        let (_, _, value) = history.entry(&account, &pool, rank, row).unwrap();
                        assert!((1..=pool.total_pulls).contains(&value));
                    }
                }
                assert_eq!(count, pool.total_pulls);
            }
        }
    }

    #[test]
    fn show_the_highest_available_rank_in_each_pool() {
        let accounts = uigf::parse_str(
            r#"{"nap":[{"uid":"test","list":[
            {"id":"1","gacha_type":"2","time":"2025-01-01","rank_type":"A"},
            {"id":"2","gacha_type":"2","time":"2025-01-01","rank_type":"B"},
            {"id":"3","gacha_type":"3","time":"2025-01-01","rank_type":"B"},
            {"id":"4","gacha_type":"5","time":"2025-01-01"}
        ]}]}"#,
        )
        .unwrap();
        let account = &accounts[0];
        let stats = analyze_account(account);
        let histories = timelines(account, &stats.pools);
        let ranks: Vec<_> = histories
            .iter()
            .zip(&stats.pools)
            .map(|(history, pool)| history.first_rank(pool))
            .collect();
        assert_eq!(ranks, [Rank::Mid, Rank::Low, Rank::Unknown]);
        assert_eq!(histories[0].period, "2025/01/01");
    }

    #[test]
    fn shared_pity_is_chronological_and_unknown_is_not_a_three_star() {
        let mut accounts = uigf::parse_str(
            r#"{"hk4e":[{"uid":"test","list":[
          {"id":"11","gacha_type":"400","time":"2025-02-02","rank_type":"4"},
          {"id":"2","gacha_type":"301","time":"2025-02-02","rank_type":"4"},
          {"id":"1","gacha_type":"301","time":"2025-01-01","rank_type":"5"},
          {"id":"12","gacha_type":"301","time":"2025-03-03","name":"待核对"},
          {"id":"7","gacha_type":"400","time":"2025-02-02","rank_type":"3","name":"短剑"}
        ]}]}"#,
        )
        .unwrap();
        let account = &mut accounts[0];
        account.records.reverse();
        let stats = analyze_account(account);
        let history = timelines(account, &stats.pools).remove(0);
        assert_eq!(history.period, "2025/01/01  –  2025/03/03");
        assert_eq!(history.since_four, 1);
        assert_eq!(history.four, [(1, 2), (3, 2)]);
        let pool = &stats.pools[0];
        assert_eq!(history.count(pool, Rank::Low), 1);
        assert_eq!(
            history.entry(account, pool, Rank::Low, 0),
            Some(("短剑", "2025-02-02", 3))
        );
        assert_eq!(
            history.entry(account, pool, Rank::Unknown, 0),
            Some(("待核对", "2025-03-03", 5))
        );
    }
}
