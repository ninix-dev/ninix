//! 单池和对比视图共用稀有度筛选、间隔条和虚拟列表。
use super::*;

impl Rank {
    fn label(self, game: GameId) -> &'static str {
        match self {
            Self::High => ranks(game).0,
            Self::Mid => ranks(game).1,
            Self::Low if game == GameId::Zenless => "B 级",
            Self::Low => "三星",
            Self::Unknown => "未知",
        }
    }

    fn color(self) -> u32 {
        match self {
            Self::High => colors().warning,
            Self::Mid => colors().primary,
            Self::Low => colors().secondary,
            Self::Unknown => colors().subtle_text(),
        }
    }

    fn interval(self) -> bool {
        matches!(self, Self::High | Self::Mid)
    }
}

fn card_heading(cx: &Cx, index: usize, pool: &PoolAnalysis, history: &Timeline) -> Div {
    let known = pool.unknown_ranks == 0;
    let average = average(pool.average_five.filter(|_| known));
    col()
        .gap(px(5.))
        .flex_none()
        .child(
            press_named(cx, Action::Gacha(Event::Details(index)), "pool-heading")
                .w_full()
                .h(px(28.))
                .gap(px(6.))
                .rounded(px(7.))
                .tooltip(hint(format!("{} · 查看单池分析", pool.label)))
                .hover(|s| s.bg(rgb(colors().hover)))
                .child(
                    strong(&pool.label, 16., colors().text)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(num(pool.total_pulls.to_string(), 17., colors().text))
                .child(subtitle("抽"))
                .child(icon("chevron-right", 15., colors().subtle_text())),
        )
        .child(
            text(&history.period, 12., colors().subtle_text())
                .font_family("Segoe UI")
                .truncate(),
        )
        .child(
            row()
                .mt(px(4.))
                .gap(px(6.))
                .child(subtitle("已垫"))
                .child(num(
                    if known {
                        pool.current_pity.to_string()
                    } else {
                        "—".into()
                    },
                    21.,
                    colors().text,
                ))
                .when_some(remaining(pool), |s, _| {
                    s.child(subtitle(&format!("/ {}", pool.hard_pity)))
                })
                .child(space())
                .child(subtitle("平均"))
                .child(num(average, 21., colors().primary)),
        )
}

fn portrait(rank: Rank, image: Option<std::sync::Arc<gpui::RenderImage>>) -> Div {
    let color = rank.color();
    let glyph = match rank {
        Rank::High => "star",
        Rank::Mid => "sparkles",
        Rank::Low => "sparkle",
        Rank::Unknown => "info",
    };
    row()
        .size(px(28.))
        .flex_none()
        .justify_center()
        .rounded(px(9.))
        .bg(rgba(tint(color, 0x1f)))
        .child(match image {
            Some(image) => img(image)
                .size(px(28.))
                .rounded(px(9.))
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None => icon(glyph, 16., color).into_any_element(),
        })
}

fn rank_picker(
    cx: &Cx,
    account: &AccountAnalysis,
    index: usize,
    history: &Timeline,
    rank: Rank,
    width: f32,
) -> Div {
    let pool = &account.pools[index];
    let known = pool.unknown_ranks == 0;
    let mut tabs = row().w_full().flex_none().gap(px(5.));
    for option in Rank::ALL {
        let count = history.count(pool, option);
        if count == 0 && option == Rank::Unknown {
            continue;
        }
        let percent = count as f64 * 100. / pool.total_pulls.max(1) as f64;
        let active = option == rank;
        let color = option.color();
        let label = option.label(account.game);
        let narrow = width < if known { 276. } else { 380. };
        let value = row()
            .max_w_full()
            .gap(px(6.))
            .when(narrow, |s| s.flex_col().gap_0())
            .child(strong(label, 13., color))
            .child(
                num(
                    count.to_string(),
                    if narrow { 15. } else { 18. },
                    colors().text,
                )
                .min_w_0()
                .truncate(),
            );
        tabs = tabs.child(
            press(cx, Action::Gacha(Event::Rank(index, option)))
                .flex_1()
                .min_w_0()
                .flex_col()
                .gap(px(2.))
                .py(px(8.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgba(tint(color, if active { 0xa0 } else { 0x00 })))
                .bg(rgba(if active {
                    tint(color, 0x20)
                } else {
                    tint(colors().background, 0x55)
                }))
                .hover(move |s| s.bg(rgba(tint(color, 0x32))))
                .tooltip(hint(format!("{label} · {count} 抽 · {percent:.2}%")))
                .child(value)
                .child(
                    text(format!("{percent:.2}%"), 12., colors().subtle_text())
                        .font_family("Segoe UI"),
                ),
        );
    }
    tabs
}

// 表头和虚拟列表共用列宽。空间不足时只显示日期，悬停可查看完整时间。
struct Columns {
    rank: Rank,
    wide: bool,
    show_date: bool,
}

impl Columns {
    fn time(&self, label: &str) -> Div {
        text(label, 12., colors().subtle_text())
            .flex_none()
            .w(px(if self.wide { 123. } else { 72. }))
            .truncate()
    }

    fn value_width(&self) -> gpui::Pixels {
        px(if self.wide { 102. } else { 66. })
    }

    fn header(&self, history: &Timeline, known: bool) -> Div {
        row()
            .h(px(38.))
            .flex_none()
            .gap(px(10.))
            .border_b_1()
            .border_color(rgba(tint(colors().accent, 0x28)))
            .child(text("物品名称", 12., colors().subtle_text()))
            .when(known && self.rank == Rank::Mid, |s| {
                s.child(
                    text(
                        format!("已垫 {} 抽", history.since_four),
                        12.,
                        self.rank.color(),
                    )
                    .whitespace_nowrap(),
                )
            })
            .child(space())
            .when(self.show_date, |s| s.child(self.time("抽取时间")))
            .child(
                text(
                    if self.rank.interval() {
                        "间隔抽数"
                    } else {
                        "池内序号"
                    },
                    12.,
                    colors().subtle_text(),
                )
                .text_right()
                .w(self.value_width()),
            )
    }

    fn value(&self, value: usize, pool: &PoolAnalysis, history: &Timeline) -> Div {
        let interval = self.rank.interval();
        let visible = !interval || pool.unknown_ranks == 0;
        let mut cell = row()
            .w(self.value_width())
            .gap(px(6.))
            .justify_end()
            .flex_none();
        if interval && visible {
            let hard = pool.hard_pity as usize;
            let scale = if self.rank == Rank::Mid {
                history.four_scale
            } else if hard > 0 {
                hard
            } else {
                pool.worst_five.unwrap_or_default().max(pool.current_pity)
            };
            let ratio = (value as f32 / scale.max(1) as f32).min(1.);
            let color = if self.rank == Rank::High && hard > 0 {
                if ratio >= 0.8 {
                    colors().error
                } else {
                    colors().success
                }
            } else {
                self.rank.color()
            };
            cell = cell.child(
                div()
                    .flex_1()
                    .h(px(5.))
                    .rounded_full()
                    .bg(rgba(tint(colors().accent, 0x23)))
                    .child(
                        div()
                            .h_full()
                            .w(relative(ratio))
                            .min_w(px(2.))
                            .rounded_full()
                            .bg(rgb(color)),
                    ),
            );
        }
        let number = if visible {
            value.to_string()
        } else {
            "—".into()
        };
        cell.child(num(number, 14., colors().text).min_w(px(25.)).text_right())
    }

    fn record(
        &self,
        app: &Ninix,
        pool: &PoolAnalysis,
        history: &Timeline,
        source: &ninix_core::GachaAccount,
        i: usize,
    ) -> Option<Stateful<Div>> {
        let (name, time, value) = history.entry(source, pool, self.rank, i)?;
        let date = if self.wide {
            time
        } else {
            time.split_whitespace().next().unwrap_or(time)
        };
        let image = if self.rank.interval() {
            app.gacha_view.art.image(name)
        } else {
            None
        };
        Some(
            row()
                .id(i)
                .w_full()
                .h(px(if self.wide { 45. } else { 39. }))
                .gap(px(10.))
                .border_b_1()
                .border_color(rgba(tint(colors().accent, 0x14)))
                .hover(|s| s.bg(rgb(colors().hover)))
                .tooltip(hint(format!("{name}  ·  {time}")))
                .child(portrait(self.rank, image))
                .child(text(name, 13., colors().text).flex_1().min_w_0().truncate())
                .when(self.show_date, |s| {
                    s.child(self.time(date).font_family("Segoe UI"))
                })
                .child(self.value(value, pool, history)),
        )
    }
}

impl Ninix {
    pub(super) fn gacha_cards(
        &self,
        cx: &Cx,
        account: &AccountAnalysis,
        histories: &[Timeline],
        width: f32,
    ) -> Div {
        let mut cards = row()
            .id("gacha-columns")
            .w_full()
            .h_full()
            .min_h_0()
            .gap(px(COLUMN_GAP))
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&self.gacha_view.columns);
        for (index, (pool, history)) in account.pools.iter().zip(histories).enumerate() {
            cards = cards.child(
                glass()
                    .h_full()
                    .w(px(width))
                    .flex_none()
                    .overflow_hidden()
                    .p(px(14.))
                    .gap(px(12.))
                    .child(card_heading(cx, index, pool, history))
                    .child(self.gacha_records(cx, account, index, history, width - 30.)),
            );
        }
        div()
            .w_full()
            .min_h_0()
            .flex_1()
            .overflow_hidden()
            .child(cards)
    }

    pub(super) fn gacha_records(
        &self,
        cx: &Cx,
        account: &AccountAnalysis,
        index: usize,
        history: &Timeline,
        width: f32,
    ) -> Div {
        let pool = &account.pools[index];
        let rank = self
            .gacha_view
            .ranks
            .get(&(self.account, index))
            .copied()
            .unwrap_or_else(|| history.first_rank(pool));
        let hits = history.count(pool, rank);
        let columns = Columns {
            rank,
            wide: width >= 389.,
            show_date: width >= 276.,
        };
        let content = col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(rank_picker(cx, account, index, history, rank, width))
            .child(columns.header(history, pool.unknown_ranks == 0));
        if hits == 0 {
            return content.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap(px(8.))
                    .child(icon("sparkle", 23., colors().muted))
                    .child(subtitle(&format!("暂无{}记录", rank.label(account.game)))),
            );
        }
        // 列表只构建可见行，切换账号、池或稀有度时隔离滚动状态。
        let id = format!("gacha-hits-{}-{index}-{rank:?}-{hits}", self.account);
        let mut list = gpui::uniform_list(
            id,
            hits,
            cx.processor(move |this, range: std::ops::Range<usize>, _, _| {
                let Some(source) = this.gacha_account() else {
                    return Vec::new();
                };
                let Some(history) = this
                    .gacha_view
                    .histories
                    .get(&source.id)
                    .and_then(|all| all.get(index))
                else {
                    return Vec::new();
                };
                let pool = &this.stats[this.account].pools[index];
                range
                    .filter_map(|i| columns.record(this, pool, history, source, i))
                    .collect()
            }),
        )
        .size_full();
        list.style().restrict_scroll_to_axis = Some(true);
        let content = content.child(div().flex_1().min_h_0().overflow_hidden().child(list));
        if self.gacha_view.comparing {
            return content;
        }
        let note = if !rank.interval() {
            "池内序号从本池最早记录起算，包含所有稀有度。"
        } else if pool.unknown_ranks > 0 {
            "部分记录缺少稀有度，无法计算同级间隔。"
        } else {
            "间隔按同稀有度计算，首段从本池最早记录起算。"
        };
        content.child(
            text(note, 12., colors().subtle_text())
                .mt(px(12.))
                .flex_none(),
        )
    }
}
