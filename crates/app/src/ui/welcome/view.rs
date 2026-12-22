//! 欢迎页沿用主窗口的标题栏、主题色和内置插画。首次打开无需下载任何素材。
use super::*;
use gpui::KeyDownEvent;

const MUTED: u32 = 0xbac5df;
const ACCENT: u32 = 0xc2b4ff;
const COLUMN: f32 = 432.;

fn backdrop_art(width: f32, height: f32, inset: f32) -> Div {
    // 银狼的双眼中心在原图横向约 54% 处，取景时对准表单右侧的留白。
    let w = (height * 16. / 9.).max(width * 0.8);
    let h = w * 9. / 16.;
    let edge = (inset + COLUMN) / width;
    let focus = ((1. + edge) * 0.5).clamp(0.69, 0.8);
    // 左边界始终藏在不透明的遮罩内，窄窗口再加深表单底色。
    let left = (width * focus - w * 0.54).min(width * 0.28);
    let shade = ((edge - 0.42) * 3.2).clamp(0., 0.72);
    layer()
        .bg(rgb(0x100d22))
        .child(
            backdrop("images/default_poster.jpg")
                .left(px(left))
                .top(px((height - h) * 0.5))
                .w(px(w))
                .h(px(h))
                .with_animation("welcome-art", motion::ease(520), |s, t| s.opacity(t)),
        )
        .child(layer().bg(linear_gradient(
            90.,
            linear_color_stop(rgba(0x100d22ff), 0.28),
            linear_color_stop(rgba(0x100d2200), 0.69),
        )))
        .child(layer().opacity(shade).bg(linear_gradient(
            90.,
            linear_color_stop(rgba(0x100d22ff), edge),
            linear_color_stop(rgba(0x100d2200), 0.76),
        )))
        .child(layer().bg(linear_gradient(
            0.,
            linear_color_stop(rgba(0x070a1be8), 0.),
            linear_color_stop(rgba(0x070a1b00), 0.32),
        )))
}

fn titlebar(window: &Window) -> Div {
    row()
        .w_full()
        .bg(fade(180., 0x070a1b60, 0x070a1b00))
        .h(px(48.))
        .flex_none()
        .child(
            row()
                .flex_1()
                .h_full()
                .pl(px(22.))
                .gap(px(10.))
                .window_control_area(WindowControlArea::Drag)
                .child(icon("ninix", 20., colors().primary))
                .child(
                    text(concat!("v", env!("CARGO_PKG_VERSION")), 13., MUTED)
                        .font_family("Segoe UI"),
                ),
        )
        .child(navigation::controls(window))
}

fn intro(compact: bool) -> Div {
    col()
        .gap(px(4.))
        .child(
            row()
                .gap(px(11.))
                .child(strong(
                    "欢迎使用",
                    if compact { 27. } else { 33. },
                    0xffffff,
                ))
                .child(
                    num("Ninix", if compact { 34. } else { 42. }, ACCENT)
                        .font_weight(FontWeight::BOLD),
                ),
        )
        .child(text(
            "在一个地方启动游戏、查看实时便笺和抽卡记录。",
            15.,
            MUTED,
        ))
}

impl Welcome {
    fn folder(&self, compact: bool, cx: &Context<Self>) -> Div {
        let folders = self.folders.as_ref();
        let selected = folders.map_or(Location::Local, |f| f.selected);
        let slot = (COLUMN - 8.) / Location::ALL.len() as f32;
        let mut tabs = row()
            .relative()
            .w_full()
            .h(px(44.))
            .px(px(4.))
            .rounded(px(12.))
            .bg(rgba(0xffffff10))
            .child(
                div()
                    .absolute()
                    .top(px(4.))
                    .w(px(slot))
                    .h(px(36.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(rgba(0xb6a4ff70))
                    .bg(fade(110., 0x8165e172, 0x8165e142))
                    .with_spring(
                        "destination",
                        motion::spring(selected as usize as f32 * slot),
                        |s, x| s.left(px(4. + x.round())),
                    ),
            );
        for location in Location::ALL {
            let available = folders.is_some_and(|f| f.available(location));
            let active = selected == location;
            let color = if active { 0xffffff } else { MUTED };
            let (name, glyph, tip) = match location {
                Location::Local => (
                    "用户目录",
                    None,
                    "保存在当前 Windows 用户的本地应用数据文件夹中",
                ),
                Location::Documents => (
                    "文档目录",
                    Some("ledger"),
                    "在 Windows「文档」中使用 Ninix 文件夹",
                ),
                Location::Portable => (
                    "程序目录",
                    Some("apps"),
                    "便携模式，数据随整个程序文件夹一起移动",
                ),
                Location::Custom => (
                    "自定义",
                    Some("folder-open"),
                    "选择其他磁盘或文件夹（Ctrl + O）",
                ),
            };
            let tip = if folders.is_none() {
                "正在检查存储位置…"
            } else if !available {
                "目录不可用或无法写入，请选择其他位置"
            } else {
                tip
            };
            tabs = tabs.child(
                row()
                    .id(("destination-tab", location as usize))
                    .w(px(slot))
                    .h(px(36.))
                    .justify_center()
                    .gap(px(5.))
                    .rounded(px(9.))
                    .tooltip(hint(tip))
                    .when_some(glyph, |s, glyph| s.child(icon(glyph, 15., color)))
                    .child(strong(name, 14., color))
                    .when(location == Location::Local && available, |s| {
                        s.child(
                            text("推荐", 11., 0xe1d9ff)
                                .px(px(4.))
                                .py(px(1.))
                                .rounded(px(5.))
                                .bg(rgba(0xb8a4ff38)),
                        )
                    })
                    .when(!available, |s| s.opacity(0.42))
                    .when(available && !self.busy, |s| {
                        s.cursor_pointer()
                            .hover(|s| s.bg(rgba(0xffffff12)))
                            .on_click(cx.listener(move |view, _, _, cx| view.choose(location, cx)))
                    }),
            );
        }
        let path = match self.root() {
            Some(root) => root.display().to_string(),
            None if folders.is_none() => "正在检查存储位置…".into(),
            None => "请选择一个可写的文件夹".into(),
        };
        col()
            .gap(px(if compact { 6. } else { 10. }))
            .child(
                col()
                    .gap(px(4.))
                    .child(strong("数据存储位置", 17., 0xffffff))
                    .child(text(
                        "用于保存游戏库、抽卡记录和缓存。游戏安装位置单独选择。",
                        13.,
                        MUTED,
                    )),
            )
            .child(tabs)
            .child(
                row()
                    .id("folder-path")
                    .gap(px(8.))
                    .h(px(23.))
                    .w_full()
                    .tooltip(hint(&path))
                    .child(icon("folder-open", 15., ACCENT))
                    .child(
                        text(path, 13., 0xe3e9fa)
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_middle(),
                    )
                    .child(
                        row()
                            .id("browse")
                            .gap(px(3.))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.75))
                            .child(strong("更改", 13., ACCENT))
                            .child(icon("chevron-right", 13., ACCENT))
                            .on_click(
                                cx.listener(|view, _, _, cx| view.choose(Location::Custom, cx)),
                            ),
                    ),
            )
    }

    fn components(&self, cx: &Context<Self>) -> Div {
        let check = self.components.as_ref();
        let webview = check.and_then(|c| c.webview.as_deref());
        let ready = |name, icon_name: &str, usage, detected: bool| {
            row()
                .h(px(30.))
                .w_full()
                .gap(px(9.))
                .child(icon(icon_name, 16., MUTED))
                .child(strong(name, 14., 0xeef2ff).w(px(100.)))
                .child(text(usage, 13., MUTED))
                .child(space())
                .when(check.is_none(), |s| s.child(text("正在检测…", 13., MUTED)))
                .when(detected, |s| {
                    s.child(icon("check", 16., colors().success)).child(text(
                        "已就绪",
                        13.,
                        colors().success,
                    ))
                })
        };
        col()
            .gap(px(4.))
            .child(
                row()
                    .h(px(28.))
                    .gap(px(10.))
                    .child(strong("运行环境", 17., 0xffffff))
                    .when(
                        check.is_some_and(|c| !c.installer || c.webview.is_none()),
                        |s| {
                            s.child(
                                row()
                                    .id("recheck")
                                    .gap(px(4.))
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.8))
                                    .child(icon("refresh-cw", 13., ACCENT))
                                    .child(text("重新检测", 12., ACCENT))
                                    .on_click(
                                        cx.listener(|view, _, _, cx| view.check_components(cx)),
                                    ),
                            )
                        },
                    ),
            )
            .child(
                ready(
                    "游戏安装组件",
                    "download",
                    "下载与更新游戏",
                    check.is_some_and(|c| c.installer),
                )
                .when(check.is_some_and(|c| !c.installer), |s| {
                    s.child(
                        text("请完整解压发行包", 13., colors().warning)
                            .id("installer-help")
                            .tooltip(hint("将 ninix-install.exe 和 Ninix.exe 放在同一个文件夹中")),
                    )
                }),
            )
            .child(
                ready(
                    "WebView2",
                    "community",
                    "米游社网页登录与战绩",
                    webview.is_some(),
                )
                .id("webview")
                .when_some(webview, |s, version| {
                    s.tooltip(hint(format!("Microsoft Edge WebView2  {version}")))
                })
                .when(check.is_some() && webview.is_none(), |s| {
                    s.child(
                        row()
                            .id("webview-download")
                            .cursor_pointer()
                            .gap(px(4.))
                            .hover(|s| s.opacity(0.8))
                            .child(text("前往下载", 13., colors().warning))
                            .child(icon("external-link", 13., colors().warning))
                            .on_click(|_, _, cx| {
                                cx.open_url(
                                    "https://developer.microsoft.com/microsoft-edge/webview2/",
                                )
                            }),
                    )
                }),
            )
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        let note = match &self.error {
            Some(error) => row()
                .id("error")
                .gap(px(8.))
                .flex_1()
                .min_w_0()
                .tooltip(hint(error))
                .child(icon("info", 16., colors().error))
                .child(text(error, 13., 0xffb6c1).flex_1().min_w_0().truncate()),
            None => row()
                .id("next")
                .gap(px(5.))
                .flex_1()
                .child(text("进入后可查找已安装的游戏，也可点", 13., MUTED))
                .child(
                    row()
                        .size(px(20.))
                        .rounded(px(6.))
                        .bg(rgba(0xffffff1f))
                        .justify_center()
                        .child(icon("plus", 14., 0xffffff)),
                )
                .child(text("手动添加", 13., MUTED)),
        };
        let enabled = self.folders.is_some() && !self.busy && !self.browsing;
        row().w_full().gap(px(22.)).flex_none().child(note).child(
            row()
                .id("continue")
                .w(px(166.))
                .h(px(46.))
                .flex_none()
                .justify_center()
                .gap(px(14.))
                .rounded_full()
                .bg(fade(110., 0xd2c6ffff, 0xa695ffff))
                .shadow_lg()
                .child(strong(
                    if self.busy {
                        "正在打开…"
                    } else if self.folders.is_some() && self.root().is_none() {
                        "选择文件夹"
                    } else {
                        "进入 Ninix"
                    },
                    16.,
                    0x19132e,
                ))
                .when(!self.busy, |s| s.child(icon("arrow-right", 18., 0x19132e)))
                .when(!enabled, |s| s.opacity(0.65))
                .when(enabled, |s| {
                    s.cursor_pointer()
                        .hover(|s| s.bg(rgb(0xddd4ff)))
                        .active(|s| s.opacity(0.82))
                        .on_click(cx.listener(|view, _, window, cx| view.confirm(window, cx)))
                }),
        )
    }
}

impl Render for Welcome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width);
        let height = f32::from(viewport.height);
        let compact = height < 530.;
        let inset = (width * 0.056).clamp(28., 96.);
        if !self.focus.is_focused(window) {
            self.focus.focus(window, cx);
        }
        let sections = col()
            .w(px(COLUMN))
            .gap(px(if compact { 15. } else { 32. }))
            .child(motion::enter(intro(compact), "welcome-title", 10., 260))
            .child(motion::enter(
                self.folder(compact, cx),
                "welcome-data",
                15.,
                320,
            ))
            .child(motion::enter(
                self.components(cx),
                "welcome-checks",
                20.,
                380,
            ));
        col()
            .id("welcome")
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family("Microsoft YaHei UI")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => view.confirm(window, cx),
                    "o" if event.keystroke.modifiers.control => view.choose(Location::Custom, cx),
                    _ => (),
                }
            }))
            .child(backdrop_art(width, height, inset))
            .child(titlebar(window))
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .justify_center()
                    .px(px(inset))
                    .child(sections),
            )
            .child(
                div()
                    .px(px(inset))
                    .pt(px(if compact { 8. } else { 18. }))
                    .pb(px(if compact { 18. } else { 32. }))
                    .child(self.footer(cx)),
            )
    }
}
