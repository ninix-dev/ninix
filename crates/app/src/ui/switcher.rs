//! 首页竖排游戏库与其他页面底栏。滚动只改变可见范围，选中游戏才更新首页和游戏库。
use super::home::{EDGE, FLYOUT_RIGHT, FLYOUT_TOP, GAME_RAIL_INSET, GAME_RAIL_WIDTH};
use super::navigation::FOOTER;
use super::*;
use gpui::{ScrollEvent, Transformation, radians};
use motion::Hot;
use ninix_hoyo_sdk::catalog::LauncherGame;

struct Games<'a> {
    data: &'a crate::store::Data,
    missing: Vec<LauncherGame>,
}

type Badge = (&'static str, &'static str);

impl<'a> Games<'a> {
    fn new(data: &'a crate::store::Data) -> Self {
        let missing = LauncherGame::ALL
            .into_iter()
            .filter(|&id| !data.has_product(id))
            .collect();
        Self { data, missing }
    }

    fn added(data: &'a crate::store::Data) -> Self {
        Self {
            data,
            missing: Vec::new(),
        }
    }

    fn len(&self) -> usize {
        self.data.games.len() + self.missing.len()
    }

    fn selected(&self) -> usize {
        self.data
            .preview
            .and_then(|id| self.missing.iter().position(|game| *game == id))
            .map_or(self.data.selected, |i| self.data.games.len() + i)
    }

    fn item(
        &self,
        index: usize,
        downloads: &downloads::Downloads,
    ) -> Option<(&str, Action, Option<Badge>)> {
        if let Some(game) = self.data.games.get(index) {
            return Some((
                &game.name,
                Action::ChangeGame(index),
                downloads.badge(game.product(), Some(&game.path)),
            ));
        }
        let id = *self.missing.get(index - self.data.games.len())?;
        let badge = downloads
            .badge(Some(id), None)
            .or(Some(if downloads.released(id) {
                ("download", "未安装")
            } else {
                ("clock", "暂未开放下载")
            }));
        Some((id.title(), Action::Preview(id), badge))
    }
}

const GRID_WIDTH: f32 = 46.;
const ARROW: f32 = 24.;
const MAX_VISIBLE: usize = 12;
const MENU_ROW: f32 = 52.;
const MENU_COLS: usize = 2;
const MENU_ROWS: usize = 5;

#[derive(Clone, Copy)]
struct Strip {
    first: usize,
    visible: usize,
    last_start: usize,
    slot: f32,
    grid: bool,
}

impl Strip {
    fn new(count: usize, selected: usize, extent: f32, home: bool, start: Option<usize>) -> Self {
        let slot = if home { GAME_RAIL_WIDTH } else { 40. };
        let grid = !home && count > 3;
        let space = if home {
            // 添加按钮和上下内边距合计占用一个头像位置。
            extent - slot
        } else if grid {
            extent - GRID_WIDTH
        } else {
            extent
        };
        let capacity = |w: f32| ((w / slot) as usize).clamp(1, MAX_VISIBLE);
        let visible = if count > capacity(space) {
            capacity(space - 2. * ARROW)
        } else {
            count
        };
        let last_start = count.saturating_sub(visible);
        let first = start
            .unwrap_or_else(|| selected.saturating_sub(visible / 2))
            .min(last_start);
        Self {
            first,
            visible,
            last_start,
            slot,
            grid,
        }
    }

    /// 单独绘制在头像和阴影上方，滑动过程中不改变头像的点击区域。
    fn selection(&self, index: usize, vertical: bool) -> impl IntoElement {
        let start = if self.last_start > 0 { ARROW } else { 0. };
        let position = start + (index - self.first) as f32 * self.slot + 2.;
        let id = if vertical {
            "home-selection"
        } else {
            "footer-selection"
        };
        div()
            .absolute()
            .size(px(self.slot - 4.))
            .border_2()
            .border_color(rgb(colors().primary))
            .rounded(px(if vertical { 16. } else { 12. }))
            .with_spring(id, motion::spring(position), move |s, pos| {
                if vertical {
                    s.left(px(2.)).top(px(pos.round()))
                } else {
                    s.top_0().left(px(pos.round()))
                }
            })
    }

    fn arrow(&self, cx: &Cx, forward: bool, vertical: bool) -> Stateful<Div> {
        let target = if forward {
            (self.first + self.visible).min(self.last_start)
        } else {
            self.first.saturating_sub(self.visible)
        };
        let glyph = icon("chevron-right", 17., 0xffffff);
        press_named(
            cx,
            Action::BrowseGames(target),
            if forward { "next" } else { "previous" },
        )
        .w(px(if vertical {
            GAME_RAIL_WIDTH - 12.
        } else {
            ARROW
        }))
        .h(px(if vertical { ARROW } else { 36. }))
        .rounded(px(8.))
        .bg(rgba(0x11162988))
        .opacity(if target == self.first { 0.4 } else { 1. })
        .hover(|s| s.bg(rgba(0x111629c0)))
        .tooltip(hint(if forward {
            "后面的游戏"
        } else {
            "前面的游戏"
        }))
        .child(glyph.with_transformation(Transformation::rotate(radians(
            match (vertical, forward) {
                (true, true) => std::f32::consts::FRAC_PI_2,
                (true, false) => -std::f32::consts::FRAC_PI_2,
                (false, true) => 0.,
                (false, false) => std::f32::consts::PI,
            },
        ))))
    }
}

// 没有官方头像的本地程序也应能区分。编号保留末尾数字，中文名使用两个字。
fn initials(name: &str) -> String {
    let name = name.trim();
    let first = name.chars().next().unwrap_or('游');
    let suffix = name.trim_start_matches(|c: char| !c.is_ascii_digit());
    if !suffix.is_empty() && suffix.bytes().all(|c| c.is_ascii_digit()) {
        if suffix.len() >= 2 {
            return suffix[suffix.len() - 2..].to_owned();
        }
        return format!("{first}{suffix}");
    }
    name.strip_prefix("崩坏")
        .filter(|rest| !rest.is_empty())
        .unwrap_or(name)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(2)
        .collect()
}

impl Ninix {
    pub(super) fn game_icon(&self, name: &str, size: f32) -> Div {
        let graphic = self
            .media
            .feeds
            .values()
            .flat_map(|feed| feed.icons.iter())
            .chain(&self.downloads.directory.icons)
            .find(|(g, _)| g.title() == name);
        let radius = px(size * 0.28);
        let tile = row()
            .flex_none()
            .size(px(size))
            .justify_center()
            .rounded(radius);
        if let Some((_, path)) = graphic {
            tile.child(
                img(path.clone())
                    .size_full()
                    .rounded(radius)
                    .object_fit(ObjectFit::Cover),
            )
        } else {
            let palette = [
                0x6354a2, 0x31679c, 0x3a7471, 0x905173, 0x986039, 0x4e668d, 0x3a6e8a, 0x786099,
            ];
            let index = name
                .bytes()
                .fold(0usize, |n, b| n.wrapping_mul(31).wrapping_add(b as usize));
            let color = palette[index % palette.len()];
            let mark = initials(name);
            let scale = if mark.chars().count() > 1 { 0.36 } else { 0.48 };
            tile.bg(fade(
                145.,
                tint(crate::theme::blend(color, 0xffffff, 0.18), 0xff),
                tint(color, 0xff),
            ))
            .child(
                strong(
                    if mark.is_empty() { "游".into() } else { mark },
                    size * scale,
                    0xffffff,
                )
                .whitespace_nowrap(),
            )
        }
    }

    pub(super) fn home_games(&self, cx: &Cx, height: f32, panel: Div) -> Div {
        let space = height - 2. * GAME_RAIL_INSET;
        col()
            .absolute()
            .top(px(GAME_RAIL_INSET))
            .bottom(px(GAME_RAIL_INSET))
            .right(px(EDGE))
            .w(px(GAME_RAIL_WIDTH))
            .justify_center()
            .child(
                panel
                    .py(px(4.))
                    .justify_center()
                    .child(self.game_switcher(cx, space, true)),
            )
    }

    fn game_switcher(&self, cx: &Cx, extent: f32, home: bool) -> Div {
        let data = &self.lib.data;
        let games = if home {
            Games::added(data)
        } else {
            Games::new(data)
        };
        let selected = games.selected();
        let strip = Strip::new(games.len(), selected, extent, home, self.game_strip_start);
        let mut group = if home {
            col().w(px(strip.slot)).items_center()
        } else {
            row()
        }
        .relative()
        .flex_none();
        if strip.last_start > 0 {
            group = group
                .on_scroll(cx.listener(move |app, event: &ScrollEvent, _, cx| {
                    let delta = event.delta.pixel_delta(px(18.));
                    let d = if delta.x.abs() > delta.y.abs() {
                        delta.x
                    } else {
                        delta.y
                    };
                    if d == px(0.) {
                        return;
                    }
                    let first = app
                        .game_strip_start
                        .unwrap_or(strip.first)
                        .min(strip.last_start);
                    let start = if d > px(0.) {
                        first.saturating_sub(1)
                    } else {
                        (first + 1).min(strip.last_start)
                    };
                    if start != first {
                        app.game_strip_start = Some(start);
                        app.hovered = None;
                        cx.notify();
                    }
                    cx.stop_propagation();
                }))
                .child(strip.arrow(cx, false, home));
        }
        for i in strip.first..strip.first + strip.visible {
            let Some((name, action, badge)) = games.item(i, &self.downloads) else {
                continue;
            };
            let mut tip =
                badge.map_or_else(|| name.to_owned(), |(_, label)| format!("{name} · {label}"));
            if let Some(game) = data.games.get(i) {
                if let Some(region) = self.installs.label(&game.path) {
                    tip.push_str(&format!(" · {region}"));
                }
                if data
                    .games
                    .iter()
                    .filter(|g| g.name == game.name)
                    .nth(1)
                    .is_some()
                {
                    tip.push_str(&format!(" · {}", game.path.display()));
                }
            }
            let hot = Hot::Avatar(i);
            let active = selected == i && (!home || data.preview.is_none());
            let hovered = self.hovered == Some(hot);
            let tile = press_named(cx, action, "quick-game")
                .relative()
                .on_hover(hot.watch(cx))
                .tooltip(hint(tip))
                .size(px(strip.slot - 4.))
                .when(home, |s| s.my(px(2.)))
                .when(!home, |s| s.mx(px(2.)))
                .rounded(px(if home { 16. } else { 12. }))
                .child(
                    self.game_icon(name, strip.slot - 12.)
                        .when(home, |s| s.shadow_md())
                        .with_spring(
                            "portrait-size",
                            motion::spring(f32::from(hovered)),
                            move |s, t| s.size(px(strip.slot - 12. + (4. * t).round())),
                        ),
                )
                .when_some(
                    badge.filter(|(glyph, _)| {
                        !home || (!active && !matches!(*glyph, "download" | "clock"))
                    }),
                    |s, (glyph, _)| {
                        s.child(
                            row()
                                .absolute()
                                .right(px(-2.))
                                .bottom(px(-2.))
                                .size(px(16.))
                                .justify_center()
                                .rounded_full()
                                .bg(rgb(if active {
                                    colors().primary
                                } else {
                                    colors().surface
                                }))
                                .border_1()
                                .border_color(rgba(0xffffff77))
                                .child(icon(
                                    glyph,
                                    10.,
                                    if active {
                                        colors().on_primary()
                                    } else {
                                        0xffffff
                                    },
                                )),
                        )
                    },
                )
                .when(self.lib.running(i), |s| {
                    s.child(
                        div()
                            .absolute()
                            .right_0()
                            .bottom_0()
                            .rounded_full()
                            .size(px(10.))
                            .bg(rgb(colors().success))
                            .border_2()
                            .border_color(rgb(colors().surface)),
                    )
                });
            group = group.child(tile.with_spring(
                ("avatar", i),
                motion::spring(if hovered || active { 1. } else { 0. }),
                |s, t| s.opacity(0.80 + 0.20 * t.clamp(0., 1.)),
            ));
        }
        // 翻页后若选中项不可见，不在边缘留下高亮。
        if (!home || data.preview.is_none())
            && (strip.first..strip.first + strip.visible).contains(&selected)
        {
            group = group.child(strip.selection(selected, home));
        }
        if strip.last_start > 0 {
            group = group.child(strip.arrow(cx, true, home));
        }
        if home {
            return group.child(
                press(cx, Action::Menu(Menu::Games))
                    .size(px(strip.slot - 12.))
                    .my(px(2.))
                    .rounded(px(12.))
                    .bg(rgba(0xffffff12))
                    .hover(|s| s.bg(rgba(0xffffff30)))
                    .tooltip(hint("添加游戏 · 下载或定位"))
                    .child(motion::rotate(
                        icon("plus", 23., 0xffffff),
                        self.menu == Some(Menu::Games),
                        0.,
                        std::f32::consts::FRAC_PI_4,
                    )),
            );
        }
        if strip.grid {
            group = group
                .child(div().w(px(1.)).h(px(22.)).mx(px(4.5)).bg(rgba(0xffffff35)))
                .child(
                    press(cx, Action::Menu(Menu::Games))
                        .size(px(36.))
                        .rounded(px(10.))
                        .hover(|s| s.bg(rgba(0xffffff20)))
                        .tooltip(hint(format!("全部游戏 · {} 款", games.len())))
                        .child(icon("layout-grid", 19., 0xffffff)),
                );
        }
        group
    }

    pub(super) fn game_footer(&self, cx: &Cx, width: f32) -> Div {
        let data = &self.lib.data;
        let name = data.current_name().unwrap_or("游戏库");
        row()
            .h(px(FOOTER))
            .flex_none()
            .justify_end()
            .pr(px(28.))
            .gap(px(10.))
            .child(
                press_named(cx, Action::Go(Page::Games), "library")
                    .gap(px(8.))
                    .h(px(34.))
                    .px(px(9.))
                    .rounded(px(10.))
                    .hover(|s| s.bg(rgba(0xffffff14)))
                    .tooltip(hint("打开游戏库"))
                    .child(icon("gamepad-2", 16., 0xe4e6f2))
                    .child(strong(name, 13., 0xffffff).max_w(px(210.)).truncate()),
            )
            .child(self.game_switcher(cx, width - 320., false))
    }

    pub(crate) fn reveal_selected_game(&self) {
        self.game_list_scroll.scroll_to_item_strict(
            Games::new(&self.lib.data).selected() / MENU_COLS,
            gpui::ScrollStrategy::Center,
        );
    }

    pub(super) fn game_list(&self, cx: &Cx) -> Div {
        let count = Games::new(&self.lib.data).len();
        let rows = count.div_ceil(MENU_COLS);
        let list = gpui::uniform_list(
            "all-games",
            rows,
            cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                let games = Games::new(&app.lib.data);
                range
                    .map(|r| {
                        let mut line = row().w_full().gap(px(6.)).h(px(MENU_ROW));
                        for i in r * MENU_COLS..(r + 1) * MENU_COLS {
                            if let Some((name, action, badge)) = games.item(i, &app.downloads) {
                                let active = i == games.selected();
                                let region = games
                                    .data
                                    .games
                                    .get(i)
                                    .and_then(|g| app.installs.label(&g.path));
                                let detail = if let Some(g) = games.data.games.get(i) {
                                    let path = &g.path;
                                    let dir = path.parent().unwrap_or(path).display();
                                    if let Some(r) = region {
                                        format!("{r} · {dir}")
                                    } else {
                                        dir.to_string()
                                    }
                                } else {
                                    badge.map(|(_, label)| label.to_owned()).unwrap_or_default()
                                };
                                line = line.child(
                                    press_named(cx, action, "all-games")
                                        .flex_1()
                                        .min_w_0()
                                        .h(px(48.))
                                        .px(px(9.))
                                        .gap(px(10.))
                                        .rounded(px(11.))
                                        .when(active, |s| s.bg(rgba(tint(colors().primary, 0x3a))))
                                        .hover(|s| s.bg(rgb(colors().selection)))
                                        .tooltip(hint(format!("{name} · {detail}")))
                                        .child(app.game_icon(name, 32.))
                                        .child(
                                            strong(name, 14., colors().text)
                                                .flex_1()
                                                .min_w_0()
                                                .truncate(),
                                        )
                                        .when_some(region, |s, r| {
                                            s.child(text(r, 12., colors().primary).flex_none())
                                        })
                                        .when_some(badge, |s, (_, label)| {
                                            s.child(text(label, 12., colors().muted))
                                        })
                                        .when(active, |s| {
                                            s.child(icon("check", 16., colors().primary))
                                        }),
                                );
                            } else {
                                line = line.child(space());
                            }
                        }
                        line
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .track_scroll(&self.game_list_scroll)
        .h(px(rows.min(MENU_ROWS) as f32 * MENU_ROW));
        let games = col()
            .id("switch-games")
            .occlude()
            .w(px(474.))
            .p(px(10.))
            .gap(px(8.))
            .rounded(px(16.))
            .border_1()
            .border_color(rgba(0xffffff30))
            .bg(rgba(tint(colors().surface, 0xf5)))
            .shadow_lg()
            .child(
                row()
                    .px(px(6.))
                    .gap(px(8.))
                    .child(heading("layout-grid", "全部游戏", colors().primary))
                    .child(text(format!("{count} 款"), 13., colors().muted))
                    .when(rows > MENU_ROWS, |s| {
                        s.child(text("· 滚轮浏览", 13., colors().muted))
                    })
                    .child(space())
                    .child(button(
                        cx,
                        Action::Go(Page::Games),
                        "gamepad-2",
                        "游戏库",
                        false,
                    )),
            )
            .child(divider())
            .child(list);
        div()
            .absolute()
            .when(self.page == Page::Home, |s| {
                s.right(px(FLYOUT_RIGHT)).top(px(FLYOUT_TOP))
            })
            .when(self.page != Page::Home, |s| {
                s.right(px(28.)).bottom(px(FOOTER))
            })
            .child(motion::flyout(games, "games-in", true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Data, Game};

    fn library(count: usize, selected: usize) -> Data {
        Data {
            games: vec![Game::default(); count],
            selected,
            ..Default::default()
        }
    }

    #[test]
    fn switcher_appends_missing_games_without_duplicating_installed_copies() {
        let mut data = library(2, 1);
        data.games[0].name = "原神".into();
        data.games[1].name = "崩坏：星穹铁道".into();
        assert_eq!(Games::new(&data).len(), 6);
        data.preview = Some(LauncherGame::Zenless);
        let games = Games::new(&data);
        assert_eq!(games.selected(), 2);
        assert_eq!(games.missing[0], LauncherGame::Zenless);
        assert_eq!(data.selected, 1);
        data.games.push(data.games[0].clone());
        assert_eq!(Games::new(&data).len(), 7);
        assert_eq!(Games::new(&Data::default()).len(), 6);
        assert_eq!(Games::added(&data).len(), 3);
        assert_eq!(Games::added(&Data::default()).len(), 0);
    }

    #[test]
    fn home_strip_clears_shortcuts_and_running_game_hint() {
        for height in [620., 668., 720., 1080.] {
            let space = height - 2. * GAME_RAIL_INSET;
            for count in 0..=24 {
                let strip = Strip::new(count, count.saturating_sub(1), space, true, None);
                let arrows = if strip.last_start > 0 { 2. * ARROW } else { 0. };
                let occupied = (strip.visible + 1) as f32 * strip.slot + arrows;
                assert!(occupied <= space);
                assert!((height - occupied) / 2. >= FLYOUT_TOP);
                assert!(strip.visible >= count.min(3));
                assert_eq!(strip.first + strip.visible, count);
            }
        }
    }

    #[test]
    fn strip_keeps_the_selected_game_visible_unless_browsing() {
        for count in [3, 6, 8] {
            let strip = Strip::new(count, 0, 504., true, None);
            assert_eq!(strip.visible, count);
            assert!(!strip.grid);
        }
        assert_eq!(Strip::new(24, 0, 504., true, None).visible, 7);
        assert_eq!(Strip::new(24, 0, 1000., true, None).visible, MAX_VISIBLE);
        for (width, home) in [(458., true), (682., true), (640., false)] {
            for selected in [0, 5, 11, 72, 99] {
                let strip = Strip::new(100, selected, width, home, None);
                assert!((strip.first..strip.first + strip.visible).contains(&selected));
                let end = Strip::new(100, selected, width, home, Some(usize::MAX));
                assert_eq!(end.first + end.visible, 100);
                assert_eq!(Strip::new(100, selected, width, home, Some(1)).first, 1);
            }
            let fewer = Strip::new(3, 2, width, home, Some(97));
            assert_eq!((fewer.first, fewer.visible), (0, 3));
        }
    }

    #[test]
    fn local_game_badges_distinguish_shared_titles_and_numbers() {
        assert_eq!(initials("崩坏3"), "崩3");
        assert_eq!(initials("崩坏：星穹铁道"), "星穹");
        assert_eq!(initials("崩坏因缘精灵"), "因缘");
        assert_eq!(initials("星布谷地"), "星布");
        assert_eq!(initials("鸣潮"), "鸣潮");
        assert_eq!(initials("Game 12"), "12");
    }
}
