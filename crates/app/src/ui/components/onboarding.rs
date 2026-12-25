//! 安装器与首次设置共用首页的品牌栏、磨砂背景和主操作样式。
use super::*;
use crate::ui::{home, motion, navigation};
use gpui::FocusHandle;

pub(in crate::ui) const WIDTH: f32 = 412.;
pub(in crate::ui) const MUTED: u32 = 0xc2c7dc;
pub(in crate::ui) const ACCENT: u32 = 0xcbbaff;

pub(in crate::ui) fn frame(window: &Window, focus: &FocusHandle, content: Div) -> Stateful<Div> {
    let viewport = window.viewport_size();
    let w = f32::from(viewport.width);
    let h = f32::from(viewport.height);
    let art = crate::Art::default();
    // 原图的视线位于横向 54%，对齐左侧展示区中心。右侧沿用首页的模糊纹理。
    let width = h * 16. / 9.;
    let left = w * 0.24 - width * 0.54;
    let bounds = Bounds::new(gpui::point(px(0.), px(0.)), viewport);
    let card = frosted_panel(&art, bounds, home::GLASS_OPACITY)
        .bg(rgba(0x11112aab))
        .p(px(26.))
        .w(px(WIDTH + 52.))
        .child(content.w_full());
    col()
        .id("onboarding")
        .relative()
        .size_full()
        .overflow_hidden()
        .font_family("Microsoft YaHei UI")
        .text_color(rgb(0xffffff))
        .track_focus(focus)
        .child(blurred_background(&art, w, h))
        .child(backdrop(art.poster).left(px(left)).w(px(width)))
        .child(layer().bg(linear_gradient(
            90.,
            linear_color_stop(rgba(0x15112e00), 0.34),
            linear_color_stop(rgba(0x15112eff), 0.73),
        )))
        .child(
            row()
                .relative()
                .h(px(navigation::TOP))
                .w_full()
                .pl(px(14.))
                .bg(fade(180., 0x080f24bd, 0x080f2400))
                .child(
                    row()
                        .h_full()
                        .flex_1()
                        .gap(px(7.))
                        .window_control_area(WindowControlArea::Drag)
                        .child(icon("ninix", 22., colors().primary))
                        .child(num("Ninix", 20., 0xffffff).font_weight(FontWeight::BOLD))
                        .child(num(concat!("v", env!("CARGO_PKG_VERSION")), 12., MUTED).ml(px(4.))),
                )
                .child(navigation::controls()),
        )
        .child(
            row()
                .relative()
                .flex_1()
                .pb(px(24.))
                .pr(px(48.))
                .justify_end()
                .child(motion::enter(card, "setup-panel", 10., 240)),
        )
}

pub(in crate::ui) fn heading(title: &str, note: impl Into<String>) -> Div {
    col()
        .gap(px(6.))
        .child(strong(title, 24., 0xffffff))
        .child(text(note, 14., MUTED))
}

pub(in crate::ui) fn path(value: String) -> Stateful<Div> {
    row()
        .id("folder-path")
        .h(px(42.))
        .w_full()
        .px(px(12.))
        .gap(px(9.))
        .rounded(px(10.))
        .border_1()
        .border_color(rgba(0xffffff24))
        .bg(rgba(0x08091c60))
        .tooltip(hint(&value))
        .child(icon("folder-open", 17., ACCENT))
        .child(
            text(value, 13., 0xeff1ff)
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis_middle(),
        )
}

pub(in crate::ui) fn change() -> Div {
    row()
        .gap(px(3.))
        .child(strong("更改", 13., ACCENT))
        .child(icon("chevron-right", 13., ACCENT))
}

pub(in crate::ui) fn primary(label: &str, enabled: bool) -> Stateful<Div> {
    row()
        .id("continue")
        .h(px(home::LAUNCH_HEIGHT))
        .w(px(home::LAUNCH_WIDTH))
        .justify_center()
        .gap(px(12.))
        .rounded_full()
        .shadow_md()
        .bg(rgb(colors().primary))
        .child(strong(label, 15., colors().on_primary()))
        .when(enabled, |s| {
            s.cursor_pointer()
                .hover(|s| s.bg(rgb(ACCENT)))
                .active(|s| s.opacity(0.8))
                .child(icon("arrow-right", 17., colors().on_primary()))
        })
        .when(!enabled, |s| s.opacity(0.62))
}

pub(in crate::ui) fn error(message: &str) -> Div {
    row()
        .gap(px(8.))
        .child(icon("info", 16., colors().error))
        .child(text(message, 13., 0xffb6c1).flex_1().min_w_0())
}
