use super::*;
use crate::media::Mode;
use gpui::ImageSource;
use motion::Hot;

const RAIL: f32 = 56.;
const TOP: f32 = 54.;
const EDGE: f32 = 40.;
const NEWS_WIDTH: f32 = 380.;
const LAUNCH_HEIGHT: f32 = 44.;
const LAUNCH_WIDTH: f32 = 180.;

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
        .h(px(43.))
        .px(px(16.))
        .rounded(px(10.))
        .bg(rgba(0x141821bb))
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
        .bottom(px(LAUNCH_HEIGHT + 4.))
        .left(px((LAUNCH_WIDTH - 260.) / 2.))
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

fn rail_item(app: &Ninix, cx: &Cx, page: Page, glyph: &str, label: &str) -> Stateful<Div> {
    let active = app.page == page;
    let hot = Hot::Rail(page);
    let hovered = app.hovered == Some(hot);
    press_named(cx, Action::Go(page), "rail")
        .relative()
        .tooltip(hint(label))
        .on_hover(hot.watch(cx))
        .w(px(48.))
        .h(px(40.))
        .rounded(px(5.))
        .child(layer().rounded(px(5.)).bg(rgba(0xffffff14)).with_spring(
            "rail-fill",
            motion::spring(if active {
                1.
            } else if hovered {
                0.55
            } else {
                0.
            }),
            |s, v| s.opacity(v.clamp(0., 1.)),
        ))
        .when(active, |s| {
            s.child(
                div()
                    .absolute()
                    .left_0()
                    .w(px(3.))
                    .rounded_full()
                    .bg(rgb(colors().primary))
                    .with_animation("rail-accent", motion::ease(205), |s, t| {
                        s.h(px(3. + 13. * t)).opacity(t)
                    }),
            )
        })
        .child(icon(glyph, 17., 0xffffff).with_spring(
            "rail-glyph",
            motion::spring(if hovered { 1. } else { 0. }),
            |s, t| s.size(px(17. + 2. * t)),
        ))
}

fn controls(window: &Window) -> Div {
    let mut group = row().h(px(48.)).flex_none().self_start();
    for (name, area) in [
        ("minus", WindowControlArea::Min),
        (
            if window.is_maximized() {
                "copy"
            } else {
                "square"
            },
            WindowControlArea::Max,
        ),
        ("x", WindowControlArea::Close),
    ] {
        group = group.child(
            row()
                .id(name)
                .size(px(48.))
                .justify_center()
                .window_control_area(area)
                .hover(move |s| s.bg(rgba(if name == "x" { 0xc42b1cff } else { 0xffffff1a })))
                .child(icon(
                    name,
                    if name == "square" { 12. } else { 15. },
                    0xffffff,
                )),
        );
    }
    group
}

fn backdrop(source: impl Into<ImageSource>) -> gpui::Img {
    img(source)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .object_fit(ObjectFit::Cover)
}

impl Ninix {
    fn sidebar(&self, cx: &Cx, width: f32, height: f32) -> Div {
        let mut rail = col()
            .relative()
            .flex_none()
            .h_full()
            .w(px(RAIL))
            .overflow_hidden()
            .items_center()
            .pr(px(2.))
            .pt(px(9.))
            .pb(px(3.))
            .gap(px(4.))
            .when(self.page == Page::Home, |s| {
                s.child(blurred_background(self, width, height))
            })
            .child(
                press(cx, Action::Menu)
                    .size(px(40.))
                    .mb(px(10.))
                    .rounded(px(8.))
                    .bg(rgba(0xffffff12))
                    .hover(|s| s.bg(rgba(0xffffff24)))
                    .tooltip(hint("游戏库、工具箱与游戏背景"))
                    .child(icon(
                        "apps",
                        21.,
                        if self.menu_open
                            || matches!(self.page, Page::Games | Page::Tools | Page::Background)
                        {
                            colors().primary
                        } else {
                            0xffffff
                        },
                    )),
            );
        for (page, glyph, label) in [
            (Page::Home, "house", "首页"),
            (Page::Album, "image", "游戏截图"),
            (Page::Gacha, "sparkles", "抽卡记录"),
            (Page::Battle, "trophy", "战绩与实时便笺"),
            (Page::Ledger, "ledger", "账号记录"),
            (Page::Beyond, "beyond", "千星奇域颂愿"),
        ] {
            rail = rail.child(rail_item(self, cx, page, glyph, label));
        }
        let profile = if self.battle.connected() {
            self.battle.profile_image()
        } else {
            self.battle.portrait(self.lib.data.selected_game())
        };
        rail.child(space())
            .child(
                press_named(
                    cx,
                    Action::Profile(super::battle::ProfileEvent::Open),
                    "profile",
                )
                .size(px(32.))
                .mb(px(8.))
                .rounded_full()
                .overflow_hidden()
                .bg(rgba(0xffffff15))
                .border_1()
                .border_color(rgba(0xffffff9a))
                .hover(|s| s.border_color(rgb(colors().primary)))
                .tooltip(hint(if self.battle.connected() {
                    "管理米游社账号"
                } else {
                    "连接米游社 · 战绩与便笺"
                }))
                .child(match profile {
                    Some(portrait) => img(portrait.clone())
                        .size_full()
                        .rounded_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    None if self.battle.connected() => {
                        self.battle.profile_initial(16.).into_any_element()
                    }
                    None => icon("user", 18., 0xffffff).into_any_element(),
                }),
            )
            .child(rail_item(self, cx, Page::Settings, "settings", "设置"))
    }

    fn topbar(&self, window: &Window, cx: &Cx, compact: bool) -> Div {
        let mut bar = row()
            .w_full()
            .h(px(TOP))
            .pl(px(11.))
            .flex_none()
            .gap(px(10.));
        if !self.lib.data.games.is_empty() {
            let data = &self.lib.data;
            let limit = if compact { 7 } else { 10 };
            let first = (data.selected + 1).saturating_sub(limit);
            for (i, game) in data.games.iter().enumerate().skip(first).take(limit) {
                let active = data.selected == i;
                let hot = Hot::Avatar(i);
                let mut avatar = press_named(cx, Action::ChangeGame(i), "top-game")
                    .on_hover(hot.watch(cx))
                    .tooltip(hint(&game.name))
                    .mt(px(6.))
                    .size(px(40.))
                    .rounded(px(8.))
                    .bg(rgba(0xffffff16));
                let graphic = self
                    .media
                    .feeds
                    .values()
                    .flat_map(|feed| feed.icons.iter())
                    .find(|(g, _)| g.title() == game.name);
                if let Some((_, path)) = graphic {
                    avatar = avatar.child(
                        img(path.clone())
                            .size(px(40.))
                            .rounded(px(8.))
                            .object_fit(ObjectFit::Cover),
                    );
                } else {
                    avatar = avatar.child(strong(
                        game.name.chars().next().unwrap_or('游').to_string(),
                        18.,
                        if active {
                            colors().primary
                        } else {
                            colors().text
                        },
                    ));
                }
                let hovered = self.hovered == Some(hot);
                bar = bar.child(avatar.with_spring(
                    ("avatar", i),
                    motion::spring(if hovered || active { 1. } else { 0. }),
                    |s, t| s.opacity(0.56 + 0.44 * t.clamp(0., 1.)),
                ));
            }
        } else {
            bar = bar.child(
                press_named(cx, Action::Go(Page::Games), "empty-library")
                    .size(px(40.))
                    .mt(px(6.))
                    .rounded(px(8.))
                    .bg(rgba(0xffffff12))
                    .hover(|s| s.bg(rgba(0xffffff25)))
                    .tooltip(hint("添加游戏"))
                    .child(icon("plus", 18., 0xffffff)),
            );
        }
        bar = bar.child(
            space()
                .h_full()
                .window_control_area(WindowControlArea::Drag),
        );
        bar.child(controls(window))
    }

    fn app_menu(&self, cx: &Cx) -> Div {
        let mut items = col()
            .id("apps-menu")
            .occlude()
            .p(px(6.))
            .gap(px(2.))
            .w(px(208.))
            .rounded(px(10.))
            .bg(rgba(0x191a20f5))
            .shadow_lg();
        for (page, glyph, label) in [
            (Page::Games, "gamepad-2", "游戏库"),
            (Page::Tools, "wrench", "工具箱"),
            (Page::Background, "video", "游戏背景"),
        ] {
            items = items.child(
                press_named(cx, Action::Go(page), "apps")
                    .justify_start()
                    .px(px(12.))
                    .gap(px(10.))
                    .h(px(36.))
                    .rounded(px(5.))
                    .when(self.page == page, |s| s.bg(rgba(0xffffff15)))
                    .hover(|s| s.bg(rgba(0xffffff24)))
                    .child(icon(glyph, 17., colors().text))
                    .child(text(label, 14., colors().text)),
            );
        }
        if self.lib.data.selected_game().is_some() {
            items = items.child(
                press(cx, Action::Refresh)
                    .justify_start()
                    .px(px(12.))
                    .gap(px(10.))
                    .h(px(36.))
                    .rounded(px(5.))
                    .hover(|s| s.bg(rgba(0xffffff24)))
                    .child(icon("refresh-cw", 17., colors().text))
                    .child(text("刷新公告与背景", 14., colors().text)),
            );
            let mut switch = row().gap(px(4.)).mt(px(4.));
            for (mode, glyph, label) in [
                (Mode::Video, "video", "视频"),
                (Mode::Picture, "image", "图片"),
            ] {
                let active = self.mode() == mode;
                let color = if active {
                    colors().on_primary()
                } else {
                    colors().text
                };
                switch = switch.child(
                    press_named(cx, Action::Mode(mode), "quick")
                        .gap(px(5.))
                        .w(px(96.))
                        .h(px(32.))
                        .rounded(px(5.))
                        .when(active, |s| s.bg(rgb(colors().primary)))
                        .when(!active, |s| s.hover(|s| s.bg(rgb(colors().hover))))
                        .child(icon(glyph, 14., color))
                        .child(strong(label, 12., color)),
                );
            }
            items = items.child(switch);
        }
        layer()
            .child(
                layer()
                    .id("close-menu")
                    .occlude()
                    .on_click(cx.listener(|app, _, _, cx| app.dispatch(Action::Menu, cx))),
            )
            .child(
                div()
                    .absolute()
                    .left(px(59.))
                    .top(px(9.))
                    .child(motion::enter(items, "apps-in", 5., 145)),
            )
    }

    fn news(&self, cx: &Cx, viewport: [f32; 2], left: f32) -> Div {
        let bottom = viewport[1] - EDGE;
        let sample = |x, y| {
            tint(
                self.artwork().glass_color(viewport, [left + x, bottom - y]),
                0xf2,
            )
        };
        let feed = self.current_feed();
        let game = self.lib.data.selected_game();
        let busy = game.is_some_and(|g| self.media.refreshing.contains(&g));
        let offline = self.media.offline() || game.is_some_and(|g| self.media.failed.contains(&g));
        let mut card = col()
            .relative()
            .w(px(NEWS_WIDTH))
            .flex_none()
            .rounded(px(8.))
            .shadow_md()
            .overflow_hidden()
            .bg(fade(155., sample(0., 204.), sample(NEWS_WIDTH, 0.)));
        let banners = feed.map_or(&[][..], |f| &f.banners[..]);
        if let Some(b) = banners.get(self.media.slide) {
            let mut carousel = col()
                .relative()
                .group("carousel")
                .w_full()
                .h(px(176.))
                .flex_none()
                .overflow_hidden()
                .child(
                    press_named(cx, Action::OpenSlide(self.media.slide), "banner")
                        .size_full()
                        .relative()
                        .when(!b.title.is_empty(), |s| s.tooltip(hint(&b.title)))
                        .child(backdrop(b.image.clone()).rounded(px(8.)).with_animation(
                            "banner",
                            motion::ease(240),
                            |s, t| s.opacity(t),
                        )),
                );
            if banners.len() > 1 {
                let mut dots = row()
                    .absolute()
                    .bottom(px(4.))
                    .left_0()
                    .w_full()
                    .invisible()
                    .group_hover("carousel", |s| s.visible())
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
        let mut head = row().px(px(12.)).h(px(43.)).pt(px(5.)).gap(px(24.));
        for category in ["活动", "公告", "资讯"] {
            let active = category == self.media.category;
            head = head.child(
                press(cx, Action::News(category))
                    .relative()
                    .h(px(30.))
                    .w(px(32.))
                    .when(active, |s| {
                        s.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .w(px(32.))
                                .h(px(2.))
                                .rounded_full()
                                .bg(rgb(0xffffff)),
                        )
                    })
                    .child(strong(
                        category,
                        16.,
                        if active { 0xffffff } else { 0xc6c8cf },
                    )),
            );
        }
        head = head.child(space());
        if offline {
            head = head.child(text("离线", 12., 0xdedfe4));
        } else if busy {
            head = head.child(text("更新中", 12., 0xdedfe4));
        }
        head = head.child(
            press(cx, Action::ExpandNews)
                .size(px(32.))
                .rounded(px(5.))
                .hover(|s| s.bg(rgba(0xffffff1a)))
                .child(icon(
                    if self.media.expanded { "minus" } else { "news" },
                    22.,
                    0xe0e2e9,
                ))
                .tooltip(hint(if self.media.expanded {
                    "收起列表"
                } else {
                    "展开列表"
                })),
        );
        let mut posts = col()
            .id(format!("posts-{game:?}-{}", self.media.category))
            .w_full()
            .h(px(if self.media.expanded { 162. } else { 81. }))
            .overflow_y_scroll();
        let mut count = 0;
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
                        .h(px(27.))
                        .w_full()
                        .pl(px(12.))
                        .pr(px(16.))
                        .gap(px(10.))
                        .hover(|s| s.bg(rgba(0xffffff1c)))
                        .child(text(&p.title, 13., 0xffffff).flex_1().min_w_0().truncate())
                        .child(
                            text(&p.date, 13., 0xe3e4e9)
                                .font_family("Segoe UI")
                                .flex_none(),
                        ),
                );
            }
        }
        if count == 0 {
            let msg = if busy {
                "正在获取官方内容…"
            } else if offline && feed.is_none() {
                "暂无缓存，联网后可刷新"
            } else {
                "当前分类暂无内容"
            };
            posts = posts
                .justify_center()
                .items_center()
                .gap(px(6.))
                .child(icon("news", 19., colors().muted))
                .child(subtitle(msg));
        }
        card.child(head)
            .child(motion::enter(posts, self.media.category, 6., 165))
            .pb(px(4.))
    }

    fn launch_area(&self, cx: &Cx, viewport: [f32; 2]) -> Div {
        let i = self.lib.data.selected;
        let Some(_) = self.lib.data.games.get(i) else {
            return row().child(
                button(cx, Action::Pick(Pick::Game), "plus", "添加游戏", true)
                    .rounded_full()
                    .h(px(LAUNCH_HEIGHT))
                    .w(px(LAUNCH_WIDTH)),
            );
        };
        let session = self.lib.session(i);
        let starting = self.lib.starting(i);
        let sample = |offset| {
            self.artwork().glass_color(
                viewport,
                [
                    viewport[0] - EDGE - offset,
                    viewport[1] - EDGE - LAUNCH_HEIGHT / 2.,
                ],
            )
        };
        let foreground = if session.is_some() {
            0xb7bdc9
        } else {
            colors().on_primary()
        };
        let mut launch = row()
            .relative()
            .rounded_full()
            .shadow_md()
            .h(px(LAUNCH_HEIGHT))
            .w(px(LAUNCH_WIDTH))
            .when(session.is_none(), |s| s.bg(rgb(colors().primary)));
        if let Some(session) = session {
            launch = launch
                .bg(fade(
                    90.,
                    tint(sample(LAUNCH_WIDTH), 0xf7),
                    tint(sample(0.), 0xf7),
                ))
                .child(layer().rounded_full().bg(rgba(0x10152239)))
                .child(
                    row()
                        .justify_center()
                        .w(px(LAUNCH_WIDTH - LAUNCH_HEIGHT))
                        .pl(px(32.))
                        .child(
                            text(session_clock(session.seconds()), 14., foreground)
                                .font_family("Segoe UI")
                                .whitespace_nowrap(),
                        ),
                )
                .when(self.hovered == Some(Hot::Launch), |s| {
                    s.child(process_hint(session))
                });
        } else if starting {
            launch = launch.child(
                row()
                    .justify_center()
                    .w(px(LAUNCH_WIDTH - LAUNCH_HEIGHT))
                    .pl(px(20.))
                    .gap(px(7.))
                    .child(icon("circle-dot", 18., foreground).with_animation(
                        "launch-state",
                        motion::ease(200),
                        |s, t| s.size(px(11. + 7. * t)).opacity(t),
                    ))
                    .child(strong("正在启动…", 14., foreground)),
            );
        } else {
            let hover = if self.hovered == Some(Hot::Launch) {
                1.
            } else {
                0.
            };
            launch = launch.child(
                press(cx, Action::Launch(i))
                    .relative()
                    .on_hover(Hot::Launch.watch(cx))
                    .h_full()
                    .w(px(LAUNCH_WIDTH - LAUNCH_HEIGHT))
                    .pl(px(32.))
                    .rounded_full()
                    .child(layer().rounded_full().bg(rgba(0xffffff45)).with_spring(
                        "launch-glow",
                        motion::spring(hover),
                        |s, t| s.opacity(t.clamp(0., 1.)),
                    ))
                    .child(text("开始游戏", 14., foreground).with_spring(
                        "launch-label",
                        motion::spring(hover),
                        |s, t| s.top(px(-t)),
                    )),
            );
        }
        let launch = launch
            .id("launch-area")
            .when(session.is_some(), |s| s.on_hover(Hot::Launch.watch(cx)))
            .child(
                press_named(cx, Action::Go(Page::Settings), "launch-settings")
                    .when(session.is_none(), |s| s.tooltip(hint("游戏设置")))
                    .size(px(LAUNCH_HEIGHT))
                    .rounded_full()
                    .hover(move |s| s.bg(rgba(tint(foreground, 0x30))))
                    .child(icon("settings", 20., foreground)),
            );
        let seconds = self.lib.seconds(i);
        let minutes = seconds.saturating_add(30) / 60;
        let elapsed = format!("{}h {}m", minutes / 60, minutes % 60);
        let time_bg = sample(LAUNCH_WIDTH + 12. + 59.);
        row()
            .gap(px(12.))
            .child(
                press_named(cx, Action::Go(Page::Games), "time")
                    .tooltip(hint(format!("累计游玩 {} · 打开游戏库", duration(seconds))))
                    .rounded_full()
                    .shadow_md()
                    .gap(px(8.))
                    .h(px(LAUNCH_HEIGHT))
                    .w(px(118.))
                    .bg(rgba(tint(time_bg, 0xef)))
                    .hover(|s| s.bg(rgba(0x101524a0)))
                    .child(icon("clock", 20., 0xf0f1f5))
                    .child(
                        strong(elapsed, 14., 0xf0f1f5)
                            .font_family("Segoe UI")
                            .max_w(px(82.))
                            .truncate(),
                    ),
            )
            .child(launch)
    }

    fn home(&self, cx: &Cx, width: f32, height: f32) -> Div {
        let data = &self.lib.data;
        let game = data.selected_game();
        let margin = 60.;
        let mut scene = col()
            .relative()
            .size_full()
            .pl(px(margin))
            .pr(px(EDGE))
            .pb(px(EDGE));
        let official = game.is_some() && self.mode() != Mode::Local;
        if let Some(feed) = self.current_feed() {
            let mut links = col().absolute().right(px(4.)).top(px(-2.)).gap(px(4.));
            for (i, link) in feed.shortcuts.iter().take(2).enumerate() {
                links = links.child(
                    press(cx, Action::Shortcut(i))
                        .size(px(40.))
                        .rounded(px(8.))
                        .tooltip(hint(&link.title))
                        .hover(|s| s.bg(rgba(0xffffff1a)))
                        .child(if link.title == "版本亮点" {
                            // 服务端为此链接提供的是横版文字标识，方形按钮改用图标。
                            icon("moon", 27., 0xe1edff).into_any_element()
                        } else {
                            img(link.image.clone())
                                .size(px(30.))
                                .object_fit(ObjectFit::Contain)
                                .into_any_element()
                        }),
                );
            }
            scene = scene.child(links);
        }
        if official && self.media.frame.is_some() {
            if let Some(logo) = self
                .current_feed()
                .filter(|f| f.theme.is_none())
                .and_then(|f| f.logo.as_ref())
            {
                scene = scene.child(
                    img(logo.clone())
                        .absolute()
                        .left(px(margin))
                        .top(px(0.))
                        .w(px(width * 0.077))
                        .h(px(height * 0.075))
                        .object_fit(ObjectFit::Contain),
                );
            }
        } else if !official || self.media.poster.is_none() {
            let label = data
                .games
                .get(data.selected)
                .map_or("Ninix", |g| g.name.as_str());
            scene = scene.child(
                col()
                    .mt(px(35.))
                    .max_w(relative(0.66))
                    .gap(px(6.))
                    .child(strong(label, 38., 0xffffff).truncate())
                    .when(data.games.is_empty(), |s| {
                        s.child(text("添加本地游戏或拖入安装目录", 14., 0xedeaf5))
                    }),
            );
        }
        let mut bottom = row().w_full().items_end().justify_between();
        if game.is_some() {
            bottom = bottom.child(self.news(cx, [width, height], RAIL + margin));
        } else if data.games.is_empty() {
            bottom = bottom.child(
                button(
                    cx,
                    Action::Pick(Pick::Folder),
                    "folder-open",
                    "扫描游戏目录",
                    false,
                )
                .bg(rgba(tint(colors().surface, 0xd9))),
            );
        } else {
            bottom = bottom.child(
                button(
                    cx,
                    Action::Pick(Pick::Wallpaper),
                    "image",
                    "更换背景",
                    false,
                )
                .bg(rgba(tint(colors().surface, 0xd9))),
            );
        }
        let mut right = col().items_end().gap(px(12.));
        if let Some(game) = game
            && self.mode() == Mode::Video
            && !(self.hovered == Some(Hot::Launch) && self.lib.running(data.selected))
        {
            let status = if self.media.movie_error.is_some() {
                Some("视频不可用 · 已回退至图片")
            } else if self.media.downloading.contains(&game) {
                Some("正在缓存背景视频…")
            } else if self.current_feed().is_some_and(|f| f.video_url.is_none()) {
                Some("当前版本仅提供图片")
            } else if self.media.offline() && self.media.frame.is_none() {
                Some("离线图片")
            } else {
                None
            };
            if let Some(label) = status {
                right = right.child(
                    press_named(cx, Action::Go(Page::Background), "status")
                        .rounded_full()
                        .bg(rgba(tint(colors().surface, 0xd9)))
                        .px(px(12.))
                        .py(px(6.))
                        .child(text(label, 12., colors().text)),
                );
            }
        }
        scene
            .child(space())
            .child(bottom.child(right.child(self.launch_area(cx, [width, height]))))
    }

    fn backgrounds(&self, cx: &Cx) -> Div {
        let data = &self.lib.data;
        let current = data
            .games
            .get(data.selected)
            .map_or("本地游戏", |g| g.name.as_str());
        let mut modes = row().gap(px(10.)).flex_wrap();
        if data.selected_game().is_some() {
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
        let mut actions = row().gap(px(10.)).child(button(
            cx,
            Action::Pick(Pick::Wallpaper),
            "image",
            "选择图片或视频",
            true,
        ));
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
            .child(subtitle(
                "背景按游戏保存。可选择 JPG、PNG、WebP 图片或 MP4、WebM 视频。",
            ));
        if let Some(path) = data.cover() {
            detail = detail.child(text(path.display().to_string(), 12., colors().muted).truncate());
        }
        if let Some(error) = &self.media.movie_error {
            detail = detail.child(text(error, 12., colors().error).truncate());
        }
        page().child(title("游戏背景","视频静音循环播放。切换页面或启动游戏时保持播放，最小化窗口时暂停解码。"))
            .child(panel().child(row().gap(px(25.))
                .child(img(self.art.poster.clone()).w(px(304.)).h(px(171.)).rounded(px(13.)).object_fit(ObjectFit::Cover))
                .child(detail.child(actions))))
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
        if let Some(g) = self.lib.data.games.get(self.lib.data.selected) {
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
        content.child(panel().py(px(15.)).gap(px(8.)).child(heading("folder-open","本地数据",colors().primary))
                .child(subtitle("游戏路径、计时、抽卡记录和背景缓存保存在本机。关闭 Ninix 后停止计时，游戏继续运行。"))
                .child(row().gap(px(12.)).child(text(self.lib.dir.display().to_string(),13.,colors().subtle_text()).flex_1().truncate()).child(button(cx,Action::DataDir,"folder-open","打开目录",false))))
            .child(panel().py(px(15.)).child(row().gap(px(18.)).child(col().gap(px(8.)).flex_1().child(heading("info","抽卡数据格式",colors().warning))
                .child(subtitle("支持 UIGF 导入及单账号导出。若旧记录缺少必要字段，仅能在本地分析。")))
                .child(button(cx,Action::Standard,"external-link","UIGF-Org",false))))
    }

    pub(super) fn layout(&self, window: &Window, cx: &Cx) -> Div {
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width);
        let height = f32::from(viewport.height);
        let compact = width < 1100.;
        let pad = match self.page {
            Page::Gacha | Page::Home => 0.,
            Page::Battle => 20.,
            Page::Album | Page::Ledger | Page::Beyond => 24.,
            _ if compact => 18.,
            _ => 34.,
        };
        let top = if matches!(
            self.page,
            Page::Settings | Page::Tools | Page::Games | Page::Background
        ) {
            10.
        } else {
            0.
        };
        let inner_width = width - RAIL - 2. * pad;
        let inner_height = height - TOP - top - 16.;
        let mut shell = row()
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
        if self.page == Page::Home {
            let source = self.artwork().poster.clone();
            // 官方海报左上角有文字。缩放时保持视频宽高比，固定左上角，只裁去右侧或底部。
            let official = self.mode() != Mode::Local && self.lib.data.selected_game().is_some();
            let sw = width.max(height * 16. / 9.);
            let sh = sw * 9. / 16.;
            shell = shell.child(backdrop(source).when(official, |s| s.w(px(sw)).h(px(sh))));
            if self.mode() == Mode::Video
                && self.media.frame.is_some()
                && let Some(theme) = &self.media.overlay
            {
                let [x, y, w, h] = theme.bounds;
                let tw = width.min(height * 1.87);
                let th = tw * 9. / 16.;
                shell = shell.child(
                    img(theme.image.clone())
                        .absolute()
                        .left(px((x * tw - 2.).max(RAIL)))
                        .top(px((y * th - 6.).max(TOP)))
                        .w(px(w * tw))
                        .h(px(h * th))
                        .object_fit(ObjectFit::Contain),
                );
            }
        } else {
            shell = shell.child(blurred_background(self, width, height));
        }
        let content = match self.page {
            Page::Home => self.home(cx, width, height),
            Page::Games => self.games(cx),
            Page::Background => self.backgrounds(cx),
            Page::Album => self.album(cx, width),
            Page::Gacha => self.gacha(cx, inner_width, height - TOP),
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
            .w_full()
            .when(!matches!(self.page, Page::Home | Page::Gacha), |s| {
                s.px(px(pad)).pt(px(top)).pb(px(16.)).overflow_y_scroll()
            })
            .when(self.page == Page::Album, |s| {
                s.track_scroll(&self.album.scroll)
            })
            .child(motion::enter(
                content,
                ("page-in", self.lib.data.selected),
                16.,
                215,
            ));
        shell
            .child(self.sidebar(cx, width, height))
            .child(
                col()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.topbar(window, cx, compact))
                    .child(body),
            )
            .when(self.menu_open, |s| s.child(self.app_menu(cx)))
            .when(self.battle.profile_open(), |s| {
                s.child(self.profile_card(cx))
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
