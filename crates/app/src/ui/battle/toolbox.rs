//! 米游社工具箱。只有「战绩」和「验证账号」进入官方战绩窗口。
use super::super::{home::hint, *};
use super::{Battle, Event, Recovery, model::*, view::glyph};

fn action(event: Event) -> Action {
    Action::Battle(event)
}

fn flyout() -> Div {
    col()
        .rounded(px(9.))
        .p(px(5.))
        .gap(px(2.))
        .border_1()
        .border_color(rgba(0xffffff24))
        .bg(rgba(tint(colors().elevated, 0xfa)))
        .shadow_lg()
}

fn dismiss(cx: &Cx, event: Event) -> Stateful<Div> {
    layer()
        .id("dismiss-record-flyout")
        .occlude()
        .on_click(cx.listener(move |app, _, _, cx| app.dispatch(action(event), cx)))
}

fn menu_item(cx: &Cx, command: Action, symbol: &str, title: &str) -> Stateful<Div> {
    press_named(cx, command, "records-menu")
        .h(px(34.))
        .gap(px(10.))
        .px(px(12.))
        .justify_start()
        .rounded(px(5.))
        .hover(|s| s.bg(rgba(0xffffff16)))
        .child(icon(symbol, 16., colors().subtle_text()))
        .child(text(title, 14., colors().text))
}

pub(super) fn login_options(cx: &Cx) -> Div {
    col()
        .gap(px(2.))
        .child(menu_item(
            cx,
            action(Event::WebLogin),
            "external-link",
            "网页登录",
        ))
        .child(menu_item(
            cx,
            Action::Connect(crate::Connect::Battle),
            "copy",
            "输入 Cookie",
        ))
}

fn nav(
    cx: &Cx,
    event: Event,
    title: &str,
    symbol: &str,
    color: u32,
    selected: bool,
    narrow: bool,
) -> Stateful<Div> {
    press(cx, action(event))
        .w_full()
        .h(px(40.))
        .justify_start()
        .gap(px(12.))
        .rounded(px(5.))
        .when(narrow, |s| s.tooltip(hint(title)))
        .when(selected, |s| s.bg(rgba(0xffffff16)))
        .hover(|s| s.bg(rgba(0xffffff20)))
        .child(
            div()
                .w(px(3.))
                .h(px(17.))
                .rounded_full()
                .when(selected, |s| s.bg(rgb(colors().primary))),
        )
        .child(icon(symbol, 20., color))
        .when(!narrow, |s| s.child(text(title, 14., colors().text)))
}

fn details(role: &Role) -> Div {
    let level = if role.level.is_empty() {
        role.server.clone()
    } else {
        format!("{}  Lv.{}", role.server, role.level)
    };
    col()
        .min_w_0()
        .flex_1()
        .gap(px(1.))
        .child(text(&role.name, 14., colors().text).truncate())
        .child(text(level, 12., colors().subtle_text()).truncate())
}

impl Battle {
    fn portrait_badge(&self, side: f32) -> Div {
        let mut circle = row()
            .size(px(side))
            .flex_none()
            .rounded_full()
            .overflow_hidden()
            .justify_center()
            .bg(fade(145., 0x62bcffff, 0x416fdbff));
        if let Some(image) = self
            .portrait(self.game)
            .or_else(|| self.profile_image().filter(|_| !self.is_backup()))
        {
            circle = circle.child(
                img(image.clone())
                    .size_full()
                    .rounded_full()
                    .object_fit(ObjectFit::Cover),
            );
        } else if let Some(role) = self.role() {
            circle = circle.child(strong(
                role.name.chars().take(1).collect::<String>(),
                17.,
                0xffffff,
            ));
        } else {
            circle = circle.child(icon("community", side * 0.74, 0xffffff));
        }
        circle
    }

    fn role_header(&self, cx: &Cx, narrow: bool) -> Div {
        let mut head = row()
            .h(px(56.))
            .pr(px(if narrow { 0. } else { 12. }))
            .gap(px(8.))
            .flex_none()
            .child(
                press(cx, action(Event::TogglePane))
                    .w(px(if narrow { 48. } else { 64. }))
                    .h_full()
                    .when(!narrow, |s| s.pl(px(8.)))
                    .tooltip(hint(if narrow {
                        "展开菜单"
                    } else {
                        "收起菜单"
                    }))
                    .child(self.portrait_badge(if narrow { 40. } else { 44. })),
            );
        if !narrow {
            if self.session.is_none() {
                head =
                    head.child(button(cx, action(Event::ToggleRoles), "", "登录", true).flex_1());
            } else {
                let mut select = press(cx, action(Event::ToggleRoles))
                    .flex_1()
                    .min_w_0()
                    .h(px(44.))
                    .rounded(px(5.))
                    .hover(|s| s.bg(rgba(0xffffff0e)));
                if let Some(role) = self.role() {
                    select = select
                        .tooltip(hint(format!("UID {}", role.id.uid)))
                        .child(details(role));
                } else {
                    select = select.child(
                        text(
                            if self.loading {
                                "正在读取角色…"
                            } else {
                                "选择角色"
                            },
                            14.,
                            colors().text,
                        )
                        .flex_1(),
                    );
                }
                head = head.child(
                    select.child(icon("switch-role", 17., colors().subtle_text()).mx(px(5.))),
                );
            }
        }
        head
    }

    fn role_menu(&self, cx: &Cx, height: f32) -> Div {
        let mut menu = flyout().w(px(266.));
        if self.session.is_some() {
            menu = menu
                .child(
                    row()
                        .gap(px(4.))
                        .child(
                            menu_item(cx, action(Event::RefreshRoles), "refresh-cw", "刷新信息")
                                .flex_1(),
                        )
                        .child(menu_item(cx, action(Event::AddRole), "plus", "登录").flex_1()),
                )
                .when(self.adding, |s| s.child(login_options(cx)))
                .child(divider());
            let mut list = col()
                .id("active-roles")
                .max_h(px((height - if self.adding { 360. } else { 290. }).max(80.)))
                .overflow_y_scroll();
            for (i, role) in self
                .roles
                .iter()
                .enumerate()
                .filter(|(_, r)| Some(r.id.game) == self.game)
            {
                let current = Some(i) == self.selected;
                list = list.child(
                    row()
                        .flex_none()
                        .rounded(px(5.))
                        .when(current, |s| s.bg(rgba(0xffffff10)))
                        .child(
                            press(cx, action(Event::Role(i)))
                                .flex_1()
                                .justify_start()
                                .min_w_0()
                                .h(px(54.))
                                .gap(px(10.))
                                .rounded(px(5.))
                                .hover(|s| s.bg(rgba(0xffffff10)))
                                .tooltip(hint(format!("UID {}", role.id.uid)))
                                .child(
                                    div()
                                        .w(px(3.))
                                        .h(px(18.))
                                        .rounded_full()
                                        .when(current, |s| s.bg(rgb(colors().primary))),
                                )
                                .child(details(role)),
                        )
                        .child(
                            press(cx, action(Event::More(i)))
                                .w(px(36.))
                                .h(px(30.))
                                .rounded(px(5.))
                                .hover(|s| s.bg(rgba(0xffffff16)))
                                .child(text("•••", 13., colors().subtle_text())),
                        ),
                );
                if self.more_role == Some(i) {
                    list = list.child(
                        row()
                            .px(px(8.))
                            .flex_none()
                            .child(text(
                                format!("UID {}", role.id.uid),
                                12.,
                                colors().subtle_text(),
                            ))
                            .child(space())
                            .child(
                                menu_item(cx, action(Event::HideRole(i)), "trash", "移除角色")
                                    .tooltip(hint("仅从本机列表移除，刷新信息可恢复")),
                            ),
                    );
                }
            }
            if let Some(game) = self.game {
                for (member, index, role) in self.other_roles(game) {
                    list = list.child(
                        press(
                            cx,
                            Action::Profile(super::ProfileEvent::SelectRole(member, index)),
                        )
                        .w_full()
                        .flex_none()
                        .justify_start()
                        .h(px(54.))
                        .pl(px(13.))
                        .gap(px(8.))
                        .rounded(px(5.))
                        .hover(|s| s.bg(rgba(0xffffff10)))
                        .tooltip(hint(format!("切换至此角色的账号 · UID {}", role.id.uid)))
                        .child(details(&role))
                        .child(text(&role.id.uid, 12., colors().subtle_text()).mr(px(8.))),
                    );
                }
            }
            menu = menu.child(list);
            if self.role().is_some() {
                menu = menu
                    .child(divider())
                    .child(menu_item(
                        cx,
                        action(Event::SelectTab(Tab::Overview)),
                        "layout-grid",
                        "战绩总览",
                    ))
                    .child(menu_item(
                        cx,
                        action(Event::Chronicle),
                        "external-link",
                        "竖版战绩",
                    ))
                    .child(menu_item(
                        cx,
                        action(Event::SelectTab(Tab::Notes)),
                        "clock",
                        "实时便笺",
                    ));
            }
        } else {
            menu = menu.child(login_options(cx));
        }
        layer().child(dismiss(cx, Event::ToggleRoles)).child(
            div()
                .absolute()
                .left(px(6.))
                .top(px(55.))
                .child(motion::enter(
                    menu.id("role-flyout").occlude(),
                    "role-flyout-in",
                    5.,
                    130,
                )),
        )
    }

    fn record_actions(&self, cx: &Cx) -> Div {
        let mut buttons = row().gap(px(6.)).flex_wrap();
        if matches!(self.recovery, Recovery::Official) {
            buttons = buttons.child(button(cx, action(Event::Verify), "", "验证账号", true));
        }
        if matches!(self.recovery, Recovery::Login) {
            buttons = buttons.child(button(cx, action(Event::WebLogin), "", "重新登录", true));
        }
        buttons
    }
}

impl Ninix {
    pub(super) fn toolbox(&self, cx: &Cx, game: GameId, width: f32, height: f32) -> Div {
        let b = &self.battle;
        let narrow = self.media.records_collapsed();
        let side = if narrow { 52. } else { 248. };
        let mut items = col()
            .id("record-modules")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(2.))
            .px(px(4.))
            .child(
                nav(cx, Event::Verify, "战绩", "trophy", 0xffda84, false, narrow)
                    .on_hover(cx.listener(|app, over, _, _| app.hover_records(*over))),
            );
        for &tab in Tab::for_game(game) {
            if matches!(tab, Tab::Overview | Tab::Notes) {
                continue;
            }
            let (symbol, tone) = match tab {
                Tab::Abyss => ("abyss", 0x9ce4ff),
                Tab::Theater => ("theater", 0xf2c7ff),
                Tab::Onslaught => ("onslaught", 0xffb27a),
                Tab::Diary | Tab::Calendar | Tab::Monthly => ("calendar", 0xffdc99),
                Tab::Hall | Tab::Shadow | Tab::Assault => (glyph(tab), 0x98e6ff),
                _ => (glyph(tab), 0xe5c8ff),
            };
            items = items.child(nav(
                cx,
                Event::SelectTab(tab),
                tab.title(),
                symbol,
                tone,
                b.panel && b.query.tab == tab,
                narrow,
            ));
        }
        let sidebar = glass()
            .w(px(side))
            .h_full()
            .flex_none()
            .pb(px(4.))
            .child(b.role_header(cx, narrow))
            .child(div().mx(px(9.)).my(px(6.)).h(px(1.)).bg(rgba(0xffffff21)))
            .child(items);
        let mut area = row()
            .relative()
            .w(px(width))
            .h(px(height))
            .items_start()
            .child(sidebar);
        if b.panel {
            area = area.child(b.record_content(
                cx,
                width - side,
                height,
                self.media.offline(),
                &self.lib.cache,
            ));
        } else {
            let (title, description, event, cta) = if let Some(role) = b.role() {
                (
                    format!("{}的战绩", role.name),
                    "查看角色数据，或从左侧选择要查看的月报和挑战。",
                    Event::SelectTab(Tab::Overview),
                    "角色总览",
                )
            } else if b.session.is_some() {
                (
                    format!("{} · 米游社", game.title()),
                    "选择要查看的国服角色，读取月报和挑战记录。",
                    Event::ToggleRoles,
                    "选择角色",
                )
            } else {
                (
                    format!("{} · 米游社", game.title()),
                    "登录后可查看角色战绩、月报和挑战记录。",
                    Event::ToggleRoles,
                    "登录米游社",
                )
            };
            let welcome = col()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .justify_center()
                .gap(px(14.))
                .child(stars())
                .child(strong(title, 24., colors().text).max_w_full().truncate())
                .child(subtitle(description))
                .child(
                    row()
                        .gap(px(10.))
                        .mt(px(6.))
                        .child(button(cx, action(event), "user", cta, true).h(px(38.)))
                        .child(
                            button(
                                cx,
                                Action::Pick(Pick::Battle),
                                "upload",
                                "导入战绩备份",
                                false,
                            )
                            .h(px(38.)),
                        ),
                );
            area = area.child(welcome);
        }
        if let Some(message) = &b.error
            && self.notice.is_none()
        {
            let toast = row()
                .id("record-warning")
                .occlude()
                .rounded(px(8.))
                .border_1()
                .border_color(rgba(0xffffff1e))
                .bg(rgb(colors().elevated))
                .shadow_lg()
                .px(px(12.))
                .py(px(9.))
                .gap(px(10.))
                .child(icon("info", 18., colors().warning))
                .child(text(message, 13., colors().text).min_w_0())
                .child(b.record_actions(cx))
                .child(small(cx, action(Event::Dismiss), "x"));
            area = area.child(
                row()
                    .absolute()
                    .left(px(side + 10.))
                    .right(px(10.))
                    .bottom(px(16.))
                    .justify_center()
                    .child(toast),
            );
        }
        if b.picking {
            area = area.child(b.role_menu(cx, height));
        }
        area
    }

    pub(in crate::ui) fn daily_button(&self, cx: &Cx) -> Stateful<Div> {
        let (symbol, tone) = match self.lib.data.selected_game().unwrap_or(self.plan.game) {
            GameId::Genshin => ("resin", 0xb7eaff),
            GameId::StarRail => ("sparkle", 0xc9a6ff),
            GameId::Zenless => ("battery", 0xe8ff7f),
        };
        press(cx, action(Event::Daily))
            .size(px(40.))
            .rounded(px(8.))
            .hover(|s| s.bg(rgba(0xffffff20)))
            .tooltip(hint("实时便笺"))
            .child(icon(symbol, 24., tone))
    }

    pub(in crate::ui) fn daily_flyout(&self, cx: &Cx, height: f32) -> Div {
        let b = &self.battle;
        let mut head = row().gap(px(12.)).flex_none().child(b.portrait_badge(40.));
        if let Some(role) = b.role() {
            head = head.child(details(role));
        } else {
            head = head.child(text("实时便笺", 14., colors().text).flex_1());
        }
        if b.session.is_some() && !self.media.offline() {
            head = head
                .child(small(cx, action(Event::Refresh), "refresh-cw").tooltip(hint("刷新便笺")));
        }
        let mut content = flyout()
            .id("daily-note")
            .occlude()
            .w(px(322.))
            .max_h(px((height - 96.).max(160.)))
            .p(px(16.))
            .gap(px(12.))
            .overflow_y_scroll()
            .child(head)
            .child(divider());
        if b.is_backup() {
            content = content.child(text("本地便笺快照", 12., colors().subtle_text()));
        } else if b.session.is_none() {
            content = content.child(button(
                cx,
                action(Event::WebLogin),
                "user",
                "登录米游社",
                true,
            ));
        } else if b.loading {
            content = content.child(text("正在刷新便笺…", 13., colors().subtle_text()));
        } else if let Some(error) = &b.error {
            content = content
                .child(text(error, 13., colors().warning))
                .child(b.record_actions(cx));
        } else if self.media.offline() {
            content = content.child(text(
                "仅用缓存，开启联网更新后可刷新便笺。",
                13.,
                colors().subtle_text(),
            ));
        }
        if let Some(report) = b.report() {
            for (i, metric) in report.metrics.iter().enumerate() {
                let tone = if i == 0 {
                    colors().secondary
                } else {
                    colors().text
                };
                content = content.child(
                    row()
                        .flex_none()
                        .child(text(metric.label, 14., colors().text))
                        .child(space())
                        .child(num(&metric.value, 16., tone)),
                );
                if let Some((value, max)) = metric.progress {
                    content = content.child(meter(("note-meter", i), value, max, tone));
                }
            }
            for group in &report.groups {
                content = content.child(divider());
                for entry in &group.rows {
                    content = content.child(
                        row()
                            .gap(px(6.))
                            .flex_none()
                            .child(text(&entry.label, 13., colors().text))
                            .child(
                                text(&entry.note, 12., colors().subtle_text())
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .child(text(&entry.value, 13., colors().primary)),
                    );
                }
            }
            if let Some(fetched) = b.cached().and_then(|s| s.fetched) {
                content = content.child(text(
                    fetched.format("%m-%d %H:%M 更新").to_string(),
                    12.,
                    colors().muted,
                ));
            }
        } else if b.is_backup() {
            content = content.child(subtitle("备份中没有便笺"));
        }
        layer().child(dismiss(cx, Event::Daily)).child(
            div()
                .absolute()
                .top(px(home::GAME_RAIL_TOP))
                .right(px(home::FLYOUT_RIGHT))
                .child(motion::enter(content, "daily-in", 5., 130)),
        )
    }
}
