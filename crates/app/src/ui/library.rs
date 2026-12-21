//! 游戏库列表与启动、定位和移除入口。
use super::*;

impl Ninix {
    pub(super) fn games(&self, cx: &Cx) -> Div {
        let games = &self.lib.data.games;
        let total = (0..games.len())
            .map(|i| self.lib.seconds(i))
            .fold(0u64, u64::saturating_add);
        let mut list = page().child(
            row()
                .gap(px(10.))
                .child(title(
                    "游戏库",
                    format!(
                        "共 {} 款游戏    /    累计游玩 {}",
                        games.len(),
                        duration(total)
                    ),
                ))
                .child(space())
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
                .gap(px(15.))
                .child(self.game_icon(&game.name, 54.))
                .child(
                    col()
                        .gap(px(3.))
                        .flex_1()
                        .min_w_0()
                        .child(strong(&game.name, 19., colors().text).truncate())
                        .child(
                            text(game.path.display().to_string(), 13., colors().subtle_text())
                                .truncate(),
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
            if self.removing == Some(i) {
                line = line
                    .child(subtitle("仅移除游戏及其计时记录"))
                    .child(button(cx, Action::Cancel, "", "取消", false))
                    .child(
                        button(cx, Action::Confirm(i), "trash", "确认移除", false)
                            .bg(rgba(tint(colors().error, 0x33))),
                    );
            } else {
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
                                .tooltip(hint("检查更新与预下载")),
                            )
                        },
                    )
                    .child(small(cx, Action::Reveal(i), "folder-open"))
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
                        .child(small(cx, Action::Remove(i), "trash"));
                }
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
