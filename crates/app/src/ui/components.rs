//! 页面共用的布局、文字和进度组件。业务页面提供文案、数值和动作，组件不持有账号或游戏状态。
use super::*;
use gpui::{Bounds, ImageSource, Pixels, canvas};

mod controls;
pub(in crate::ui) mod onboarding;
pub(super) mod preferences;
pub(super) use controls::*;

pub(super) fn row() -> Div {
    div().flex().items_center()
}

pub(super) fn col() -> Div {
    div().flex().flex_col()
}

pub(super) fn space() -> Div {
    div().flex_1()
}

pub(super) fn layer() -> Div {
    div().absolute().top_0().left_0().size_full()
}

pub(super) fn blurred_background(art: &crate::Art, width: f32, height: f32) -> gpui::Img {
    let source = art.ambient.clone();
    // 将滤波采样限制在当前精灵内。放大视频时，哪怕采到相邻图像的半个纹素，边缘也会闪烁。
    let size = source.size(0);
    let inset = (width / size.width.0 as f32).max(height / size.height.0 as f32) * 0.75;
    let bleed = inset.ceil().min(width.max(height) * 0.02);
    img(source)
        .absolute()
        .top(px(-bleed))
        .left(px(-bleed))
        .w(px(width + bleed * 2.))
        .h(px(height + bleed * 2.))
        .object_fit(ObjectFit::Cover)
}

pub(super) fn fade(angle: f32, a: u32, b: u32) -> Background {
    linear_gradient(
        angle,
        linear_color_stop(rgba(a), 0.),
        linear_color_stop(rgba(b), 1.),
    )
}

pub(super) fn glass() -> Div {
    col()
        .relative()
        .rounded(px(R))
        .border_1()
        .border_color(rgba(0xffffff20))
        .bg(fade(
            145.,
            tint(colors().surface, 0x80),
            tint(colors().background, 0x60),
        ))
}

pub(super) fn panel() -> Div {
    glass().p(px(24.)).gap(px(16.)).flex_none()
}

pub(super) fn text(value: impl Into<String>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.43).ceil()))
        .text_color(rgb(color))
        .child(value.into())
}

pub(super) fn strong(value: impl Into<String>, size: f32, color: u32) -> Div {
    text(value, size, color).font_weight(FontWeight::SEMIBOLD)
}

pub(super) fn num(value: impl Into<String>, size: f32, color: u32) -> Div {
    strong(value, size, color)
        .font_family("Segoe UI")
        .line_height(px((size * 1.24).ceil()))
}

pub(super) fn icon(name: &str, side: f32, color: u32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(side))
        .flex_none()
        .text_color(rgb(color))
}

pub(super) fn heading(glyph: &str, label: &str, color: u32) -> Div {
    row()
        .gap(px(10.))
        .child(icon(glyph, 20., color))
        .child(strong(label, 18., colors().text))
}

pub(super) fn divider() -> Div {
    div()
        .w_full()
        .h(px(1.))
        .flex_none()
        .bg(rgb(colors().border))
}

pub(super) fn meter(id: impl Into<gpui::ElementId>, part: usize, total: usize, color: u32) -> Div {
    let ratio = (part as f32 / total.max(1) as f32).min(1.);
    div()
        .w_full()
        .rounded_full()
        .h(px(6.))
        .bg(rgba(tint(colors().accent, 0x40)))
        .child(div().rounded_full().h_full().bg(rgb(color)).with_spring(
            id,
            motion::spring(ratio).from(0.),
            |s, v| s.w(relative(v.clamp(0., 1.))),
        ))
}

pub(super) fn block(label: &str, value: String, color: u32, size: f32) -> Div {
    col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(text(label, 12., colors().subtle_text()).whitespace_nowrap())
        .child(num(value, size, color).truncate())
}

pub(super) fn title(name: &str, desc: impl Into<String>) -> Div {
    col()
        .gap(px(4.))
        .child(strong(name, 28., colors().text))
        .child(text(desc, 13., colors().subtle_text()))
}

pub(super) fn page() -> Div {
    col().w_full().gap(px(18.)).pb(px(12.)).flex_none()
}

pub(super) fn subtitle(label: &str) -> Div {
    text(label, 13., colors().subtle_text())
}

pub(super) fn stars() -> Svg {
    svg()
        .path("icons/constellation.svg")
        .w(px(266.))
        .h(px(78.))
        .text_color(rgb(colors().secondary))
}

pub(super) fn backdrop(source: impl Into<ImageSource>) -> gpui::Img {
    img(source)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .object_fit(ObjectFit::Cover)
}

// 与清晰海报使用相同的缩放和偏移。直接从已模糊的同一帧裁出圆角区域，
// 各面板共用纹理，展开公告或缩放窗口时无需重新做高斯卷积。
pub(super) fn frosted_panel(art: &crate::Art, poster: Bounds<Pixels>, blur_opacity: f32) -> Div {
    frosted(art, poster, blur_opacity, R)
}

pub(super) fn frosted(
    art: &crate::Art,
    poster: Bounds<Pixels>,
    blur_opacity: f32,
    radius: f32,
) -> Div {
    let image = art.ambient.clone();
    let rect = ObjectFit::Cover.get_bounds(poster, image.size(0));
    let blur = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let _ = window.paint_image(bounds, rect, px(radius).into(), image, 0, false);
        },
    );
    row()
        .relative()
        .rounded(px(radius))
        .shadow_md()
        .child(layer().opacity(blur_opacity).child(blur.size_full()))
        .child(
            layer()
                .rounded(px(radius))
                .bg(fade(155., 0x10172d38, 0x090f2560))
                .border_1()
                .border_color(rgba(0xffffff50)),
        )
}
