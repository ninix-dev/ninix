use super::*;

fn counter(cx: &Cx, kind: Counter, label: &str, value: u32, steps: &[i32]) -> Div {
    let mut bar = row()
        .gap(px(6.))
        .child(strong(label, 14., colors().text))
        .child(space());
    for &by in steps {
        if by == 0 {
            bar = bar.child(
                num(value.to_string(), 22., colors().text)
                    .w(px(64.))
                    .text_center(),
            );
        } else {
            bar = bar.child(
                press(cx, Action::Adjust(kind, by))
                    .min_w(px(32.))
                    .px(px(7.))
                    .h(px(33.))
                    .rounded(px(10.))
                    .bg(rgb(colors().hover))
                    .hover(|s| s.bg(rgba(tint(colors().primary, 0x38))))
                    .child(num(format!("{by:+}"), 13., colors().subtle_text())),
            );
        }
    }
    bar
}

fn result(label: &str, value: u32, unit: &str, fg: u32) -> Div {
    row()
        .justify_between()
        .child(subtitle(label))
        .child(strong(format!("{value} {unit}"), 17., fg))
}

impl Ninix {
    pub(super) fn tools(&self, cx: &Cx) -> Div {
        let input = &self.plan;
        let Ok(plan) = toolbox::plan(input) else {
            return page().child(subtitle("当前卡池暂无规划规则。"));
        };
        let Some(rule) = rules::rule_for(input.game, &input.pool_code) else {
            return page();
        };
        let (high, _) = ranks(input.game);
        let mut games = row().gap(px(8.)).flex_wrap();
        for game in GameId::ALL {
            games = games.child(chip(
                cx,
                Action::Game(game),
                game.title(),
                input.game == game,
            ));
        }
        let mut pools = row().gap(px(8.)).flex_wrap();
        for r in rules::targetable_pools(input.game) {
            pools = pools.child(chip(
                cx,
                Action::Banner(r.code),
                r.label,
                r.code == input.pool_code,
            ));
        }
        let mut form = panel()
            .flex_1()
            .min_w_0()
            .gap(px(18.))
            .child(heading("sliders-horizontal", "保底规划", colors().primary))
            .child(games)
            .child(pools)
            .child(divider())
            .child(counter(
                cx,
                Counter::Pity,
                "当前垫抽",
                input.current_pity,
                &[-10, -1, 0, 1, 10],
            ))
            .child(counter(
                cx,
                Counter::Budget,
                "已有抽数",
                input.pulls_available,
                &[-100, -10, -1, 0, 1, 10, 100],
            ))
            .child(counter(
                cx,
                Counter::Copies,
                "目标份数",
                input.target_copies,
                &[-1, 0, 1],
            ));
        let fate = input.game == GameId::Genshin && matches!(rule.code, "302" | "500");
        if rule.has_featured_guarantee {
            let label = if fate {
                "已满命定值".into()
            } else {
                format!("下一个{high}必出目标")
            };
            form = form.child(
                row()
                    .justify_between()
                    .child(strong(label, 14., colors().text))
                    .child(chip(
                        cx,
                        Action::Guarantee,
                        if input.guaranteed {
                            "已开启"
                        } else {
                            "未开启"
                        },
                        input.guaranteed,
                    )),
            );
        }
        let note = if fate {
            "仅计算同一期、同一定轨目标。换期或更改定轨后，请重新确认命定值。"
        } else if rule.has_featured_guarantee {
            "按最坏情况计算，每次未抽到目标后，下一个最高稀有度必出该目标。"
        } else {
            "按已选定目标计算，每次达到最高稀有度时必出目标。"
        };
        form = form.child(text(note, 13., colors().subtle_text()));
        let summary = panel()
            .w(relative(0.38))
            .gap(px(18.))
            .child(heading("wand-sparkles", "预算结果", colors().warning))
            .child(
                col()
                    .gap(px(5.))
                    .child(subtitle(&format!(
                        "获得 {} 份目标最多需要",
                        input.target_copies
                    )))
                    .child(
                        row()
                            .gap(px(10.))
                            .child(num(plan.target_cost.to_string(), 44., colors().text))
                            .child(strong("抽", 17., colors().subtle_text())),
                    ),
            )
            .child(meter(
                "budget",
                input.pulls_available as usize,
                plan.target_cost as usize,
                colors().primary,
            ))
            .child(
                row()
                    .justify_between()
                    .child(subtitle(&format!("已备 {} 抽", input.pulls_available)))
                    .child(strong(
                        if plan.shortfall == 0 {
                            "预算充足".into()
                        } else {
                            format!("还差 {} 抽", plan.shortfall)
                        },
                        16.,
                        colors().primary,
                    )),
            )
            .child(divider())
            .child(result(
                &format!("距下一个{high}最多"),
                plan.pulls_to_next_five,
                "抽",
                colors().text,
            ))
            .child(result(
                "首份目标最多需要",
                plan.first_copy_cost,
                "抽",
                colors().text,
            ))
            .child(result(
                "当前预算至少可得",
                plan.guaranteed_copies,
                "份",
                colors().warning,
            ))
            .child(text(
                format!(
                    "每 {} 抽内至少一个{high}。结果仅按硬保底计算，未计入概率提升。",
                    plan.hard_pity
                ),
                13.,
                colors().subtle_text(),
            ));
        page()
            .child(
                row()
                    .justify_between()
                    .child(title(
                        "离线工具箱",
                        "手动设置预算，或从抽卡分析带入垫抽数。本次计划仅在当前会话保留。",
                    ))
                    .child(button(
                        cx,
                        Action::ResetPlan,
                        "refresh-cw",
                        "重置计划",
                        false,
                    )),
            )
            .child(div().flex().gap(px(18.)).child(form).child(summary))
    }
}
