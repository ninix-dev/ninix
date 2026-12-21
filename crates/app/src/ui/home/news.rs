//! 首页轮播与公告。展开高度同时用于导航避让。
use super::*;

const NEWS_ROW: f32 = 25.;
const NEWS_HEADER: f32 = 29.;
const NEWS_PADDING: f32 = 10.;
const MAX_POSTS: usize = 6;
pub(in crate::ui) const EXPANDED_NEWS: f32 =
    EDGE + 2. * NEWS_PADDING + NEWS_HEADER + NEWS_ROW * MAX_POSTS as f32;

fn chevron(up: bool) -> impl IntoElement {
    let angle = std::f32::consts::FRAC_PI_2;
    motion::rotate(icon("chevron-right", 16., 0xffffff), up, angle, -angle)
}

impl Ninix {
    pub(super) fn news(&self, cx: &Cx, panel: Div) -> Div {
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
        const TAB: f32 = 32.;
        const GAP: f32 = 14.;
        let mut head = row().relative().h(px(NEWS_HEADER)).gap(px(GAP)).flex_none();
        for (index, category) in ["活动", "公告", "资讯"].into_iter().enumerate() {
            let active = category == self.media.category;
            if active {
                head = head.child(
                    div()
                        .absolute()
                        .bottom(px(1.))
                        .w(px(TAB))
                        .h(px(2.))
                        .rounded_full()
                        .bg(rgb(colors().primary))
                        .with_spring(
                            "news-underline",
                            motion::spring(index as f32 * (TAB + GAP)),
                            |s, x| s.left(px(x.round())),
                        ),
                );
            }
            head = head.child(
                press(cx, Action::News(category))
                    .relative()
                    .h(px(27.))
                    .w(px(TAB))
                    .rounded(px(6.))
                    .hover(|s| s.bg(rgba(0xffffff16)))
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
        // 容器负责高度，列表独立淡入。切换分类时即使滚动位置重置，高度也能接续变化。
        let list = div()
            .overflow_hidden()
            .child(motion::enter(posts.h_full(), self.media.category, 6., 165))
            .with_spring(
                "news-height",
                motion::spring(NEWS_ROW * rows as f32),
                |s, h| s.h(px(h.round())),
            );
        card.child(col().flex_1().min_w_0().child(head).child(list))
    }
}
