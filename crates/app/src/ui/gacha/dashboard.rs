//! 左侧切换卡池，中间显示当前池的保底和分布，右侧浏览记录。
use super::*;
use gpui::{PathBuilder, canvas, point};

fn account_summary(account: &AccountAnalysis, compact: bool) -> Div {
    let (high, mid) = ranks(account.game);
    let size = if compact { 17. } else { 21. };
    let known = account.unknown_ranks == 0;
    glass()
        .flex_none()
        .overflow_hidden()
        .p(px(if compact { 12. } else { 18. }))
        .gap(px(if compact { 8. } else { 14. }))
        .bg(fade(
            128.,
            tint(colors().selection, 0xf5),
            tint(colors().surface, 0x95),
        ))
        .child(
            stars()
                .absolute()
                .right(px(if compact { -47. } else { -28. }))
                .top(px(3.))
                .w(px(168.))
                .h(px(62.))
                .opacity(if compact { 0.40 } else { 0.64 }),
        )
        .child(col().child(subtitle("账号总抽数")).child(num(
            account.total_pulls.to_string(),
            if compact { 30. } else { 39. },
            colors().text,
        )))
        .child(
            row()
                .child(block(
                    high,
                    account.five_stars.to_string(),
                    colors().warning,
                    size,
                ))
                .child(block(
                    mid,
                    account.four_stars.to_string(),
                    colors().primary,
                    size,
                ))
                .child(block(
                    &format!("{high}平均"),
                    average(account.average_five.filter(|_| known)),
                    colors().secondary,
                    size,
                )),
        )
        .when(!known, |s| {
            s.child(text(
                format!("{} 抽缺少稀有度", account.unknown_ranks),
                12.,
                colors().warning,
            ))
        })
}

impl Ninix {
    fn pool_picker(&self, cx: &Cx, account: &AccountAnalysis, compact: bool) -> Div {
        let mut pools = col()
            .id("gacha-pools")
            .flex_1()
            .min_h_0()
            .gap(px(4.))
            .track_scroll(&self.gacha_view.pools)
            .overflow_y_scroll();
        for (i, pool) in account.pools.iter().enumerate() {
            let active = self.pool == i;
            let note = if pool.unknown_ranks != 0 {
                "稀有度缺失".into()
            } else {
                format!("已垫 {} 抽", pool.current_pity)
            };
            let color = if active {
                colors().primary
            } else {
                colors().subtle_text()
            };
            pools = pools.child(
                press(cx, Action::Gacha(Event::Details(i)))
                    .flex_col()
                    .items_start()
                    .gap(px(6.))
                    .p(px(if compact { 9. } else { 12. }))
                    .rounded(px(11.))
                    .border_1()
                    .border_color(rgba(tint(colors().primary, if active { 0x80 } else { 0 })))
                    .when(active, |s| s.bg(rgba(tint(colors().primary, 0x21))))
                    .hover(|s| s.bg(rgba(tint(colors().primary, 0x30))))
                    .child(
                        row()
                            .w_full()
                            .gap(px(5.))
                            .child(
                                strong(&pool.label, if compact { 14. } else { 15. }, colors().text)
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(icon("chevron-right", 15., color)),
                    )
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .child(text(format!("{} 抽", pool.total_pulls), 13., color))
                            .child(text(note, 12., colors().subtle_text())),
                    ),
            );
        }
        glass()
            .p(px(8.))
            .gap(px(6.))
            .flex_1()
            .min_h_0()
            .child(
                row()
                    .flex_none()
                    .px(px(10.))
                    .h(px(31.))
                    .gap(px(8.))
                    .child(strong("卡池", 15., colors().text))
                    .child(num(
                        account.pools.len().to_string(),
                        14.,
                        colors().subtle_text(),
                    )),
            )
            .child(pools)
    }

    pub(super) fn gacha_dashboard(
        &self,
        cx: &Cx,
        account: &AccountAnalysis,
        history: &Timeline,
        width: f32,
        height: f32,
    ) -> Div {
        let pool = &account.pools[self.pool];
        let compact = width < 1000. || height < 550.;
        let left = (width * 0.22).clamp(194., 282.);
        let middle = (width * 0.36).clamp(296., 470.);
        let pad = if compact { 12. } else { 18. };
        let list_width = width - left - middle - 2. * (COLUMN_GAP + pad) - 2.;
        let high = ranks(account.game).0;
        let side = col()
            .w(px(left))
            .gap(px(COLUMN_GAP))
            .flex_none()
            .child(account_summary(account, compact))
            .child(self.pool_picker(cx, account, compact));
        let analysis = col()
            .w(px(middle))
            .flex_none()
            .gap(px(COLUMN_GAP))
            .child(pity_panel(cx, account.game, pool, compact))
            .child(distribution(pool, high, compact));
        let records = glass()
            .flex_1()
            .min_w_0()
            .p(px(pad))
            .gap(px(12.))
            .child(
                row()
                    .gap(px(8.))
                    .flex_none()
                    .child(strong("抽取记录", 17., colors().text).flex_none())
                    .child(space())
                    .child(
                        text(&history.period, 12., colors().subtle_text())
                            .font_family("Segoe UI")
                            .min_w_0()
                            .truncate(),
                    ),
            )
            .child(self.gacha_records(cx, account, self.pool, history, list_width));
        div()
            .flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap(px(COLUMN_GAP))
            .child(side)
            .child(analysis)
            .child(records)
    }
}

// 圆弧的终点代表保底上限。无适用规则或垫抽异常时不绘制进度。
fn pity_dial(pool: &PoolAnalysis, compact: bool) -> Div {
    let side = if compact { 88. } else { 118. };
    let ratio = pool.current_pity as f32 / pool.hard_pity.max(1) as f32;
    let arc = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let center = bounds.center();
            let r = bounds.size.width / 2. - px(5.);
            let at = |t: f32| {
                let (sin, cos) = ((t - 0.5) * 1.6 * std::f32::consts::PI).sin_cos();
                point(center.x + r * sin, center.y - r * cos)
            };
            for (part, color) in [
                (1., rgba(tint(colors().accent, 0x30))),
                (ratio, rgb(colors().primary)),
            ] {
                if part == 0. {
                    continue;
                }
                let mut path = PathBuilder::stroke(px(8.));
                path.move_to(at(0.));
                path.arc_to(point(r, r), px(0.), part > 0.625, true, at(part));
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    );
    col()
        .relative()
        .size(px(side))
        .flex_none()
        .items_center()
        .justify_center()
        .child(layer().child(arc.size_full()))
        .child(num(
            pool.current_pity.to_string(),
            if compact { 26. } else { 35. },
            colors().text,
        ))
        .child(text(
            format!("/ {} 抽", pool.hard_pity),
            12.,
            colors().subtle_text(),
        ))
}

fn pity_panel(cx: &Cx, game: GameId, pool: &PoolAnalysis, compact: bool) -> Div {
    let high = ranks(game).0;
    let size = if compact { 19. } else { 23. };
    let mut panel = glass()
        .flex_none()
        .p(px(if compact { 12. } else { 18. }))
        .gap(px(if compact { 9. } else { 15. }))
        .child(
            row()
                .gap(px(8.))
                .child(icon("sparkles", 19., colors().primary))
                .child(
                    strong(&pool.label, 17., colors().text)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(num(pool.total_pulls.to_string(), 17., colors().text))
                .child(subtitle("抽")),
        );
    let center = row()
        .gap(px(if compact { 14. } else { 24. }))
        .justify_center()
        .h(px(if compact { 88. } else { 118. }));
    if let Some(left) = remaining(pool) {
        let target = rules::rule_for(game, &pool.pool).is_some_and(|r| r.targetable);
        panel = panel.child(
            center.child(pity_dial(pool, compact)).child(
                col()
                    .gap(px(if compact { 3. } else { 7. }))
                    .child(subtitle(&format!("{high}垫抽")))
                    .child(
                        row()
                            .gap(px(5.))
                            .child(strong("最多再", 14., colors().text))
                            .child(num(left.to_string(), size + 3., colors().primary))
                            .child(strong(format!("抽出{high}"), 14., colors().text)),
                    )
                    .when(target, |s| {
                        s.child(
                            button(
                                cx,
                                Action::PlanFromPool,
                                "arrow-right",
                                "带入保底规划",
                                false,
                            )
                            .h(px(29.))
                            .bg(rgba(tint(colors().primary, 0x25))),
                        )
                    }),
            ),
        );
    } else {
        let note = if pool.unknown_ranks > 0 {
            format!("有 {} 抽缺少稀有度，无法推算保底", pool.unknown_ranks)
        } else if pool.hard_pity == 0 {
            format!("该卡池没有适用的{high}保底规则")
        } else {
            "垫抽已达保底上限，请核对记录".into()
        };
        panel = panel.child(
            center.child(
                col()
                    .items_center()
                    .gap(px(8.))
                    .child(icon("info", 22., colors().warning))
                    .child(subtitle(&note)),
            ),
        );
    }
    let known = pool.unknown_ranks == 0;
    let count = |n: Option<usize>| {
        n.filter(|_| known)
            .map_or_else(|| "—".into(), |n| n.to_string())
    };
    panel.child(divider()).child(
        row()
            .child(block(
                &format!("{high}平均"),
                average(pool.average_five.filter(|_| known)),
                colors().text,
                size,
            ))
            .child(block(
                "最少抽数",
                count(pool.best_five),
                colors().text,
                size,
            ))
            .child(block(
                "最多抽数",
                count(pool.worst_five),
                colors().text,
                size,
            )),
    )
}

fn distribution(pool: &PoolAnalysis, high: &str, compact: bool) -> Div {
    let max = pool
        .buckets
        .iter()
        .map(|b| b.count)
        .max()
        .unwrap_or_default();
    let panel = glass()
        .flex_1()
        .min_h_0()
        .p(px(if compact { 12. } else { 18. }))
        .gap(px(9.))
        .child(
            row()
                .gap(px(7.))
                .flex_none()
                .child(icon("chart-column", 18., colors().primary))
                .child(strong(format!("{high}出货分布"), 16., colors().text))
                .child(space())
                .child(subtitle(&format!("共 {} 次", pool.five_stars))),
        );
    if max == 0 || pool.unknown_ranks > 0 {
        return panel.child(row().justify_center().flex_1().child(subtitle(
            if pool.unknown_ranks > 0 {
                "稀有度不全，无法统计间隔"
            } else {
                "暂无出货记录"
            },
        )));
    }
    let mut chart = row()
        .flex_1()
        .min_h_0()
        .gap(px(if compact { 0. } else { 2. }));
    for (index, bucket) in pool.buckets.iter().enumerate() {
        let count = bucket.count;
        let color = if count > 0 {
            colors().text
        } else {
            colors().muted
        };
        let ratio = count as f32 / max as f32;
        chart = chart.child(
            col()
                .id(("bucket", index))
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .tooltip(hint(format!("{} 抽 · {count} 次", bucket.label)))
                .child(
                    col()
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .mt(px(19.))
                        .justify_end()
                        .items_center()
                        .child(num(count.to_string(), 13., color).flex_none())
                        .child(
                            div()
                                .flex_none()
                                .w(relative(0.70))
                                .max_w(px(42.))
                                .h(relative(ratio))
                                .min_h(px(3.))
                                .rounded(px(5.))
                                .bg(if count == 0 {
                                    rgba(tint(colors().accent, 0x28)).into()
                                } else {
                                    fade(
                                        180.,
                                        tint(colors().secondary, 0xeb),
                                        tint(colors().primary, 0xe0),
                                    )
                                }),
                        ),
                )
                .child(
                    text(
                        &bucket.label,
                        if compact { 10. } else { 11. },
                        colors().subtle_text(),
                    )
                    .font_family("Segoe UI")
                    .whitespace_nowrap()
                    .mt(px(5.))
                    .flex_none(),
                ),
        );
    }
    panel.child(chart)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ninix_core::{analysis, uigf};

    #[test]
    fn only_show_remaining_pulls_for_reliable_pity() {
        let accounts = uigf::parse_str(include_str!("../../../../../samples/demo.json")).unwrap();
        let stats =
            analysis::analyze_account(accounts.iter().find(|a| a.game == GameId::Genshin).unwrap());
        let mut pool = stats.pools[0].clone();
        assert_eq!(remaining(&pool), Some(57));
        pool.unknown_ranks = 1;
        assert_eq!(remaining(&pool), None);
        pool.unknown_ranks = 0;
        pool.current_pity = 90;
        assert_eq!(remaining(&pool), None);
        pool.current_pity = 0;
        pool.hard_pity = 0;
        assert_eq!(remaining(&pool), None);
    }
}
