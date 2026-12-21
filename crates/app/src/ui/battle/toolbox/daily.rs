//! 首页实时便笺和详情卡片。
use super::*;
use chrono::Local;

mod cards;
use cards::{daily_cards, summary_metric};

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
                .child(motion::flyout(content, "daily-in", true)),
        )
    }
}
