//! 窗口坐标系和页面路由。首页海报、版本图层和毛玻璃共用同一套尺寸。
use super::{
    home::EDGE,
    navigation::{FOOTER, SIDE, TOP},
    *,
};
use crate::art::Overlay;
use gpui::{Bounds, point, size};

impl Ninix {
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
        let top = if home { 0. } else { TOP + 14. };
        let left = if home { 0. } else { pad + SIDE };
        let inner_width = width - left - pad;
        let scroll = !toolbox && !matches!(self.page, Page::Home | Page::Gacha);
        let inner_height = height - top - FOOTER - if scroll { 16. } else { 0. };
        let mut shell = col()
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family("Microsoft YaHei UI")
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| {
                if this.migration.is_some() {
                    if let [path] = paths.paths() {
                        this.choose_migration(path.clone(), cx);
                    } else {
                        this.message("请只拖入一个目标文件夹", true, cx);
                    }
                } else if this.installs.dialog.is_some() {
                    if let [path] = paths.paths() {
                        this.inspect_location(path.clone(), false, cx);
                    } else {
                        this.message("请只拖入一个游戏主程序", true, cx);
                    }
                } else {
                    for path in paths.paths() {
                        this.open_path(path.clone(), cx);
                    }
                }
            }))
            .text_color(rgb(colors().text))
            .text_size(px(14.));
        let mut poster = Bounds::new(point(px(0.), px(0.)), viewport);
        if home {
            // 新画面始终铺满底层。旧画面按自己的宽高比和版本图层淡出，避免本地图片被拉伸。
            let sw = width.max(height * 16. / 9.);
            let official_size = size(px(sw), px(sw * 9. / 16.));
            let scene = |source, official: bool, overlay: Option<&Overlay>, opacity: f32| {
                let bounds = if official { official_size } else { viewport };
                layer()
                    .opacity(opacity)
                    .child(backdrop(source).w(bounds.width).h(bounds.height))
                    .when_some(overlay, |s, theme| {
                        let [x, y, w, h] = theme.bounds;
                        let tw = sw.min(height * 2.1);
                        let th = tw * 9. / 16.;
                        s.child(
                            img(theme.image.clone())
                                .absolute()
                                .left(px(x * tw))
                                .top(px(y * th))
                                .w(px(w * tw))
                                .h(px(h * th))
                                .object_fit(ObjectFit::Contain),
                        )
                    })
            };
            if self.media.official {
                poster.size = official_size;
            }
            shell = shell.child(scene(
                self.artwork(cx).poster.clone(),
                self.media.official,
                self.media.frame.as_ref().and(self.media.overlay.as_ref()),
                1.,
            ));
            if let Some(old) = &self.media.outgoing {
                shell = shell.child(scene(
                    old.poster.clone(),
                    old.official,
                    old.overlay.as_ref(),
                    old.opacity,
                ));
            }
        }
        let content = match self.page {
            Page::Home => self.home(cx, width, height, poster),
            Page::Games => self.games(cx, inner_width),
            Page::Background => self.backgrounds(cx, inner_width),
            Page::Album => self.album(cx, inner_width),
            Page::Gacha => self.gacha(cx, inner_width, inner_height),
            Page::Battle => self.battle(cx, inner_width, inner_height),
            Page::Ledger => self.ledger(cx, inner_width, inner_height),
            Page::Beyond => self.beyond(cx, inner_width, inner_height),
            Page::Tools => self.tools(cx),
            Page::Settings => self.settings(cx, inner_width, inner_height),
        };
        let body = col()
            .id(format!(
                "body-{:?}-{}-{}-{}",
                self.page,
                self.account,
                self.pool,
                self.installs.space.is_some()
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
            .when(home, |s| s.child(self.titlebar(cx)))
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
