//! 首页竖排游戏库与其他页面底栏。滚动只改变可见范围，选中游戏才更新首页和游戏库。
use super::home::{EDGE, FLYOUT_RIGHT, FLYOUT_TOP, GAME_RAIL_INSET, GAME_RAIL_WIDTH};
use super::navigation::FOOTER;
use super::*;
use crate::catalog::Product;
use gpui::{ElementId, MouseButton, Pixels, Point, ScrollEvent, Transformation, radians};
use motion::Hot;
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

struct RailDrag {
    index: usize,
    path: PathBuf,
    last_scroll: Cell<Option<Instant>>,
}

#[derive(Default)]
pub(crate) struct RailState {
    pressed: Point<Pixels>,
    origin_row: usize,
    preview: Option<Preview>,
    landing: Option<(usize, Point<Pixels>)>,
}

impl RailState {
    fn settle(&mut self, slot: usize, row: usize, cursor: Point<Pixels>) {
        // 保留抓取点，跨页后使用屏幕上的行差，避免从列表原下标飞回落点。
        let mut offset = cursor - self.pressed;
        offset.y -= px((row as f32 - self.origin_row as f32) * GAME_RAIL_WIDTH);
        self.landing = Some((slot, offset));
    }

    pub(super) fn finish(&mut self, cursor: Point<Pixels>) {
        if let Some(preview) = self.preview.take() {
            if self.landing.is_none() {
                // 取消时就近回位，避免从窗口另一端横穿整个界面。
                let mut offset = cursor - self.pressed;
                let distance = offset.magnitude() as f32;
                if distance > GAME_RAIL_WIDTH {
                    offset *= GAME_RAIL_WIDTH / distance;
                }
                self.landing = Some((preview.from, offset));
            }
        } else {
            // 只在首次绘制时为弹簧设置起点，之后由 GPUI 保持位置和速度。
            self.landing = None;
        }
    }
}

#[derive(Clone, Copy)]
struct Preview {
    from: usize,
    to: Option<usize>,
}

impl Preview {
    // 只改变各位置绘制的游戏，命中区域和持久化顺序在松手前保持不变。
    fn game_at(self, slot: usize) -> usize {
        match self.to {
            Some(to) if slot == to => self.from,
            Some(to) if self.from <= slot && slot < to => slot + 1,
            Some(to) if to < slot && slot <= self.from => slot - 1,
            _ => slot,
        }
    }
}

struct DragAvatar {
    name: String,
    image: Option<PathBuf>,
    shift: Point<Pixels>,
}

impl Render for DragAvatar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // GPUI 以越过拖动阈值的那一帧为原点，补回按下至该帧的位移。
        let shift = self.shift;
        Ninix::portrait(&self.name, GAME_RAIL_WIDTH - 12., self.image.clone())
            .relative()
            .shadow_lg()
            .with_animation("rail-lift", motion::ease(115), move |s, t| {
                // 仅改变尺寸，位移始终直接跟随指针。
                let grow = (3. * t).round();
                s.size(px(GAME_RAIL_WIDTH - 12. + 2. * grow))
                    .left(shift.x + px(4. - grow))
                    .top(shift.y + px(6. - grow))
            })
    }
}

struct Games<'a> {
    data: &'a crate::store::Data,
    indices: Option<&'a [usize]>,
    missing: Vec<Product>,
}

type Badge = (&'static str, &'static str);

impl<'a> Games<'a> {
    fn menu(data: &'a crate::store::Data, page: Page, installs: &'a [usize]) -> Self {
        let mut games = Self::added(data);
        match page {
            Page::Home => {
                games.missing = Product::all().filter(|&id| !data.has_product(id)).collect();
            }
            Page::Gacha => games.indices = Some(installs),
            _ => {}
        }
        games
    }

    fn added(data: &'a crate::store::Data) -> Self {
        Self {
            data,
            indices: None,
            missing: Vec::new(),
        }
    }

    fn len(&self) -> usize {
        self.indices.map_or(self.data.games.len(), <[usize]>::len) + self.missing.len()
    }

    // 列表位置用于布局，操作、路径和运行状态始终使用原游戏库下标。
    fn install(&self, slot: usize) -> Option<(usize, &'a crate::store::Game)> {
        let index = match self.indices {
            Some(indices) => *indices.get(slot)?,
            None => slot,
        };
        Some((index, self.data.games.get(index)?))
    }

    fn selected(&self) -> Option<usize> {
        if let Some(id) = self.data.preview {
            return self
                .missing
                .iter()
                .position(|game| *game == id)
                .map(|i| self.data.games.len() + i);
        }
        self.data.current()?;
        match self.indices {
            Some(indices) => indices.binary_search(&self.data.selected).ok(),
            None => Some(self.data.selected),
        }
    }

    fn item(
        &self,
        index: usize,
        downloads: &downloads::Downloads,
    ) -> Option<(&str, Action, Option<Badge>)> {
        if let Some((index, game)) = self.install(index) {
            return Some((
                &game.name,
                Action::ChangeGame(index),
                downloads.badge(game.product(), Some(&game.path)),
            ));
        }
        let id = *self
            .missing
            .get(index.checked_sub(self.data.games.len())?)?;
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
    fn target(&self, x: f32, y: f32) -> Option<usize> {
        let top = if self.last_start == 0 { 0. } else { ARROW };
        let row = ((y - top) / self.slot) as usize;
        ((2.0..self.slot - 2.0).contains(&x) && y >= top && row < self.visible)
            .then_some(self.first + row)
    }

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
        .when(vertical && target != self.first, |s| {
            let next = if forward {
                self.first + 1
            } else {
                self.first - 1
            };
            s.drag_over::<RailDrag>(|s, _, _, _| s.bg(rgb(colors().primary)))
                .on_drag_move(cx.listener(
                    move |app, event: &gpui::DragMoveEvent<RailDrag>, _, cx| {
                        if !event.bounds.contains(&event.event.position) {
                            return;
                        }
                        let drag = event.drag(cx);
                        if drag
                            .last_scroll
                            .get()
                            .is_none_or(|t| t.elapsed() >= Duration::from_millis(300))
                        {
                            drag.last_scroll.set(Some(Instant::now()));
                            app.game_strip_start = Some(next);
                            cx.notify();
                        }
                    },
                ))
        })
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
    fn icon_path(&self, name: &str) -> Option<PathBuf> {
        self.media
            .feeds
            .values()
            .flat_map(|feed| feed.icons.iter())
            .chain(&self.downloads.directory.icons)
            .find(|(g, _)| g.title() == name)
            .map(|(_, path)| path.clone())
    }

    pub(super) fn game_icon(&self, name: &str, size: f32) -> Div {
        Self::portrait(name, size, self.icon_path(name))
    }

    fn portrait(name: &str, size: f32, graphic: Option<PathBuf>) -> Div {
        let radius = px(size * 0.28);
        let tile = row()
            .flex_none()
            .size(px(size))
            .justify_center()
            .rounded(radius);
        if let Some(path) = graphic {
            tile.child(
                img(path)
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

    fn game_menu(&self) -> Games<'_> {
        Games::menu(&self.lib.data, self.page, &self.gacha_view.installs)
    }

    fn game_switcher(&self, cx: &Cx, extent: f32, home: bool) -> Div {
        let data = &self.lib.data;
        let games = if home {
            Games::added(data)
        } else {
            self.game_menu()
        };
        let selected = games.selected();
        let strip = Strip::new(
            games.len(),
            selected.unwrap_or(0),
            extent,
            home,
            self.game_strip_start,
        );
        let sortable = home && games.len() > 1;
        let preview = self
            .game_rail
            .preview
            .filter(|p| sortable && p.from < games.len() && p.to.is_none_or(|to| to < games.len()));
        let mut group = if home {
            col()
                .w(px(strip.slot))
                .items_center()
                .on_drag_move(cx.listener(
                    move |app, event: &gpui::DragMoveEvent<RailDrag>, _, cx| {
                        let offset = event.event.position - event.bounds.origin;
                        let to = strip.target(offset.x.into(), offset.y.into());
                        if let Some(preview) = &mut app.game_rail.preview
                            && preview.to != to
                        {
                            preview.to = to;
                            cx.notify();
                        }
                    },
                ))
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
                        if let Some(preview) = &mut app.game_rail.preview
                            && let Some(to) = preview.to
                        {
                            preview.to = Some(start + to.saturating_sub(first));
                        }
                        app.hovered = None;
                        cx.notify();
                    }
                    cx.stop_propagation();
                }))
                .child(strip.arrow(cx, false, home));
        }
        let mut selected_slot = None;
        for slot in strip.first..strip.first + strip.visible {
            let position = preview.map_or(slot, |p| p.game_at(slot));
            let Some((i, game)) = games.install(position) else {
                continue;
            };
            let lifted = preview.is_some_and(|p| p.from == i);
            let name = &game.name;
            let action = Action::ChangeGame(i);
            let badge = self.downloads.badge(game.product(), Some(&game.path));
            let mut tip =
                badge.map_or_else(|| name.to_owned(), |(_, label)| format!("{name} · {label}"));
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
            if sortable {
                tip.push_str(" · 拖动排序");
            }
            let hot = Hot::Avatar(i);
            let active = selected == Some(position);
            if active && !lifted {
                selected_slot = Some(slot);
            }
            let hovered = preview.is_none() && self.hovered == Some(hot);
            let image = self.icon_path(name);
            let landing = self
                .game_rail
                .landing
                .filter(|(target, _)| home && *target == slot);
            let tile = press_named(cx, action, "quick-game")
                .relative()
                .on_hover(hot.watch(cx))
                .tooltip(hint(tip))
                .size(px(strip.slot - 4.))
                // 纵向热区连续，松手在两个头像之间也能完成拖放。
                .when(home, |s| s.h(px(strip.slot)))
                .when(!home, |s| s.mx(px(2.)))
                .rounded(px(if home { 16. } else { 12. }))
                .when(sortable, |s| {
                    let path = data.games[slot].path.clone();
                    let name = name.to_owned();
                    let image = image.clone();
                    let drag = RailDrag {
                        index: i,
                        path: data.games[i].path.clone(),
                        last_scroll: Cell::new(None),
                    };
                    let lift = cx.processor(move |app, offset: Point<Pixels>, window, cx| {
                        let top = if strip.last_start == 0 { 0. } else { ARROW };
                        let y =
                            top + (slot - strip.first) as f32 * strip.slot + f32::from(offset.y);
                        app.game_rail.origin_row = slot - strip.first;
                        app.game_rail.landing = None;
                        app.game_rail.preview = Some(Preview {
                            from: i,
                            to: strip.target(f32::from(offset.x) + 2., y),
                        });
                        app.hovered = None;
                        let shift = window.mouse_position() - app.game_rail.pressed;
                        cx.notify();
                        cx.new(|_| DragAvatar {
                            name: name.clone(),
                            image: image.clone(),
                            shift,
                        })
                    });
                    s.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, event: &gpui::MouseDownEvent, _, _| {
                            app.game_rail.pressed = event.position;
                        }),
                    )
                    .on_drag(drag, move |_, offset, window, cx| lift(offset, window, cx))
                    .on_drop(cx.listener(
                        move |app, drag: &RailDrag, window, cx| {
                            // 同名安装按路径确认。拖动中游戏库若有变动，不移动已被替换的条目。
                            let games = &app.lib.data.games;
                            if app.page != Page::Home
                                || games.get(drag.index).is_none_or(|g| g.path != drag.path)
                                || games.get(slot).is_none_or(|g| g.path != path)
                            {
                                return;
                            }
                            if let Err(error) = app.lib.move_game(drag.index, slot) {
                                app.message(format!("无法保存游戏顺序 · {error:#}"), true, cx);
                            } else {
                                app.game_rail.settle(
                                    slot,
                                    slot - strip.first,
                                    window.mouse_position(),
                                );
                            }
                            app.game_strip_start = Some(strip.first);
                            app.hovered = None;
                            cx.notify();
                        },
                    ))
                });
            // 按钮始终占据真实的放置区域。头像、任务徽标和运行标记一起让位。
            let visual = row()
                .relative()
                .size_full()
                .justify_center()
                .when(lifted, |s| {
                    let valid = preview.is_some_and(|p| p.to.is_some());
                    let label = if valid {
                        format!("第 {} 位", slot + 1)
                    } else {
                        "松开取消".into()
                    };
                    s.child(
                        div()
                            .size(px(strip.slot - 4.))
                            .rounded(px(16.))
                            .bg(rgba(0xffffff20))
                            .border_2()
                            .border_color(if valid {
                                rgb(colors().primary)
                            } else {
                                rgb(0x969baa)
                            }),
                    )
                    .child(
                        row()
                            .absolute()
                            .h(px(28.))
                            .px(px(10.))
                            .rounded(px(9.))
                            .bg(rgba(0x161b2bf0))
                            .shadow_md()
                            .child(strong(label, 13., 0xffffff))
                            .with_animation("rail-position", motion::ease(105), move |s, t| {
                                s.opacity(t).right(px(strip.slot + t * 6.))
                            }),
                    )
                })
                .when(!lifted, |s| {
                    s.child(
                        Self::portrait(name, strip.slot - 12., image)
                            .when(home, |s| s.shadow_md())
                            .with_spring(
                                "portrait-size",
                                motion::spring(f32::from(hovered)).from(if landing.is_some() {
                                    1.5
                                } else {
                                    f32::from(hovered)
                                }),
                                move |s, t| s.size(px(strip.slot - 12. + (4. * t).round())),
                            ),
                    )
                })
                .when_some(
                    badge.filter(|(glyph, _)| {
                        !lifted
                            && (!home
                                || matches!(*glyph, "download" | "refresh-cw")
                                || (!active && *glyph != "clock"))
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
                .when(!lifted && self.lib.running(i), |s| {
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
            // 按安装路径跟踪位置，松手写库、下标变化或快速折返时仍沿用同一条运动轨迹。
            let (id, position) = if home && !lifted {
                (
                    ElementId::from(Arc::<Path>::from(data.games[i].path.as_path())),
                    slot as f32,
                )
            } else {
                (ElementId::from(("avatar", i)), 0.)
            };
            let offset = landing.map(|(_, p)| p).unwrap_or_default();
            let slide = motion::spring(position).from(position + f32::from(offset.y) / strip.slot);
            group = group.child(
                tile.with_spring(
                    "avatar-opacity",
                    motion::spring(if lifted || hovered || active { 1. } else { 0. }),
                    |s, t| s.opacity(0.80 + 0.20 * t.clamp(0., 1.)),
                )
                .with_spring(id, slide, move |tile, y| {
                    let visual = visual.top(px(((y - position) * strip.slot).round()));
                    tile.child(visual.with_spring(
                        "avatar-horizontal",
                        motion::spring(0.).from(offset.x.into()),
                        |s, x| s.left(px(x.round())),
                    ))
                }),
            );
        }
        // 翻页后若选中项不可见，不在边缘留下高亮。
        if let Some(slot) = selected_slot {
            group = group.child(strip.selection(slot, home));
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
                        .tooltip(hint(format!("已添加游戏 · {} 款", games.len())))
                        .child(icon("layout-grid", 19., 0xffffff)),
                );
        }
        group
    }

    pub(super) fn game_footer(&self, cx: &Cx, width: f32) -> Div {
        let games = self.game_menu();
        let name = games
            .selected()
            .and_then(|slot| games.install(slot))
            .map_or("游戏库", |(_, game)| game.name.as_str());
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
            self.game_menu().selected().unwrap_or(0) / MENU_COLS,
            gpui::ScrollStrategy::Center,
        );
    }

    pub(super) fn game_list(&self, cx: &Cx) -> Div {
        let count = self.game_menu().len();
        let title = if self.page == Page::Home {
            "全部游戏"
        } else {
            "已添加游戏"
        };
        let rows = count.div_ceil(MENU_COLS);
        let list = gpui::uniform_list(
            "all-games",
            rows,
            cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                let games = app.game_menu();
                range
                    .map(|r| {
                        let mut line = row().w_full().gap(px(6.)).h(px(MENU_ROW));
                        for i in r * MENU_COLS..(r + 1) * MENU_COLS {
                            if let Some((name, action, badge)) = games.item(i, &app.downloads) {
                                let active = Some(i) == games.selected();
                                let game = games.install(i).map(|(_, game)| game);
                                let region = game.and_then(|g| app.installs.label(&g.path));
                                let detail = if let Some(g) = game {
                                    let path = &g.path;
                                    let dir = path.parent().unwrap_or(path).display();
                                    if let Some(r) = region {
                                        format!("{r} · {dir}")
                                    } else {
                                        dir.to_string()
                                    }
                                } else {
                                    let label = badge.map_or("", |(_, label)| label);
                                    match action {
                                        Action::Preview(id) => format!("{} · {label}", id.vendor()),
                                        _ => label.to_owned(),
                                    }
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
                    .child(heading("layout-grid", title, colors().primary))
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
    use ninix_hoyo_sdk::catalog::LauncherGame;

    fn library(count: usize, selected: usize) -> Data {
        Data {
            games: vec![Game::default(); count],
            selected,
            ..Default::default()
        }
    }

    #[test]
    fn only_home_catalog_includes_previews_and_preserves_installed_copies() {
        let mut data = library(2, 1);
        data.games[0].name = "原神".into();
        data.games[1].name = "崩坏：星穹铁道".into();
        assert_eq!(Games::menu(&data, Page::Home, &[]).len(), 7);
        assert_eq!(Games::menu(&data, Page::Gacha, &[0, 1]).selected(), Some(1));
        data.preview = Some(Product::Hoyo(LauncherGame::Zenless));
        let games = Games::menu(&data, Page::Home, &[]);
        assert_eq!(games.selected(), Some(2));
        assert_eq!(games.missing[0], Product::Hoyo(LauncherGame::Zenless));
        assert_eq!(data.selected, 1);
        data.games.push(data.games[0].clone());
        assert_eq!(Games::menu(&data, Page::Home, &[]).len(), 8);
        assert_eq!(Games::menu(&Data::default(), Page::Home, &[]).len(), 7);
        for page in [Page::Gacha, Page::Album, Page::Battle] {
            let games = Games::menu(&data, page, &[0, 1, 2]);
            assert_eq!(games.len(), 3);
            assert_eq!(games.selected(), None);
            assert_eq!(Games::menu(&Data::default(), page, &[]).len(), 0);
        }
        assert_eq!(Games::added(&data).len(), 3);
        assert_eq!(Games::added(&Data::default()).len(), 0);
    }

    #[test]
    fn kuro_is_locatable_once_and_installed_copies_keep_their_slots() {
        let wuwa = Product::Kuro(ninix_kuro_sdk::catalog::Game::WutheringWaves);
        let mut data = Data {
            preview: Some(wuwa),
            ..Data::default()
        };
        let menu = Games::menu(&data, Page::Home, &[]);
        let slot = menu.selected().unwrap();
        assert_eq!(menu.missing[slot], wuwa);
        assert_eq!(menu.missing.iter().filter(|&&id| id == wuwa).count(), 1);
        data.preview = None;
        for folder in ["A", "B"] {
            data.games.push(Game {
                name: "鸣潮".into(),
                path: Path::new(folder).join("Wuthering Waves.exe"),
                ..Game::default()
            });
        }
        let menu = Games::menu(&data, Page::Home, &[]);
        assert!(!menu.missing.contains(&wuwa));
        assert_eq!(menu.install(1).unwrap().0, 1);
        assert_eq!(Games::menu(&data, Page::Gacha, &[]).len(), 0);
    }

    #[test]
    fn gacha_slots_keep_original_library_indices_and_selection() {
        let mut data = library(7, 5);
        let indices = [1, 3, 5, 6];
        let games = Games::menu(&data, Page::Gacha, &indices);
        assert_eq!(games.len(), 4);
        assert_eq!(games.selected(), Some(2));
        for (slot, index) in indices.into_iter().enumerate() {
            assert_eq!(games.install(slot).unwrap().0, index);
        }
        assert!(games.install(4).is_none());
        data.selected = 2;
        assert_eq!(Games::menu(&data, Page::Gacha, &indices).selected(), None);
        assert_eq!(Games::menu(&data, Page::Gacha, &[]).len(), 0);
        assert_eq!(Games::menu(&data, Page::Album, &indices).len(), 7);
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
    fn landing_preserves_pointer_offset_across_pages_and_only_seeds_one_frame() {
        let mut rail = RailState {
            pressed: gpui::point(px(80.), px(200.)),
            origin_row: 2,
            preview: Some(Preview {
                from: 3,
                to: Some(7),
            }),
            ..Default::default()
        };
        let cursor = gpui::point(px(89.), px(79.));
        rail.settle(7, 0, cursor);
        rail.finish(cursor);
        assert_eq!(rail.landing, Some((7, gpui::point(px(9.), px(-9.)))));
        assert!(rail.preview.is_none());
        rail.finish(cursor);
        assert!(rail.landing.is_none());

        rail.preview = Some(Preview { from: 2, to: None });
        rail.finish(gpui::point(px(-450.), px(200.)));
        assert_eq!(
            rail.landing,
            Some((2, gpui::point(px(-GAME_RAIL_WIDTH), px(0.))))
        );
    }

    #[test]
    fn preview_matches_every_drop_and_restores_original_order_outside() {
        for from in 0..8 {
            for to in (0..8).map(Some).chain([None]) {
                let preview = Preview { from, to };
                let mut order: Vec<_> = (0..8).collect();
                if let Some(to) = to {
                    let item = order.remove(from);
                    order.insert(to, item);
                }
                for (slot, expected) in order.into_iter().enumerate() {
                    assert_eq!(preview.game_at(slot), expected);
                }
            }
        }
    }

    #[test]
    fn preview_targets_only_avatar_slots_on_the_current_page() {
        let s = Strip::new(8, 0, 320., true, Some(2));
        assert_eq!(s.visible, 3);
        assert_eq!(s.target(28., 23.), None);
        assert_eq!(s.target(28., 24.), Some(2));
        assert_eq!(s.target(28., 80.), Some(3));
        assert_eq!(s.target(28., 191.), Some(4));
        assert_eq!(s.target(28., 192.), None);
        assert_eq!(s.target(28., 238.), None);
        assert_eq!(s.target(0., 80.), None);
        assert_eq!(s.target(58., 80.), None);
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
