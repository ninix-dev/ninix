//! 各类设置共用的弹窗、分组、路径与单选控件。
use super::*;

pub(in crate::ui) fn dialog(art: &crate::Art, size: gpui::Size<Pixels>) -> Div {
    // 复用海报的模糊纹理，避免把后方控件和文案混入弹窗。
    let poster = Bounds::new(gpui::point(px(0.), px(0.)), size);
    frosted_panel(art, poster, 1.)
        .flex_col()
        .items_stretch()
        .overflow_hidden()
        .px(px(24.))
        .pb(px(20.))
        .shadow_lg()
        .child(layer().rounded(px(R)).bg(fade(
            135.,
            tint(colors().surface, 0x80),
            tint(colors().background, 0xa0),
        )))
}

pub(in crate::ui) fn dialog_header(glyph: &str, title: &str) -> Div {
    row()
        .w_full()
        .h(px(74.))
        .flex_none()
        .gap(px(12.))
        .child(
            row()
                .size(px(40.))
                .rounded(px(12.))
                .justify_center()
                .bg(rgba(tint(colors().primary, 0x24)))
                .child(icon(glyph, 24., colors().primary)),
        )
        .child(strong(title, 23., colors().text))
}

pub(in crate::ui) fn surface() -> Div {
    glass().min_w_0().px(px(18.)).py(px(12.)).bg(fade(
        145.,
        tint(colors().surface, 0xc4),
        tint(colors().background, 0xa8),
    ))
}

pub(in crate::ui) fn section(header: Div) -> Div {
    surface()
        .flex_1()
        .pb(px(6.))
        .child(header.h(px(34.)).flex_none())
}

pub(in crate::ui) fn path_caption(id: &'static str, path: &std::path::Path) -> Stateful<Div> {
    let path = path.display().to_string();
    subtitle(&path)
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_middle()
        .id(id)
        .tooltip(hint(path))
}

pub(in crate::ui) fn setting(height: f32, label: &str, detail: impl IntoElement) -> Div {
    row().min_h(px(height)).gap(px(8.)).child(
        col()
            .flex_1()
            .min_w_0()
            .gap(px(3.))
            .child(strong(label, 15., colors().text).truncate())
            .child(detail),
    )
}

pub(in crate::ui) fn separator() -> Div {
    divider().bg(rgba(0xffffff18))
}

pub(in crate::ui) fn segments() -> Div {
    row()
        .flex_none()
        .gap(px(2.))
        .p(px(3.))
        .rounded(px(10.))
        .bg(rgba(0x00000036))
}

pub(in crate::ui) fn segment(
    cx: &Cx,
    action: Action,
    label: impl Into<String>,
    active: bool,
) -> Stateful<Div> {
    press(cx, action)
        .h(px(28.))
        .px(px(11.))
        .rounded(px(8.))
        .when(active, |s| s.bg(rgb(colors().primary)))
        .when(!active, |s| s.hover(|s| s.bg(rgb(colors().hover))))
        .child(strong(
            label,
            13.,
            if active {
                colors().on_primary()
            } else {
                colors().accent
            },
        ))
}
