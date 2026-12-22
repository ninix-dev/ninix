//! 控件的点击、焦点与提示样式。相同动作可用不同名称区分同屏控件的交互状态。
use super::*;

pub(in crate::ui) fn press(cx: &Cx, action: Action) -> Stateful<Div> {
    press_named(cx, action, "")
}

pub(in crate::ui) fn press_named(cx: &Cx, action: Action, name: &str) -> Stateful<Div> {
    // 同一卡片的快捷入口和全宽按钮可能触发相同操作。
    // GPUI 按元素 ID 记录指针状态，因此两个控件要使用不同的 ID。
    row()
        .id(format!("{action:?}/{name}"))
        .flex_none()
        .justify_center()
        .cursor_pointer()
        .whitespace_nowrap()
        .active(|s| s.opacity(0.73))
        .on_click(cx.listener(move |this, _, _, cx| this.dispatch(action, cx)))
}

/// 把悬停状态限制在按钮的生命周期内。外层负责点击，底色单独渐变，文字和图标保持清晰。
#[derive(IntoElement)]
struct HoverFill {
    radius: f32,
    color: gpui::Rgba,
}

impl gpui::RenderOnce for HoverFill {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let over = window.use_state(cx, |_, _| false);
        let target = f32::from(*over.read(cx));
        layer()
            .id("hover-fill")
            .rounded(px(self.radius))
            .bg(self.color)
            .on_hover(move |hover, _, cx| {
                over.update(cx, |state, cx| {
                    *state = *hover;
                    cx.notify();
                });
            })
            .with_spring("fill-opacity", motion::spring(target), |s, t| {
                s.opacity(t.clamp(0., 1.))
            })
    }
}

pub(in crate::ui) fn button(
    cx: &Cx,
    action: Action,
    glyph: &str,
    label: &str,
    primary: bool,
) -> Stateful<Div> {
    let color = if primary {
        colors().on_primary()
    } else {
        colors().text
    };
    press_named(cx, action, label)
        .relative()
        .gap(px(6.))
        .h(px(32.))
        .px(px(11.))
        .rounded(px(9.))
        .bg(rgba(if primary {
            tint(colors().primary, 0xff)
        } else {
            0xffffff15
        }))
        .border_1()
        .border_color(rgba(if primary {
            tint(colors().primary, 0xff)
        } else {
            0xffffff1c
        }))
        .child(HoverFill {
            radius: 8.,
            color: if primary {
                rgba(0xffffff29)
            } else {
                rgb(colors().selection)
            },
        })
        .when(!glyph.is_empty(), |s| s.child(icon(glyph, 16., color)))
        .child(text(label, 14., color))
}

pub(in crate::ui) fn small(cx: &Cx, action: Action, glyph: &str) -> Stateful<Div> {
    press_named(cx, action, glyph)
        .relative()
        .size(px(34.))
        .rounded(px(10.))
        .child(HoverFill {
            radius: 10.,
            color: rgb(colors().hover),
        })
        .child(icon(glyph, 17., colors().text))
}

pub(in crate::ui) fn chip(
    cx: &Cx,
    action: Action,
    label: impl Into<String>,
    active: bool,
) -> Stateful<Div> {
    press(cx, action)
        .relative()
        .h(px(34.))
        .px(px(13.))
        .rounded(px(11.))
        .border_1()
        .border_color(rgb(if active {
            colors().primary
        } else {
            colors().border
        }))
        .bg(rgb(colors().surface))
        .child(
            layer()
                .rounded(px(10.))
                .bg(rgb(colors().selection))
                .with_spring("chip-active", motion::spring(f32::from(active)), |s, t| {
                    s.opacity(t.clamp(0., 1.))
                }),
        )
        .hover(|s| s.border_color(rgb(colors().primary)))
        .child(text(
            label,
            13.,
            if active {
                colors().text
            } else {
                colors().subtle_text()
            },
        ))
}

pub(in crate::ui) fn toggle(cx: &Cx, action: Action, label: &str, on: bool) -> Stateful<Div> {
    let c = colors();
    let target = f32::from(on);
    press(cx, action)
        .gap(px(10.))
        .h(px(34.))
        .hover(|s| s.opacity(0.85))
        .child(text(label, 14., if on { c.primary } else { c.accent }))
        .child(
            row()
                .w(px(40.))
                .h(px(22.))
                .rounded_full()
                .child(div().size(px(16.)).rounded_full().with_spring(
                    "thumb",
                    motion::spring(target),
                    move |s, t| {
                        s.ml(px(3. + 18. * t)).bg(rgb(crate::theme::blend(
                            c.text,
                            c.on_primary(),
                            t,
                        )))
                    },
                ))
                .with_spring("track", motion::spring(target), move |s, t| {
                    s.bg(rgb(crate::theme::blend(c.disabled, c.primary, t)))
                }),
        )
}

struct Hint(String);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        text(&self.0, 13., colors().text)
            .max_w(px(460.))
            .px(px(11.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(rgb(colors().elevated))
            .border_1()
            .border_color(rgb(colors().border))
    }
}

pub(in crate::ui) fn hint(
    label: impl Into<String>,
) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
    let label = label.into();
    move |_, cx| cx.new(|_| Hint(label.clone())).into()
}
