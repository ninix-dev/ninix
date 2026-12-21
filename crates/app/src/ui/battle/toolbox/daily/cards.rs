//! 便笺的只读卡片。首页摘要、完整资源和派遣列表复用相同的配色与图标。
use super::*;

pub(super) fn summary_metric(metric: &Metric) -> Div {
    let (glyph, color) = metric_style(metric.label);
    let mut value = row().gap(px(3.));
    if let Some((current, max)) = metric.progress {
        value = value
            .child(num(current.to_string(), 14., 0xffffff))
            .child(num(format!("/ {max}"), 12., 0xd8e0f2));
    } else {
        value = value.child(num(&metric.value, 14., 0xffffff).truncate());
    }
    row()
        .flex_1()
        .min_w_0()
        .gap(px(5.))
        .child(glyph.render(16., color))
        .child(
            col()
                .min_w_0()
                .child(text(metric.label, 12., 0xd8e0f2))
                .child(value),
        )
}

fn energy_card(game: GameId, energy: &Metric, eta: Option<String>) -> Div {
    let (symbol, tone) = energy_style(game);
    let mut value = row().gap(px(5.));
    if let Some((current, max)) = energy.progress {
        value = value
            .child(num(current.to_string(), 26., colors().text))
            .child(num(format!("/ {max}"), 15., tone).mt(px(6.)));
    } else {
        value = value.child(num(&energy.value, 26., colors().text));
    }
    let mut info = col()
        .gap(px(2.))
        .child(strong(energy.label, 14., colors().text));
    if let Some(eta) = eta {
        info = info.child(
            row()
                .gap(px(5.))
                .child(icon(
                    if eta == "已满" { "check" } else { "clock" },
                    13.,
                    tone,
                ))
                .child(text(eta, 13., tone)),
        );
    }
    let mut card = col()
        .flex_none()
        .gap(px(10.))
        .p(px(13.))
        .rounded(px(13.))
        .border_1()
        .border_color(rgba(tint(tone, 0x30)))
        .bg(fade(115., tint(tone, 0x35), tint(tone, 0x0b)))
        .child(
            row()
                .gap(px(10.))
                .child(
                    row()
                        .size(px(40.))
                        .justify_center()
                        .rounded_full()
                        .bg(rgba(tint(tone, 0x1c)))
                        .child(symbol.render(25., tone)),
                )
                .child(info)
                .child(space())
                .child(value),
        );
    if let Some((current, max)) = energy.progress {
        card = card.child(meter("daily-energy", current, max, tone).h(px(5.)));
    }
    card
}

fn metric_style(label: &str) -> (NoteIcon, u32) {
    use NoteIcon::{Color, Tinted};
    match label {
        "每日委托" | "每日实训" | "今日活跃度" => (Tinted("check"), colors().success),
        "后备开拓力" => (Color("icons/reserved-trailblaze-power.svg"), 0x7ee9f0),
        "洞天宝钱" | "长效历练点" => (Tinted("circle-dot"), colors().warning),
        "征讨领域" | "历战余响" | "悬赏委托" => (Tinted("trophy"), 0xffb59a),
        "探索派遣" | "委托" => (Tinted("orbit"), colors().secondary),
        "录像店" => (Tinted("video"), colors().secondary),
        "参量质变仪" | PERIOD_SCORE => (Tinted("sparkles"), colors().secondary),
        "报刊亭" => (Tinted("news"), colors().warning),
        _ => (Tinted("calendar"), colors().primary),
    }
}

fn tile(label: &str, value: &str, caption: &str, progress: Option<(usize, usize)>) -> Div {
    let (symbol, tone) = metric_style(label);
    let mut heading = row().gap(px(5.)).flex_wrap().child(
        row()
            .gap(px(5.))
            .child(symbol.render(15., tone))
            .child(text(label, 13., colors().subtle_text())),
    );
    if !caption.is_empty() {
        heading = heading
            .justify_between()
            .child(text(caption, 11., colors().subtle_text()));
    }
    let mut data = row().gap(px(6.)).justify_between();
    if let Some((current, max)) = progress {
        data = data
            .child(
                row()
                    .gap(px(4.))
                    .child(num(current.to_string(), 17., colors().text))
                    .child(num(format!("/ {max}"), 13., colors().subtle_text())),
            )
            .child(
                meter(format!("daily-{label}"), current, max, tone)
                    .w(px(54.))
                    .h(px(4.)),
            );
    } else {
        data = data.child(
            strong(value, 14., colors().text)
                .w_full()
                .min_w_0()
                .whitespace_normal(),
        );
    }
    col()
        .flex_1()
        .min_w_0()
        .bg(rgba(0xffffff0c))
        .rounded(px(11.))
        .px(px(11.))
        .py(px(9.))
        .gap(px(5.))
        .child(heading)
        .child(data)
}

fn pairs(items: Vec<Div>) -> Div {
    let mut grid = col().flex_none().gap(px(8.));
    let mut items = items.into_iter();
    while let Some(first) = items.next() {
        grid = grid.child(
            div()
                .flex()
                .flex_none()
                .gap(px(8.))
                .child(first)
                .children(items.next()),
        );
    }
    grid
}

fn assignments(group: &Group, count: Option<&Metric>) -> Div {
    let mut heading = row()
        .gap(px(7.))
        .child(strong(&group.title, 14., colors().text));
    if let Some(metric) = count {
        heading = heading.child(num(&metric.value, 14., colors().subtle_text()));
    }
    let ready = group.rows.iter().filter(|e| e.value == "可领取").count();
    if ready > 0 {
        heading =
            heading
                .child(space())
                .child(text(format!("{ready} 项可领取"), 12., colors().success));
    }
    let items = group
        .rows
        .iter()
        .map(|entry| {
            let (symbol, color) = if entry.value == "可领取" {
                ("check", colors().success)
            } else {
                ("clock", colors().subtle_text())
            };
            let status = if entry.value.is_empty() {
                &entry.note
            } else {
                &entry.value
            };
            row()
                .flex_1()
                .min_w_0()
                .gap(px(5.))
                .px(px(9.))
                .py(px(6.))
                .rounded(px(9.))
                .bg(rgba(tint(color, 0x10)))
                .child(icon(symbol, 13., color))
                .child(
                    text(&entry.label, 13., colors().text)
                        .min_w_0()
                        .flex_1()
                        .truncate(),
                )
                .child(text(status, 12., color).flex_none())
        })
        .collect();
    col()
        .flex_none()
        .gap(px(8.))
        .child(heading)
        .child(pairs(items))
}

pub(super) fn daily_cards(game: GameId, snapshot: &Snapshot, report: &Report) -> Div {
    let mut stack = col().flex_none().gap(px(10.));
    if let Some(energy) = snapshot.energy(game) {
        stack = stack.child(energy_card(
            game,
            energy,
            snapshot.energy_time(game, Local::now()),
        ));
    }
    // 便笺报告同时供战绩页使用。在这里把资源数值和同名的任务说明合为一张卡。
    let group = |title: &str| report.groups.iter().find(|g| g.title == title);
    let tasks = group(NOTE_TASKS).map_or(&[][..], |g| g.rows.as_slice());
    let dispatch = group(NOTE_EXPEDITIONS);
    let mut count = None;
    let mut tiles = Vec::new();
    for metric in &report.metrics {
        if metric.label == energy_label(game) {
            continue;
        }
        if dispatch.is_some() && matches!(metric.label, "探索派遣" | "委托") {
            count = Some(metric);
            continue;
        }
        let caption = tasks
            .iter()
            .find(|e| e.label == metric.label)
            .map(|e| match e.note.as_str() {
                "距回满" if e.value == "已满" => e.value.clone(),
                "距回满" => {
                    let time = e.value.replace(' ', "");
                    if time.ends_with('分') {
                        format!("{}后满", time.replace("小时", "时"))
                    } else {
                        format!("{time}后满")
                    }
                }
                "额外奖励" => format!("奖励{}", e.value),
                _ => format!("{}{}", e.note, e.value),
            })
            .unwrap_or_default();
        tiles.push(tile(metric.label, &metric.value, &caption, metric.progress));
    }
    for task in tasks {
        if task.label != PERIOD_SCORE && !report.metrics.iter().any(|m| m.label == task.label) {
            tiles.push(tile(&task.label, &task.value, &task.note, None));
        }
    }
    if !tiles.is_empty() {
        stack = stack.child(pairs(tiles));
    }
    // 两种玩法共用一栏，给五位数的当前值和上限留出整行宽度。
    if let Some(score) = tasks.iter().find(|t| t.label == PERIOD_SCORE) {
        stack = stack.child(row().flex_none().child(tile(
            &score.label,
            &score.value,
            &score.note,
            None,
        )));
    }
    if let Some(expeditions) = dispatch {
        stack = stack.child(assignments(expeditions, count));
    }
    if let Some(quests) = group("魔神任务") {
        stack = stack
            .child(strong(&quests.title, 14., colors().text))
            .child(pairs(
                quests
                    .rows
                    .iter()
                    .map(|q| tile(&q.label, &q.note, &q.value, None))
                    .collect(),
            ));
    }
    stack
}
