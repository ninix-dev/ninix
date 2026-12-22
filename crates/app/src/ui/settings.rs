//! 外观、联网和本地数据设置。
use super::*;
use motion::Hot;

impl Ninix {
    fn theme_picker(&self, cx: &Cx) -> Div {
        let card = |&(theme, name, description): &(Theme, &str, &str)| {
            let palette = theme.colors();
            let selected = self.media.ui_theme() == theme;
            let hot = Hot::Theme(theme);
            let hovered = self.hovered == Some(hot);
            let strip = row().gap(px(4.)).w_full().children(
                [palette.primary, palette.secondary]
                    .map(|color| div().flex_1().rounded_full().h(px(8.)).bg(rgb(color))),
            );
            let indicator = row()
                .size(px(18.))
                .flex_none()
                .rounded_full()
                .justify_center()
                .border_1()
                .border_color(rgb(if selected {
                    palette.primary
                } else {
                    palette.disabled
                }))
                .when(selected, |s| {
                    s.bg(rgb(palette.primary)).child(
                        icon("check", 13., palette.on_primary()).with_animation(
                            "check-in",
                            motion::ease(175),
                            |s, t| s.size(px(6. + 7. * t)).opacity(t),
                        ),
                    )
                });
            press(cx, Action::Theme(theme))
                .on_hover(hot.watch(cx))
                .flex_1()
                .min_w_0()
                .h(px(88.))
                .flex_col()
                .gap(px(9.))
                .px(px(13.))
                .rounded(px(14.))
                .bg(rgb(palette.surface))
                .border_2()
                .border_color(rgb(if selected {
                    palette.primary
                } else {
                    palette.border
                }))
                .child(
                    row()
                        .w_full()
                        .gap(px(9.))
                        .child(
                            row()
                                .size(px(34.))
                                .flex_none()
                                .justify_center()
                                .rounded(px(9.))
                                .bg(rgb(palette.background))
                                .child(icon("ninix", 19., palette.primary).with_spring(
                                    "theme-glyph",
                                    motion::spring(if hovered { 1. } else { 0. }),
                                    |s, t| s.size(px(19. + 3. * t)),
                                )),
                        )
                        .child(
                            col()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    strong(name, 16., palette.primary)
                                        .font_family("Segoe UI")
                                        .truncate(),
                                )
                                .child(text(description, 12., palette.accent)),
                        )
                        .child(indicator),
                )
                .child(strip)
                .with_spring(
                    ("theme-hover", theme as usize),
                    motion::spring(if hovered { 1. } else { 0. }),
                    move |s, t| {
                        s.bg(rgb(crate::theme::blend(palette.surface, palette.hover, t)))
                            .when(!selected, |s| {
                                s.border_color(rgb(crate::theme::blend(
                                    palette.border,
                                    palette.primary,
                                    t,
                                )))
                            })
                    },
                )
        };
        col()
            .gap(px(10.))
            .w_full()
            .flex_none()
            .children(Theme::ALL.chunks(4).map(|group| {
                row()
                    .gap(px(12.))
                    .w_full()
                    .flex_none()
                    .children(group.iter().map(card))
            }))
    }

    pub(super) fn settings(&self, cx: &Cx) -> Div {
        let offline = self.media.offline();
        let mut content = page()
            .gap(px(12.))
            .child(
                row()
                    .child(strong("设置", 28., colors().text))
                    .child(space())
                    .child(button(cx, downloads::tuning::open(), "download", "下载设置", false))
                    .child(div().w(px(16.)))
                    .child(press(cx, Action::Update(updates::Event::Open))
                        .w(px(148.)).h(px(34.)).gap(px(8.)).rounded(px(10.))
                        .hover(|s|s.bg(rgb(colors().hover)))
                        .child(icon("refresh-cw",15.,colors().primary))
                        .child(text(format!("检查更新 · {}",env!("CARGO_PKG_VERSION")),14.,colors().text))
                        .tooltip(hint("检查 Ninix 启动器版本"))),
            )
            .child(
                col()
                    .gap(px(8.))
                    .child(strong("外观主题", 16., colors().text))
                    .child(self.theme_picker(cx)),
            )
            .child(
                panel().py(px(15.)).child(
                    row().gap(px(16.))
                        .child(col().flex_1().gap(px(6.))
                            .child(heading("news", "官方内容", colors().primary))
                            .child(subtitle("从米哈游国服公开接口获取背景、轮播与公告。关闭联网后，首页只使用已有缓存。")))
                        .child(button(cx, Action::Offline, if offline { "minus" } else { "check" },
                            if offline { "仅用缓存" } else { "联网更新" }, !offline)),
                ),
            );
        if let Some(g) = self.lib.data.current() {
            content = content.child(
                panel().py(px(15.)).child(
                    row()
                        .gap(px(15.))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(9.))
                                .child(heading("gamepad-2", &g.name, colors().primary))
                                .child(
                                    text(g.path.display().to_string(), 13., colors().subtle_text())
                                        .truncate(),
                                ),
                        )
                        .child(button(
                            cx,
                            Action::Reveal(self.lib.data.selected),
                            "folder-open",
                            "安装目录",
                            false,
                        ))
                        .child(button(
                            cx,
                            Action::Go(Page::Background),
                            "image",
                            "游戏背景",
                            false,
                        )),
                ),
            );
        }
        let tray = self.media.close_to_tray();
        content.child(self.storage_panel(cx))
            .child(panel().py(px(15.)).child(row().gap(px(10.))
                .child(col().flex_1().gap(px(6.)).child(heading("minus","关闭主窗口时",colors().primary))
                    .child(subtitle("托盘中仍会计时和下载。右键托盘图标可完全退出。")))
                .child(chip(cx,Action::CloseToTray(false),"退出",!tray))
                .child(chip(cx,Action::CloseToTray(true),"收进托盘",tray))
                .child(button(cx,Action::HideToTray,"minus","立即隐藏",false))))
            .child(panel().py(px(15.)).child(row().gap(px(18.)).child(col().gap(px(8.)).flex_1().child(heading("info","抽卡数据格式",colors().warning))
                .child(subtitle("支持 UIGF 导入及单账号导出。缺少导出必需字段的记录仍可在本地分析。")))
                .child(button(cx,Action::Standard,"external-link","UIGF-Org",false))))
    }
}
