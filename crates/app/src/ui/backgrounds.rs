//! 按官方分组列出背景预览。选择与媒体加载由 media 处理。
use super::*;
use crate::media::Mode;

impl Ninix {
    fn official_gallery(&self, cx: &Cx, width: f32) -> Div {
        let choices = self
            .current_feed()
            .map_or(&[][..], |feed| &feed.backgrounds[..]);
        let active = self
            .official_background()
            .filter(|_| self.mode() != Mode::Local);
        let mut cards = row().flex_wrap().gap(px(12.));
        let size = ((width - 114.) / 5.).floor().clamp(130., 188.);
        for (index, bg) in choices.iter().enumerate() {
            let selected = active.is_some_and(|current| std::ptr::eq(current, bg));
            let (glyph, label) = if bg.video_url.is_some() {
                ("video", "动态")
            } else {
                ("image", "静态")
            };
            let path: std::sync::Arc<std::path::Path> = bg.image.as_path().into();
            cards = cards.child(
                press(cx, Action::Background(index))
                    .relative()
                    .w(px(size))
                    .h(px(size * 9. / 16.))
                    .rounded(px(12.))
                    .border_2()
                    .border_color(rgba(if selected {
                        tint(colors().primary, 0xff)
                    } else {
                        0xffffff24
                    }))
                    .when(!selected, |s| s.hover(|s| s.border_color(rgba(0xffffffac))))
                    .child(
                        gpui::image_cache(gpui::retain_all(path.clone()))
                            .size_full()
                            .child(backdrop(path).rounded(px(10.))),
                    )
                    .child(
                        row()
                            .absolute()
                            .bottom(px(6.))
                            .left(px(6.))
                            .gap(px(5.))
                            .rounded(px(6.))
                            .px(px(7.))
                            .py(px(3.))
                            .bg(rgba(0x0b1022c9))
                            .child(icon(glyph, 13., 0xffffff))
                            .child(strong(label, 12., 0xffffff)),
                    )
                    .when(selected, |s| {
                        s.child(
                            row()
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .size(px(21.))
                                .justify_center()
                                .rounded_full()
                                .bg(rgb(colors().primary))
                                .child(icon("check", 14., colors().on_primary())),
                        )
                    }),
            );
        }
        let busy = self
            .lib
            .data
            .launcher_game()
            .is_some_and(|game| self.media.refreshing.contains(&game));
        panel()
            .child(
                row()
                    .gap(px(10.))
                    .child(heading("layout-grid", "官方背景", colors().primary))
                    .child(subtitle(&format!("{} 组", choices.len())))
                    .child(space())
                    .when(busy, |s| s.child(subtitle("正在更新…")))
                    .when(!busy && !self.media.offline(), |s| {
                        s.child(button(cx, Action::Refresh, "refresh-cw", "刷新", false))
                    }),
            )
            .when(choices.is_empty() && !busy, |s| {
                s.child(subtitle(if self.media.offline() {
                    "本地暂无缓存，请联网后刷新。"
                } else {
                    "暂未获取到官方背景。"
                }))
            })
            .when(!choices.is_empty(), |s| s.child(cards))
    }

    pub(super) fn backgrounds(&self, cx: &Cx, width: f32) -> Div {
        let data = &self.lib.data;
        let current = data.current_name().unwrap_or("本地游戏");
        let mut modes = row().gap(px(10.)).flex_wrap();
        if data.launcher_game().is_some() {
            for (mode, label) in [(Mode::Video, "官方视频"), (Mode::Picture, "官方图片")] {
                modes = modes.child(chip(cx, Action::Mode(mode), label, self.mode() == mode));
            }
        }
        if data.cover().is_some() {
            modes = modes.child(chip(
                cx,
                Action::Mode(Mode::Local),
                "自定义",
                self.mode() == Mode::Local,
            ));
        }
        let mut actions = row().gap(px(10.)).when(data.preview.is_none(), |s| {
            s.child(button(
                cx,
                Action::Pick(Pick::Wallpaper),
                "image",
                "选择图片或视频",
                true,
            ))
        });
        if data.cover().is_some() {
            actions = actions.child(button(
                cx,
                Action::ResetArt,
                "refresh-cw",
                "恢复默认",
                false,
            ));
        }
        let mut detail = col()
            .flex_1()
            .min_w_0()
            .gap(px(13.))
            .child(heading("image", current, colors().primary))
            .child(modes)
            .child(subtitle(if data.preview.is_some() {
                "安装后可设置自定义背景。"
            } else {
                "背景按游戏保存。可选择 JPG、PNG、WebP 图片或 MP4、WebM 视频。"
            }));
        if let Some(path) = data.cover() {
            detail = detail.child(text(path.display().to_string(), 12., colors().muted).truncate());
        }
        if let Some(error) = &self.media.movie_error {
            detail = detail.child(text(error, 12., colors().error).truncate());
        }
        page().child(title("游戏背景","选择一组背景即可应用。动态背景支持切换为静态海报。"))
            .child(panel().child(row().gap(px(25.))
                .child(img(self.artwork(cx).poster.clone()).w(px(304.)).h(px(171.)).rounded(px(13.)).object_fit(ObjectFit::Cover))
                .child(detail.child(actions))))
            .when(data.launcher_game().is_some(), |s| s.child(self.official_gallery(cx, width)))
            .child(panel().child(heading("video","播放与缓存",colors().primary))
                .child(subtitle("官方视频首次播放时下载，后续从本地缓存读取。静态模式保留版本背景和公告，不请求新视频。"))
                .child(subtitle("解码使用 Windows Media Foundation。若系统未安装 VP9 视频扩展，可使用图片模式。"))
                .child(subtitle("首页显示清晰画面，其他页面实时显示同一段视频的高斯模糊效果。")))
    }
}
