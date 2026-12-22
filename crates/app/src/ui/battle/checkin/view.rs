use super::{Error, Event, Panel, Scope, today};
use crate::ui::battle::portraits;
use crate::ui::*;
use ninix_hoyo_sdk::checkin::{Calendar, Status};
use std::{path::Path, sync::Arc};

impl Panel {
    pub(in crate::ui::battle) fn view(&self, app: &Ninix, cx: &Cx, height: f32) -> Div {
        let b = &app.battle;
        let offline = app.media.offline();
        let current = Scope::current(b, self.scope.game, today());
        let stale = self.scope != current;
        let loading = self.pending.is_some();
        let state = self.data.status.and_then(Result::ok).filter(|_| !stale);
        let error = self.data.status.and_then(Result::err);
        let c = colors();
        let mut header = row()
            .gap(px(8.))
            .child(strong("签到福利", 21., c.text))
            .child(text(self.scope.game.title(), 14., c.subtle_text()).truncate())
            .child(space());
        if !offline {
            header = header.child(
                button(
                    cx,
                    Action::Battle(Event::OfficialCheckIn),
                    "external-link",
                    "官方签到页",
                    error == Some(Error::Verification),
                )
                .tooltip(hint("在浏览器中打开，请核对账号和角色，完成后返回刷新")),
            );
            if !loading {
                header = header.child(
                    small(cx, Action::Battle(Event::RefreshCheckIn), "refresh-cw")
                        .tooltip(hint("重新查询状态和奖励日历")),
                );
            }
        }

        let mut content = glass()
            .ml(px(12.))
            .flex_1()
            .min_w_0()
            .h_full()
            .p(px(16.))
            .gap(px(10.))
            .child(header);
        if offline {
            return content.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap(px(8.))
                    .child(icon("calendar", 36., c.muted))
                    .child(strong("当前处于离线模式", 17., c.text))
                    .child(subtitle("请在设置中开启联网更新后再查看签到福利。")),
            );
        }
        let mut summary = row().gap(px(10.)).min_h(px(48.)).flex_none();
        let mut details = col().min_w_0().flex_1().gap(px(2.));
        if let Some(role) = b.role() {
            details = details.child(
                text(
                    format!("{} · {} · UID {}", role.name, role.server, role.id.uid),
                    13.,
                    c.subtle_text(),
                )
                .truncate(),
            );
        }
        let (message, color) = if app.signing_in {
            ("正在登录米游社…".into(), c.subtle_text())
        } else if self.scope.day != current.day {
            (Error::DateChanged.to_string(), c.warning)
        } else if stale {
            ("账号或角色已变化，请刷新签到状态".into(), c.warning)
        } else if b.session.is_none() {
            summary = summary.child(button(
                cx,
                Action::Battle(Event::ToggleRoles),
                "user",
                "登录米游社",
                true,
            ));
            ("登录后可为当前角色签到".into(), c.text)
        } else if current.role.is_none() {
            summary = summary.child(button(
                cx,
                Action::Battle(Event::ToggleRoles),
                "user",
                "选择角色",
                true,
            ));
            ("请选择国服角色，或在角色菜单刷新信息".into(), c.text)
        } else if loading {
            let label = match self.pending.as_deref() {
                Some(Event::SignToday) => "正在签到并核对结果…",
                Some(Event::RefreshCheckIn) => "正在刷新签到状态…",
                _ => "正在查询签到状态…",
            };
            (label.into(), c.subtle_text())
        } else if let Some(err) = error {
            if err == Error::Login {
                summary = summary.child(button(
                    cx,
                    Action::Battle(Event::WebLogin),
                    "user",
                    "重新登录",
                    true,
                ));
            }
            (err.to_string(), c.warning)
        } else if let Some(s) = state {
            let label = if s.signed {
                "今日已签到"
            } else {
                "今日未签到"
            };
            if self.can_sign(&current) {
                summary = summary.child(button(
                    cx,
                    Action::Battle(Event::SignToday),
                    "check",
                    "立即签到",
                    true,
                ));
            }
            (
                format!("{label}  ·  本月累计 {} 天", s.days),
                if s.signed { c.success } else { c.text },
            )
        } else {
            ("请刷新签到状态".into(), c.subtle_text())
        };
        content = content
            .child(
                summary
                    .flex_row_reverse()
                    .child(details.child(strong(message, 14., color))),
            )
            .child(divider());
        match &self.data.calendar {
            Some(Ok(calendar)) if !stale => {
                let root = Arc::from(app.lib.cache.as_path());
                content
                    .child(
                        row()
                            .gap(px(10.))
                            .child(strong(format!("{} 月奖励", calendar.month), 15., c.text))
                            .child(text("按累计签到天数排列", 12., c.subtle_text())),
                    )
                    .child(rewards(calendar, state, root, height))
            }
            _ => {
                let label = match &self.data.calendar {
                    _ if stale => "请刷新本月奖励日历",
                    Some(Err(_)) => "奖励日历暂时不可用，请稍后刷新",
                    _ => "正在读取奖励日历…",
                };
                content.child(row().flex_1().justify_center().child(subtitle(label)))
            }
        }
    }
}

fn rewards(calendar: &Calendar, state: Option<Status>, root: Arc<Path>, height: f32) -> Div {
    let c = colors();
    let mut grid = col().flex_1().min_h_0().gap(px(6.));
    let size = ((height - 198.) / 5. - 36.).clamp(23., 44.);
    for (row_index, week) in calendar.awards.chunks(7).enumerate() {
        let mut line = row().flex_1().min_h_0().gap(px(6.));
        for (column, reward) in week.iter().enumerate() {
            let day = row_index * 7 + column + 1;
            let done = state.is_some_and(|s| day <= usize::from(s.days));
            let next = state.is_some_and(|s| !s.signed && day == usize::from(s.days) + 1);
            let color = if done {
                c.success
            } else if next {
                c.primary
            } else {
                c.subtle_text()
            };
            let caption = if next {
                "今日".to_owned()
            } else {
                format!("第 {day} 天")
            };
            let title = format!("累计第 {day} 天  ·  {} × {}", reward.name, reward.count);
            let mut card = col()
                .id(("checkin-award", day))
                .flex_1()
                .min_w_0()
                .h_full()
                .rounded(px(9.))
                .items_center()
                .justify_center()
                .border_1()
                .border_color(rgba(if next {
                    tint(c.primary, 220)
                } else {
                    0xffffff0c
                }))
                .bg(rgba(if done {
                    tint(c.success, 20)
                } else if next {
                    tint(c.primary, 44)
                } else {
                    0xffffff0c
                }))
                .hover(|s| s.bg(rgba(0xffffff1e)))
                .tooltip(hint(title))
                .child(
                    row()
                        .gap(px(2.))
                        .child(text(caption, 11., color))
                        .when(done, |line| line.child(icon("check", 12., c.success))),
                );
            if let Some(url) = &reward.icon {
                card = card.child(
                    div()
                        .relative()
                        .size(px(size))
                        .child(portraits::reward(root.clone(), url.clone())),
                );
            } else {
                card = card.child(text(&reward.name, 12., c.text).max_w_full().truncate());
            }
            line = line.child(card.child(num(format!("×{}", reward.count), 12., c.text)));
        }
        for _ in week.len()..7 {
            line = line.child(div().flex_1());
        }
        grid = grid.child(line);
    }
    grid
}
