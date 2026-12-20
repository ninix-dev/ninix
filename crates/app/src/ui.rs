use crate::store::GameExt as _;
use crate::{Action, Counter, Menu, Ninix, Page, Pick};
use gpui::{
    AnimationExt, Background, Context, Div, FontWeight, IntoElement, ObjectFit, Stateful, Svg,
    Window, WindowControlArea, div, img, linear_color_stop, linear_gradient, prelude::*, px,
    relative, rgb, rgba, svg,
};
use ninix_core::{GameId, rules, toolbox};

pub(crate) mod album;
pub(crate) mod battle;
pub(crate) mod connect;
pub(crate) mod downloads;
pub(crate) mod gacha;
pub(crate) mod game_settings;
mod home;
pub(crate) mod ledger;
pub(crate) mod motion;
mod navigation;
pub(crate) mod storage;
mod switcher;
mod tools;
pub(crate) mod wish;

use crate::theme::{Theme, colors, tint};
const R: f32 = 16.;

type Cx<'a> = Context<'a, Ninix>;
fn row() -> Div {
    div().flex().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn space() -> Div {
    div().flex_1()
}
fn layer() -> Div {
    div().absolute().top_0().left_0().size_full()
}
fn blurred_background(art: &crate::Art, width: f32, height: f32) -> gpui::Img {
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
fn fade(angle: f32, a: u32, b: u32) -> Background {
    linear_gradient(
        angle,
        linear_color_stop(rgba(a), 0.),
        linear_color_stop(rgba(b), 1.),
    )
}
fn glass() -> Div {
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
fn panel() -> Div {
    glass().p(px(24.)).gap(px(16.)).flex_none()
}
fn text(value: impl Into<String>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.43).ceil()))
        .text_color(rgb(color))
        .child(value.into())
}
fn strong(value: impl Into<String>, size: f32, color: u32) -> Div {
    text(value, size, color).font_weight(FontWeight::SEMIBOLD)
}
fn num(value: impl Into<String>, size: f32, color: u32) -> Div {
    strong(value, size, color)
        .font_family("Segoe UI")
        .line_height(px((size * 1.24).ceil()))
}
fn icon(name: &str, side: f32, color: u32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(side))
        .flex_none()
        .text_color(rgb(color))
}
fn heading(glyph: &str, label: &str, color: u32) -> Div {
    row()
        .gap(px(10.))
        .child(icon(glyph, 20., color))
        .child(strong(label, 18., colors().text))
}
fn divider() -> Div {
    div()
        .w_full()
        .h(px(1.))
        .flex_none()
        .bg(rgb(colors().border))
}
fn press(cx: &Cx, action: Action) -> Stateful<Div> {
    press_named(cx, action, "")
}
fn press_named(cx: &Cx, action: Action, name: &str) -> Stateful<Div> {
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
fn button(cx: &Cx, action: Action, glyph: &str, label: &str, primary: bool) -> Stateful<Div> {
    let color = if primary {
        colors().on_primary()
    } else {
        colors().text
    };
    press_named(cx, action, label)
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
        .hover(move |s| {
            if primary {
                s.border_color(rgb(colors().on_primary()))
            } else {
                s.bg(rgb(colors().selection))
            }
        })
        .when(!glyph.is_empty(), |s| s.child(icon(glyph, 16., color)))
        .child(text(label, 14., color))
}
fn small(cx: &Cx, action: Action, glyph: &str) -> Stateful<Div> {
    press_named(cx, action, glyph)
        .size(px(34.))
        .rounded(px(10.))
        .hover(|s| s.bg(rgb(colors().hover)))
        .child(icon(glyph, 17., colors().text))
}
fn chip(cx: &Cx, action: Action, label: impl Into<String>, active: bool) -> Stateful<Div> {
    press(cx, action)
        .h(px(34.))
        .px(px(13.))
        .rounded(px(11.))
        .border_1()
        .border_color(rgb(if active {
            colors().primary
        } else {
            colors().border
        }))
        .bg(rgb(if active {
            colors().selection
        } else {
            colors().surface
        }))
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
fn meter(id: impl Into<gpui::ElementId>, part: usize, total: usize, color: u32) -> Div {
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
fn block(label: &str, value: impl Into<String>, color: u32) -> Div {
    col()
        .flex_1()
        .gap(px(3.))
        .child(text(label, 13., colors().subtle_text()))
        .child(num(value, 29., color))
}
fn title(name: &str, desc: impl Into<String>) -> Div {
    col()
        .gap(px(4.))
        .child(strong(name, 28., colors().text))
        .child(text(desc, 13., colors().subtle_text()))
}
fn page() -> Div {
    col().w_full().gap(px(18.)).pb(px(12.)).flex_none()
}
fn duration(s: u64) -> String {
    if s < 60 {
        format!("{s} 秒")
    } else if s < 3600 {
        format!("{} 分 {} 秒", s / 60, s % 60)
    } else {
        format!("{} 小时 {} 分", s / 3600, s % 3600 / 60)
    }
}
fn ranks(game: GameId) -> (&'static str, &'static str) {
    if game == GameId::Zenless {
        ("S 级", "A 级")
    } else {
        ("五星", "四星")
    }
}
fn subtitle(label: &str) -> Div {
    text(label, 13., colors().subtle_text())
}
fn stars() -> Svg {
    svg()
        .path("icons/constellation.svg")
        .w(px(266.))
        .h(px(78.))
        .text_color(rgb(colors().secondary))
}

impl Ninix {
    fn games(&self, cx: &Cx) -> Div {
        let games = &self.lib.data.games;
        let total = (0..games.len())
            .map(|i| self.lib.seconds(i))
            .fold(0u64, u64::saturating_add);
        let mut list = page().child(
            row()
                .gap(px(10.))
                .child(title(
                    "游戏库",
                    format!(
                        "共 {} 款游戏    /    累计游玩 {}",
                        games.len(),
                        duration(total)
                    ),
                ))
                .child(space())
                .child(button(
                    cx,
                    Action::Pick(Pick::Folder),
                    "folder-open",
                    "扫描目录",
                    false,
                ))
                .child(button(
                    cx,
                    Action::Pick(Pick::Game),
                    "plus",
                    "添加游戏",
                    true,
                )),
        );
        if games.is_empty() {
            return list.child(panel().h(px(354.)).justify_center().items_center().child(icon("gamepad-2",46.,colors().primary)).child(strong("选择游戏的主程序",21.,colors().text))
                .child(subtitle("可拖入游戏安装目录或 .exe 文件。计时跟随主程序，选择更新器可能导致时长偏短。"))
                .child(button(cx,Action::Pick(Pick::Game),"folder-open","浏览本地文件",false)));
        }
        for (i, game) in games.iter().enumerate() {
            let current = self.lib.data.preview.is_none() && self.lib.data.selected == i;
            let running = self.lib.running(i);
            let mut line = row()
                .gap(px(15.))
                .child(self.game_icon(&game.name, 54.))
                .child(
                    col()
                        .gap(px(3.))
                        .flex_1()
                        .min_w_0()
                        .child(strong(&game.name, 19., colors().text).truncate())
                        .child(
                            text(game.path.display().to_string(), 13., colors().subtle_text())
                                .truncate(),
                        )
                        .child(text(
                            format!(
                                "{}   ·   {}",
                                duration(self.lib.seconds(i)),
                                game.last_played.as_deref().unwrap_or("尚未启动")
                            ),
                            12.,
                            colors().muted,
                        )),
                );
            if self.removing == Some(i) {
                line = line
                    .child(subtitle("仅移除游戏及其计时记录"))
                    .child(button(cx, Action::Cancel, "", "取消", false))
                    .child(
                        button(cx, Action::Confirm(i), "trash", "确认移除", false)
                            .bg(rgba(tint(colors().error, 0x33))),
                    );
            } else {
                line = line
                    .when(
                        game.product().is_some_and(|id| self.downloads.released(id)),
                        |s| {
                            s.child(
                                small(
                                    cx,
                                    Action::Download(downloads::Event::Manage(i)),
                                    "refresh-cw",
                                )
                                .tooltip(home::hint("检查更新与预下载")),
                            )
                        },
                    )
                    .child(small(cx, Action::Reveal(i), "folder-open"))
                    .child(button(
                        cx,
                        Action::Select(i),
                        if current { "check" } else { "house" },
                        if current {
                            "首页游戏"
                        } else {
                            "设为首页"
                        },
                        false,
                    ));
                if self.lib.starting(i) {
                    line = line.child(strong("正在启动…", 14., colors().primary));
                } else if running {
                    line = line.child(strong("游戏运行中", 14., colors().success));
                } else {
                    line = line
                        .child(button(cx, Action::Launch(i), "play", "启动游戏", true))
                        .child(small(cx, Action::Remove(i), "trash"));
                }
            }
            list = list.child(
                panel()
                    .p(px(20.))
                    .when(current, |s| {
                        s.border_color(rgba(tint(colors().primary, 0xb0)))
                    })
                    .child(line),
            );
        }
        list
    }
}

pub(crate) struct MainWindow(pub gpui::Entity<Ninix>);

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.0.read(cx);
        let mut root = div().relative().size_full().overflow_hidden();
        if app.page != Page::Home {
            let size = window.viewport_size();
            root = root.child(blurred_background(
                app.artwork(cx),
                size.width.into(),
                size.height.into(),
            ));
        }
        // 只有首页的毛玻璃和背景预览依赖视频帧。其他页面复用 GPUI 的前景绘制结果，
        // 输入、动效、数据变化以及窗口尺寸变化仍会使其失效。
        if app.media.frame.is_some() && !matches!(app.page, Page::Home | Page::Background) {
            root.child(
                self.0
                    .clone()
                    .cached(gpui::StyleRefinement::default().size_full()),
            )
        } else {
            root.child(self.0.clone())
        }
    }
}

impl Render for Ninix {
    fn render(&mut self, window: &mut Window, cx: &mut Cx) -> impl IntoElement {
        if let Some(transition) = &self.theme_transition {
            if !cx.reduce_motion() && transition.advance(self.media.ui_theme()) {
                window.request_animation_frame();
            } else {
                self.media.ui_theme().apply();
                self.theme_transition = None;
                cx.refresh_windows();
            }
        }
        let mut shell = self.layout(window, cx);
        if let Some(dialog) = &self.game_settings {
            shell = shell.child(dialog.render(self, window, cx));
        }
        if let Some(dialog) = self.download_dialog(window, cx) {
            shell = shell.child(dialog);
        }
        if let Some(ref prompt) = self.prompt {
            if !prompt.focus.is_focused(window) {
                prompt.focus.focus(window, cx);
            }
            shell = shell.child(prompt.render(cx, self.media.offline()));
        }
        if let Some((message, error)) = &self.notice {
            shell = shell.child(
                row()
                    .absolute()
                    .when(self.page == Page::Home, |s| {
                        s.top(px(navigation::TOP + 16.))
                    })
                    .when(self.page != Page::Home, |s| {
                        s.bottom(px(navigation::FOOTER + 8.))
                    })
                    .left_0()
                    .w_full()
                    .justify_center()
                    .child(
                        row()
                            .id("toast")
                            .occlude()
                            .rounded(px(16.))
                            .border_1()
                            .border_color(rgb(colors().border))
                            .max_w(px(760.))
                            .bg(rgb(colors().elevated))
                            .px(px(14.))
                            .py(px(7.))
                            .gap(px(12.))
                            .child(icon(
                                if *error { "info" } else { "check" },
                                18.,
                                if *error {
                                    colors().error
                                } else {
                                    colors().success
                                },
                            ))
                            .child(text(message, 14., colors().text).min_w_0())
                            .child(small(cx, Action::Dismiss, "x"))
                            .with_animation(
                                ("toast-entry", self.notice_id),
                                motion::ease(195),
                                |s, t| s.opacity(t).top(px((12. * (1. - t)).round())),
                            ),
                    ),
            );
        }
        shell
    }
}
