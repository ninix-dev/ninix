use super::timeline::{Timeline, third_count, timelines};
use super::*;

fn rarity(label: &str, count: usize, total: usize, color: u32) -> Div {
    let percent = count as f64 * 100. / total.max(1) as f64;
    col()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(1.))
        .child(text(label, 12., color))
        .child(
            num(count.to_string(), 20., colors().text)
                .max_w_full()
                .truncate(),
        )
        .child(text(format!("{percent:.2}%"), 12., colors().subtle_text()).font_family("Segoe UI"))
}

fn selector(cx: &Cx, index: usize, labels: [&str; 2], four: bool) -> Div {
    let mut tabs = row()
        .w_full()
        .flex_none()
        .h(px(34.))
        .my(px(10.))
        .p(px(3.))
        .rounded(px(10.))
        .bg(rgba(tint(colors().background, 0x9e)));
    for (label, color, is_four) in [
        (labels[0], colors().warning, false),
        (labels[1], colors().primary, true),
    ] {
        let active = is_four == four;
        tabs = tabs.child(
            press(cx, Action::Gacha(Event::Rank(index, is_four)))
                .relative()
                .flex_1()
                .h_full()
                .rounded(px(8.))
                .when(active, |s| s.bg(rgba(tint(color, 0x27))))
                .hover(move |s| s.bg(rgba(tint(color, 0x38))))
                .child(strong(
                    format!("{label}记录"),
                    13.,
                    if active {
                        color
                    } else {
                        colors().subtle_text()
                    },
                )),
        );
    }
    tabs
}

fn pull_bar(
    name: &str,
    pulls: Option<usize>,
    scale: usize,
    four: bool,
    current: bool,
    portrait: Option<std::sync::Arc<gpui::RenderImage>>,
) -> Div {
    let ratio = (pulls.unwrap_or_default() as f32 / scale.max(1) as f32).min(1.);
    let fill = if four {
        tint(colors().primary, 0x35)
    } else if ratio >= 0.8 {
        tint(colors().error, 0x33)
    } else {
        tint(colors().success, 0x31)
    };
    let (glyph, bar_color) = if current {
        ("clock", colors().subtle_text())
    } else if four {
        ("sparkle", colors().primary)
    } else {
        ("star", colors().warning)
    };
    row()
        .w_full()
        .h(px(34.))
        .gap(px(9.))
        .flex_none()
        .child(
            row()
                .size(px(24.))
                .justify_center()
                .rounded(px(8.))
                .flex_none()
                .bg(rgba((bar_color << 8) | 0x17))
                .child(match portrait {
                    Some(image) => img(image)
                        .size(px(26.))
                        .rounded(px(8.))
                        .object_fit(ObjectFit::Contain)
                        .into_any_element(),
                    None => icon(glyph, 15., bar_color).into_any_element(),
                }),
        )
        .child(
            row()
                .relative()
                .h(px(26.))
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .when(ratio > 0., |s| {
                    s.child(layer().rounded(px(7.)).w(relative(ratio)).bg(rgba(fill)))
                })
                .child(
                    text(name, 13., colors().text)
                        .relative()
                        .pl(px(7.))
                        .min_w_0()
                        .flex_1()
                        .truncate(),
                ),
        )
        .child(
            text(
                pulls.map_or_else(|| "—".into(), |n| n.to_string()),
                13.,
                colors().text,
            )
            .font_family("Segoe UI")
            .flex_none()
            .min_w(px(22.))
            .text_right(),
        )
}

impl Ninix {
    pub(super) fn gacha_cards(&self, cx: &Cx, account: &AccountAnalysis, width: f32) -> Div {
        let Some(source) = self.gacha_account() else {
            return div();
        };
        let mut cards = row()
            .id("gacha-columns")
            .w_full()
            .h_full()
            .min_h_0()
            .gap(px(COLUMN_GAP))
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&self.gacha_view.columns);
        let mut cache = self.gacha_view.histories.borrow_mut();
        let histories = cache.entry(self.account).or_insert_with(|| {
            timelines(source, &account.pools)
                .into_iter()
                .map(Rc::new)
                .collect()
        });
        for (i, (pool, history)) in account.pools.iter().zip(histories.iter()).enumerate() {
            cards = cards.child(
                self.pool_card(cx, i, pool, history.clone(), account.game)
                    .w(px(width)),
            );
        }
        div()
            .w_full()
            .min_h_0()
            .flex_1()
            .overflow_hidden()
            .child(cards)
    }

    fn pool_card(
        &self,
        cx: &Cx,
        index: usize,
        pool: &PoolAnalysis,
        history: Rc<Timeline>,
        game: GameId,
    ) -> Div {
        let [high, mid, low] = if game == GameId::Zenless {
            ["S 级", "A 级", "B 级"]
        } else {
            ["5★", "4★", "3★"]
        };
        let four = self.gacha_view.four_star.contains(&(self.account, index));
        let known = pool.unknown_ranks == 0;
        let average = pool
            .average_five
            .filter(|_| known)
            .map_or_else(|| "—".into(), |n| format!("{n:.2}"));
        let title = press_named(cx, Action::Gacha(Event::Details(index)), "pool-heading")
            .w_full()
            .h(px(26.))
            .gap(px(8.))
            .rounded(px(8.))
            .tooltip(super::super::home::hint(format!(
                "{} · 查看分析详情",
                pool.label
            )))
            .hover(|s| s.bg(rgb(colors().hover)))
            .child(
                strong(&pool.label, 16., colors().text)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(num(pool.total_pulls.to_string(), 17., colors().text).flex_none())
            .child(subtitle("抽"))
            .child(icon("chevron-right", 15., colors().subtle_text()));
        let mut card = glass()
            .h_full()
            .flex_none()
            .overflow_hidden()
            .px(px(14.))
            .py(px(13.))
            .child(title)
            .child(
                text(&history.period, 12., colors().subtle_text())
                    .font_family("Segoe UI")
                    .h(px(19.))
                    .flex_none()
                    .truncate(),
            )
            .child(
                row()
                    .flex_none()
                    .mt(px(13.))
                    .items_center()
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap(px(1.))
                            .child(
                                text(format!("{high} 平均"), 12., colors().subtle_text())
                                    .whitespace_nowrap(),
                            )
                            .child(
                                num(average, 20., colors().secondary)
                                    .max_w_full()
                                    .truncate(),
                            )
                            .child(text("抽", 12., colors().subtle_text())),
                    )
                    .child(div().w(px(1.)).h(px(42.)).bg(rgba(0xffffff20)))
                    .child(rarity(
                        high,
                        pool.five_stars,
                        pool.total_pulls,
                        colors().warning,
                    ))
                    .child(rarity(
                        mid,
                        pool.four_stars,
                        pool.total_pulls,
                        colors().primary,
                    ))
                    .child(rarity(
                        low,
                        third_count(pool),
                        pool.total_pulls,
                        colors().subtle_text(),
                    )),
            );
        if !known {
            let percent = pool.unknown_ranks as f64 * 100. / pool.total_pulls.max(1) as f64;
            card = card.child(
                text(
                    format!("未知稀有度   {} 抽   ·   {percent:.2}%", pool.unknown_ranks),
                    12.,
                    colors().subtle_text(),
                )
                .mt(px(5.)),
            );
        }
        let (high, mid) = ranks(game);
        card.child(selector(cx, index, [high, mid], four))
            .child(self.pull_list(cx, index, pool, history, four))
    }

    fn pull_list(
        &self,
        cx: &Cx,
        index: usize,
        pool: &PoolAnalysis,
        history: Rc<Timeline>,
        four: bool,
    ) -> Div {
        let account = self.account;
        let (hits, current, scale) = if four {
            (history.four.len(), history.since_four, history.four_scale)
        } else {
            let scale = if pool.hard_pity == 0 {
                pool.worst_five.unwrap_or_default().max(pool.current_pity)
            } else {
                pool.hard_pity as usize
            };
            (pool.five_history.len(), pool.current_pity, scale)
        };
        let mut content = col().flex_1().min_h_0().overflow_hidden();
        let known = pool.unknown_ranks == 0;
        content = content.child(pull_bar(
            "已垫",
            known.then_some(current),
            scale,
            four,
            true,
            None,
        ));
        if hits == 0 {
            return content.child(
                text("暂无该稀有度的记录", 13., colors().muted)
                    .mt(px(12.))
                    .text_center(),
            );
        }
        // GPUI 只创建可见行，各卡池按稀有度分别保存滚动位置。
        let id = format!("gacha-hits-{account}-{index}-{four}-{hits}");
        let mut list = gpui::uniform_list(
            id,
            hits,
            cx.processor(move |this, range: std::ops::Range<usize>, _, _| {
                range
                    .map(|row| {
                        let (name, time, interval) = if four {
                            let (record, interval) = history.four[row];
                            let pull = &this.lib.data.accounts[account].records[record];
                            (&pull.name, &pull.time, interval)
                        } else {
                            let pull = &this.stats[account].pools[index].five_history[row];
                            (&pull.name, &pull.time, pull.pity_used)
                        };
                        let portrait = this.gacha_view.art.image(name);
                        pull_bar(
                            name,
                            known.then_some(interval),
                            scale,
                            four,
                            false,
                            portrait,
                        )
                        .id(row)
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .tooltip(super::super::home::hint(format!("{name}  ·  {time}")))
                    })
                    .collect()
            }),
        )
        .size_full();
        list.style().restrict_scroll_to_axis = Some(true);
        content.child(div().flex_1().min_h_0().overflow_hidden().child(list))
    }
}
