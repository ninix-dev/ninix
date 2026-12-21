//! 将 SDK 的便笺字段转换为一份报告。首页只选取摘要，工具箱和竖版窗口读取完整分组。
use super::*;
use ninix_hoyo_sdk::records::notes::{Details, Progress, QuestStatus, StoreState, Transformer};

fn remaining(seconds: usize) -> String {
    if seconds == 0 {
        "已满".into()
    } else {
        note_duration(seconds)
    }
}

fn claimed(done: bool) -> &'static str {
    if done { "已领取" } else { "未领取" }
}

fn progress(report: &mut Report, label: &'static str, value: Option<Progress>) {
    if let Some(p) = value {
        report.progress(label, Some(p.current), p.max);
    }
}

fn task(tasks: &mut Group, name: &str, caption: &str, value: Option<Progress>) {
    if let Some(Progress { current, max }) = value {
        let text = match max {
            Some(max) => format!("{current} / {max}"),
            None => current.to_string(),
        };
        tasks.add(name, caption, text);
    }
}

pub(super) fn report(note: DailyNote, names: &Names) -> Report {
    let mut report = Report::default();
    let mut tasks = Group::new(NOTE_TASKS);
    let mut quests = Group::new("魔神任务");
    let energy = energy_label(names.game);
    progress(&mut report, energy, note.energy);
    if let Some(seconds) = note.recovery_seconds {
        tasks.add(energy, "距回满", remaining(seconds));
    }
    match note.details {
        Details::Genshin(g) => {
            progress(&mut report, "每日委托", note.daily);
            progress(&mut report, "洞天宝钱", g.home_coin);
            progress(&mut report, "探索派遣", note.expedition_count);
            if let Some(seconds) = g.coin_recovery_seconds {
                tasks.add("洞天宝钱", "距回满", remaining(seconds));
            }
            if let Some(done) = g.extra_reward_claimed {
                tasks.add("每日委托", "额外奖励", claimed(done));
            }
            if !g.stored_attendance.is_empty() {
                tasks.add("长效历练点", "", g.stored_attendance);
            }
            task(&mut tasks, "征讨领域", "本周减半剩余", g.weekly_discounts);
            task(&mut tasks, "每周活跃度", "", g.weekly_activity);
            if let Some(transformer) = g.transformer {
                let status = match transformer {
                    Transformer::Ready => "可使用".into(),
                    Transformer::Cooling {
                        days,
                        hours,
                        minutes,
                    } => [(days, "天"), (hours, "小时"), (minutes, "分")]
                        .into_iter()
                        .filter_map(|(n, unit)| n.map(|n| format!("{n}{unit}")))
                        .collect::<String>(),
                };
                tasks.add("参量质变仪", "", status);
            }
            for quest in g.archon_quests {
                let state = match quest.status {
                    Some(QuestStatus::Finished) => "已完成",
                    Some(QuestStatus::Ongoing) => "进行中",
                    Some(QuestStatus::Locked) => "未开启",
                    None => "",
                };
                quests.add(quest.chapter, quest.title, state);
            }
        }
        Details::StarRail(s) => {
            progress(&mut report, "每日实训", note.daily);
            if let Some(reserve) = s.reserve_stamina {
                report.metric("后备开拓力", reserve.to_string());
            }
            progress(&mut report, "委托", note.expedition_count);
            task(&mut tasks, "历战余响", "剩余次数", s.echo_of_war);
            if let Some(score) = s.period_score {
                // 共享周常只有一条进度。缺失上限或误传拟合值上限时使用当前周奖励上限。
                // 保留服务端后续调整的有效上限，不能把两个玩法的分数相加。
                let max = score.max.filter(|&n| n != 1000).unwrap_or(18_000);
                tasks.add(
                    PERIOD_SCORE,
                    "差分宇宙 / 货币战争",
                    format!("{} / {max}", score.current),
                );
            }
        }
        Details::Zenless(z) => {
            progress(&mut report, "今日活跃度", note.daily);
            progress(&mut report, "每周任务", z.weekly);
            progress(&mut report, "悬赏委托", z.bounty);
            if let Some(done) = z.scratch_card_claimed {
                tasks.add("报刊亭", "每日刮刮卡", claimed(done));
            }
            if let Some(state) = z.video_store {
                tasks.add(
                    "录像店",
                    "经营状态",
                    match state {
                        StoreState::Closed => "未营业",
                        StoreState::Open => "营业中",
                        StoreState::Finished => "营业结束",
                    },
                );
            }
        }
    }
    report.group(tasks);
    let mut expeditions = Group::new(NOTE_EXPEDITIONS);
    for (i, item) in note.expeditions.into_iter().enumerate() {
        let mut label = resolve(item.avatar, names);
        if label.is_empty() {
            label = format!("派遣 {}", i + 1);
        }
        if item.finished {
            expeditions.add(label, "已完成", "可领取");
        } else {
            expeditions.add(
                label,
                "进行中",
                item.remaining_seconds
                    .map(note_duration)
                    .unwrap_or_default(),
            );
        }
    }
    report.group(expeditions);
    report.group(quests);
    report
}
