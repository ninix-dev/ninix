use super::{Battle, ProfileEvent as Event};
use crate::ui::*;

fn action(event: Event) -> Action {
    Action::Profile(event)
}

fn control(cx: &Cx, event: Event, glyph: &str, label: &str) -> Stateful<Div> {
    press_named(cx, action(event), "profile-control")
        .tooltip(hint(label))
        .size(px(28.))
        .rounded(px(5.))
        .bg(rgba(0xffffff10))
        .hover(|s| s.bg(rgba(0xffffff26)))
        .child(icon(glyph, 17., colors().text))
}

fn game_login(cx: &Cx, user: &super::profile::Label) -> Div {
    let on = user.enabled;
    let switch = row()
        .w(px(40.))
        .h(px(20.))
        .flex_none()
        .rounded_full()
        .px(px(4.))
        .border_1()
        .border_color(rgba(if on {
            tint(colors().primary, 0xff)
        } else {
            0xffffff98
        }))
        .bg(rgba(if on {
            tint(colors().primary, 0xff)
        } else {
            0x0000002a
        }))
        .when(on, |s| s.justify_end())
        .child(div().size(px(13.)).rounded_full().bg(rgb(if on {
            colors().on_primary()
        } else {
            0xeeeeee
        })));
    let tip = if user.available {
        "使用当前账号登录游戏。仅用于原神、星穹铁道和绝区零国服官服，下次启动时生效"
    } else {
        "当前账号缺少游戏授权。请通过网页登录米游社，或关闭游戏登录后普通启动。"
    };
    row()
        .w_full()
        .h(px(40.))
        .rounded(px(6.))
        .bg(rgba(0xffffff0e))
        .child(
            press(cx, action(Event::Toggle))
                .w(px(136.))
                .h_full()
                .gap(px(8.))
                .rounded(px(6.))
                .hover(|s| s.bg(rgba(0xffffff1f)))
                .tooltip(hint(tip))
                .child(switch)
                .child(text("游戏登录", 13., colors().text)),
        )
        .when(!user.available, |s| {
            s.child(
                press(cx, Action::Battle(super::Event::WebLogin))
                    .flex_1()
                    .h_full()
                    .rounded(px(6.))
                    .hover(|s| s.bg(rgba(0xffffff1f)))
                    .child(strong("网页登录", 13., colors().warning)),
            )
        })
        .when(user.available, |s| {
            s.child(text("已授权", 13., colors().subtle_text()).ml(px(16.)))
        })
}

impl Battle {
    pub(crate) fn profile_initial(&self, side: f32) -> Div {
        let initial = self.profile.initial();
        row()
            .size_full()
            .rounded_full()
            .justify_center()
            .bg(fade(
                145.,
                tint(colors().secondary, 0xc0),
                tint(colors().primary, 0x86),
            ))
            .child(strong(initial.to_string(), side, 0xffffff))
    }
}

impl Ninix {
    pub(in crate::ui) fn profile_card(&self, cx: &Cx, height: f32) -> Div {
        let profile = &self.battle.profile;
        let (selected, users) = profile.labels();
        let mut tools = row()
            .absolute()
            .top(px(10.))
            .right(px(10.))
            .gap(px(6.))
            .child(control(cx, Event::Add, "plus", "添加账号或重新登录"));
        let mut card = col()
            .id("account-card")
            .relative()
            .occlude()
            .w(px(238.))
            .p(px(9.))
            .border_1()
            .border_color(rgba(0xffffff20))
            .rounded(px(10.))
            .shadow_lg()
            .bg(fade(
                150.,
                tint(colors().elevated, 0xf2),
                tint(colors().surface, 0xee),
            ));
        if let Some(index) = selected {
            let user = &users[index];
            tools = tools.child(control(
                cx,
                Event::Logout,
                "power",
                "退出当前账号并清除所有抽卡临时授权，保留记录",
            ));
            let avatar = self.battle.profile_image();
            let portrait = div()
                .mt(px(24.))
                .mb(px(8.))
                .size(px(72.))
                .rounded_full()
                .overflow_hidden()
                .border_2()
                .border_color(rgba(tint(colors().primary, 0xb5)))
                .child(match avatar {
                    Some(image) => img(image.clone())
                        .size_full()
                        .rounded_full()
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    None => self.battle.profile_initial(30.).into_any_element(),
                });
            card = card
                .child(
                    col()
                        .items_center()
                        .child(portrait)
                        .child(
                            strong(&user.name, 14., colors().text)
                                .max_w(px(200.))
                                .truncate(),
                        )
                        .child(
                            text(format!("ID {}", user.id), 12., colors().subtle_text())
                                .mt(px(2.))
                                .mb(px(13.)),
                        ),
                )
                .child(game_login(cx, user));
        } else {
            card = card.child(strong("选择米游社账号", 14., colors().text).m(px(8.)));
        }
        let login_menu = profile.adding || users.is_empty();
        if users.len() > usize::from(selected.is_some()) {
            let mut choices = col()
                .id("account-choices")
                .mt(px(6.))
                .max_h(px(152.))
                .overflow_y_scroll();
            for (index, user) in users
                .into_iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != selected)
            {
                choices = choices.child(
                    press(cx, action(Event::Select(index)))
                        .w_full()
                        .justify_start()
                        .h(px(36.))
                        .rounded(px(5.))
                        .gap(px(8.))
                        .px(px(8.))
                        .hover(|s| s.bg(rgba(0xffffff18)))
                        .tooltip(hint("切换至此账号"))
                        .child(
                            text(user.name, 13., colors().text)
                                .min_w_0()
                                .flex_1()
                                .truncate(),
                        )
                        .child(text(format!("ID {}", user.id), 12., colors().subtle_text())),
                );
            }
            card = card.child(choices);
        }
        let card = if login_menu {
            super::toolbox::login_options(cx)
                .id("profile-login")
                .occlude()
                .w(px(180.))
                .p(px(5.))
                .rounded(px(9.))
                .border_1()
                .border_color(rgba(0xffffff24))
                .bg(rgb(colors().elevated))
                .shadow_lg()
        } else {
            card.child(tools)
        };
        layer()
            .child(
                layer()
                    .id("dismiss-profile")
                    .occlude()
                    .on_click(cx.listener(|app, _, _, cx| app.dispatch(action(Event::Open), cx))),
            )
            .child(
                gpui::anchored()
                    .position(navigation::profile_anchor(height))
                    .snap_to_window_with_margin(px(12.))
                    .child(motion::flyout(card, "profile-in", false)),
            )
    }
}
