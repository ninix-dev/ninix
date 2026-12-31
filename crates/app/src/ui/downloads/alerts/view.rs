use super::*;
use crate::{catalog::install_root, media::game_updates::Notice, store::Game};
use std::collections::HashSet;

impl Ninix {
    pub(in crate::ui) fn alert_button(&self, cx: &Cx) -> Stateful<Div> {
        let unread = self.media.unread_count();
        let hint_text = if unread == 0 {
            "通知中心".to_owned()
        } else {
            format!("通知中心 · {unread} 条未读")
        };
        press_named(cx, alert(Edit::Show(Tab::Notices)), "notifications")
            .relative()
            .size(px(40.))
            .mr(px(6.))
            .rounded(px(10.))
            .hover(|s| s.bg(rgba(0xffffff16)))
            .tooltip(hint(hint_text))
            .child(icon("bell", 19., 0xffffff))
            .when(unread > 0, |s| {
                s.child(
                    row()
                        .absolute()
                        .top_0()
                        .right_0()
                        .rounded_full()
                        .min_w(px(17.))
                        .h(px(17.))
                        .px(px(3.))
                        .justify_center()
                        .bg(rgb(colors().primary))
                        .child(num(
                            if unread > 99 {
                                "99+".into()
                            } else {
                                unread.to_string()
                            },
                            11.,
                            colors().on_primary(),
                        )),
                )
            })
    }

    pub(in crate::ui::downloads) fn alert_view(&self, tab: Tab, cx: &Cx, height: f32) -> Div {
        let unread = self.media.unread_count();
        let c = colors();
        let settings = tab == Tab::Settings;
        let mut seen = HashSet::new();
        let games = self.lib.data.games.iter().enumerate().filter(|(_, g)| {
            Product::from_exe(&g.path).is_some() && seen.insert(game_updates::key(&g.path))
        });
        let header = row()
            .h(px(36.))
            .gap(px(12.))
            .child(heading("bell", "通知中心", c.primary))
            .when(unread > 0, |s| {
                s.child(subtitle(&format!("{unread} 条未读")))
            })
            .child(space())
            .child(button(
                cx,
                action(Event::Center),
                "refresh-cw",
                "更新中心",
                false,
            ))
            .child(small(cx, action(Event::Close), "x").tooltip(hint("关闭")));
        let tabs = row()
            .h(px(36.))
            .gap(px(8.))
            .child(chip(
                cx,
                alert(Edit::Show(Tab::Notices)),
                format!("更新通知  {}", self.media.active_notices().count()),
                !settings,
            ))
            .child(chip(
                cx,
                alert(Edit::Show(Tab::Settings)),
                "检查设置",
                settings,
            ))
            .child(space())
            .when(!settings && unread > 0, |s| {
                s.child(button(cx, alert(Edit::ReadAll), "check", "全部已读", false))
            });
        let height = (height - 250.).clamp(310., 408.);
        let mut content = col().gap(px(12.)).h(px(height));
        let mut list = col()
            .id(("alert-list", settings as usize))
            .flex_1()
            .min_h_0()
            .gap(px(8.))
            .overflow_y_scroll();
        let hours = self.media.game_check_hours();
        if settings {
            let mut period = row()
                .gap(px(8.))
                .child(strong("自动检查", 15., c.text))
                .child(space());
            for h in game_updates::HOURS {
                let label = if h == 0 {
                    "关闭".to_owned()
                } else {
                    format!("{h} 小时")
                };
                period = period.child(chip(cx, alert(Edit::Hours(h)), label, h == hours));
            }
            let desktop = self.media.desktop_notifications();
            content = content
                .child(divider())
                .child(period)
                .child(
                    row()
                        .gap(px(12.))
                        .child(strong("Windows 桌面通知", 15., c.text))
                        .child(subtitle("关闭后仍在通知中心保留提醒"))
                        .child(space())
                        .child(button(
                            cx,
                            alert(Edit::Desktop),
                            if desktop { "check" } else { "" },
                            if desktop { "已开启" } else { "已关闭" },
                            desktop,
                        )),
                )
                .child(divider())
                .child(
                    row()
                        .gap(px(12.))
                        .child(strong("按安装设置", 15., c.text))
                        .child(subtitle("同一游戏的不同目录可独立开关")),
                );
            let mut empty = true;
            for (i, game) in games {
                empty = false;
                let enabled = self.media.watches(&game.path);
                let status = if !enabled || hours == 0 {
                    "已停用"
                } else if self.media.offline() {
                    "仅用缓存"
                } else if self.lib.running(i) || self.lib.starting(i) {
                    "运行中"
                } else if self.downloads.has_task_in(&game.path) {
                    "已有任务"
                } else {
                    self.downloads.preloads.status(&game.path)
                };
                list = list.child(
                    self.install_row(game, self.installs.label(&game.path), None)
                        .child(subtitle(status))
                        .child(
                            button(
                                cx,
                                alert(Edit::Watch(i)),
                                if enabled { "check" } else { "" },
                                if enabled { "自动检查" } else { "不检查" },
                                enabled,
                            )
                            .w(px(106.)),
                        ),
                );
            }
            if empty {
                list = list.child(subtitle("游戏库中还没有支持检查的安装。"));
            }
        } else {
            let mut notes = games
                .flat_map(|(i, g)| self.media.notices(&g.path).map(move |n| (i, g, n)))
                .collect::<Vec<_>>();
            notes.sort_by_key(|(_, _, n)| std::cmp::Reverse((n.unread, n.at)));
            if notes.is_empty() {
                list = list
                    .justify_center()
                    .items_center()
                    .gap(px(12.))
                    .child(icon("bell", 34., c.muted))
                    .child(strong("暂无更新通知", 17., c.text))
                    .child(subtitle(
                        "发现游戏新版、插件、热更新或预下载后，会在这里提醒你。",
                    ));
            }
            for (i, game, note) in notes {
                list = list.child(self.notice_row(cx, i, game, note));
            }
        }
        let foot = if self.media.offline() {
            "当前仅用缓存，恢复联网后才能检查更新。".to_owned()
        } else if hours == 0 {
            "已关闭自动检查，仍可在更新中心手动检查。".to_owned()
        } else {
            format!("启动时和每 {hours} 小时检查一次，收进托盘后继续检查。仅提醒，不自动下载。")
        };
        col()
            .gap(px(14.))
            .child(header)
            .child(tabs)
            .child(content.child(list))
            .child(subtitle(&foot))
    }

    fn install_row(&self, game: &Game, server: Option<&str>, note: Option<&Notice>) -> Div {
        let c = colors();
        let path = install_root(&game.path)
            .unwrap_or(&game.path)
            .display()
            .to_string();
        let unread = note.is_some_and(|n| n.unread);
        let mut title = row()
            .gap(px(8.))
            .child(strong(&game.name, 15., c.text).truncate().min_w_0())
            .when_some(server, |s, label| {
                s.child(
                    text(label, 12., c.muted)
                        .flex_none()
                        .px(px(6.))
                        .rounded(px(5.))
                        .bg(rgba(0xffffff12)),
                )
            });
        if let Some(n) = note {
            let kind = match n.kind {
                Kind::Game => "可更新至",
                Kind::Preload => "可预下载",
                Kind::Plugin => "插件更新",
                Kind::Hot => "热更新",
            };
            title = title.child(
                strong(
                    format!("{kind} {}", n.version),
                    14.,
                    if unread { c.primary } else { c.subtle_text() },
                )
                .truncate(),
            );
        }
        row()
            .gap(px(12.))
            .flex_none()
            .px(px(14.))
            .h(px(72.))
            .rounded(px(12.))
            .bg(rgba(if unread {
                tint(c.primary, 0x17)
            } else {
                0xffffff0a
            }))
            .when(note.is_some(), |s| {
                s.child(
                    div()
                        .size(px(7.))
                        .rounded_full()
                        .when(unread, |d| d.bg(rgb(c.primary))),
                )
            })
            .child(self.game_icon(&game.name, 38.))
            .child(
                col().flex_1().min_w_0().gap(px(5.)).child(title).child(
                    text(&path, 12., c.muted)
                        .truncate()
                        .id(format!("alert-{path}-{:?}", note.map(|n| n.kind)))
                        .tooltip(hint(path)),
                ),
            )
    }

    fn notice_row(&self, cx: &Cx, i: usize, game: &Game, n: &Notice) -> Div {
        let time = chrono::DateTime::from_timestamp(n.at, 0)
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let server = if !n.global {
            "国服"
        } else if game.product() == Some(Product::Hoyo(LauncherGame::Honkai3)) {
            "欧美服"
        } else {
            "国际服"
        };
        self.install_row(game, Some(server), Some(n))
            .child(subtitle(&time))
            .child(button(
                cx,
                alert(Edit::Review(i, n.kind, n.at)),
                "chevron-right",
                if self.downloads.has_task_in(&game.path) {
                    "查看任务"
                } else {
                    "查看更新"
                },
                false,
            ))
    }
}
