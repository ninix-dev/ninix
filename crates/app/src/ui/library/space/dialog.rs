use super::*;

fn category(kind: Kind) -> &'static str {
    match kind {
        Kind::Patch => "差分补丁",
        Kind::Chunk => "下载分块",
        Kind::Partial => "续传残留",
    }
}

fn path_line(e: &Entry, i: usize, label: &str, color: u32) -> Div {
    let path = e.root().display().to_string();
    col()
        .gap(px(3.))
        .flex_1()
        .min_w_0()
        .child(
            row()
                .gap(px(10.))
                .child(strong(&e.name, 15., colors().text).min_w_0().truncate())
                .child(space())
                .child(strong(label, 14., color)),
        )
        .child(
            subtitle(&path)
                .whitespace_normal()
                .id(("clean-target", i))
                .tooltip(hint(path)),
        )
}

impl Ninix {
    pub(in crate::ui) fn space_dialog(
        &self,
        window: &mut Window,
        cx: &mut Cx,
    ) -> Option<Stateful<Div>> {
        let s = self.installs.space.as_ref()?;
        let b = s.batch.as_ref()?;
        if !b.focus.is_focused(window) {
            b.focus.focus(window, cx);
        }
        let c = colors();
        let (count, sum) = b.summary(s);
        let mut card = col()
            .w(px(692.))
            .p(px(24.))
            .gap(px(15.))
            .rounded(px(18.))
            .shadow_lg()
            .bg(rgb(c.surface))
            .border_1()
            .border_color(rgb(c.border));
        let mut footer = row().gap(px(10.));
        let mut items = col()
            .gap(px(7.))
            .max_h(px(
                (f32::from(window.viewport_size().height) - 322.).max(125.)
            ))
            .id("space-batch-list")
            .overflow_y_scroll();
        match b.phase {
            Phase::Running => {
                card = card
                    .child(strong("正在清理游戏资源", 21., c.text))
                    .child(subtitle(&format!(
                        "已处理 {} / {count} 份安装，请勿启动游戏或关闭 Ninix。",
                        b.results.len()
                    )))
                    .child(meter("batch-progress", b.results.len(), count, c.primary));
            }
            Phase::Report => {
                let mut done = Total::default();
                let mut failures = 0;
                for (i, result) in &b.results {
                    let e = &s.entries[*i];
                    let item = match result {
                        Ok(n) => {
                            accumulate(&mut done, *n);
                            path_line(
                                e,
                                *i,
                                &format!("已清理 {} 个文件    {}", n.count, size(n.bytes)),
                                c.success,
                            )
                        }
                        Err(err) => {
                            failures += 1;
                            path_line(e, *i, "未完成", c.error)
                                .child(text(err, 13., c.warning).whitespace_normal())
                        }
                    };
                    items = items.child(
                        row()
                            .flex_none()
                            .p(px(12.))
                            .rounded(px(10.))
                            .bg(rgb(c.background))
                            .child(item),
                    );
                }
                card = card
                    .child(strong("清理结果", 21., c.text))
                    .child(subtitle(&format!(
                        "已完成 {} 份安装，共清理 {} 个文件，合计 {}。",
                        count - failures,
                        done.count,
                        size(done.bytes)
                    )))
                    .child(items)
                    .child(footer.child(space()).child(button(
                        cx,
                        event(Event::Back),
                        "",
                        "完成",
                        true,
                    )));
            }
            Phase::Choose | Phase::Review => {
                let review = matches!(b.phase, Phase::Review);
                card = card.child(strong(
                    if review {
                        "确认清理游戏资源"
                    } else {
                        "选择清理范围"
                    },
                    21.,
                    c.text,
                ));
                let mut categories = row().gap(px(10.));
                for kind in KINDS {
                    let mut group = Total::default();
                    for &(i, selected) in &b.rows {
                        if selected && let Some(plan) = &s.entries[i].cache {
                            accumulate(&mut group, plan.group(kind));
                        }
                    }
                    let on = b.kinds[kind as usize];
                    let name = format!("{}  {}", category(kind), size(group.bytes));
                    if review {
                        if on && group.count != 0 {
                            categories = categories.child(strong(name, 14., c.primary));
                        }
                    } else {
                        categories =
                            categories.child(chip(cx, event(Event::Toggle(kind)), name, on));
                    }
                }
                for &(i, on) in &b.rows {
                    let e = &s.entries[i];
                    let total = e.total(b.kinds);
                    if review && (!on || total.count == 0) {
                        continue;
                    }
                    let line = path_line(
                        e,
                        i,
                        &format!("{} 个文件    {}", total.count, size(total.bytes)),
                        if on { c.primary } else { c.subtle_text() },
                    );
                    items = if review {
                        items.child(
                            row()
                                .flex_none()
                                .p(px(12.))
                                .rounded(px(10.))
                                .bg(rgb(c.background))
                                .child(line),
                        )
                    } else {
                        items.child(
                            press(cx, event(Event::Select(i)))
                                .p(px(12.))
                                .gap(px(12.))
                                .rounded(px(10.))
                                .bg(if on {
                                    rgba(tint(c.primary, 0x1c))
                                } else {
                                    rgb(c.background)
                                })
                                .child(
                                    row()
                                        .size(px(18.))
                                        .justify_center()
                                        .rounded(px(5.))
                                        .border_1()
                                        .border_color(rgb(if on { c.primary } else { c.border }))
                                        .when(on, |r| {
                                            r.bg(rgb(c.primary)).child(icon(
                                                "check",
                                                14.,
                                                c.on_primary(),
                                            ))
                                        }),
                                )
                                .child(line),
                        )
                    };
                }
                card = card.child(categories).child(items).child(subtitle(if review {
                    "确认后将永久删除所选缓存。会逐份复查安装，跳过已变化或正在使用的目录。"
                } else {
                    "仅列出有可清理缓存的安装。选择类别和安装目录，保留有效预下载、语音包和截图。"
                }).whitespace_normal());
                footer = footer
                    .child(text(
                        format!(
                            "{count} 份安装    ·    {} 个文件    ·    预计可释放",
                            sum.count
                        ),
                        14.,
                        c.subtle_text(),
                    ))
                    .child(num(size(sum.bytes), 18., c.primary))
                    .child(space())
                    .child(button(
                        cx,
                        event(Event::Back),
                        "",
                        if review { "返回" } else { "取消" },
                        false,
                    ));
                if review {
                    footer = footer.child(
                        button(cx, event(Event::Confirm), "trash", "确认清理", false)
                            .bg(rgba(tint(c.error, 0x36))),
                    );
                } else if count > 0 {
                    footer = footer.child(button(cx, event(Event::Review), "", "核对清单", true));
                }
                card = card.child(footer);
            }
        }
        Some(
            layer()
                .id("space-batch")
                .occlude()
                .flex()
                .justify_center()
                .items_center()
                .track_focus(&b.focus)
                .on_key_down(cx.listener(|app, key: &KeyDownEvent, _, cx| {
                    cx.stop_propagation();
                    if key.keystroke.key == "escape" {
                        app.dispatch(event(Event::Back), cx);
                    }
                }))
                .child(layer().bg(rgba(0x0507159c)))
                .child(motion::enter(card, "space-batch-in", 10., 160)),
        )
    }
}
