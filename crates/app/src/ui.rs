//! 窗口绘制与顶层弹窗。页面布局见 layout，共用控件见 components。
use crate::store::GameExt as _;
use crate::{Action, Counter, Menu, Ninix, Page, Pick};
use gpui::{
    AnimationExt, Background, Context, Div, FontWeight, IntoElement, ObjectFit, Stateful, Svg,
    Window, WindowControlArea, div, img, linear_color_stop, linear_gradient, prelude::*, px,
    relative, rgb, rgba, svg,
};
use ninix_core::{GameId, rules, toolbox};

pub(crate) mod album;
mod backgrounds;
pub(crate) mod battle;
mod components;
pub(crate) mod connect;
pub(crate) mod discovery;
pub(crate) mod downloads;
pub(crate) mod gacha;
pub(crate) mod game_settings;
mod home;
mod layout;
pub(crate) mod ledger;
pub(crate) mod library;
pub(crate) mod motion;
mod navigation;
pub(crate) mod playtime;
mod settings;
pub(crate) mod setup;
pub(crate) mod storage;
mod switcher;
pub(crate) use switcher::RailState;
mod tools;
pub(crate) mod updates;
pub(crate) mod welcome;
pub(crate) mod wish;

use crate::theme::{Theme, colors, tint};
use components::*;
const R: f32 = 16.;

type Cx<'a> = Context<'a, Ninix>;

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
pub(crate) struct MainWindow(pub gpui::Entity<Ninix>);

impl Render for MainWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.0.read(cx);
        let home = app.page == Page::Home;
        let cache = app.media.frame.is_some() && !matches!(app.page, Page::Home | Page::Background);
        let mut root = div().relative().size_full().overflow_hidden();
        if !home {
            let size = window.viewport_size();
            root = root.child(blurred_background(
                app.artwork(cx),
                size.width.into(),
                size.height.into(),
            ));
            // GPUI 复用前景绘制时不会重建 Windows 标题栏命中区域。把标题栏放在
            // 背景上、页面弹层下，每帧单独绘制，保留系统拖动和关闭到托盘的行为。
            let bar = self.0.update(cx, |app, cx| app.titlebar(cx));
            root = root.child(
                bar.absolute()
                    .top_0()
                    .left_0()
                    .font_family("Microsoft YaHei UI"),
            );
        }
        // 只有首页的毛玻璃和背景预览依赖视频帧。其他页面复用 GPUI 的前景绘制结果，
        // 输入、动效、数据变化以及窗口尺寸变化仍会使其失效。
        if cache {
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
        if !cx.has_active_drag() {
            self.game_rail.finish(window.mouse_position());
        }
        if let Some(transition) = &self.theme_transition {
            if !cx.reduce_motion() && transition.advance(self.media.ui_theme()) {
                window.request_animation_frame();
            } else {
                self.media.ui_theme().apply();
                self.theme_transition = None;
                cx.refresh_windows();
            }
        }
        self.advance_transition(window, cx);
        let mut shell = self.layout(window, cx);
        if let Some(dialog) = self.space_dialog(window, cx) {
            shell = shell.child(dialog);
        } else if let Some(dialog) = &self.migration {
            shell = shell.child(dialog.render(self, window, cx));
        } else if let Some(dialog) = &self.removing {
            shell = shell.child(dialog.render(self, window, cx));
        } else if let Some(dialog) = &self.game_settings {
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
        if let Some(dialog) = &self.playtime {
            shell = shell.child(dialog.render(self, window, cx));
        }
        if let Some(dialog) = &self.installs.dialog {
            shell = shell.child(dialog.render(self, window, cx));
        }
        if let Some(dialog) = self.launcher_update_dialog(window, cx) {
            shell = shell.child(dialog);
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
        if let Some(dialog) = &self.discovery {
            shell = shell.child(dialog.render(self, window, cx));
        }
        shell
    }
}
