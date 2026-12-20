//! 首页实时便笺和详情卡片。
use super::*;
use chrono::Local;

// GPUI 的 svg() 只绘制透明度蒙版。彩色资源用 img() 加载，保留原有渐变。
enum NoteIcon {
    Tinted(&'static str),
    Color(&'static str),
}

impl NoteIcon {
    fn render(self, side: f32, tone: u32) -> gpui::AnyElement {
        match self {
            Self::Tinted(name) => icon(name, side, tone).into_any_element(),
            Self::Color(path) => img(path)
                .size(px(side))
                .flex_none()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
        }
    }
}

fn energy_style(game: GameId) -> (NoteIcon, u32) {
    match game {
        GameId::Genshin => (NoteIcon::Tinted("resin"), 0xb7eaff),
        GameId::StarRail => (NoteIcon::Color("icons/trailblaze-power.svg"), 0xc9a6ff),
        GameId::Zenless => (NoteIcon::Color("icons/battery-charge.svg"), 0xe8ff7f),
    }
}

impl Ninix {
    pub(in crate::ui) fn daily_summary(&self, cx: &Cx, game: GameId) -> Stateful<Div> {
        let b = &self.battle;
        let (symbol, tone) = energy_style(game);
        let card = press(cx, action(Event::Daily))
            .h(px(48.))
            .w(px(124.))
            .rounded(px(R))
            .gap(px(9.))
            .hover(|s| s.bg(rgba(0xffffff20)));
        let note = b.daily_note(game);
        let Some((note, energy)) = note.and_then(|s| Some((s, s.energy(game)?))) else {
            let label = if b.is_backup() {
                "暂无快照"
            } else if b.session.is_none() {
                "实时便笺"
            } else if b.selected.is_none() {
                "暂无角色"
            } else if b.error.is_some() {
                "刷新失败"
            } else if self.media.offline() {
                "暂无缓存"
            } else if b.loading {
                "刷新中…"
            } else {
                "暂无数据"
            };
            let tip = if b.session.is_none() && !b.is_backup() {
                format!("登录米游社查看{}", energy_label(game))
            } else {
                "查看实时便笺".into()
            };
            return card
                .tooltip(hint(tip))
                .child(symbol.render(22., tone))
                .child(strong(label, 14., 0xffffff));
        };

        let status = if b.is_backup() {
            Some("快照")
        } else if self.media.offline() || b.error.is_some() {
            Some("缓存")
        } else {
            None
        };
        let mut headline = row().gap(px(4.)).w_full();
        if let Some(label) = status {
            headline = headline.child(
                text(label, 11., tone)
                    .rounded(px(5.))
                    .bg(rgba(tint(tone, 0x20)))
                    .px(px(4.))
                    .py(px(1.)),
            );
        } else {
            headline = headline.child(symbol.render(20., tone));
        }
        if let Some((current, max)) = energy.progress {
            headline = headline
                .child(num(current.to_string(), 18., 0xffffff))
                .child(num(format!("/ {max}"), 13., 0xd8e0f2));
        } else {
            headline = headline.child(num(&energy.value, 17., 0xffffff));
        }
        if let Some(eta) = note.energy_time(game, Local::now()) {
            // 快照的相对时长比时刻长，收紧单位间距以完整显示两位数的小时和分钟。
            let eta = if note.fetched.is_none() {
                eta.replace(' ', "")
            } else {
                eta
            };
            headline = headline
                .child(space())
                .child(text(eta, 12., tone).truncate());
        }
        let mut summary = col().w_full().gap(px(6.)).child(headline);
        if let Some((current, max)) = energy.progress {
            summary = summary.child(
                meter("home-energy", current, max, tone)
                    .h(px(4.))
                    .flex_none(),
            );
        }

        // 使用当前便笺已有的指标，任务或资源缺失时不显示占位数值。
        let extras = note
            .reports
            .first()
            .into_iter()
            .flat_map(|report| &report.metrics)
            .filter(|m| m.label != energy.label)
            .take(2);
        let mut stats = row().gap(px(8.)).w_full();
        let mut expanded = false;
        for metric in extras {
            if expanded {
                stats = stats.child(div().w(px(1.)).h(px(26.)).bg(rgba(0xffffff30)));
            }
            stats = stats.child(summary_metric(metric));
            expanded = true;
        }
        if expanded {
            summary = summary.child(stats);
        }
        let mut tip = format!("实时便笺 · {}", energy.label);
        if let Some(fetched) = note.fetched {
            tip.push_str(&format!(" · {} 更新", fetched.format("%H:%M")));
        }
        card.w(px(228.))
            .px(px(12.))
            .when(expanded, |s| s.h(px(home::SHORTCUT_HEIGHT)))
            .tooltip(hint(tip))
            .child(summary)
    }

    pub(in crate::ui) fn daily_flyout(&self, cx: &Cx, height: f32) -> Div {
        let b = &self.battle;
        let note = self
            .lib
            .data
            .selected_game()
            .and_then(|game| b.daily_note(game).map(|s| (game, s)));
        let mut head = row()
            .h(px(40.))
            .flex_none()
            .gap(px(10.))
            .child(b.portrait_badge(38.));
        if let Some(role) = b.role() {
            head = head.child(details(role));
        } else {
            head = head.child(strong("实时便笺", 16., colors().text).flex_1());
        }
        if b.is_backup() {
            head = head.child(
                text("本地快照", 12., colors().primary)
                    .bg(rgba(tint(colors().primary, 0x18)))
                    .rounded_full()
                    .px(px(9.))
                    .py(px(3.)),
            );
        } else if b.loading {
            head = head.child(text("刷新中…", 12., colors().subtle_text()));
        } else if let Some(fetched) = note.and_then(|(_, s)| s.fetched) {
            let format = if fetched.date_naive() == Local::now().date_naive() {
                "%H:%M 更新"
            } else {
                "%m-%d %H:%M 更新"
            };
            head = head.child(text(
                fetched.format(format).to_string(),
                12.,
                colors().subtle_text(),
            ));
        }
        if b.session.is_some() && !b.is_backup() && !self.media.offline() {
            head = head.child(
                small(cx, action(Event::Refresh), "refresh-cw")
                    .rounded_full()
                    .bg(rgba(0xffffff0d))
                    .tooltip(hint("刷新便笺")),
            );
        }

        // 标题和刷新按钮固定，内容较多时只滚动下方的卡片。
        let mut body = col()
            .id("daily-note")
            .w_full()
            .min_h_0()
            // 预留标题、面板边距和窗口底部的空隙。
            .max_h(px((height - home::FLYOUT_TOP - 100.).max(100.)))
            .overflow_y_scroll()
            .gap(px(10.));
        if b.session.is_none() && !b.is_backup() {
            body = body
                .child(text(
                    "登录米游社后，在这里查看体力恢复、任务和派遣进度。",
                    13.,
                    colors().subtle_text(),
                ))
                .child(button(
                    cx,
                    action(Event::WebLogin),
                    "user",
                    "登录米游社",
                    true,
                ));
        } else if let Some(error) = &b.error {
            body = body
                .child(text(error, 13., colors().warning).flex_none())
                .child(b.record_actions(cx).flex_none());
        } else if self.media.offline() && !b.is_backup() {
            body = body.child(
                text(
                    "仅用缓存，开启联网更新后可刷新便笺。",
                    13.,
                    colors().subtle_text(),
                )
                .flex_none(),
            );
        }
        if let Some((game, snapshot)) = note
            && let Some(report) = snapshot.reports.first()
            && (!report.metrics.is_empty() || !report.groups.is_empty())
        {
            body = body.child(daily_cards(game, snapshot, report));
        } else if b.is_backup() {
            body = body.child(subtitle("备份中没有便笺"));
        } else if b.session.is_some() && !b.loading && b.error.is_none() && !self.media.offline() {
            body = body.child(subtitle(if b.selected.is_none() {
                "暂无角色"
            } else {
                "暂无便笺数据"
            }));
        }
        let content = col()
            .occlude()
            .w(px(392.))
            .rounded(px(18.))
            .border_1()
            .border_color(rgba(0xffffff22))
            .bg(rgba(tint(colors().elevated, 0xfa)))
            .shadow_lg()
            .p(px(14.))
            .gap(px(12.))
            .child(head)
            .child(body);
        layer().child(dismiss(cx, Event::Daily)).child(
            div()
                .absolute()
                .top(px(home::FLYOUT_TOP))
                .right(px(home::FLYOUT_RIGHT))
                .child(motion::enter(content, "daily-in", 5., 130)),
        )
    }
}

fn summary_metric(metric: &Metric) -> Div {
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
        "参量质变仪" | "差分宇宙" => (Tinted("sparkles"), colors().secondary),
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

fn daily_cards(game: GameId, snapshot: &Snapshot, report: &Report) -> Div {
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
        if !report.metrics.iter().any(|m| m.label == task.label) {
            tiles.push(tile(&task.label, &task.value, &task.note, None));
        }
    }
    if !tiles.is_empty() {
        stack = stack.child(pairs(tiles));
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
