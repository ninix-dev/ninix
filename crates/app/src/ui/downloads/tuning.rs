//! 下载设置使用独立草稿。只有应用设置成功后才更新所有任务共用的带宽上限。
use super::*;
use crate::download::Tuning;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Edit {
    Open,
    Focus,
    Limit(u16),
    Threads(u8),
    Apply,
}

fn edit(e: Edit) -> Action {
    action(Event::Tuning(e))
}
pub(in crate::ui) fn open() -> Action {
    edit(Edit::Open)
}

pub(super) struct Draft {
    rate: String,
    selected: bool,
    editing: bool,
    threads: u8,
}

fn parse_limit(text: &str) -> Option<u32> {
    let rate = text.parse::<f64>().ok()?;
    if rate == 0. {
        return Some(0);
    }
    (0.01..=1024.)
        .contains(&rate)
        .then(|| (rate * 1024.).round() as u32)
}

impl Draft {
    fn new(tuning: Tuning) -> Self {
        let rate = (tuning.limit_kib as f64 * 100. / 1024.).round() / 100.;
        Self {
            rate: rate.to_string(),
            selected: false,
            editing: false,
            threads: tuning.threads,
        }
    }

    fn speed_panel(&self, cx: &Cx, limit: Option<u32>) -> Div {
        let c = colors();
        let field = press_named(cx, edit(Edit::Focus), "rate")
            .cursor_text()
            .child(
                readout()
                    .justify_center()
                    .border_1()
                    .border_color(rgba(if limit.is_none() {
                        tint(c.error, 0xff)
                    } else if self.editing {
                        tint(c.primary, 0xff)
                    } else {
                        0xffffff15
                    }))
                    .when(limit.is_some(), |s| {
                        s.hover(|s| s.border_color(rgb(c.primary)))
                    })
                    .when(!self.editing && limit == Some(0), |s| {
                        s.child(strong("不限速", 20., c.primary))
                    })
                    .when(self.editing || limit != Some(0), |s| {
                        s.child(num(&self.rate, 26., c.primary).when(self.selected, |s| {
                            s.bg(rgb(c.selection)).text_color(rgb(c.text))
                        }))
                        .when(self.editing && !self.selected, |s| {
                            s.child(div().h(px(24.)).w(px(1.)).bg(rgb(c.primary)))
                        })
                    }),
            );
        let speeds = [0, 1, 5, 10, 20, 50, 100];
        let preset = speeds
            .into_iter()
            .find(|&v| limit == Some(u32::from(v) * 1024));
        let buttons = speeds.map(|v| {
            let label = if v == 0 {
                "不限速".into()
            } else {
                v.to_string()
            };
            chip(
                cx,
                edit(Edit::Limit(v)),
                label,
                !self.editing && preset == Some(v),
            )
        });
        let custom = chip(
            cx,
            edit(Edit::Focus),
            "自定义",
            self.editing || preset.is_none(),
        );
        option_panel(
            "chart-column",
            "总下载限速",
            "MiB/s",
            "所有任务共享，应用后立即生效。",
        )
        .child(field)
        .child(presets(buttons.into_iter().chain([custom])))
    }

    fn thread_panel(&self, cx: &Cx) -> Div {
        let n = self.threads;
        let label = |v: u8| {
            if v == 0 {
                "自动".to_owned()
            } else {
                v.to_string()
            }
        };
        let step = |next: u8, glyph: &str| {
            if next == n {
                row()
                    .size(px(34.))
                    .justify_center()
                    .child(icon(glyph, 17., colors().muted))
            } else {
                row().child(small(cx, edit(Edit::Threads(next)), glyph))
            }
        };
        let field = readout()
            .px(px(10.))
            .justify_between()
            .child(step(n.saturating_sub(1), "minus"))
            .child(if n == 0 {
                strong(label(n), 20., colors().primary)
            } else {
                num(label(n), 26., colors().primary)
            })
            .child(step((n + 1).min(16), "plus"));
        let buttons =
            [0, 1, 2, 4, 6, 8, 12, 16].map(|v| chip(cx, edit(Edit::Threads(v)), label(v), n == v));
        option_panel(
            "sliders-horizontal",
            "下载线程",
            "每个任务",
            "新建任务或恢复下载时生效。",
        )
        .child(field)
        .child(presets(buttons))
    }

    pub(super) fn render(&self, cx: &Cx) -> Div {
        let limit = parse_limit(&self.rate);
        let c = colors();
        let header = preferences::dialog_header("download", "下载设置")
            .child(space())
            .child(small(cx, action(Event::Close), "x"));
        let note = if limit.is_none() {
            text("请将限速设为 0 或 0.01 至 1024 MiB/s。", 13., c.error)
        } else if self.editing {
            subtitle("支持两位小数，按 Enter 应用设置。")
        } else {
            subtitle("自定义限速范围为 0.01 至 1024 MiB/s，填 0 不限速。")
        };
        let footer = row()
            .gap(px(10.))
            .child(icon(
                "info",
                16.,
                if limit.is_none() { c.error } else { c.accent },
            ))
            .child(note)
            .child(space())
            .child(button(cx, action(Event::Close), "", "取消", false).w(px(82.)))
            .child(
                button(cx, edit(Edit::Apply), "check", "应用", true)
                    .w(px(96.))
                    .when(limit.is_none(), |s| s.cursor_default().opacity(0.45)),
            );
        col()
            .child(header)
            .child(preferences::separator())
            .child(
                row()
                    .py(px(16.))
                    .gap(px(14.))
                    .child(self.speed_panel(cx, limit))
                    .child(self.thread_panel(cx)),
            )
            .child(footer)
    }
}

fn option_panel(glyph: &str, title: &str, unit: &str, detail: &str) -> Div {
    preferences::surface()
        .flex_1()
        .py(px(16.))
        .gap(px(14.))
        .child(
            col()
                .gap(px(4.))
                .child(
                    heading(glyph, title, colors().primary)
                        .child(space())
                        .child(
                            text(unit, 13., colors().accent)
                                .rounded(px(7.))
                                .px(px(8.))
                                .py(px(3.))
                                .bg(rgba(0xffffff12)),
                        ),
                )
                .child(subtitle(detail)),
        )
}

fn readout() -> Div {
    let c = colors();
    row()
        .relative()
        .w_full()
        .h(px(58.))
        .rounded(px(11.))
        .overflow_hidden()
        .bg(fade(110., tint(c.primary, 0x28), tint(c.secondary, 0x0e)))
        .child(
            stars()
                .absolute()
                .right(px(-44.))
                .bottom(px(-2.))
                .w(px(164.))
                .h(px(48.))
                .opacity(0.14),
        )
}

fn presets(buttons: impl IntoIterator<Item = Stateful<Div>>) -> Div {
    let mut buttons = buttons.into_iter().peekable();
    let mut grid = col().gap(px(8.));
    while buttons.peek().is_some() {
        grid = grid.child(
            row()
                .gap(px(8.))
                .children(buttons.by_ref().take(4).map(|s| s.flex_1().px(px(4.)))),
        );
    }
    grid
}

impl Ninix {
    pub(super) fn edit_tuning(&mut self, e: Edit, cx: &mut Cx) -> Result<()> {
        if matches!(e, Edit::Open) {
            self.downloads.tuning = Some(Draft::new(self.media.tuning()));
            self.downloads.focus = Some(cx.focus_handle());
            return Ok(());
        }
        let Some(d) = self.downloads.tuning.as_mut() else {
            return Ok(());
        };
        match e {
            Edit::Limit(rate) => d.rate = rate.to_string(),
            Edit::Threads(n) => d.threads = n.min(16),
            Edit::Apply => {
                // 表单已就地提示范围错误，按回车时保留光标以便继续输入。
                let Some(limit_kib) = parse_limit(&d.rate) else {
                    return Ok(());
                };
                self.media.set_tuning(
                    &self.lib.dir,
                    Tuning {
                        limit_kib,
                        threads: d.threads,
                        ..self.media.tuning()
                    },
                )?;
                self.downloads.bandwidth.set_limit(limit_kib);
                self.download_event(Event::Close, cx)?;
                self.message("下载设置已保存", false, cx);
                return Ok(());
            }
            _ => (),
        }
        d.selected = matches!(e, Edit::Focus);
        d.editing = d.selected;
        Ok(())
    }

    pub(super) fn tuning_key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Cx) {
        let Some(d) = &mut self.downloads.tuning else {
            return;
        };
        let k = &event.keystroke;
        if k.key == "enter" {
            self.dispatch(edit(Edit::Apply), cx);
            return;
        }
        if !d.editing {
            return;
        }
        match k.key.as_str() {
            "a" if k.modifiers.control => d.selected = true,
            "backspace" | "delete" => {
                if d.selected {
                    d.rate.clear()
                } else {
                    d.rate.pop();
                }
                d.selected = false;
            }
            _ => {
                let Some(s) = k.key_char.as_deref() else {
                    return;
                };
                if !s.chars().all(|c| c.is_ascii_digit() || c == '.')
                    || k.modifiers.control
                    || k.modifiers.alt
                {
                    return;
                }
                let mut next = if d.selected {
                    String::new()
                } else {
                    d.rate.clone()
                };
                next.push_str(s);
                if next.len() <= 7
                    && next
                        .split_once('.')
                        .is_none_or(|(_, frac)| frac.len() <= 2 && !frac.contains('.'))
                {
                    d.rate = next;
                    d.selected = false;
                }
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speed_field_roundtrips_and_rejects_invalid_limits() {
        for value in ["0", "0.01", "0.5", "3.25", "50", "1024"] {
            let rate = parse_limit(value).unwrap();
            let draft = Draft::new(Tuning {
                limit_kib: rate,
                threads: 16,
                ..Tuning::default()
            });
            assert_eq!(parse_limit(&draft.rate), Some(rate));
        }
        for value in ["", ".", "-2", "NaN", "0.001", "1024.01"] {
            assert_eq!(parse_limit(value), None);
        }
    }
}
