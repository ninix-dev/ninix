use ninix_core::{GachaAccount, PoolAnalysis, rules, uigf};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Timeline {
    pub period: String,
    pub since_four: usize,
    pub four_scale: usize,
    // 只存记录索引和间隔抽数，避免在长时间线中重复存储物品名和时间戳。
    pub four: Vec<(usize, usize)>,
}

pub(super) fn timelines(account: &GachaAccount, pools: &[PoolAnalysis]) -> Vec<Timeline> {
    let records = &account.records;
    let mut grouped: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, record) in records.iter().enumerate() {
        let code = rules::rule_for(account.game, &record.pool)
            .map_or(record.pool.as_str(), |rule| rule.code);
        grouped.entry(code).or_default().push(index);
    }
    pools
        .iter()
        .map(|pool| {
            let Some(mut indices) = grouped.remove(pool.pool.as_str()) else {
                return Timeline::default();
            };
            indices.sort_by(|&a, &b| uigf::record_order(&records[a], &records[b]));
            let first = &records[indices[0]].time;
            let last = &records[*indices.last().unwrap()].time;
            let mut timeline = Timeline {
                period: format!(
                    "{}  –  {}",
                    first.replacen('-', "/", 2),
                    last.replacen('-', "/", 2)
                ),
                four: Vec::with_capacity(pool.four_stars),
                ..Default::default()
            };
            for index in indices {
                timeline.since_four += 1;
                timeline.four_scale = timeline.four_scale.max(timeline.since_four);
                if records[index].analysis_rank(account.game) == 4 {
                    timeline.four.push((index, timeline.since_four));
                    timeline.since_four = 0;
                }
            }
            timeline.four.reverse();
            timeline
        })
        .collect()
}

pub(super) fn third_count(pool: &PoolAnalysis) -> usize {
    pool.total_pulls
        .saturating_sub(pool.five_stars + pool.four_stars + pool.unknown_ranks)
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
                assert!(history.four.iter().all(|&(index, _)| {
                    account.records[index].analysis_rank(account.game) == 4
                }));
            }
        }
    }

    #[test]
    fn shared_pity_is_chronological_and_unknown_is_not_a_three_star() {
        let mut accounts = uigf::parse_str(
            r#"{"hk4e":[{"uid":"test","list":[
          {"id":"11","gacha_type":"400","time":"2025-02-02","rank_type":"4"},
          {"id":"2","gacha_type":"301","time":"2025-02-02","rank_type":"4"},
          {"id":"1","gacha_type":"301","time":"2025-01-01","rank_type":"5"},
          {"id":"12","gacha_type":"301","time":"2025-03-03"},
          {"id":"7","gacha_type":"400","time":"2025-02-02","rank_type":"3"}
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
        assert_eq!(third_count(&stats.pools[0]), 1);
    }
}
