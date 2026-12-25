use super::*;
use archive::{Ode, Stats};

fn rarity(rank: usize) -> u32 {
    match rank {
        5 => colors().warning,
        4 => colors().primary,
        3 => colors().subtle_text(),
        _ => colors().primary,
    }
}

fn metric(label: String, value: String, color: u32) -> Div {
    col()
        .flex_1()
        .gap(px(2.))
        .child(text(label, 12., colors().subtle_text()))
        .child(num(value, 23., color))
}

fn action(cx: &Cx, event: Event, label: &str) -> Stateful<Div> {
    button(cx, Action::Wish(event), "", label, false)
        .h(px(28.))
        .px(px(10.))
        .rounded(px(7.))
}

fn history_row(item: &Ode, interval: usize, wide: bool) -> Div {
    let color = rarity(item.rank());
    let name = if item.item_name.is_empty() {
        &item.item_id
    } else {
        &item.item_name
    };
    row()
        .h(px(35.))
        .gap(px(8.))
        .border_b_1()
        .border_color(rgb(colors().border))
        .child(
            strong(format!("{}★", item.rank_type), 13., color)
                .w(px(23.))
                .flex_none(),
        )
        .child(strong(name, 13., colors().text).min_w_0().truncate())
        .when(item.is_up.as_deref() == Some("1"), |s| {
            s.child(num("UP", 11., colors().warning).flex_none())
        })
        .child(space())
        .when(wide && !item.item_type.is_empty(), |s| {
            s.child(
                text(&item.item_type, 12., colors().muted)
                    .max_w(px(76.))
                    .truncate(),
            )
        })
        .child(
            text(&item.time, 12., colors().subtle_text())
                .font_family("Segoe UI")
                .flex_none(),
        )
        .child(
            strong(format!("{interval} 抽"), 12., color)
                .w(px(56.))
                .text_right()
                .flex_none(),
        )
}

impl Wish {
    fn pool_card(&self, cx: &Cx, pool: usize, account: &Archive, width: f32, height: f32) -> Div {
        let filter = self.ranks[pool];
        let stats = Stats::new(account, pool, filter);
        let (label, high) = if pool == 0 {
            ("常驻颂愿", 4)
        } else {
            ("活动颂愿", 5)
        };
        let color = rarity(high);
        let mut card = glass()
            .flex_1()
            .min_w_0()
            .rounded(px(15.))
            .p(px(16.))
            .gap(px(10.))
            .child(
                row()
                    .gap(px(8.))
                    .child(icon(
                        if pool == 0 { "sparkle" } else { "sparkles" },
                        18.,
                        color,
                    ))
                    .child(strong(label, 17., colors().text))
                    .child(space())
                    .child(num(stats.total.to_string(), 20., colors().text))
                    .child(text("抽", 13., colors().subtle_text())),
            );
        if stats.total == 0 {
            return card.child(
                col()
                    .flex_1()
                    .min_h(px(200.))
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .child(icon("beyond", 36., colors().muted))
                    .child(text(
                        format!("暂无{label}记录"),
                        14.,
                        colors().subtle_text(),
                    )),
            );
        }
        let average = stats
            .average(high)
            .map_or_else(|| "—".into(), |n| format!("{n:.1}"));
        card = card
            .child(
                text(
                    format!("{}  —  {}", stats.first, stats.last),
                    12.,
                    colors().muted,
                )
                .font_family("Segoe UI"),
            )
            .child(divider())
            .child(
                row()
                    .child(metric(format!("{high}★ 平均抽数"), average, color))
                    .child(metric(
                        format!("{high}★ 垫抽"),
                        stats.pity[high].to_string(),
                        colors().text,
                    ))
                    .child(metric(
                        format!("{}★ 垫抽", high - 1),
                        stats.pity[high - 1].to_string(),
                        colors().text,
                    )),
            );
        let mut bar = row().h(px(5.)).rounded_full().overflow_hidden();
        let mut rates = row().gap(px(6.));
        for rank in (2..=5).rev() {
            if rank == 5 && pool == 0 && stats.counts[5] == 0 {
                continue;
            }
            let count = stats.counts[rank];
            let ratio = count as f32 / stats.total as f32;
            if count > 0 {
                bar = bar.child(div().h_full().w(relative(ratio)).bg(rgb(rarity(rank))));
            }
            rates = rates.child(
                col()
                    .flex_1()
                    .gap(px(2.))
                    .child(strong(format!("{rank}★   {count}"), 13., rarity(rank)))
                    .child(text(
                        format!("{:.2}%", ratio * 100.),
                        12.,
                        colors().subtle_text(),
                    )),
            );
        }
        card = card.child(bar).child(rates).child(divider());
        let mut tabs = row()
            .gap(px(4.))
            .child(strong("颂愿历史", 14., colors().text))
            .child(space());
        for rank in [0, 5, 4, 3, 2] {
            if rank != 0 && stats.counts[rank] == 0 {
                continue;
            }
            let active = rank == filter;
            let label = if rank == 0 {
                "全部".to_string()
            } else {
                format!("{rank}★")
            };
            tabs = tabs.child(
                press(cx, Action::Wish(Event::Rank(pool, rank)))
                    .rounded(px(7.))
                    .h(px(26.))
                    .px(px(9.))
                    .when(active, |s| s.bg(rgb(colors().selection)))
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .child(strong(
                        label,
                        12.,
                        if active {
                            colors().text
                        } else {
                            colors().subtle_text()
                        },
                    )),
            );
        }
        let size = ((height - 420.) / 35.).floor().clamp(3., 20.) as usize;
        let pages = stats.history.len().div_ceil(size).max(1);
        let index = self.pages[pool].min(pages - 1);
        let mut rows = col();
        for &(item, interval) in stats.history.iter().rev().skip(index * size).take(size) {
            rows = rows.child(history_row(item, interval, width > 510.));
        }
        card = card.child(tabs).child(rows).child(space());
        let mut footer = row()
            .gap(px(10.))
            .h(px(28.))
            .child(text(
                format!("共 {} 条", stats.history.len()),
                12.,
                colors().muted,
            ))
            .child(space());
        if index > 0 {
            footer = footer.child(action(cx, Event::History(pool, index - 1), "上一页"));
        }
        if pages > 1 {
            footer = footer.child(text(
                format!("{} / {pages}", index + 1),
                12.,
                colors().subtle_text(),
            ));
        }
        if index + 1 < pages {
            footer = footer.child(action(cx, Event::History(pool, index + 1), "下一页"));
        }
        card.child(footer)
    }
}

impl Ninix {
    pub(crate) fn beyond(&self, cx: &Cx, width: f32, height: f32) -> Div {
        let wish = &self.wish;
        let accounts = wish.accounts();
        let current = accounts.get(wish.selected);
        let (update, update_label) = if History::Beyond.install(&self.lib.data).is_ok() {
            (Action::Wish(Event::UpdateBeyond), "更新记录")
        } else {
            (
                Action::Pick(Pick::History(Some(History::Beyond))),
                "选择原神程序",
            )
        };
        let mut head = row()
            .w_full()
            .h(px(44.))
            .gap(px(10.))
            .child(strong("千星奇域颂愿", 21., colors().text))
            .child(space());
        if let Some(account) = current {
            let label = format!("UID  {}", account.uid);
            if accounts.len() > 1 {
                head = head.child(
                    press(cx, Action::Wish(Event::Accounts))
                        .gap(px(8.))
                        .h(px(34.))
                        .px(px(11.))
                        .rounded(px(9.))
                        .bg(rgba(tint(colors().accent, 0x26)))
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .child(icon("user", 16., colors().primary))
                        .child(text(label, 13., colors().text).max_w(px(136.)).truncate())
                        .child(text(
                            if wish.menu { "▴" } else { "▾" },
                            12.,
                            colors().subtle_text(),
                        )),
                );
            } else {
                head = head.child(
                    text(label, 13., colors().subtle_text())
                        .max_w(px(150.))
                        .truncate(),
                );
            }
            head = head.child(
                button(
                    cx,
                    Action::Wish(Event::Export),
                    "folder-open",
                    "导出",
                    false,
                )
                .h(px(34.))
                .px(px(12.)),
            );
        }
        head = head.child(
            button(cx, Action::Pick(Pick::Beyond), "upload", "导入 UIGF", false)
                .h(px(34.))
                .px(px(12.)),
        );
        head = if let Some((true, progress)) = &wish.progress {
            head.child(text(progress, 13., colors().primary))
                .child(action(cx, Event::Cancel, "取消"))
        } else {
            head.child(
                button(cx, update, "refresh-cw", update_label, true)
                    .h(px(34.))
                    .px(px(12.)),
            )
        };
        let mut body = col().w_full().flex_none().gap(px(12.)).child(head);
        let Some(account) = current else {
            let mut empty = col()
                .h(px((height - 62.).max(275.)))
                .justify_center()
                .items_center()
                .gap(px(12.));
            if wish.load_failed {
                empty = empty
                    .child(icon("info", 38., colors().warning))
                    .child(strong("无法读取本地颂愿记录", 19., colors().text))
                    .child(text(
                        "已保留原文件。请检查数据目录或从备份恢复后重试。",
                        13.,
                        colors().subtle_text(),
                    ))
                    .child(
                        row()
                            .gap(px(10.))
                            .child(button(
                                cx,
                                Action::DataDir,
                                "folder-open",
                                "数据目录",
                                false,
                            ))
                            .child(button(
                                cx,
                                Action::Wish(Event::Reload),
                                "refresh-cw",
                                "重新读取",
                                false,
                            )),
                    );
            } else {
                empty = empty
                    .child(stars())
                    .child(strong("暂无颂愿记录", 20., colors().text))
                    .child(text(
                        "在原神里打开颂愿历史，即可从游戏更新。也可导入含颂愿的 UIGF 文件。",
                        14.,
                        colors().subtle_text(),
                    ))
                    .child(text(
                        "颂愿独立保存，不计入原神祈愿统计。",
                        13.,
                        colors().muted,
                    ))
                    .child(
                        row()
                            .mt(px(6.))
                            .gap(px(10.))
                            .child(if wish.progress.is_some() {
                                button(cx, Action::Wish(Event::Cancel), "x", "取消更新", false)
                            } else {
                                button(cx, update, "refresh-cw", update_label, true)
                            })
                            .child(button(
                                cx,
                                Action::Connect(crate::Connect::Beyond),
                                "external-link",
                                "使用已有链接",
                                false,
                            )),
                    );
            }
            return body.child(empty);
        };
        if wish.menu {
            let mut choices = row().gap(px(8.)).flex_wrap().justify_end();
            for (index, account) in accounts.iter().enumerate() {
                choices = choices.child(chip(
                    cx,
                    Action::Wish(Event::Select(index)),
                    format!("{}  ·  {} 抽", account.uid, account.list.len()),
                    index == wish.selected,
                ));
            }
            body = body.child(choices);
        }
        let stacked = width < 760.;
        let card_width = if stacked { width } else { (width - 12.) / 2. };
        let cards = div()
            .flex()
            .gap(px(12.))
            .when(stacked, |s| s.flex_col())
            .child(wish.pool_card(cx, 0, account, card_width, height))
            .child(wish.pool_card(cx, 1, account, card_width, height));
        let note = format!(
            "共 {} 抽    ·    UTC{:+}    ·    右侧抽数为同星级间隔，首段从本池最早记录起算。平均值不含当前垫抽。",
            account.list.len(),
            account.timezone
        );
        body.child(cards).child(text(note, 12., colors().muted))
    }
}
