use super::super::*;
use super::{Battle, Event, model::*};
use crate::Connect;

fn glyph(tab: Tab) -> &'static str {
    match tab {
        Tab::Overview => "layout-grid",
        Tab::Notes => "clock",
        Tab::Diary => "calendar",
        Tab::Abyss | Tab::Hall | Tab::Shiyu => "star",
        Tab::Theater | Tab::Fiction => "sparkles",
        Tab::Onslaught | Tab::Shadow => "circle-dot",
    }
}

fn hint(tab: Tab) -> &'static str {
    match tab {
        Tab::Overview => "查看角色、活跃天数、成就和探索进度",
        Tab::Notes => "查看当前体力、任务和每日资源恢复进度",
        Tab::Diary => "按月查看原石与摩拉的来源和收入明细",
        Tab::Abyss => "比较当期与上期的渊星、角色统计和通关阵容",
        Tab::Theater => "查看演出幕数、明星挑战星章和每幕出战角色",
        Tab::Onslaught => "查看单人或多人挑战成绩、用时和阵容",
        _ => "查看当期与上期挑战成绩和各关出战角色",
    }
}

fn card() -> Div {
    glass().rounded(px(12.))
}

fn option(cx: &Cx, event: Event, title: impl Into<String>, active: bool) -> Stateful<Div> {
    press(cx, Action::Battle(event))
        .h(px(30.))
        .px(px(12.))
        .rounded(px(8.))
        .bg(rgba(if active {
            tint(colors().selection, 0xff)
        } else {
            tint(colors().surface, 0xff)
        }))
        .hover(|s| s.bg(rgb(colors().hover)))
        .child(text(
            title,
            13.,
            if active {
                colors().primary
            } else {
                colors().subtle_text()
            },
        ))
}

fn role_label(role: &Role) -> Div {
    let mut desc = role.server.clone();
    if !role.level.is_empty() {
        desc.push_str(&format!("   Lv.{}", role.level));
    }
    col()
        .min_w_0()
        .flex_1()
        .gap(px(1.))
        .child(strong(&role.name, 14., colors().text).truncate())
        .child(text(desc, 12., colors().subtle_text()).truncate())
        .child(text(format!("UID  {}", role.id.uid), 12., colors().muted).truncate())
}

impl Battle {
    fn sidebar(&self, cx: &Cx, width: f32, height: f32, game: GameId, offline: bool) -> Div {
        let mut side = card()
            .flex_none()
            .w(px(width))
            .min_h(px(height))
            .p(px(12.))
            .gap(px(9.));
        let mut badge = row()
            .size(px(42.))
            .rounded_full()
            .flex_none()
            .overflow_hidden()
            .justify_center()
            .bg(fade(
                135.,
                tint(colors().primary, 0x35),
                tint(colors().secondary, 0x37),
            ));
        let mut profile = row().gap(px(10.)).w_full().h(px(66.)).px(px(4.));
        if let Some(role) = self.role() {
            if let Some(portrait) = self.selected.and_then(|i| self.portraits.get(&i)) {
                badge = badge.child(
                    img(portrait.clone())
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                );
            } else {
                badge = badge.child(strong(
                    role.name.chars().take(1).collect::<String>(),
                    18.,
                    colors().text,
                ));
            }
            profile = profile.child(badge).child(role_label(role));
            if self.roles.len() > 1 {
                side = side.child(
                    press(cx, Action::Battle(Event::ToggleRoles))
                        .w_full()
                        .rounded(px(10.))
                        .hover(|s| s.bg(rgba(tint(colors().accent, 0x26))))
                        .child(profile.flex_1().min_w_0())
                        .child(icon(
                            if self.picking { "x" } else { "chevron-right" },
                            15.,
                            colors().text,
                        )),
                );
            } else {
                side = side.child(profile);
            }
        } else {
            side = side.child(
                profile
                    .child(badge.child(icon("gamepad-2", 22., colors().primary)))
                    .child(
                        col()
                            .min_w_0()
                            .gap(px(3.))
                            .child(strong(game.title(), 14., colors().text).truncate())
                            .child(text(
                                if self.loading {
                                    "正在读取角色"
                                } else if self.session.is_some() {
                                    "暂无绑定角色"
                                } else if !self.roles.is_empty() {
                                    "备份中无此游戏"
                                } else {
                                    "尚未登录"
                                },
                                12.,
                                colors().subtle_text(),
                            )),
                    ),
            );
        }
        side = side.child(divider());
        if self.picking {
            let mut entries = col()
                .gap(px(4.))
                .id("battle-role-menu")
                .max_h(px((height - 195.).max(180.)))
                .overflow_y_scroll();
            for (i, r) in self.roles.iter().enumerate() {
                let active = self.selected == Some(i);
                entries = entries.child(
                    press(cx, Action::Battle(Event::Role(i)))
                        .gap(px(6.))
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(9.))
                        .bg(rgba(if active {
                            tint(colors().selection, 0xff)
                        } else {
                            0
                        }))
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(text(r.id.game.title(), 11., colors().primary))
                                .child(role_label(r)),
                        )
                        .when(active, |s| s.child(icon("check", 14., colors().primary))),
                );
            }
            side = side.child(entries);
        } else {
            let mut tabs = col().gap(px(3.));
            for &tab in Tab::for_game(game) {
                let active = self.query.tab == tab;
                let icon_color = if active {
                    colors().primary
                } else {
                    colors().subtle_text()
                };
                tabs = tabs.child(
                    press(cx, Action::Battle(Event::SelectTab(tab)))
                        .w_full()
                        .justify_start()
                        .h(px(38.))
                        .gap(px(11.))
                        .rounded(px(9.))
                        .bg(rgba(if active {
                            tint(colors().selection, 0xff)
                        } else {
                            0
                        }))
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .child(
                            div()
                                .w(px(3.))
                                .h(px(17.))
                                .rounded_full()
                                .when(active, |s| s.bg(rgb(colors().primary))),
                        )
                        .child(icon(glyph(tab), 16., icon_color))
                        .child(text(
                            tab.title(),
                            13.,
                            if active {
                                colors().text
                            } else {
                                colors().subtle_text()
                            },
                        )),
                );
            }
            side = side.child(tabs);
        }
        side = side.child(space());
        if self.session.is_some() || !self.roles.is_empty() {
            let status = if self.session.is_none() {
                "本地备份"
            } else if offline {
                "已离线"
            } else {
                "米游社会话"
            };
            side = side.child(divider()).child(
                row()
                    .px(px(4.))
                    .gap(px(6.))
                    .child(text(status, 12., colors().muted))
                    .child(space())
                    .child(option(
                        cx,
                        Event::Clear,
                        if self.session.is_some() {
                            "退出登录"
                        } else {
                            "关闭备份"
                        },
                        false,
                    )),
            );
        } else {
            side = side.child(
                text("战绩数据仅在本次使用期间保留", 11., colors().muted)
                    .px(px(5.))
                    .pb(px(5.)),
            );
        }
        side
    }

    fn controls(&self, cx: &Cx) -> Div {
        let q = self.query;
        let mut controls = row().gap(px(6.)).flex_wrap().flex_none();
        if q.tab == Tab::Diary {
            let months = self.role().map_or_else(Vec::new, Role::months);
            for month in months {
                controls = controls.child(option(
                    cx,
                    Event::Period(month),
                    format!("{month} 月"),
                    self.ledger_month() == month,
                ));
            }
            controls = controls.child(space());
            for (kind, name) in [(0, "总览"), (1, "原石明细"), (2, "摩拉明细")] {
                controls =
                    controls.child(option(cx, Event::Currency(kind), name, q.currency == kind));
            }
        } else {
            if q.tab.scheduled() || q.tab.bundled() {
                let selected = if q.tab.bundled() {
                    self.bundled_index as u8 + 1
                } else {
                    q.period
                };
                for (i, title) in [(1, "当期"), (2, "上期")] {
                    controls = controls.child(option(cx, Event::Period(i), title, selected == i));
                }
            }
            if q.tab == Tab::Onslaught {
                controls = controls
                    .child(div().w(px(9.)))
                    .child(option(cx, Event::Multi(false), "单人", !self.multi))
                    .child(option(cx, Event::Multi(true), "多人", self.multi));
            }
            if matches!(
                q.tab,
                Tab::Overview | Tab::Abyss | Tab::Theater | Tab::Onslaught
            ) {
                let (a, b) = match q.tab {
                    Tab::Overview => ("统计", "角色"),
                    Tab::Abyss => ("角色统计", "详细数据"),
                    Tab::Theater => ("演出统计", "详细数据"),
                    _ => ("成绩", "详细数据"),
                };
                controls = controls
                    .child(space())
                    .child(option(cx, Event::Detail(false), a, !self.detail))
                    .child(option(cx, Event::Detail(true), b, self.detail));
            }
        }
        controls
    }

    fn welcome(&self, cx: &Cx, game: GameId, height: f32, offline: bool) -> Div {
        let mut empty = card()
            .min_h(px((height - 56.).max(280.)))
            .p(px(24.))
            .items_center()
            .justify_center()
            .gap(px(11.));
        let tab = self.query.tab;
        empty = empty.child(
            row()
                .size(px(58.))
                .rounded_full()
                .justify_center()
                .bg(rgba(tint(colors().primary, 0x20)))
                .child(icon(glyph(tab), 27., colors().primary)),
        );
        if self.loading {
            return empty.child(strong("正在读取角色数据…", 17., colors().text));
        }
        let local = self.session.is_none() && !self.roles.is_empty();
        let title = if self.error.is_some() {
            "暂时无法读取角色".into()
        } else if local {
            format!("备份中没有{}角色", game.title())
        } else {
            format!("查看{}{}", game.title(), tab.title())
        };
        let note = if local {
            "请在顶部切换回有记录的游戏，或选择其他战绩备份。"
        } else {
            hint(tab)
        };
        empty = empty.child(strong(title, 18., colors().text)).child(text(
            self.error.as_deref().unwrap_or(note),
            13.,
            if self.error.is_some() {
                colors().warning
            } else {
                colors().subtle_text()
            },
        ));
        let mut options = row().mt(px(9.)).gap(px(9.));
        if !offline {
            options = options.child(button(
                cx,
                Action::Connect(Connect::Battle),
                "",
                if self.session.is_some() {
                    "重新登录"
                } else {
                    "登录米游社"
                },
                true,
            ));
            if self.session.is_some() {
                options = options.child(button(
                    cx,
                    Action::Battle(Event::Refresh),
                    "refresh-cw",
                    "重试",
                    false,
                ));
            }
        }
        options = options.child(button(
            cx,
            Action::Pick(Pick::Battle),
            "upload",
            "导入战绩 JSON",
            offline,
        ));
        empty.child(options).child(text(
            if offline {
                "已开启离线模式，可导入本地备份查看。"
            } else {
                "仅查询本人绑定的国服角色。可在左下角头像中管理或退出登录。"
            },
            12.,
            colors().muted,
        ))
    }

    fn page_controls(&self, cx: &Cx) -> Div {
        let page = self.query.page;
        let next = Query {
            page: page.saturating_add(1),
            ..self.query
        };
        let more = self.role().is_some_and(|r| r.records.contains_key(&next))
            || (self.session.is_some() && self.cached().is_some_and(|v| v.more));
        let mut pages = row().gap(px(8.)).justify_end();
        if page > 1 {
            pages = pages.child(option(cx, Event::Page(page - 1), "上一页", false));
        }
        pages = pages.child(text(format!("第 {page} 页"), 12., colors().muted));
        if more {
            pages = pages.child(option(cx, Event::Page(next.page), "下一页", false));
        }
        pages
    }
}

fn group_card(group: &Group, compact: bool) -> Div {
    let mut section = card().px(px(18.)).py(px(13.)).gap(px(7.)).flex_none();
    if !group.title.is_empty() {
        section = section.child(strong(&group.title, 14., colors().text).mb(px(3.)));
    }
    for (i, item) in group.rows.iter().enumerate() {
        let mut line = row().gap(px(10.)).min_h(px(25.)).flex_none();
        if item.note.is_empty() && item.percent.is_none() {
            line = line.child(
                text(&item.label, 13., colors().subtle_text())
                    .flex_1()
                    .min_w_0(),
            );
        } else {
            line = line.child(
                text(&item.label, 13., colors().text)
                    .w(px(if compact { 92. } else { 130. }))
                    .flex_none(),
            );
            if let Some(percent) = item.percent {
                line = line
                    .child(div().flex_1().child(meter(
                        ("row-meter", i),
                        percent,
                        100,
                        colors().primary,
                    )))
                    .child(text(&item.note, 12., colors().muted));
            } else {
                line = line.child(
                    text(&item.note, 13., colors().subtle_text())
                        .flex_1()
                        .min_w_0(),
                );
            }
        }
        section = section.child(line.child(strong(&item.value, 13., colors().primary).flex_none()));
    }
    section
}

impl Ninix {
    pub(crate) fn battle(&self, cx: &Cx, width: f32, height: f32) -> Div {
        let b = &self.battle;
        let game = b
            .game
            .unwrap_or_else(|| self.lib.data.selected_game().unwrap_or(self.plan.game));
        let compact = width < 940.;
        let side = if compact { 200. } else { 225. };
        let offline = self.media.offline();
        let height = height.max(434.);
        let tab = b.query.tab;
        let mut header = row()
            .h(px(42.))
            .gap(px(10.))
            .flex_none()
            .child(strong(tab.title(), 18., colors().text))
            .child(space());
        if b.role().is_some() {
            header = header.child(
                button(
                    cx,
                    Action::Battle(Event::Chronicle),
                    "external-link",
                    "竖版战绩",
                    false,
                )
                .h(px(32.)),
            );
            if !compact && let Some(time) = b.cached().and_then(|c| c.fetched) {
                header = header.child(text(
                    format!("更新于 {}", time.format("%m-%d %H:%M")),
                    12.,
                    colors().muted,
                ));
            }
            if !offline {
                if b.session.is_none() || b.error.is_some() {
                    header = header.child(
                        button(
                            cx,
                            Action::Connect(Connect::Battle),
                            "",
                            if b.session.is_some() {
                                "重新登录"
                            } else {
                                "登录米游社"
                            },
                            false,
                        )
                        .h(px(32.)),
                    );
                }
                if b.session.is_some() && !b.loading {
                    header = header.child(
                        button(
                            cx,
                            Action::Battle(Event::Refresh),
                            "refresh-cw",
                            "刷新",
                            false,
                        )
                        .h(px(32.)),
                    );
                }
            }
            header = header
                .child(button(cx, Action::Pick(Pick::Battle), "upload", "导入", false).h(px(32.)));
            if b.loading {
                header = header.child(text("读取中…", 12., colors().primary));
            }
        }
        let mut right = col().flex_1().min_w_0().gap(px(12.)).child(header);
        if b.role().is_none() {
            right = right.child(b.welcome(cx, game, height, offline));
        } else {
            if tab.scheduled() || tab.bundled() || matches!(tab, Tab::Overview | Tab::Diary) {
                right = right.child(b.controls(cx));
            }
            if b.query.currency != 0 {
                right = right.child(b.page_controls(cx));
            }
            if let Some(error) = &b.error {
                right = right.child(text(error, 13., colors().error));
            }
            let mut empty = true;
            let mut message = None;
            if let Some(report) = b.report() {
                message = report.empty;
                if !report.caption.is_empty() {
                    right = right.child(text(&report.caption, 13., colors().subtle_text()));
                }
                if !report.metrics.is_empty() && !(b.detail && tab == Tab::Overview) {
                    empty = false;
                    let mut stats = row().gap(px(9.)).items_stretch().flex_none();
                    for (i, metric) in report.metrics.iter().enumerate() {
                        let color = [
                            colors().primary,
                            colors().warning,
                            colors().secondary,
                            colors().text,
                        ][i % 4];
                        let mut block = card()
                            .flex_1()
                            .min_w_0()
                            .px(px(if compact { 10. } else { 16. }))
                            .py(px(12.))
                            .gap(px(5.))
                            .child(text(metric.label, 13., colors().subtle_text()))
                            .child(strong(
                                &metric.value,
                                if compact || metric.value.len() > 10 {
                                    17.
                                } else {
                                    21.
                                },
                                color,
                            ));
                        if let Some((now, total)) = metric.progress {
                            block = block.child(meter(("metric", i), now, total, color));
                        }
                        stats = stats.child(block);
                    }
                    right = right.child(stats);
                }
                let groups = if b.detail {
                    &report.detail
                } else {
                    &report.groups
                };
                for (i, group) in groups.iter().enumerate() {
                    empty = false;
                    right = right.child(group_card(group, compact).id(("stat-group", i)));
                }
                if b.detail && groups.is_empty() && message.is_none() {
                    message = Some(if tab == Tab::Overview {
                        "米游社未提供展示角色，请检查战绩展示设置。"
                    } else {
                        "这一期暂时没有可用的详细数据。"
                    });
                }
            }
            if empty || message.is_some() {
                let note = message.unwrap_or(if b.loading {
                    "正在读取战绩…"
                } else if b.error.is_some() {
                    "请检查提示后重试。"
                } else if b.session.is_none() {
                    "本地备份未包含这项数据，可导入其他备份。"
                } else if offline {
                    "当前处于离线模式，尚未缓存这项数据。"
                } else {
                    "暂无记录，可切换角色、选择其他周期或刷新。"
                });
                right = right.child(
                    card()
                        .min_h(px(140.))
                        .p(px(20.))
                        .items_center()
                        .justify_center()
                        .gap(px(12.))
                        .child(icon("info", 22., colors().muted))
                        .child(text(note, 13., colors().subtle_text())),
                );
            }
        }
        div()
            .flex()
            .items_start()
            .w_full()
            .flex_none()
            .gap(px(if compact { 14. } else { 22. }))
            .child(b.sidebar(cx, side, height, game, offline))
            .child(right)
    }
}
