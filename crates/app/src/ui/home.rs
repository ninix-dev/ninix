use super::*;
use crate::media::Mode;
use gpui::{Bounds, ImageSource, Pixels, Transformation, canvas, point, radians, size};
use motion::Hot;

use super::navigation::{FOOTER, SIDE, TOP};

pub(super) const EDGE: f32 = 28.;
const SHORTCUT_TOP: f32 = 20.;
const PANEL_GAP: f32 = 10.;
const SHORTCUT_SIZE: f32 = 40.;
pub(super) const SHORTCUT_HEIGHT: f32 = 2. * SHORTCUT_SIZE + 2. + 8.;
pub(super) const GAME_RAIL_WIDTH: f32 = 56.;
pub(super) const FLYOUT_TOP: f32 = TOP + SHORTCUT_TOP + SHORTCUT_HEIGHT + PANEL_GAP;
pub(super) const FLYOUT_RIGHT: f32 = EDGE + GAME_RAIL_WIDTH + PANEL_GAP;
pub(super) const LAUNCH_HEIGHT: f32 = 44.;
pub(super) const LAUNCH_WIDTH: f32 = 188.;
const LAUNCH_GAP: f32 = 12.;
const PROCESS_HINT_HEIGHT: f32 = 43.;
// 上下留出相同空间，游戏栏始终以窗口为中心，避开快捷入口和启动区的进程提示。
pub(super) const GAME_RAIL_INSET: f32 = {
    let bottom = EDGE + LAUNCH_GAP + LAUNCH_HEIGHT + LAUNCH_GAP + PROCESS_HINT_HEIGHT + PANEL_GAP;
    if FLYOUT_TOP > bottom {
        FLYOUT_TOP
    } else {
        bottom
    }
};
const NEWS_ROW: f32 = 25.;
const NEWS_HEADER: f32 = 29.;
const NEWS_PADDING: f32 = 10.;
const MAX_POSTS: usize = 6;
pub(super) const EXPANDED_NEWS: f32 =
    EDGE + 2. * NEWS_PADDING + NEWS_HEADER + NEWS_ROW * MAX_POSTS as f32;

fn session_clock(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn process_hint(session: &crate::store::Session) -> Div {
    let info = row()
        .min_w(px(200.))
        .max_w(px(260.))
        .h(px(PROCESS_HINT_HEIGHT))
        .px(px(16.))
        .rounded(px(10.))
        .bg(rgba(0x141821f2))
        .font_family("Segoe UI")
        .whitespace_nowrap()
        .child(
            text(&session.executable, 14., 0xe3e5eb)
                .min_w_0()
                .truncate(),
        )
        .when_some(session.pid, |s, pid| {
            s.child(text(format!(" ({pid})"), 14., 0xe3e5eb).flex_none())
        });
    row()
        .absolute()
        .bottom(px(LAUNCH_HEIGHT + LAUNCH_GAP))
        .right_0()
        .w(px(260.))
        .justify_center()
        .child(motion::enter(info, "process-info", 6., 130))
}

struct Hint(String);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        text(&self.0, 13., colors().text)
            .max_w(px(460.))
            .px(px(11.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(rgb(colors().elevated))
            .border_1()
            .border_color(rgb(colors().border))
    }
}

pub(super) fn hint(
    label: impl Into<String>,
) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
    let label = label.into();
    move |_, cx| cx.new(|_| Hint(label.clone())).into()
}

fn backdrop(source: impl Into<ImageSource>) -> gpui::Img {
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

fn frosted(art: &crate::Art, poster: Bounds<Pixels>, blur_opacity: f32, radius: f32) -> Div {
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

fn chevron(up: bool) -> impl IntoElement {
    let angle = std::f32::consts::FRAC_PI_2;
    icon("chevron-right", 16., 0xffffff).with_transformation(Transformation::rotate(radians(
        if up { -angle } else { angle },
    )))
}

impl Ninix {
    fn news(&self, cx: &Cx, panel: Div) -> Div {
        if self.media.news_collapsed() {
            return panel.child(
                press(cx, Action::ToggleNews)
                    .h(px(42.))
                    .px(px(14.))
                    .gap(px(8.))
                    .rounded(px(R))
                    .hover(|s| s.bg(rgba(0xffffff1a)))
                    .tooltip(hint("显示轮播和公告"))
                    .child(icon("news", 17., 0xffffff))
                    .child(strong("公告", 14., 0xffffff))
                    .child(chevron(true)),
            );
        }
        let feed = self.current_feed();
        let game = self.lib.data.launcher_game();
        let busy = game.is_some_and(|g| self.media.refreshing.contains(&g));
        let offline = self.media.offline() || game.is_some_and(|g| self.media.failed.contains(&g));
        if feed.is_none_or(|f| f.banners.is_empty() && f.posts.is_empty()) {
            let label = if busy {
                "正在获取官方内容…"
            } else if offline {
                "暂无公告缓存"
            } else {
                "暂无公告"
            };
            return panel
                .h(px(42.))
                .px(px(14.))
                .gap(px(8.))
                .child(icon("news", 17., 0xffffff))
                .child(text(label, 14., 0xffffff));
        }
        let banners = feed.map_or(&[][..], |f| &f.banners[..]);
        let banner = banners.get(self.media.slide);
        let mut card = panel
            .min_w_0()
            .w(px(if banner.is_some() { 584. } else { 352. }))
            .p(px(NEWS_PADDING))
            .pr(px(14.))
            .gap(px(16.));
        if let Some(b) = banner {
            // 轮播切图时连同旧控件一起释放解码数据和纹理，避免为所有游戏常驻全部横幅。
            let path: std::sync::Arc<std::path::Path> = b.image.as_path().into();
            let mut carousel = col()
                .relative()
                .group("carousel")
                .w(px(224.))
                .h(px(104.))
                .flex_none()
                .overflow_hidden()
                .child(
                    press_named(cx, Action::OpenSlide(self.media.slide), "banner")
                        .size_full()
                        .relative()
                        .when(!b.title.is_empty(), |s| s.tooltip(hint(&b.title)))
                        .child(
                            gpui::image_cache(gpui::retain_all(path.clone()))
                                .size_full()
                                .child(backdrop(path).rounded(px(12.)).with_animation(
                                    "banner",
                                    motion::ease(240),
                                    |s, t| s.opacity(t),
                                )),
                        ),
                );
            if banners.len() > 1 {
                let mut dots = row()
                    .absolute()
                    .bottom(px(4.))
                    .left_0()
                    .w_full()
                    .group_hover("carousel", |s| s.opacity(1.))
                    .opacity(0.85)
                    .justify_center();
                for i in 0..banners.len() {
                    let selected = i == self.media.slide;
                    dots = dots.child(
                        press(cx, Action::Slide(i))
                            .occlude()
                            .h(px(19.))
                            .px(px(4.))
                            .child(
                                div()
                                    .h(px(5.))
                                    .rounded_full()
                                    .bg(rgba(if selected { 0xffffffff } else { 0xffffff90 }))
                                    .with_spring(
                                        "slide-width",
                                        motion::spring(if selected { 18. } else { 5. }),
                                        |s, v| s.w(px(v)),
                                    ),
                            ),
                    );
                }
                carousel = carousel.child(dots);
            }
            card = card.child(carousel);
        }
        let mut head = row().h(px(NEWS_HEADER)).gap(px(14.)).flex_none();
        for category in ["活动", "公告", "资讯"] {
            let active = category == self.media.category;
            head = head.child(
                press(cx, Action::News(category))
                    .relative()
                    .h(px(27.))
                    .w(px(32.))
                    .rounded(px(6.))
                    .hover(|s| s.bg(rgba(0xffffff16)))
                    .when(active, |s| {
                        s.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .w(px(32.))
                                .h(px(2.))
                                .rounded_full()
                                .bg(rgb(colors().primary)),
                        )
                    })
                    .child(strong(
                        category,
                        15.,
                        if active { 0xffffff } else { 0xe0e4f2 },
                    )),
            );
        }
        head = head.child(space());
        if offline {
            head = head.child(text("离线", 12., 0xe3e7f2));
        } else if busy {
            head = head.child(text("更新中", 12., 0xdedfe4));
        }
        let mut posts = col()
            .id(format!("posts-{game:?}-{}", self.media.category))
            .w_full()
            .overflow_y_scroll();
        let mut count = 0usize;
        if let Some(f) = feed {
            for (index, p) in f
                .posts
                .iter()
                .enumerate()
                .filter(|(_, post)| post.category == self.media.category)
            {
                count += 1;
                posts = posts.child(
                    press(cx, Action::OpenPost(index))
                        .tooltip(hint(&p.title))
                        .h(px(NEWS_ROW))
                        .w_full()
                        .rounded(px(6.))
                        .gap(px(7.))
                        .hover(|s| s.bg(rgba(0xffffff1c)))
                        .child(
                            div()
                                .size(px(4.))
                                .flex_none()
                                .rounded_full()
                                .bg(rgb(colors().primary)),
                        )
                        .child(text(&p.title, 14., 0xffffff).flex_1().min_w_0().truncate())
                        .child(
                            text(&p.date, 12., 0xe0e5f4)
                                .font_family("Segoe UI")
                                .flex_none(),
                        ),
                );
            }
        }
        // 展开时只为实际存在的条目留位，较长列表仍可滚动。
        let mut controls = row().gap(px(3.)).flex_none();
        if count > 3 {
            controls = controls.child(
                press(cx, Action::ExpandNews)
                    .size(px(26.))
                    .rounded(px(7.))
                    .hover(|s| s.bg(rgba(0xffffff1a)))
                    .child(chevron(!self.media.expanded))
                    .tooltip(hint(if self.media.expanded {
                        "收起列表"
                    } else {
                        "展开列表"
                    })),
            );
        }
        head = head.child(
            controls.child(
                press(cx, Action::ToggleNews)
                    .size(px(26.))
                    .rounded(px(7.))
                    .hover(|s| s.bg(rgba(0xffffff1a)))
                    .tooltip(hint("收起轮播和公告"))
                    .child(icon("minus", 16., 0xffffff)),
            ),
        );
        let rows = if self.media.expanded {
            count.clamp(3, MAX_POSTS)
        } else {
            3
        };
        posts = posts.h(px(NEWS_ROW * rows as f32));
        if count == 0 {
            let msg = if busy {
                "正在获取官方内容…"
            } else {
                "当前分类暂无内容"
            };
            posts = posts
                .justify_center()
                .items_center()
                .gap(px(6.))
                .child(icon("news", 19., 0xe0e5f4))
                .child(text(msg, 13., 0xe0e5f4));
        }
        card.child(col().flex_1().min_w_0().child(head).child(motion::enter(
            posts,
            self.media.category,
            6.,
            165,
        )))
    }

    fn launch_area(&self, cx: &Cx, poster: Bounds<Pixels>) -> Div {
        // 每个状态都保留同一个主操作位置。只有辅助操作使用毛玻璃。
        let glass =
            || frosted(self.artwork(cx), poster, 0.88, LAUNCH_HEIGHT / 2.).h(px(LAUNCH_HEIGHT));
        let data = &self.lib.data;
        if self.downloads.inline_task(data) {
            return self.downloads.home_progress(cx, glass());
        }
        if let Some(game) = data.preview {
            return self.downloads.install_button(cx, game, glass());
        }

        let i = data.selected;
        let name = data.current_name().unwrap_or("游戏");
        let session = self.lib.session(i);
        let hover = self.hovered == Some(Hot::Launch);
        let fg = colors().on_primary();
        let mut launch = if session.is_some() {
            glass()
        } else {
            row()
                .rounded_full()
                .shadow_md()
                .h(px(LAUNCH_HEIGHT))
                .bg(rgb(colors().primary))
        }
        .relative()
        .w(px(LAUNCH_WIDTH));

        if let Some(session) = session {
            launch = launch
                .child(
                    row()
                        .id("running-timer")
                        .on_hover(Hot::Launch.watch(cx))
                        .flex_1()
                        .h_full()
                        .pl(px(10.))
                        .gap(px(8.))
                        .justify_center()
                        .child(div().rounded_full().size(px(7.)).bg(rgb(colors().success)))
                        .child(
                            num(session_clock(session.seconds()), 16., 0xffffff)
                                .whitespace_nowrap(),
                        ),
                )
                .when(hover, |s| s.child(process_hint(session)));
        } else if self.lib.starting(i) {
            launch = launch.child(row().flex_1().pl(px(10.)).justify_center().child(strong(
                "正在启动…",
                15.,
                fg,
            )));
        } else {
            launch = launch.child(
                press(cx, Action::Launch(i))
                    .flex_1()
                    .h_full()
                    .pl(px(10.))
                    .rounded_full()
                    .hover(|s| s.bg(rgba(0xffffff26)))
                    .tooltip(hint(format!("启动{name}")))
                    .child(strong("开始游戏", 15., fg)),
            );
        }
        launch = launch.child(
            press(cx, Action::GameSettings(game_settings::Event::Open))
                .tooltip(hint(format!("{name} · 游戏设置")))
                .size(px(LAUNCH_HEIGHT))
                .rounded_full()
                .hover(|s| s.bg(rgba(0xffffff38)))
                .child(icon(
                    "settings",
                    18.,
                    if session.is_some() { 0xffffff } else { fg },
                )),
        );

        let seconds = self.lib.seconds(i);
        let minutes = seconds.saturating_add(30) / 60;
        let elapsed = format!("{}h {}m", minutes / 60, minutes % 60);
        let mut controls = row().gap(px(10.));
        if self.downloads.pending() {
            controls = controls.child(self.downloads.task_shortcut(cx, glass(), data));
        }
        controls
            .child(
                glass().child(
                    press_named(cx, Action::Go(Page::Games), "time")
                        .h_full()
                        .px(px(16.))
                        .gap(px(8.))
                        .rounded_full()
                        .tooltip(hint(format!(
                            "{name} · 累计游玩 {} · 打开游戏库",
                            duration(seconds)
                        )))
                        .hover(|s| s.bg(rgba(0xffffff20)))
                        .child(icon("clock", 16., 0xeeeeff))
                        .child(num(elapsed, 14., 0xffffff).max_w(px(90.)).truncate()),
                ),
            )
            .child(launch)
    }

    fn shortcut_bar(&self, cx: &Cx, panel: impl Fn() -> Div) -> Div {
        let mut bar = row()
            .absolute()
            .right(px(EDGE))
            .top(px(SHORTCUT_TOP))
            .items_start()
            .gap(px(PANEL_GAP));
        if let Some(game) = self.lib.data.selected_game() {
            bar = bar.child(panel().child(self.daily_summary(cx, game)));
        }
        let mut shortcuts = self.shortcuts().take(2).enumerate().peekable();
        if shortcuts.peek().is_some() {
            let mut links = panel()
                .flex_col()
                .w(px(GAME_RAIL_WIDTH))
                .p(px(4.))
                .gap(px(2.));
            for (i, link) in shortcuts {
                links = links.child(
                    press(cx, Action::Shortcut(i))
                        .w_full()
                        .h(px(SHORTCUT_SIZE))
                        .rounded(px(11.))
                        .tooltip(hint(&link.title))
                        .hover(|s| s.bg(rgba(0xffffff20)))
                        .child(if link.title == "版本亮点" {
                            icon("moon", 23., 0xe1edff).into_any_element()
                        } else {
                            img(link.image.clone())
                                .size(px(26.))
                                .object_fit(ObjectFit::Contain)
                                .into_any_element()
                        }),
                );
            }
            bar = bar.child(links);
        }
        bar
    }

    fn home(&self, cx: &Cx, width: f32, height: f32, poster: Bounds<Pixels>) -> Div {
        let data = &self.lib.data;
        let game = data.launcher_game();
        let panel = || frosted_panel(self.artwork(cx), poster, 0.80);
        let mut scene = col()
            .relative()
            .size_full()
            .justify_end()
            .items_center()
            .px(px(EDGE))
            .pb(px(EDGE))
            .child(self.shortcut_bar(cx, panel));
        if game.is_some()
            && self.mode() == Mode::Video
            && self.media.frame.is_some()
            && let Some(logo) = self
                .current_feed()
                .filter(|_| {
                    self.official_background()
                        .is_none_or(|bg| bg.theme.is_none())
                })
                .and_then(|f| f.logo.as_ref())
        {
            scene = scene.child(
                img(logo.clone())
                    .absolute()
                    .left(px(width * 0.10))
                    .top(px(10.))
                    .w(px(width * 0.077))
                    .h(px(height * 0.075))
                    .object_fit(ObjectFit::Contain),
            );
        }
        let mut launch = col().flex_none().items_end().gap(px(LAUNCH_GAP));
        if let Some(game) = game
            && self.mode() == Mode::Video
            && !(self.hovered == Some(Hot::Launch) && self.lib.running(data.selected))
        {
            let status = if self.media.movie_error.is_some() {
                Some("视频不可用 · 已回退至图片")
            } else if self.media.downloading.contains(&game) {
                Some("正在缓存背景视频…")
            } else {
                None
            };
            if let Some(label) = status {
                launch = launch.child(
                    press_named(cx, Action::Go(Page::Background), "status")
                        .rounded(px(10.))
                        .bg(rgba(tint(colors().surface, 0x98)))
                        .px(px(12.))
                        .py(px(6.))
                        .child(text(label, 12., colors().text)),
                );
            }
        }
        let left = if game.is_some() {
            self.news(cx, panel())
        } else {
            panel()
                .p(px(8.))
                .gap(px(8.))
                .child(button(
                    cx,
                    Action::Pick(Pick::Wallpaper),
                    "image",
                    "更换背景",
                    false,
                ))
                .child(button(
                    cx,
                    Action::Reveal(data.selected),
                    "folder-open",
                    "安装目录",
                    false,
                ))
        };
        let launch = launch
            .pr(px(8.))
            .pb(px(LAUNCH_GAP))
            .child(self.launch_area(cx, poster).mr(px(4.)));
        scene.child(
            row()
                .w_full()
                .items_end()
                .justify_between()
                .gap(px(28.))
                .child(left)
                .child(launch),
        )
    }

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

    fn backgrounds(&self, cx: &Cx, width: f32) -> Div {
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

    fn settings(&self, cx: &Cx) -> Div {
        let offline = self.media.offline();
        let mut content = page()
            .gap(px(12.))
            .child(
                row()
                    .child(strong("设置", 28., colors().text))
                    .child(space())
                    .child(subtitle(&format!(
                        "Ninix  {}    /    Windows",
                        env!("CARGO_PKG_VERSION")
                    ))),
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
        content.child(self.storage_panel(cx))
            .child(panel().py(px(15.)).child(row().gap(px(18.)).child(col().gap(px(8.)).flex_1().child(heading("info","抽卡数据格式",colors().warning))
                .child(subtitle("支持 UIGF 导入及单账号导出。缺少导出必需字段的记录仍可在本地分析。")))
                .child(button(cx,Action::Standard,"external-link","UIGF-Org",false))))
    }

    pub(super) fn layout(&self, window: &Window, cx: &Cx) -> Div {
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width);
        let height = f32::from(viewport.height);
        let toolbox = self.page == Page::Battle && !self.battle.is_backup();
        let pad = match self.page {
            Page::Home => 0.,
            Page::Gacha => 4.,
            Page::Battle if toolbox => 18.,
            Page::Games | Page::Tools | Page::Background | Page::Settings if width >= 1100. => 36.,
            _ => EDGE,
        };
        let home = self.page == Page::Home;
        let top = if home { 0. } else { 14. };
        let left = if home { 0. } else { pad + SIDE };
        let inner_width = width - left - pad;
        let scroll = !toolbox && !matches!(self.page, Page::Home | Page::Gacha);
        let inner_height = height - TOP - top - FOOTER - if scroll { 16. } else { 0. };
        let mut shell = col()
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family("Microsoft YaHei UI")
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| {
                for path in paths.paths() {
                    this.open_path(path.clone(), cx);
                }
            }))
            .text_color(rgb(colors().text))
            .text_size(px(14.));
        let mut poster = Bounds::new(point(px(0.), px(0.)), viewport);
        if home {
            let source = self.artwork(cx).poster.clone();
            // 标题栏悬在画面上方，官方海报和版本图层均以整个窗口为基准。
            let official = self.mode() != Mode::Local && self.lib.data.launcher_game().is_some();
            let sw = width.max(height * 16. / 9.);
            let sh = sw * 9. / 16.;
            if official {
                poster.size = size(px(sw), px(sh));
            }
            shell = shell.child(
                backdrop(source)
                    .top(poster.origin.y)
                    .w(poster.size.width)
                    .h(poster.size.height),
            );
            if self.mode() == Mode::Video
                && self.media.frame.is_some()
                && let Some(theme) = &self.media.overlay
            {
                let [x, y, w, h] = theme.bounds;
                let tw = sw.min(height * 2.1);
                let th = tw * 9. / 16.;
                shell = shell.child(
                    img(theme.image.clone())
                        .absolute()
                        .left(px(x * tw))
                        .top(px(y * th))
                        .w(px(w * tw))
                        .h(px(h * th))
                        .object_fit(ObjectFit::Contain),
                );
            }
        }
        let content = match self.page {
            Page::Home => self.home(cx, width, height, poster),
            Page::Games => self.games(cx),
            Page::Background => self.backgrounds(cx, inner_width),
            Page::Album => self.album(cx, inner_width),
            Page::Gacha => self.gacha(cx, inner_width, inner_height),
            Page::Battle => self.battle(cx, inner_width, inner_height),
            Page::Ledger => self.ledger(cx, inner_width, inner_height),
            Page::Beyond => self.beyond(cx, inner_width, inner_height),
            Page::Tools => self.tools(cx),
            Page::Settings => self.settings(cx),
        };
        let body = col()
            .id(format!(
                "body-{:?}-{}-{}",
                self.page, self.account, self.pool
            ))
            .relative()
            .flex_1()
            .min_h_0()
            .ml(px(left))
            .mr(px(pad))
            .mt(px(top))
            .w(px(inner_width))
            .when(scroll, |s| s.pb(px(16.)).overflow_y_scroll())
            .when(self.page == Page::Album, |s| {
                s.track_scroll(&self.album.scroll)
            })
            .child(motion::enter(
                content,
                ("page-in", self.lib.data.selected),
                16.,
                215,
            ));
        let rail = || {
            if home {
                // 侧栏展开会盖在版本标题上，隔开两层文字，同时保留背景色彩。
                frosted_panel(self.artwork(cx), poster, 1.)
            } else {
                // 向右展开时加深文字下方的底色，避免与页面内容叠字。
                col().relative().rounded(px(R)).shadow_md().child(
                    layer()
                        .rounded(px(R))
                        .border_1()
                        .border_color(rgba(0xffffff34))
                        .bg(linear_gradient(
                            90.,
                            linear_color_stop(rgba(tint(colors().surface, 0x99)), 0.),
                            linear_color_stop(rgba(tint(colors().background, 0xf8)), 0.54),
                        )),
                )
            }
        };
        shell
            .child(self.titlebar(window, cx))
            .child(body)
            .when(home, |s| s.child(self.home_games(cx, height, rail())))
            .when(!home, |s| s.child(self.game_footer(cx, width)))
            .child(self.sidebar(cx, height, rail))
            .when(self.page == Page::Home && self.battle.daily_open(), |s| {
                s.child(self.daily_flyout(cx, height))
            })
            .when_some(self.menu, |s, menu| s.child(self.navigation_menu(cx, menu)))
            .when(self.battle.profile_open(), |s| {
                s.child(self.profile_card(cx, height))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::session_clock;

    #[test]
    fn session_clock_preserves_elapsed_hours_and_zero_padding() {
        for (seconds, label) in [
            (0, "00:00:00"),
            (5, "00:00:05"),
            (59, "00:00:59"),
            (60, "00:01:00"),
            (3599, "00:59:59"),
            (3600, "01:00:00"),
            (86400, "24:00:00"),
            (360125, "100:02:05"),
        ] {
            assert_eq!(session_clock(seconds), label);
        }
    }
}
