//! 首页时长弹窗。同一份安装的历史在后台加载，显示时再叠加本次运行的秒数。
use super::*;
use crate::play::history::{self, History, Range, Slot};
use anyhow::{Context as _, Result};
use chrono::{Local, NaiveDate};
use gpui::{FocusHandle, Transformation, radians};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Event {
    Open,
    Close,
    Range(Range),
    DayStart(u8),
}

fn action(event: Event) -> Action {
    Action::Playtime(event)
}

pub(crate) struct Dialog {
    focus: FocusHandle,
    path: PathBuf,
    range: Range,
    data: Option<History>,
    live: Option<String>,
    generation: u64,
    error: bool,
}

impl Ninix {
    pub(crate) fn playtime_event(&mut self, event: Event, cx: &mut Cx) -> Result<()> {
        match event {
            Event::Close => self.playtime = None,
            Event::Open => {
                let path = self
                    .lib
                    .data
                    .current()
                    .context("请先选择已添加的游戏")?
                    .path
                    .clone();
                self.playtime = Some(Dialog {
                    focus: cx.focus_handle(),
                    path,
                    range: Range::Days,
                    data: None,
                    live: None,
                    generation: 0,
                    error: false,
                });
                self.load_playtime(cx);
            }
            Event::Range(range) => {
                if let Some(dialog) = &mut self.playtime {
                    dialog.range = range;
                }
            }
            Event::DayStart(hour) => {
                if hour < 24 && self.playtime.is_some() {
                    self.media.set_day_start(&self.lib.dir, hour)?;
                    self.load_playtime(cx);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn refresh_playtime(&mut self, cx: &mut Cx) {
        let Some(dialog) = &self.playtime else { return };
        let current = self.lib.session(self.lib.data.selected).map(|s| s.id());
        if current != dialog.live.as_deref()
            || dialog.data.as_ref().is_some_and(|data| {
                data.today != history::day(Local::now().naive_local(), data.hour)
            })
        {
            self.load_playtime(cx);
        }
    }

    fn load_playtime(&mut self, cx: &mut Cx) {
        let Some(d) = &mut self.playtime else { return };
        d.generation += 1;
        d.data = None;
        d.error = false;
        d.live = self
            .lib
            .session(self.lib.data.selected)
            .map(|s| s.id().to_owned());
        let (generation, focus, path, live) = (
            d.generation,
            d.focus.clone(),
            d.path.clone(),
            d.live.clone(),
        );
        let db = self.lib.db.clone();
        let hour = self.media.day_start();
        // 按保存队列顺序读取，避免刚退出的游戏漏掉最后一段时间。
        let saved = self.lib.checkpoint();
        let load = cx.background_spawn(async move {
            saved?.wait().await?;
            let records = db.play_sessions(&path)?;
            Ok::<_, anyhow::Error>(History::build(
                Local::now().naive_local(),
                hour,
                records,
                live.as_deref(),
            ))
        });
        cx.spawn(async move |this, cx| {
            let result = load.await;
            let _ = this.update(cx, |app, cx| {
                let Some(d) = &mut app.playtime else { return };
                if d.focus != focus
                    || d.generation != generation
                    || app
                        .lib
                        .data
                        .current()
                        .is_none_or(|game| game.path != d.path)
                {
                    return;
                }
                d.error = result.is_err();
                d.data = result.ok();
                cx.notify();
            });
        })
        .detach();
    }
}

fn dates(start: NaiveDate, end: NaiveDate) -> String {
    if start == end {
        return start.to_string();
    }
    format!("{} 至 {}", start, end)
}

fn chart(slots: &[Slot], range: Range) -> Div {
    let peak = slots.iter().map(|s| s.seconds).max().unwrap_or_default();
    if peak == 0 {
        return col()
            .h(px(176.))
            .gap(px(8.))
            .items_center()
            .justify_center()
            .child(icon("clock", 28., colors().muted))
            .child(strong("这段时间没有游玩明细", 15., colors().text))
            .child(subtitle("仅有累计时长的旧记录会保留在总计中。"));
    }
    let mut graph = row().w_full().items_end().gap(px(4.));
    for (i, slot) in slots.iter().enumerate() {
        let label = match range {
            Range::Months => slot.start.format("%m月").to_string(),
            _ => slot.start.format("%m/%d").to_string(),
        };
        let top = slot.seconds == peak;
        let color = if top {
            colors().secondary
        } else {
            colors().primary
        };
        let height = if slot.seconds == 0 {
            2.
        } else {
            (124. * slot.seconds as f32 / peak as f32).max(4.)
        };
        let tip = format!(
            "{}  ·  {}",
            dates(slot.start, slot.end),
            duration(slot.seconds)
        );
        graph =
            graph.child(
                col()
                    .id(("time-bar", i))
                    .flex_1()
                    .min_w_0()
                    .h(px(176.))
                    .justify_end()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(8.))
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .tooltip(hint(tip))
                    .when(slot.seconds > 0, |s| {
                        let t = slot.seconds;
                        let value = if t < 60 {
                            format!("{t}s")
                        } else if t < 3600 {
                            format!("{}m", t / 60)
                        } else {
                            format!("{}:{:02}", t / 3600, t % 3600 / 60)
                        };
                        s.child(
                            num(value, 12., if top { color } else { colors().subtle_text() })
                                .max_w(px(44.))
                                .truncate(),
                        )
                    })
                    .child(div().rounded(px(5.)).w(px(22.)).h(px(height)).bg(
                        if slot.seconds == 0 {
                            rgb(colors().disabled)
                        } else {
                            rgb(color)
                        },
                    ))
                    .child(text(
                        label,
                        12.,
                        if top { color } else { colors().subtle_text() },
                    )),
            );
    }
    col()
        .relative()
        .child(
            layer()
                .pt(px(22.))
                .pb(px(24.))
                .flex()
                .flex_col()
                .justify_between()
                .children((0..4).map(|_| divider())),
        )
        .child(graph)
}

impl Dialog {
    fn content(&self, app: &Ninix) -> Div {
        let Some(mut history) = self.data.clone() else {
            let label = if self.error {
                "读取游玩记录失败，请关闭后重试"
            } else {
                "正在读取游玩记录…"
            };
            return col()
                .h(px(296.))
                .justify_center()
                .items_center()
                .child(subtitle(label));
        };
        let i = app.lib.data.selected;
        if let Some(session) = app.lib.session(i) {
            history.add(&session.record(false), Local::now().naive_local());
        }
        let slots = history.slots(self.range);
        let total = slots.iter().map(|s| s.seconds).sum();
        let active = slots.iter().map(|s| s.active).sum::<usize>();
        let peak = slots.iter().map(|s| s.seconds).max().unwrap_or(0);
        let metric = |label: &str, value: String, color| {
            col()
                .gap(px(4.))
                .flex_1()
                .child(text(label, 13., colors().subtle_text()))
                .child(strong(value, 19., color).truncate())
        };
        col()
            .gap(px(14.))
            .child(
                row()
                    .rounded(px(12.))
                    .p(px(14.))
                    .bg(rgb(colors().background))
                    .child(metric(
                        "累计游玩",
                        duration(app.lib.seconds(i)),
                        colors().text,
                    ))
                    .child(metric("所选时段", duration(total), colors().primary))
                    .child(metric("游玩天数", format!("{active} 天"), colors().text))
                    .child(metric(
                        match self.range {
                            Range::Days => "单日最长",
                            Range::Weeks => "单周最长",
                            Range::Months => "单月最长",
                        },
                        duration(peak),
                        colors().secondary,
                    )),
            )
            .child(
                row()
                    .child(subtitle(&dates(slots[0].start, history.today)))
                    .child(space())
                    .when(peak > 0, |s| s.child(subtitle("悬停查看各时段记录"))),
            )
            .child(chart(&slots, self.range))
    }

    pub(super) fn render(&self, app: &Ninix, window: &mut Window, cx: &mut Cx) -> impl IntoElement {
        if !self.focus.is_focused(window) {
            self.focus.focus(window, cx);
        }
        let name = app.lib.data.current_name().unwrap_or("游戏");
        let hour = app.media.day_start();
        let card = col()
            .id("playtime-card")
            .occlude()
            .w(px(748.))
            .p(px(24.))
            .gap(px(18.))
            .rounded(px(18.))
            .bg(rgb(colors().surface))
            .border_1()
            .border_color(rgb(colors().border))
            .shadow_lg()
            .child(
                row()
                    .gap(px(9.))
                    .child(app.game_icon(name, 42.))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(strong("游玩统计", 20., colors().text))
                            .child(
                                subtitle(&app.installs.label(&self.path).map_or_else(
                                    || name.to_string(),
                                    |region| format!("{name} · {region}"),
                                ))
                                .truncate()
                                .id("playtime-path")
                                .tooltip(hint(self.path.display().to_string())),
                            ),
                    )
                    .children(
                        [
                            (Range::Days, "近 15 天"),
                            (Range::Weeks, "近 12 周"),
                            (Range::Months, "近 12 个月"),
                        ]
                        .map(|(r, label)| {
                            chip(cx, action(Event::Range(r)), label, self.range == r)
                        }),
                    )
                    .child(small(cx, action(Event::Close), "x")),
            )
            .child(self.content(app))
            .child(divider())
            .child(
                row()
                    .gap(px(8.))
                    .child(subtitle("每日起点"))
                    .child(
                        press(cx, action(Event::DayStart((hour + 23) % 24)))
                            .size(px(34.))
                            .rounded(px(10.))
                            .hover(|s| s.bg(rgb(colors().hover)))
                            .tooltip(hint("提前一小时"))
                            .child(
                                icon("chevron-right", 17., colors().text).with_transformation(
                                    Transformation::rotate(radians(std::f32::consts::PI)),
                                ),
                            ),
                    )
                    .child(num(format!("{hour:02}:00"), 15., colors().text))
                    .child(small(
                        cx,
                        action(Event::DayStart((hour + 1) % 24)),
                        "chevron-right",
                    ))
                    .child(subtitle("按本地时间划分，每周从周一开始"))
                    .child(space())
                    .child(button(
                        cx,
                        Action::Go(Page::Games),
                        "gamepad-2",
                        "游戏库",
                        false,
                    )),
            );
        layer()
            .id("playtime")
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, event: &gpui::KeyDownEvent, _, cx| {
                cx.stop_propagation();
                if event.keystroke.key == "escape" {
                    app.dispatch(action(Event::Close), cx)
                }
            }))
            .child(
                layer()
                    .id("playtime-dismiss")
                    .bg(rgba(0x050718aa))
                    .on_click(cx.listener(|app, _, _, cx| app.dispatch(action(Event::Close), cx))),
            )
            .child(motion::enter(card, "playtime-open", 8., 160))
    }
}
