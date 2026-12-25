use super::*;
use gpui::KeyDownEvent;
use onboarding::{ACCENT, MUTED, WIDTH};

impl Welcome {
    fn folder(&self, cx: &Context<Self>) -> Div {
        let folders = self.folders.as_ref();
        let selected = folders.map_or(Location::Local, |f| f.selected);
        let slot = (WIDTH - 8.) / Location::ALL.len() as f32;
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
                    .when(available && !self.busy && !self.browsing, |s| {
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
        col().gap(px(10.)).child(tabs).child(
            onboarding::path(path).child(onboarding::change()).when(
                !self.busy && !self.browsing,
                |s| {
                    s.cursor_pointer()
                        .hover(|s| s.border_color(rgb(ACCENT)))
                        .on_click(cx.listener(|view, _, _, cx| view.choose(Location::Custom, cx)))
                },
            ),
        )
    }

    fn components(&self) -> Div {
        let check = self.components.as_ref();
        let webview = check.and_then(|c| c.webview.as_deref());
        let ready = |name, glyph: &str, detected: bool| {
            row()
                .h(px(27.))
                .w_full()
                .gap(px(7.))
                .child(icon(glyph, 16., MUTED))
                .child(text(name, 14., 0xeef2ff))
                .child(space())
                .when(check.is_none(), |s| s.child(text("正在检测…", 13., MUTED)))
                .when(detected, |s| {
                    s.child(icon("check", 15., colors().success)).child(text(
                        "已就绪",
                        13.,
                        colors().success,
                    ))
                })
        };
        col()
            .gap(px(5.))
            .child(
                ready(
                    "游戏安装组件",
                    "download",
                    check.is_some_and(|c| c.installer),
                )
                .when(check.is_some_and(|c| !c.installer), |s| {
                    s.child(text("请完整解压发行包", 13., colors().warning))
                })
                .id("installer-help")
                .tooltip(hint(
                    "用于下载与更新游戏，需将 ninix-install.exe 和 Ninix.exe 放在同一目录",
                )),
            )
            .child(
                ready("WebView2", "community", webview.is_some())
                    .id("webview")
                    .when_some(webview, |s, version| {
                        s.tooltip(hint(format!("米游社网页登录与战绩 · WebView2 {version}")))
                    })
                    .when(check.is_some() && webview.is_none(), |s| {
                        s.child(
                            row()
                                .id("webview-download")
                                .cursor_pointer()
                                .gap(px(4.))
                                .hover(|s| s.opacity(0.8))
                                .tooltip(hint("米游社网页登录和战绩网页需要 WebView2"))
                                .child(text("前往下载", 13., colors().warning))
                                .child(icon("external-link", 13., colors().warning))
                                .on_click(|_, _, cx| {
                                    cx.open_url(
                                        "https://developer.microsoft.com/microsoft-edge/webview2/",
                                    );
                                }),
                        )
                    }),
            )
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        let enabled = self.folders.is_some() && !self.busy && !self.browsing;
        let label = if self.busy {
            "正在打开…"
        } else if self.folders.is_some() && self.root().is_none() {
            "选择文件夹"
        } else {
            "进入 Ninix"
        };
        row()
            .w_full()
            .when(
                self.components
                    .as_ref()
                    .is_some_and(|c| !c.installer || c.webview.is_none()),
                |s| {
                    s.child(
                        row()
                            .id("recheck")
                            .gap(px(5.))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.8))
                            .child(icon("refresh-cw", 14., ACCENT))
                            .child(text("重新检测", 13., ACCENT))
                            .on_click(cx.listener(|view, _, _, cx| view.check_components(cx))),
                    )
                },
            )
            .child(space())
            .child(onboarding::primary(label, enabled).when(enabled, |s| {
                s.on_click(cx.listener(|view, _, window, cx| view.confirm(window, cx)))
            }))
    }
}

impl Render for Welcome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.is_focused(window) {
            self.focus.focus(window, cx);
        }
        let content = col()
            .gap(px(20.))
            .child(onboarding::heading(
                "欢迎使用 Ninix",
                "请选择游戏库、抽卡记录和缓存的存储位置。",
            ))
            .child(self.folder(cx))
            .child(div().h(px(1.)).bg(rgba(0xffffff20)))
            .child(self.components())
            .when_some(self.error.as_deref(), |s, e| s.child(onboarding::error(e)))
            .child(self.footer(cx));
        onboarding::frame(window, &self.focus, content).on_key_down(cx.listener(
            |view, event: &KeyDownEvent, window, cx| match event.keystroke.key.as_str() {
                "enter" => view.confirm(window, cx),
                "o" if event.keystroke.modifiers.control => view.choose(Location::Custom, cx),
                _ => (),
            },
        ))
    }
}
