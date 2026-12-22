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

    pub(super) fn render(&self, cx: &Cx) -> Div {
        let c = colors();
        let limit = parse_limit(&self.rate);
        let field = press(cx, edit(Edit::Focus))
            .w(px(116.))
            .h(px(36.))
            .rounded(px(9.))
            .bg(rgb(c.background))
            .border_1()
            .border_color(rgb(if self.editing { c.primary } else { c.border }))
            .child(num(&self.rate, 16., c.text).when(self.selected, |s| s.bg(rgb(c.selection))))
            .when(self.editing && !self.selected, |s| {
                s.child(div().h(px(17.)).w(px(1.)).bg(rgb(c.primary)))
            });
        let n = self.threads;
        col()
            .gap(px(18.))
            .child(
                row()
                    .child(heading("download", "下载设置", c.primary))
                    .child(space())
                    .child(small(cx, action(Event::Close), "x")),
            )
            .child(
                row()
                    .gap(px(9.))
                    .child(strong("总下载限速", 16., c.text))
                    .child(space())
                    .child(field)
                    .child(text("MiB/s", 14., c.subtle_text())),
            )
            .child(
                row()
                    .gap(px(9.))
                    .children([0, 1, 5, 10, 20, 50, 100].map(|v| {
                        let name = if v == 0 {
                            "不限速".to_owned()
                        } else {
                            v.to_string()
                        };
                        chip(
                            cx,
                            edit(Edit::Limit(v)),
                            name,
                            limit == Some(u32::from(v) * 1024),
                        )
                    })),
            )
            .child(if limit.is_none() {
                text("请输入 0 或 0.01 至 1024 之间的数值", 13., c.error)
            } else {
                subtitle("所有下载任务共享，应用后立即生效。填 0 不限速。")
            })
            .child(divider())
            .child(
                row()
                    .gap(px(10.))
                    .child(strong("每个任务的下载线程", 16., c.text))
                    .child(space())
                    .child(chip(cx, edit(Edit::Threads(0)), "自动", n == 0))
                    .child(
                        small(cx, edit(Edit::Threads(n.saturating_sub(1))), "minus")
                            .when(n == 0, |s| s.opacity(0.35)),
                    )
                    .child(
                        num(if n == 0 { "—".into() } else { n.to_string() }, 17., c.text)
                            .w(px(28.))
                            .text_center(),
                    )
                    .child(
                        small(cx, edit(Edit::Threads((n + 1).min(16))), "plus")
                            .when(n == 16, |s| s.opacity(0.35)),
                    ),
            )
            .child(subtitle("可选 1 到 16 线程。新任务和恢复的任务使用新值。"))
            .child(
                row()
                    .gap(px(10.))
                    .child(space())
                    .child(button(cx, action(Event::Close), "", "取消", false))
                    .child(button(cx, edit(Edit::Apply), "check", "应用", true)),
            )
    }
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
        d.selected = matches!(e, Edit::Focus);
        d.editing = d.selected;
        match e {
            Edit::Limit(rate) => d.rate = rate.to_string(),
            Edit::Threads(n) => d.threads = n.min(16),
            Edit::Apply => {
                let limit_kib = parse_limit(&d.rate).context("请检查下载限速")?;
                self.media.set_tuning(
                    &self.lib.dir,
                    Tuning {
                        limit_kib,
                        threads: d.threads,
                    },
                )?;
                self.downloads.bandwidth.set_limit(limit_kib);
                self.download_event(Event::Close, cx)?;
                self.message("下载设置已保存", false, cx);
            }
            _ => (),
        }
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
            });
            assert_eq!(parse_limit(&draft.rate), Some(rate));
        }
        for value in ["", ".", "-2", "NaN", "0.001", "1024.01"] {
            assert_eq!(parse_limit(value), None);
        }
    }
}
