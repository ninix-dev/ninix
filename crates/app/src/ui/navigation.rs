use super::home::{EXPANDED_NEWS, hint};
use super::*;
use crate::media::Mode;
use gpui::{Transformation, radians};
use motion::Hot;

pub(super) const TOP: f32 = 54.;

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

const TABS: [(Page, &str, &str); 6] = [
    (Page::Home, "house", "首页"),
    (Page::Album, "image", "相册"),
    (Page::Gacha, "sparkles", "抽卡记录"),
    (Page::Battle, "trophy", "米游社"),
    (Page::Ledger, "ledger", "账号记录"),
    (Page::Beyond, "beyond", "千星奇域颂愿"),
];
pub(super) const SIDE: f32 = 72.;
pub(super) const FOOTER: f32 = 54.;
pub(super) const RAIL_TOP: f32 = TOP + 14.;
const RAIL_LEFT: f32 = 18.;
const RAIL_WIDTH: f32 = 54.;
// 首页双列收起时止于 x=106，避开官方海报左侧约 10% 处的标志与标题。
const HOME_LEFT: f32 = 8.;
pub(super) const HOME_RAIL_WIDTH: f32 = 46.;
pub(super) const GAME_RAIL_LEFT: f32 = HOME_LEFT + HOME_RAIL_WIDTH + 6.;
const OPEN_WIDTH: f32 = 156.;
const RAIL_PADDING: f32 = 5.;
const TAB_GAP: f32 = 2.;
const BLOCK_GAP: f32 = 10.;
const ITEM_COUNT: usize = TABS.len() + 2;
const RAIL_SPACING: f32 = 4. * RAIL_PADDING + (ITEM_COUNT - 2) as f32 * TAB_GAP + BLOCK_GAP;

// 预留六行公告的位置。收起公告或鼠标移入时，图标的点击位置保持不变。
fn tab_height(height: f32) -> f32 {
    ((height - RAIL_TOP - EXPANDED_NEWS - BLOCK_GAP - RAIL_SPACING) / ITEM_COUNT as f32)
        .floor()
        .clamp(32., 46.)
}

pub(super) fn profile_anchor(height: f32) -> gpui::Point<gpui::Pixels> {
    let tabs = TABS.len() as f32;
    let bottom = RAIL_TOP + 2. * RAIL_PADDING + tabs * tab_height(height) + (tabs - 1.) * TAB_GAP;
    gpui::point(
        px(RAIL_LEFT + OPEN_WIDTH + BLOCK_GAP),
        px(bottom + BLOCK_GAP),
    )
}

fn rail_item(
    cx: &Cx,
    action: Action,
    graphic: impl IntoElement,
    label: &str,
    height: f32,
    width: f32,
    active: bool,
) -> Stateful<Div> {
    let icon_width = width - 2. * RAIL_PADDING;
    press_named(cx, action, "rail")
        .w_full()
        .h(px(height))
        .justify_start()
        .rounded(px(11.))
        .overflow_hidden()
        .when(active, |s| {
            s.bg(fade(
                145.,
                tint(colors().primary, 0x51),
                tint(colors().primary, 0x1e),
            ))
        })
        .when(!active, |s| s.hover(|s| s.bg(rgba(0xffffff1c))))
        .child(
            row()
                .relative()
                .flex_none()
                .justify_center()
                .w(px(icon_width))
                .h_full()
                .child(graphic)
                .when(active, |s| {
                    s.child(
                        icon("orbit", 6., colors().primary)
                            .absolute()
                            .bottom_0()
                            .w(px(34.)),
                    )
                }),
        )
        .child(
            text(label, 14., 0xffffff)
                .flex_none()
                .ml(px(4.))
                .when(active, |s| s.font_weight(FontWeight::SEMIBOLD)),
        )
}

impl Ninix {
    fn brand(&self, cx: &Cx) -> Stateful<Div> {
        let open = self.menu == Some(Menu::App)
            || matches!(self.page, Page::Games | Page::Tools | Page::Background);
        press(cx, Action::Menu(Menu::App))
            .w(px(120.))
            .h_full()
            .gap(px(7.))
            .tooltip(hint("游戏库、工具箱与游戏背景"))
            .when(open, |s| s.bg(rgba(0xffffff12)))
            .hover(|s| s.bg(rgba(0xffffff14)))
            .child(icon("ninix", 22., colors().primary))
            .child(num("Ninix", 20., 0xffffff).font_weight(FontWeight::BOLD))
            .child(
                icon("chevron-right", 14., colors().subtle_text()).with_transformation(
                    Transformation::rotate(radians(std::f32::consts::FRAC_PI_2)),
                ),
            )
    }

    pub(super) fn sidebar(
        &self,
        cx: &Cx,
        height: f32,
        panel: impl Fn() -> Div,
    ) -> gpui::AnyElement {
        let slot = tab_height(height);
        let (left, width) = if self.page == Page::Home {
            (HOME_LEFT, HOME_RAIL_WIDTH)
        } else {
            (RAIL_LEFT, RAIL_WIDTH)
        };
        let expanded = RAIL_LEFT + OPEN_WIDTH - left;
        let profile = self.battle.profile_open();
        let open = self.hovered == Some(Hot::Sidebar) || profile;
        let section = || {
            panel()
                .flex_col()
                .flex_none()
                .w_full()
                .p(px(RAIL_PADDING))
                .gap(px(TAB_GAP))
        };
        let tab = |page, glyph: &str, label: &str| {
            let active = self.page == page;
            let color = if active { colors().primary } else { 0xf1f3ff };
            rail_item(
                cx,
                Action::Go(page),
                icon(glyph, 20., color),
                label,
                slot,
                width,
                active,
            )
        };
        let pages = section().children(TABS.map(|(page, glyph, label)| tab(page, glyph, label)));
        let tools = section()
            .child(rail_item(
                cx,
                Action::Profile(super::battle::ProfileEvent::Open),
                self.profile_avatar_icon(),
                if self.battle.connected() {
                    "管理账号"
                } else {
                    "登录米游社"
                },
                slot,
                width,
                profile,
            ))
            .child(tab(Page::Settings, "settings", "设置"));

        // 两个区块共用一个悬停区域，跨越间隙时保持展开。绝对定位使正文无需重新排版。
        col()
            .id("sidebar")
            .absolute()
            .top(px(RAIL_TOP))
            .left(px(left))
            .gap(px(BLOCK_GAP))
            .occlude()
            .on_hover(Hot::Sidebar.watch(cx))
            .child(pages)
            .child(tools)
            .with_spring(
                "rail-width",
                motion::spring(if open { 1. } else { 0. }),
                move |s, t| s.w(px(width + (expanded - width) * t.clamp(0., 1.))),
            )
            .into_any_element()
    }

    fn profile_avatar_icon(&self) -> Div {
        row()
            .size(px(28.))
            .rounded_full()
            .justify_center()
            .overflow_hidden()
            .bg(rgba(0xffffff15))
            .border_1()
            .border_color(rgba(0xffffff66))
            .child(match self.battle.profile_image() {
                Some(portrait) => img(portrait.clone())
                    .size_full()
                    .rounded_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None if self.battle.connected() => {
                    self.battle.profile_initial(14.).into_any_element()
                }
                None => icon("user", 17., 0xffffff).into_any_element(),
            })
    }

    pub(super) fn titlebar(&self, window: &Window, cx: &Cx) -> Div {
        row()
            .relative()
            .w_full()
            .h(px(TOP))
            .flex_none()
            .when(self.page == Page::Home, |s| {
                s.bg(fade(180., 0x080f24bd, 0x080f2400))
            })
            .child(self.brand(cx))
            .child(
                space()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(controls(window))
    }

    pub(super) fn navigation_menu(&self, cx: &Cx, menu: Menu) -> Div {
        layer()
            .child(
                layer().id("close-menu").occlude().on_click(
                    cx.listener(move |app, _, _, cx| app.dispatch(Action::Menu(menu), cx)),
                ),
            )
            .child(match menu {
                Menu::App => self.app_menu(cx),
                Menu::Games => self.game_list(cx),
            })
    }

    fn app_menu(&self, cx: &Cx) -> Div {
        let mut items = col()
            .id("apps-menu")
            .occlude()
            .p(px(6.))
            .gap(px(2.))
            .w(px(208.))
            .rounded(px(14.))
            .bg(rgba(tint(colors().surface, 0xfb)))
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
                    .rounded(px(9.))
                    .when(self.page == page, |s| s.bg(rgba(0xffffff15)))
                    .hover(|s| s.bg(rgba(0xffffff24)))
                    .child(icon(glyph, 17., colors().text))
                    .child(text(label, 14., colors().text)),
            );
        }
        if self.lib.data.launcher_game().is_some() {
            items = items.child(
                press(cx, Action::Refresh)
                    .justify_start()
                    .px(px(12.))
                    .gap(px(10.))
                    .h(px(36.))
                    .rounded(px(9.))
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
                        .gap(px(9.))
                        .w(px(96.))
                        .h(px(32.))
                        .rounded(px(9.))
                        .when(active, |s| s.bg(rgb(colors().primary)))
                        .when(!active, |s| s.hover(|s| s.bg(rgb(colors().hover))))
                        .child(icon(glyph, 14., color))
                        .child(strong(label, 12., color)),
                );
            }
            items = items.child(switch);
        }
        div()
            .absolute()
            .left(px(12.))
            .top(px(TOP + 6.))
            .child(motion::enter(items, "apps-in", 5., 145))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_clears_expanded_news_on_small_windows() {
        for height in [620., 640., 668., 720., 1080.] {
            let bottom = RAIL_TOP + RAIL_SPACING + ITEM_COUNT as f32 * tab_height(height);
            assert!(bottom + BLOCK_GAP <= height - EXPANDED_NEWS);
            let tools = f32::from(profile_anchor(height).y);
            assert_eq!(
                tools + 2. * (RAIL_PADDING + tab_height(height)) + TAB_GAP,
                bottom
            );
        }
    }
}
