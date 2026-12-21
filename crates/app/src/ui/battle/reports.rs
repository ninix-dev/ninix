//! 在线战绩的周期列表和报告。两列分别滚动，切换周期时保留列表位置。
use super::super::*;
use super::{Battle, Event};
use ninix_records::*;
use std::{collections::HashMap, path::Path, sync::Arc};

fn sheet() -> Div {
    glass().rounded(px(8.)).flex_none().overflow_hidden()
}

fn section(label: &str) -> Div {
    text(label, 16., colors().subtle_text())
        .mt(px(8.))
        .flex_none()
}

fn month_label(month: u32) -> String {
    match month {
        0 => "本月".into(),
        1..=12 => format!("{month} 月"),
        _ => format!("{}-{:02}", month / 100, month % 100),
    }
}

fn period_label(tab: Tab, report: Option<&Report>, period: u32) -> String {
    if tab.monthly() {
        return month_label(period);
    }
    if tab == Tab::Peak
        && let Some(version) = report.and_then(|r| r.caption.split_whitespace().next())
        && version
            .split_once('.')
            .is_some_and(|(a, b)| a.parse::<u8>().is_ok() && b.parse::<u8>().is_ok())
    {
        return version.to_owned();
    }
    // 周期标题有时包含关卡名称，日期取自服务端，不按本地时间推算赛季。
    if let Some(date) = report.and_then(|r| {
        r.caption
            .split_whitespace()
            .find_map(|s| chrono::NaiveDate::parse_from_str(s, "%Y.%m.%d").ok())
    }) {
        return date.format("%Y-%m-%d").to_string();
    }
    match period {
        1 => "当期".into(),
        2 => "上期".into(),
        _ => format!("前 {} 期", period.saturating_sub(1)),
    }
}

fn period_summary(tab: Tab, report: &Report) -> Option<(&'static str, &str)> {
    let (glyph, label) = match tab {
        Tab::Diary => ("sparkle", "当月原石"),
        Tab::Calendar => ("sparkle", "当月星琼"),
        Tab::Monthly => ("sparkle", "菲林"),
        Tab::Abyss => ("star", "渊星"),
        Tab::Theater => ("sparkles", "明星挑战星章"),
        Tab::Onslaught => ("clock", "最佳用时"),
        Tab::Universe => ("trophy", "通关次数"),
        Tab::Shiyu => ("trophy", "评级"),
        Tab::Peak => ("star", "王棋星数"),
        Tab::Assault => ("trophy", "试炼总分"),
        _ => ("star", "获得星数"),
    };
    let metric = report.metrics.iter().find(|m| m.label == label)?;
    Some((glyph, &metric.value))
}

fn period_button(
    cx: &Cx,
    tab: Tab,
    period: u32,
    active: bool,
    report: Option<&Report>,
) -> Stateful<Div> {
    let label = period_label(tab, report, period);
    let mut lines = col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(text(label, 14., colors().text));
    if let Some((glyph, value)) = report.and_then(|r| period_summary(tab, r)) {
        lines = lines.child(
            row()
                .gap(px(5.))
                .child(icon(glyph, 16., colors().warning))
                .child(
                    text(value, 13., colors().subtle_text())
                        .min_w_0()
                        .truncate(),
                ),
        );
    }
    press(cx, Action::Battle(Event::Period(period)))
        .w_full()
        .justify_start()
        .gap(px(8.))
        .py(px(8.))
        .pr(px(6.))
        .rounded(px(4.))
        .bg(rgba(tint(
            if active {
                colors().selection
            } else {
                colors().surface
            },
            0xc8,
        )))
        .hover(|s| s.bg(rgb(colors().hover)))
        .child(
            div()
                .flex_none()
                .w(px(3.))
                .h(px(20.))
                .rounded_full()
                .when(active, |s| s.bg(rgb(colors().primary))),
        )
        .child(lines)
}

fn switch(cx: &Cx, event: Event, label: &str, active: bool) -> Stateful<Div> {
    press(cx, Action::Battle(event))
        .relative()
        .h(px(30.))
        .px(px(10.))
        .rounded(px(5.))
        .bg(rgba(if active {
            tint(colors().selection, 0xff)
        } else {
            0xffffff0e
        }))
        .hover(|s| s.bg(rgb(colors().hover)))
        .child(text(
            label,
            13.,
            if active {
                colors().text
            } else {
                colors().subtle_text()
            },
        ))
        .when(active, |s| {
            s.child(
                div()
                    .absolute()
                    .bottom_0()
                    .h(px(2.))
                    .w(px(20.))
                    .rounded_full()
                    .bg(rgb(colors().primary)),
            )
        })
}

impl Battle {
    fn record_periods(&self, cx: &Cx, width: f32, offline: bool) -> Div {
        let tab = self.query.tab;
        let mut rail = col()
            .flex_none()
            .w(px(width))
            .h_full()
            .pt(px(24.))
            .pb(px(12.))
            .gap(px(12.));
        if self.loading || offline {
            rail = rail.child(
                row()
                    .self_start()
                    .h(px(36.))
                    .flex_none()
                    .px(px(14.))
                    .gap(px(8.))
                    .bg(rgba(tint(colors().primary, 0x20)))
                    .rounded_r(px(18.))
                    .child(icon("refresh-cw", 16., colors().subtle_text()))
                    .child(text(
                        if offline { "离线" } else { "读取中" },
                        13.,
                        colors().subtle_text(),
                    )),
            );
        } else {
            let action = if self.session.is_some() {
                Action::Battle(Event::Refresh)
            } else {
                Action::Battle(Event::WebLogin)
            };
            rail = rail.child(
                button(cx, action, "refresh-cw", "刷新", true)
                    .self_start()
                    .gap(px(8.))
                    .h(px(36.))
                    .px(px(16.))
                    .rounded_l(px(0.))
                    .rounded_r(px(18.)),
            );
        }
        let Some(role) = self.role() else { return rail };
        let mut periods = col()
            .id(format!("periods-{tab:?}"))
            .min_h_0()
            .flex_1()
            .gap(px(8.))
            .px(px(if width < 130. { 6. } else { 12. }))
            .overflow_y_scroll();
        if tab.monthly() {
            let latest = self.current_ledger_month();
            for month in role.months() {
                let summary = Query {
                    period: if latest == Some(month) { 0 } else { month },
                    ..Query::new(tab)
                };
                let report = role.records.get(&summary).and_then(|s| s.reports.first());
                periods = periods.child(period_button(
                    cx,
                    tab,
                    month,
                    self.ledger_month() == month,
                    report,
                ));
            }
        } else if tab.bundled() {
            if let Some(snapshot) = self.cached() {
                for (i, r) in snapshot.reports.iter().enumerate() {
                    let report = if self.multi {
                        r.multiplayer.as_deref().unwrap_or(r)
                    } else {
                        r
                    };
                    periods = periods.child(period_button(
                        cx,
                        tab,
                        i as u32 + 1,
                        self.bundled_index == i,
                        Some(report),
                    ));
                }
            }
        } else if tab.scheduled() {
            for period in [1, 2] {
                let query = Query {
                    period,
                    ..self.query
                };
                let report = role.records.get(&query).and_then(|s| s.reports.first());
                periods = periods.child(period_button(
                    cx,
                    tab,
                    period,
                    self.query.period == period,
                    report,
                ));
            }
        }
        rail.child(periods).when(tab == Tab::Overview, |s| {
            s.child(
                button(
                    cx,
                    Action::Battle(Event::Chronicle),
                    "external-link",
                    "竖版战绩",
                    false,
                )
                .self_start()
                .ml(px(6.))
                .px(px(7.)),
            )
        })
    }

    fn record_switches(&self, cx: &Cx) -> Option<Div> {
        let tab = self.query.tab;
        let mut controls = row().flex_none().flex_wrap().gap(px(4.));
        if tab.monthly() {
            // 星铁与绝区零的明细请求必须指定服务端返回的年月。
            if tab != Tab::Diary && self.ledger_month() == 0 && self.query.currency == 0 {
                return None;
            }
            controls = controls.child(switch(
                cx,
                Event::Currency(0),
                "总览",
                self.query.currency == 0,
            ));
            for (i, name) in tab.currencies().iter().enumerate() {
                let currency = i as u8 + 1;
                controls = controls.child(switch(
                    cx,
                    Event::Currency(currency),
                    &format!("{name}明细"),
                    self.query.currency == currency,
                ));
            }
            return Some(controls);
        }
        if tab == Tab::Onslaught {
            controls = controls
                .child(switch(cx, Event::Multi(false), "单人", !self.multi))
                .child(switch(cx, Event::Multi(true), "多人", self.multi))
                .child(space());
        }
        let summary = match tab {
            Tab::Overview => "统计",
            Tab::Abyss => "角色统计",
            Tab::Theater => "演出统计",
            Tab::Onslaught => "成绩",
            Tab::Universe => "通关记录",
            _ => return None,
        };
        let detail = match tab {
            Tab::Overview => "角色",
            Tab::Universe => "祝福与奇物",
            _ => "详细数据",
        };
        Some(
            controls
                .child(switch(cx, Event::Detail(false), summary, !self.detail))
                .child(switch(cx, Event::Detail(true), detail, self.detail)),
        )
    }

    pub(super) fn record_content(
        &self,
        cx: &Cx,
        width: f32,
        height: f32,
        offline: bool,
        dir: &Path,
    ) -> Div {
        let tab = self.query.tab;
        let rail = if width < 580. { 116. } else { 144. };
        let pad = if width < 580. { 10. } else { 24. };
        let available = (width - rail - 2. * pad).max(0.);
        let report = self.report();
        let mut body = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(pad))
            .pt(px(24.))
            .gap(px(8.));
        if self.role().is_some() {
            body = body.children(self.record_switches(cx));
            if self.query.currency != 0 {
                body = body.child(self.page_controls(cx).flex_none().flex_wrap());
            }
        }
        let mut content = col().w_full().gap(px(8.)).pb(px(24.)).flex_none();
        let mut empty = true;
        let mut message = None;
        if let Some(report) = report {
            message = report.empty;
            let caption = if tab.monthly() {
                let title = if self.query.currency != 0 {
                    tab.title()
                } else if self.query.period == 0 {
                    "实时数据"
                } else {
                    "历史数据"
                };
                format!("{title}   {}", month_label(self.ledger_month()))
            } else if !report.caption.is_empty() {
                format!("统计周期   {}", report.caption)
            } else {
                tab.title().to_owned()
            };
            let mut header =
                row()
                    .gap(px(6.))
                    .flex_wrap()
                    .child(text(caption, 14., colors().subtle_text()));
            if let Some(time) = self.cached().and_then(|s| s.fetched) {
                header = header.child(space()).child(text(
                    format!("更新于 {}", time.format("%m-%d %H:%M")),
                    12.,
                    colors().muted,
                ));
            }
            let layout = Layout {
                tab,
                width: available,
                icons: self.cached().map(|s| &s.icons),
                root: Arc::from(dir),
                game: self.role().map(|r| r.id.game),
                fetch_portraits: self.panel
                    && self.session.is_some()
                    && !offline
                    && !self.loading
                    && self.official.is_none()
                    && self.error.is_none()
                    && report.empty.is_none(),
            };
            // 选择历史月份时，实时数据仍来自当月汇总，不能用明细页或往月数据替代。
            if tab.monthly()
                && self.query.currency == 0
                && self.query.period != 0
                && let Some(latest) = self
                    .role()
                    .and_then(|role| role.records.get(&Query::new(tab)))
                    .and_then(|s| s.reports.first())
                    .filter(|r| !r.metrics.is_empty())
            {
                content = content
                    .child(section("实时数据"))
                    .child(layout.sections(latest, false).id("latest-income"));
            }
            content = content
                .child(header)
                .child(layout.sections(report, self.detail));
            empty = report.metrics.is_empty()
                && report.groups.is_empty()
                && (!layout.show_details(self.detail) || report.detail.is_empty());
            if self.detail && report.detail.is_empty() && message.is_none() {
                message = Some(if tab == Tab::Overview {
                    "米游社未提供展示角色，请检查战绩展示设置。"
                } else {
                    "本期暂无详细数据"
                });
            }
        }
        if empty || message.is_some() {
            let login = self.session.is_none() && !offline && !self.loading;
            let note = message.unwrap_or(if self.loading {
                "正在读取战绩…"
            } else if offline {
                "离线模式下暂无缓存"
            } else if login {
                "登录米游社查看战绩"
            } else if self.error.is_some() {
                "未能读取战绩"
            } else {
                "暂无数据"
            });
            let mut placeholder = col()
                .items_center()
                .justify_center()
                .gap(px(16.))
                .min_h(px(if empty {
                    (height - 160.).max(180.)
                } else {
                    160.
                }))
                .child(
                    row()
                        .size(px(90.))
                        .rounded_full()
                        .justify_center()
                        .bg(rgba(tint(colors().primary, 0x19)))
                        .child(icon(
                            if login { "user" } else { "chart-column" },
                            42.,
                            colors().primary,
                        )),
                )
                .child(
                    text(note, 16., colors().subtle_text())
                        .text_center()
                        .max_w_full(),
                );
            if login {
                placeholder = placeholder.child(button(
                    cx,
                    Action::Battle(Event::WebLogin),
                    "",
                    "登录米游社",
                    true,
                ));
            }
            content = content.child(placeholder);
        }
        let scroll = col()
            .id(format!(
                "record-{:?}-{:?}-{}-{}-{}",
                self.selected, self.query, self.bundled_index, self.multi, self.detail
            ))
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .child(content);
        row()
            .items_start()
            .flex_1()
            .min_w_0()
            .h(px(height))
            .overflow_hidden()
            .child(self.record_periods(cx, rail, offline).id("record-rail"))
            .child(body.id("record-body").child(scroll))
    }
}

struct Layout<'a> {
    tab: Tab,
    width: f32,
    game: Option<GameId>,
    fetch_portraits: bool,
    icons: Option<&'a HashMap<String, String>>,
    root: Arc<Path>,
}

impl Layout<'_> {
    // 原神挑战页可直接下滚到队伍，原有「详细数据」入口可单独聚焦阵容。
    fn show_details(&self, detail: bool) -> bool {
        detail || matches!(self.tab, Tab::Abyss | Tab::Theater)
    }

    fn sections(&self, report: &Report, detail: bool) -> Div {
        let mut sections = col().flex_none().gap(px(8.));
        if !report.metrics.is_empty() && !(detail && self.tab == Tab::Overview) {
            sections = sections.child(self.statistics(&report.metrics));
        }
        if !detail {
            // 月报的每日收入放在收入来源或长明细前面。
            let groups = report.groups.iter().enumerate();
            let add =
                |(i, group): (usize, &Group)| self.group(group, false).id(("report-group", i));
            sections = if self.tab.monthly() {
                sections.children(groups.rev().map(add))
            } else {
                sections.children(groups.map(add))
            };
        }
        if self.show_details(detail) {
            for (i, group) in report.detail.iter().enumerate() {
                sections = sections.child(self.group(group, true).id(("report-detail", i)));
            }
        }
        sections
    }

    fn portrait(&self, name: &str, size: f32) -> Div {
        let badge = row()
            .relative()
            .size(px(size))
            .flex_none()
            .rounded(px(6.))
            .justify_center()
            .bg(fade(
                145.,
                tint(colors().primary, 0x36),
                tint(colors().secondary, 0x13),
            ))
            .when_else(
                name.starts_with('#') || name.is_empty(),
                |s| s.child(icon("user", size * 0.55, colors().subtle_text())),
                |s| {
                    s.child(strong(
                        name.chars().take(1).collect::<String>(),
                        size * 0.42,
                        colors().text,
                    ))
                },
            );
        let Some(game) = self.game.filter(|_| !name.is_empty()) else {
            return badge;
        };
        let url = self.icons.and_then(|icons| icons.get(name)).cloned();
        if url.is_none()
            && (!self.fetch_portraits || game == GameId::Zenless || name.starts_with('#'))
        {
            return badge;
        }
        badge.child(super::portraits::face(
            self.root.clone(),
            game,
            name.to_owned(),
            url,
            self.fetch_portraits,
        ))
    }

    fn statistics(&self, metrics: &[Metric]) -> Div {
        let capacity = (self.width / 108.).floor().clamp(1., 4.) as usize;
        let columns = metrics.len().div_ceil(metrics.len().div_ceil(capacity));
        let mut stats = sheet().p(px(10.)).gap(px(10.));
        for (chunk, group) in metrics.chunks(columns).enumerate() {
            let mut line = row().items_stretch().gap(px(8.));
            for (index, metric) in group.iter().enumerate() {
                let star = metric.label.ends_with("星数")
                    || matches!(metric.label, "渊星" | "明星挑战星章");
                let mut block = col()
                    .min_w_0()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(3.))
                    .child(text(metric.label, 13., colors().subtle_text()).text_center())
                    .child(
                        row()
                            .gap(px(5.))
                            .max_w_full()
                            .when(star, |s| s.child(icon("star", 17., colors().warning)))
                            .child(
                                strong(&metric.value, 17., colors().text)
                                    .min_w_0()
                                    .text_center(),
                            ),
                    );
                if let Some((part, total)) = metric.progress {
                    block = block.child(meter(
                        ("report-meter", chunk * columns + index),
                        part,
                        total,
                        colors().primary,
                    ));
                }
                line = line.child(block);
            }
            stats = stats.child(line);
        }
        stats
    }

    fn table(&self, rows: &[Line]) -> Div {
        let narrow = self.width < 360.;
        let mut table = sheet();
        for (i, item) in rows.iter().enumerate() {
            let mut line = row()
                .gap(px(8.))
                .min_h(px(36.))
                .py(px(6.))
                .px(px(if narrow { 10. } else { 18. }))
                .when(i % 2 == 1, |s| s.bg(rgba(0xffffff0b)));
            let label = text(&item.label, 14., colors().text);
            if self.tab == Tab::Abyss && !item.label.starts_with("第 ") && !item.note.is_empty() {
                line = line.child(self.portrait(&item.note, 30.));
            }
            let note = text(&item.note, 13., colors().subtle_text());
            if narrow || item.note.is_empty() {
                line = line.child(
                    col()
                        .min_w_0()
                        .flex_1()
                        .gap(px(2.))
                        .child(label)
                        .when(!item.note.is_empty(), |s| s.child(note)),
                );
            } else {
                line = line
                    .child(label.flex_1().min_w_0())
                    .child(note.flex_1().min_w_0());
            }
            if let Some(p) = item.percent {
                line = line.child(div().flex_1().child(meter(
                    ("area", i),
                    p,
                    100,
                    colors().primary,
                )));
            }
            if !item.value.is_empty() {
                line = line.child(
                    strong(&item.value, 14., colors().text)
                        .text_right()
                        .max_w(relative(0.42)),
                );
            }
            table = table.child(line);
        }
        table
    }

    fn ranks(&self, rows: &[Line]) -> Div {
        let count = rows
            .iter()
            .take_while(|line| line.label == "出战次数")
            .count();
        let (picked, rest) = rows.split_at(count);
        let mut result = col().flex_none().gap(px(8.));
        if !picked.is_empty() {
            let mut strip = row()
                .justify_center()
                .items_start()
                .flex_wrap()
                .gap(px(12.));
            for entry in picked {
                strip = strip.child(
                    col()
                        .items_center()
                        .w(px(84.))
                        .gap(px(3.))
                        .child(self.portrait(&entry.note, 60.))
                        .child(
                            text(&entry.note, 13., colors().text)
                                .max_w_full()
                                .text_center(),
                        )
                        .child(strong(format!("{} 次", entry.value), 13., colors().primary)),
                );
            }
            result = result
                .child(section("出战次数"))
                .child(sheet().p(px(12.)).child(strip));
        }
        if !rest.is_empty() {
            result = result.child(section("战斗数据榜")).child(self.table(rest));
        }
        result
    }

    fn team(&self, item: &Line) -> Div {
        let mut members = row().flex_wrap().items_start().gap(px(8.));
        let size = if self.width < 380. { 40. } else { 50. };
        for member in item.note.split("   ·   ") {
            let (name, level) = member.split_once(" Lv.").unwrap_or((member, ""));
            members = members.child(
                col()
                    .items_center()
                    .flex_none()
                    .gap(px(2.))
                    .w(px(size + 18.))
                    .child(self.portrait(name, size))
                    .child(text(name, 12., colors().text).text_center().max_w_full())
                    .when(!level.is_empty(), |s| {
                        s.child(text(format!("Lv.{level}"), 12., colors().subtle_text()))
                    }),
            );
        }
        col()
            .gap(px(8.))
            .min_w_0()
            .child(
                row()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(text(&item.label, 13., colors().subtle_text()))
                    .child(space())
                    .child(strong(&item.value, 13., colors().primary)),
            )
            .child(members)
    }

    fn battle_card(&self, group: &Group, detail: bool) -> Div {
        let mut card = sheet().px(px(14.)).py(px(12.)).gap(px(10.));
        if !group.title.is_empty() {
            card = card.child(strong(&group.title, 16., colors().text));
        }
        let parallel = self.width >= 636.
            && group.rows.len() == 2
            && group.rows.iter().all(|line| {
                line.label.starts_with("队伍") || matches!(line.label.as_str(), "上半" | "下半")
            });
        let mut teams = if parallel { row().items_start() } else { col() }.gap(px(12.));
        for (i, item) in group.rows.iter().enumerate() {
            let lineup = !item.note.is_empty()
                && (matches!(
                    item.label.as_str(),
                    "上半" | "下半" | "出战" | "代理人" | "缓存角色"
                ) || item.label.starts_with("队伍")
                    || self.tab == Tab::Shiyu
                    || (self.tab == Tab::Onslaught && !detail));
            if i > 0 && lineup && !parallel {
                teams = teams.child(divider());
            }
            if lineup {
                teams = teams.child(self.team(item).when(parallel, |s| s.flex_1()));
            } else {
                teams = teams.child(
                    row()
                        .items_start()
                        .gap(px(8.))
                        .flex_wrap()
                        .child(text(&item.label, 13., colors().subtle_text()))
                        .child(text(&item.note, 13., colors().text).flex_1().min_w_0())
                        .when(!item.value.is_empty(), |s| {
                            s.child(strong(&item.value, 13., colors().primary))
                        }),
                );
            }
        }
        card.child(teams)
    }

    fn group(&self, group: &Group, detail: bool) -> Div {
        match self.tab {
            Tab::Abyss if !detail && group.title == "角色战斗统计" => {
                return self.ranks(&group.rows);
            }
            Tab::Diary | Tab::Calendar | Tab::Monthly
                if group.rows.iter().any(|r| r.percent.is_some()) =>
            {
                return income_chart(group);
            }
            Tab::Diary | Tab::Calendar | Tab::Monthly if group.title.starts_with("本页每日") => {
                return daily_income(group);
            }
            Tab::Abyss | Tab::Theater if detail => return self.battle_card(group, true),
            Tab::Hall
            | Tab::Fiction
            | Tab::Shadow
            | Tab::Onslaught
            | Tab::Shiyu
            | Tab::Peak
            | Tab::Assault
            | Tab::Universe => return self.battle_card(group, detail),
            _ => (),
        }
        col()
            .gap(px(8.))
            .flex_none()
            .when(!group.title.is_empty(), |s| s.child(section(&group.title)))
            .child(self.table(&group.rows))
    }
}

fn daily_income(group: &Group) -> Div {
    let maximum = group
        .rows
        .iter()
        .filter_map(|r| r.value.parse::<usize>().ok())
        .max()
        .unwrap_or(0);
    let mut days = sheet().p(px(12.)).gap(px(4.));
    for (i, item) in group.rows.iter().enumerate() {
        let amount = item.value.parse().unwrap_or(0);
        days = days.child(
            row()
                .gap(px(10.))
                .child(text(&item.label, 13., colors().subtle_text()).w(px(45.)))
                .child(div().flex_1().child(meter(
                    ("daily-income", i),
                    amount,
                    maximum,
                    colors().secondary,
                )))
                .child(
                    strong(&item.value, 13., colors().text)
                        .min_w(px(54.))
                        .text_right(),
                ),
        );
    }
    col()
        .flex_none()
        .gap(px(8.))
        .child(section(&group.title))
        .child(days)
}

fn income_chart(group: &Group) -> Div {
    let palette = [
        0x71b5f3, 0x66cebd, 0xefcc74, 0xec9b85, 0xc9a2ee, 0x8ed0ed, 0xe78fb8, 0x98c67c,
    ];
    let total: f32 = group
        .rows
        .iter()
        .filter_map(|r| r.percent)
        .map(|n| n as f32)
        .sum();
    let mut bar = row().h(px(20.)).rounded(px(4.)).overflow_hidden();
    let mut legend = row().flex_wrap().gap(px(12.));
    for (i, source) in group.rows.iter().enumerate() {
        let color = rgb(palette[i % palette.len()]);
        if let Some(percent) = source.percent.filter(|p| *p > 0) {
            bar = bar.child(div().h_full().w(relative(percent as f32 / total)).bg(color));
        }
        legend = legend.child(
            row()
                .gap(px(5.))
                .max_w_full()
                .child(div().size(px(14.)).rounded(px(3.)).bg(color).flex_none())
                .child(text(&source.label, 13., colors().text))
                .child(text(&source.note, 13., colors().subtle_text()))
                .child(strong(&source.value, 13., colors().text)),
        );
    }
    col()
        .flex_none()
        .gap(px(8.))
        .child(section(&group.title))
        .child(
            sheet()
                .gap(px(12.))
                .p(px(16.))
                .when(total > 0., |s| s.child(bar))
                .child(legend),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn period_buttons_use_the_reported_period_even_across_new_year() {
        let report = Report {
            caption: "3.8   ·   挑战   ·   2025.12.20 – 2026.01.15".into(),
            ..Default::default()
        };
        assert_eq!(period_label(Tab::Hall, Some(&report), 2), "2025-12-20");
        assert_eq!(period_label(Tab::Peak, Some(&report), 3), "3.8");
        assert_eq!(period_label(Tab::Abyss, None, 2), "上期");
        assert_eq!(period_label(Tab::Diary, None, 12), "12 月");
        assert_eq!(period_label(Tab::Calendar, None, 202601), "2026-01");
    }

    #[test]
    fn score_does_not_substitute_an_unrelated_metric_for_missing_stars() {
        let mut report = Report::default();
        report.metric("最高关卡", "12");
        assert_eq!(period_summary(Tab::Hall, &report), None);
        report.metric("获得星数", "35");
        assert_eq!(period_summary(Tab::Hall, &report), Some(("star", "35")));
    }
}
