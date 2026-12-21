//! 本机游戏选择器。安装路径始终可见，方便区分同款游戏的多个客户端。
use super::*;
use gpui::{Animation, KeyDownEvent, Transformation, radians};

const ROW: f32 = 64.;
const GAP: f32 = 6.;
const VISIBLE: usize = 4;

fn action(event: Event) -> Action {
    Action::Discover(event)
}

impl Candidate {
    fn row(&self, app: &Ninix, cx: &Cx, index: usize) -> impl IntoElement {
        let path = self.path.display().to_string();
        let selected = self.selected;
        let check = row()
            .size(px(21.))
            .flex_none()
            .justify_center()
            .rounded(px(7.))
            .border_1()
            .border_color(rgba(0xffffff55))
            .when(selected, |s| {
                s.bg(rgb(colors().primary))
                    .border_color(rgb(colors().primary))
                    .child(icon("check", 15., colors().on_primary()).with_animation(
                        "check",
                        motion::ease(145),
                        |s, t| s.opacity(t).size(px(9. + 6. * t)),
                    ))
            });
        press(cx, action(Event::Toggle(index)))
            .w_full()
            .h(px(ROW))
            .px(px(13.))
            .gap(px(13.))
            .rounded(px(13.))
            .border_1()
            .border_color(rgba(0xffffff14))
            .bg(rgba(0xffffff09))
            .when(selected, |s| {
                s.border_color(rgba(tint(colors().primary, 0xb0)))
                    .bg(rgba(tint(colors().primary, 0x20)))
            })
            .hover(|s| s.border_color(rgb(colors().primary)))
            .tooltip(hint(&path))
            .child(app.game_icon(&self.name, 39.))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(strong(&self.name, 15., colors().text))
                    .child(
                        text(path, 12., colors().subtle_text())
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_middle(),
                    ),
            )
            .child(check)
    }
}

impl Dialog {
    fn results(&self, app: &Ninix, cx: &Cx) -> Div {
        let count = self.candidates.len();
        if count == 0 {
            let (glyph, title, detail) = if self.task.is_some() {
                (
                    "refresh-cw",
                    "正在查找游戏…",
                    "正在检查启动器安装记录和常用游戏目录",
                )
            } else {
                (
                    "folder-open",
                    "暂未找到可添加的游戏",
                    "可以选择安装目录继续查找，或稍后从游戏库手动添加。",
                )
            };
            return col()
                .h(px(160.))
                .items_center()
                .justify_center()
                .gap(px(9.))
                .rounded(px(14.))
                .bg(rgba(0xffffff08))
                .child(if self.task.is_some() {
                    icon(glyph, 30., colors().primary)
                        .with_animation(
                            "scan",
                            Animation::new(std::time::Duration::from_millis(1450))
                                .repeat()
                                .with_max_fps(30.),
                            |s, t| {
                                s.with_transformation(Transformation::rotate(radians(
                                    std::f32::consts::TAU * t,
                                )))
                            },
                        )
                        .into_any_element()
                } else {
                    icon(glyph, 30., colors().primary).into_any_element()
                })
                .child(strong(title, 16., colors().text))
                .child(subtitle(detail));
        }

        let selected = self.selected();
        let mut items = col()
            .id("found-games")
            .w_full()
            .gap(px(GAP))
            .max_h(px((ROW + GAP) * VISIBLE as f32 - GAP))
            .overflow_y_scroll();
        for (index, item) in self.candidates.iter().enumerate() {
            items = items.child(item.row(app, cx, index));
        }
        col()
            .gap(px(9.))
            .child(
                row()
                    .w_full()
                    .child(subtitle(&format!(
                        "找到 {count} 个安装位置，已选 {selected} 个"
                    )))
                    .when(count > VISIBLE, |s| s.child(subtitle("　·　滚轮浏览")))
                    .child(space())
                    .child(
                        press(cx, action(Event::All))
                            .hover(|s| s.opacity(0.78))
                            .child(strong(
                                if selected == count {
                                    "取消全选"
                                } else {
                                    "全选"
                                },
                                13.,
                                colors().primary,
                            )),
                    ),
            )
            .child(items)
    }

    pub(in crate::ui) fn render(
        &self,
        app: &Ninix,
        window: &mut Window,
        cx: &mut Cx,
    ) -> impl IntoElement {
        if !self.focus.is_focused(window) {
            self.focus.focus(window, cx);
        }
        let selected = self.selected();
        let waiting = self.task.is_some();
        let header = row()
            .gap(px(14.))
            .child(
                row()
                    .size(px(46.))
                    .justify_center()
                    .rounded(px(14.))
                    .bg(rgba(tint(colors().primary, 0x23)))
                    .child(icon("gamepad-2", 26., colors().primary)),
            )
            .child(
                col()
                    .gap(px(3.))
                    .flex_1()
                    .child(strong("添加本机游戏", 22., colors().text))
                    .child(subtitle(
                        "核对安装路径，勾选要添加的游戏。游戏文件会留在原处。",
                    )),
            )
            .child(small(cx, action(Event::Skip), "x").tooltip(hint("关闭（Esc）")));
        let mut footer = row().gap(px(12.));
        if waiting {
            footer = footer.child(subtitle("正在扫描…"));
        } else {
            footer = footer.child(
                button(cx, action(Event::Folder), "folder-open", "选择目录", false).h(px(38.)),
            );
        }
        footer = footer.child(space()).child(
            press(cx, action(Event::Skip))
                .h(px(38.))
                .px(px(12.))
                .rounded(px(9.))
                .hover(|s| s.bg(rgb(colors().hover)))
                .child(text(
                    if app.page == Page::Home {
                        "跳过"
                    } else {
                        "取消"
                    },
                    14.,
                    colors().text,
                )),
        );
        if !self.candidates.is_empty() {
            let enabled = selected > 0 && !waiting;
            let label = if selected > 0 {
                format!("添加所选（{selected}）")
            } else {
                "添加所选".to_owned()
            };
            footer = footer.child(if enabled {
                button(cx, action(Event::Confirm), "plus", &label, true)
                    .h(px(38.))
                    .min_w(px(148.))
                    .into_any_element()
            } else {
                row()
                    .h(px(38.))
                    .w(px(148.))
                    .gap(px(6.))
                    .rounded(px(9.))
                    .justify_center()
                    .bg(rgba(0xffffff0f))
                    .child(icon("plus", 16., colors().muted))
                    .child(text(label, 14., colors().muted))
                    .into_any_element()
            });
        }
        let card = col()
            .id("discovery-card")
            .occlude()
            .w(px(560.))
            .p(px(24.))
            .gap(px(18.))
            .rounded(px(21.))
            .border_1()
            .border_color(rgba(0xffffff2b))
            .shadow_lg()
            .bg(fade(
                155.,
                tint(colors().elevated, 0xff),
                tint(colors().background, 0xff),
            ))
            .child(header)
            .child(motion::enter(
                self.results(app, cx),
                ("game-results", self.candidates.len()),
                6.,
                170,
            ))
            .when_some(self.error.as_ref(), |s, e| {
                s.child(
                    text(e, 13., colors().warning)
                        .truncate()
                        .id("discovery-error")
                        .tooltip(hint(e)),
                )
            })
            .child(divider())
            .child(footer);
        layer()
            .id("game-discovery")
            .occlude()
            .flex()
            .justify_center()
            .items_center()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, _, cx| {
                cx.stop_propagation();
                match e.keystroke.key.as_str() {
                    "escape" => app.dispatch(action(Event::Skip), cx),
                    "enter" => app.dispatch(action(Event::Confirm), cx),
                    _ => (),
                }
            }))
            .child(layer().bg(rgba(0x05071596)).with_animation(
                "finder-dimmer",
                motion::ease(155),
                |s, t| s.opacity(t),
            ))
            .child(motion::enter(card, "finder-in", 16., 235))
    }
}
