//! 游戏库列表与启动、定位和移除入口。
use super::*;
use gpui::{Transformation, radians};
mod location;
mod migration;
mod removal;
mod space;
pub(crate) use location::State;
pub(crate) use migration::{Migration, MigrationEvent};
pub(crate) use removal::{Removal, RemovalEvent};
pub(crate) use space::Event as SpaceEvent;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Move(usize, bool),
    Locate(usize),
    Pick,
    Confirm,
    Cancel,
}
fn action(event: Event) -> Action {
    Action::Library(event)
}

fn move_button(cx: &Cx, index: usize, up: bool, enabled: bool) -> Div {
    let glyph = icon("chevron-right", 16., colors().text).with_transformation(
        Transformation::rotate(radians(if up {
            -std::f32::consts::FRAC_PI_2
        } else {
            std::f32::consts::FRAC_PI_2
        })),
    );
    let cell = row().w(px(26.)).h(px(28.)).justify_center().rounded(px(8.));
    if enabled {
        cell.child(
            press(cx, action(Event::Move(index, up)))
                .size_full()
                .rounded(px(8.))
                .tooltip(hint(if up { "上移" } else { "下移" }))
                .hover(|s| s.bg(rgb(colors().hover)))
                .child(glyph),
        )
    } else {
        cell.opacity(0.22).child(glyph)
    }
}

impl Ninix {
    pub(super) fn games(&self, cx: &Cx, width: f32) -> Div {
        if let Some(space) = &self.installs.space {
            return space.view(self, cx, width);
        }
        let games = &self.lib.data.games;
        let total = (0..games.len())
            .map(|i| self.lib.seconds(i))
            .fold(0u64, u64::saturating_add);
        let mut list = page().child(
            row()
                .gap(px(10.))
                .child(title(
                    "游戏库",
                    if width < 900. {
                        format!("{} 款游戏 · {}", games.len(), duration(total))
                    } else {
                        format!(
                            "共 {} 款游戏    /    累计游玩 {}",
                            games.len(),
                            duration(total)
                        )
                    },
                ))
                .child(space())
                .child(button(
                    cx,
                    Action::Download(downloads::Event::Center),
                    "refresh-cw",
                    "更新中心",
                    false,
                ))
                .child(
                    small(cx, Action::Download(downloads::Event::List), "download")
                        .tooltip(hint("下载管理")),
                )
                .child(button(
                    cx,
                    Action::Space(SpaceEvent::Open),
                    "chart-column",
                    "存储空间",
                    false,
                ))
                .child(button(
                    cx,
                    Action::Discover(discovery::Event::Open),
                    "gamepad-2",
                    "查找本机游戏",
                    false,
                ))
                .child(button(
                    cx,
                    Action::Pick(Pick::Folder),
                    "folder-open",
                    "扫描目录",
                    false,
                ))
                .child(button(
                    cx,
                    Action::Pick(Pick::Game),
                    "plus",
                    "添加游戏",
                    true,
                )),
        );
        if games.is_empty() {
            return list.child(panel().h(px(354.)).justify_center().items_center().child(icon("gamepad-2",46.,colors().primary)).child(strong("选择游戏的主程序",21.,colors().text))
                .child(subtitle("可拖入游戏安装目录或 .exe 文件。计时跟随主程序，选择更新器可能导致时长偏短。"))
                .child(button(cx,Action::Pick(Pick::Game),"folder-open","浏览本地文件",false)));
        }
        for (i, game) in games.iter().enumerate() {
            let current = self.lib.data.preview.is_none() && self.lib.data.selected == i;
            let running = self.lib.running(i);
            let mut line = row()
                .gap(px(11.))
                .when(games.len() > 1, |s| {
                    s.child(
                        col()
                            .gap(px(2.))
                            .child(move_button(cx, i, true, i > 0))
                            .child(move_button(cx, i, false, i + 1 < games.len())),
                    )
                })
                .child(self.game_icon(&game.name, 54.))
                .child(
                    col()
                        .gap(px(3.))
                        .flex_1()
                        .min_w_0()
                        .child(
                            row()
                                .gap(px(9.))
                                .child(strong(&game.name, 19., colors().text).min_w_0().truncate())
                                .when_some(self.installs.label(&game.path), |s, region| {
                                    s.child(
                                        text(region, 12., colors().primary)
                                            .px(px(8.))
                                            .py(px(2.))
                                            .flex_none()
                                            .rounded(px(6.))
                                            .bg(rgba(tint(colors().primary, 0x20))),
                                    )
                                }),
                        )
                        .child(
                            text(game.path.display().to_string(), 13., colors().subtle_text())
                                .truncate()
                                .id(("library-path", i))
                                .tooltip(hint(game.path.display().to_string())),
                        )
                        .child(text(
                            format!(
                                "{}   ·   {}",
                                duration(self.lib.seconds(i)),
                                game.last_played.as_deref().unwrap_or("尚未启动")
                            ),
                            12.,
                            colors().muted,
                        )),
                );
            line = line
                .when(
                    game.product().is_some_and(|id| self.downloads.released(id)),
                    |s| {
                        s.child(
                            small(
                                cx,
                                Action::Download(downloads::Event::Manage(i)),
                                "refresh-cw",
                            )
                            .tooltip(hint(
                                if game.product() == Some(crate::catalog::Product::WUWA) {
                                    "检查更新"
                                } else {
                                    "检查更新与预下载"
                                },
                            )),
                        )
                    },
                )
                .when(
                    crate::catalog::Product::from_exe(&game.path).is_some(),
                    |s| {
                        s.child(
                            button(
                                cx,
                                Action::Migration(MigrationEvent::Open(i)),
                                "",
                                "存储管理",
                                false,
                            )
                            .tooltip(hint("查看磁盘占用或迁移游戏")),
                        )
                    },
                )
                .child(small(cx, Action::Reveal(i), "folder-open").tooltip(hint("打开所在目录")))
                .when(!running && !self.lib.starting(i), |s| {
                    s.child(button(cx, action(Event::Locate(i)), "", "重新定位", false))
                })
                .child(button(
                    cx,
                    Action::Select(i),
                    if current { "check" } else { "house" },
                    if current {
                        "首页游戏"
                    } else {
                        "设为首页"
                    },
                    false,
                ));
            if self.lib.starting(i) {
                line = line.child(strong("正在启动…", 14., colors().primary));
            } else if running {
                line = line.child(strong("游戏运行中", 14., colors().success));
            } else {
                line = line
                    .child(button(cx, Action::Launch(i), "play", "启动游戏", true))
                    .child(
                        small(cx, Action::Removal(RemovalEvent::Only(i)), "trash").tooltip(hint(
                            if crate::store::uninstall::supported(&game.path) {
                                "从游戏库移除或卸载游戏"
                            } else {
                                "仅从游戏库移除"
                            },
                        )),
                    );
            }
            list = list.child(
                panel()
                    .p(px(20.))
                    .when(current, |s| {
                        s.border_color(rgba(tint(colors().primary, 0xb0)))
                    })
                    .child(line),
            );
        }
        list
    }
}
