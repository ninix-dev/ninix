//! 启动器全局设置。安装偏好由首页的游戏设置弹窗管理。
use super::*;
use crate::theme::blend;
use motion::Hot;

use components::preferences::{path_caption, section, segment, segments, separator, setting};

impl Ninix {
    fn theme_card(
        &self,
        cx: &Cx,
        theme: Theme,
        name: &str,
        character: &str,
        height: f32,
    ) -> impl IntoElement + use<> {
        let p = theme.colors();
        let selected = self.media.ui_theme() == theme;
        let hot = Hot::Theme(theme);
        let hover = f32::from(self.hovered == Some(hot));
        let swatch = div()
            .relative()
            .flex_none()
            .size(px(40.))
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .size(px(31.))
                    .rounded_full()
                    .bg(rgb(p.primary)),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .right_0()
                    .size(px(26.))
                    .rounded_full()
                    .border_2()
                    .border_color(rgb(p.surface))
                    .bg(rgb(p.secondary)),
            );
        press(cx, Action::Theme(theme))
            .on_hover(hot.watch(cx))
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(height))
            .px(px(10.))
            .gap(px(8.))
            .rounded(px(14.))
            .overflow_hidden()
            .border_2()
            .child(
                svg()
                    .path("icons/constellation.svg")
                    .absolute()
                    .right(px(-45.))
                    .bottom(px(-5.))
                    .w(px(151.))
                    .h(px(44.))
                    .text_color(rgba(tint(p.secondary, if selected { 0x68 } else { 0x32 }))),
            )
            .child(swatch)
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .gap(px(1.))
                    .child(
                        strong(name, 15., p.primary)
                            .font_family("Segoe UI")
                            .truncate(),
                    )
                    .child(text(character, 12., p.accent)),
            )
            .when(selected, |s| {
                s.child(
                    row()
                        .size(px(20.))
                        .flex_none()
                        .rounded_full()
                        .justify_center()
                        .bg(rgb(p.primary))
                        .child(icon("check", 14., p.on_primary()).with_animation(
                            "check-in",
                            motion::ease(175),
                            |s, t| s.size(px(7. + 7. * t)).opacity(t),
                        )),
                )
            })
            .with_spring(
                ("theme-hover", theme as usize),
                motion::spring(hover),
                move |s, t| {
                    let edge = if selected {
                        p.primary
                    } else {
                        blend(p.border, p.primary, t)
                    };
                    let fill = blend(p.surface, p.hover, t);
                    s.border_color(rgb(edge)).bg(fade(
                        105.,
                        tint(fill, 0xff),
                        tint(
                            blend(fill, p.primary, if selected { 0.22 } else { 0.08 }),
                            0xff,
                        ),
                    ))
                },
            )
    }

    fn theme_picker(&self, cx: &Cx, height: f32, columns: usize) -> Div {
        col()
            .gap(px(10.))
            .child(heading("sparkles", "外观主题", colors().primary))
            .children(Theme::ALL.chunks(columns).map(|group| {
                row()
                    .gap(px(12.))
                    .children(group.iter().map(|&(theme, name, character)| {
                        self.theme_card(cx, theme, name, character, height)
                    }))
            }))
    }

    fn general_settings(&self, cx: &Cx, height: f32) -> Div {
        let online = !self.media.offline();
        let network = setting(
            height,
            "官方内容",
            subtitle(if online {
                "自动更新背景、轮播和公告"
            } else {
                "仅显示已缓存的背景、轮播和公告"
            }),
        )
        .child(
            toggle(
                cx,
                Action::Offline,
                if online {
                    "联网更新"
                } else {
                    "仅用缓存"
                },
                online,
            )
            .tooltip(hint(if online {
                "切换到仅用缓存，暂停下载和在线查询"
            } else {
                "恢复联网更新"
            })),
        );

        let tray = self.media.close_to_tray();
        let close = setting(height, "关闭主窗口时", subtitle("托盘内可计时和下载"))
            .child(
                segments()
                    .child(segment(cx, Action::CloseToTray(false), "退出", !tray))
                    .child(segment(cx, Action::CloseToTray(true), "收进托盘", tray)),
            )
            .child(
                button(cx, Action::HideToTray, "minus", "立即隐藏", false)
                    .tooltip(hint("临时收进托盘，右键托盘图标可退出 Ninix")),
            );

        let game = if let Some(game) = self.lib.data.current() {
            setting(height, &game.name, path_caption("game-path", &game.path)).child(button(
                cx,
                Action::Reveal(self.lib.data.selected),
                "folder-open",
                "安装目录",
                false,
            ))
        } else {
            setting(
                height,
                self.lib.data.current_name().unwrap_or("游戏预览"),
                subtitle("尚未添加到游戏库"),
            )
            .child(button(
                cx,
                Action::Go(Page::Games),
                "gamepad-2",
                "游戏库",
                false,
            ))
        }
        .child(button(
            cx,
            Action::Go(Page::Background),
            "image",
            "游戏背景",
            false,
        ));

        section(heading("sliders-horizontal", "常规", colors().primary))
            .child(network)
            .child(separator())
            .child(close)
            .child(separator())
            .child(game)
    }

    pub(super) fn settings(&self, cx: &Cx, width: f32, height: f32) -> Div {
        let compact = height < 525.;
        let stacked = width < 800.;
        let row_height = if compact { 62. } else { 71. };
        let header = row()
            .gap(px(12.))
            .child(strong("设置", 28., colors().text))
            .child(
                text(
                    concat!("Ninix ", env!("CARGO_PKG_VERSION")),
                    13.,
                    colors().accent,
                )
                .font_family("Segoe UI")
                .rounded(px(7.))
                .px(px(8.))
                .py(px(3.))
                .bg(rgba(0xffffff12)),
            )
            .child(space())
            .child(button(cx, downloads::tuning::open(), "download", "下载设置", false).w(px(114.)))
            .child(
                button(
                    cx,
                    Action::Update(updates::Event::Open),
                    "refresh-cw",
                    "检查更新",
                    self.has_launcher_update(),
                )
                .w(px(114.)),
            );
        page()
            .pb_0()
            .gap(px(if compact { 10. } else { 14. }))
            .child(header)
            .child(self.theme_picker(
                cx,
                if compact { 60. } else { 70. },
                if stacked { 2 } else { 4 },
            ))
            .child(
                div()
                    .flex()
                    .gap(px(14.))
                    .when(stacked, |s| s.flex_col())
                    .child(self.general_settings(cx, row_height))
                    .child(self.storage_panel(cx, row_height)),
            )
    }
}
