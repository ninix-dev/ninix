use super::*;

fn drive_card(cx: &Cx, disk: Volume, summary: &Summary, active: bool) -> Stateful<Div> {
    let c = colors();
    let used = disk.total - disk.free;
    let percent = used as f64 / disk.total as f64;
    let color = if percent >= 0.9 { c.warning } else { c.primary };
    let bar = div()
        .h(px(8.))
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(c.border))
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(rgb(color))
                .w(relative(percent as f32)),
        );
    press(cx, event(Event::Drive(Some(disk.drive))))
        .flex_1()
        .min_w_0()
        .p(px(15.))
        .rounded(px(R))
        .border_1()
        .border_color(rgb(if active { c.primary } else { c.border }))
        .bg(if active {
            rgba(tint(c.primary, 0x21))
        } else {
            rgba(tint(c.surface, 0xbe))
        })
        .hover(|s| s.border_color(rgb(c.primary)))
        .child(
            col()
                .flex_1()
                .gap(px(10.))
                .child(
                    row()
                        .gap(px(9.))
                        .child(num(format!("{}:", disk.drive), 22., c.text))
                        .child(subtitle(&format!("{} 份安装", summary.count)))
                        .child(space())
                        .child(strong(format!("已用 {:.0}%", percent * 100.), 13., color)),
                )
                .child(bar)
                .child(
                    row()
                        .child(text(format!("可用 {}", size(disk.free)), 13., c.text))
                        .child(space())
                        .child(subtitle(&format!("共 {}", size(disk.total)))),
                )
                .child(
                    row()
                        .child(text(
                            format!("游戏 {}", size(summary.bytes)),
                            13.,
                            c.subtle_text(),
                        ))
                        .child(space())
                        .child(text(
                            format!("可清理 {}", size(summary.cleanup.bytes)),
                            13.,
                            c.success,
                        )),
                ),
        )
        .tooltip(hint(if active {
            "显示全部磁盘"
        } else {
            "只显示此磁盘上的安装"
        }))
}

fn breakdown(u: Usage) -> Div {
    let c = colors();
    let mut line = row().gap(px(16.));
    for (label, n, color) in [
        ("游戏及其他", u.game, c.primary),
        ("语音包", u.voice, c.secondary),
        ("下载缓存", u.cache, c.warning),
        ("截图相册", u.photos, c.success),
    ] {
        line = line.child(
            row()
                .gap(px(6.))
                .child(div().size(px(7.)).rounded_full().bg(rgb(color)))
                .child(subtitle(label))
                .child(num(size(n), 14., c.text)),
        );
    }
    line
}

impl Entry {
    fn card(&self, i: usize, app: &Ninix, cx: &Cx) -> Div {
        let c = colors();
        let path = self.root().display().to_string();
        let supported = Product::from_exe(&self.exe);
        let mut head = row()
            .gap(px(12.))
            .child(app.game_icon(&self.name, 42.))
            .child(
                col()
                    .gap(px(2.))
                    .min_w_0()
                    .flex_1()
                    .child(
                        row()
                            .gap(px(9.))
                            .child(strong(&self.name, 17., c.text).min_w_0().truncate())
                            .when_some(app.installs.label(&self.exe), |s, region| {
                                s.child(text(region, 12., c.primary))
                            }),
                    )
                    .child(
                        subtitle(&path)
                            .truncate()
                            .id(("space-path", i))
                            .tooltip(hint(path)),
                    ),
            );
        if let Some(usage) = self.usage {
            head = head.child(num(size(usage.total()), 19., c.text)).child(
                button(
                    cx,
                    event(Event::Manage(i)),
                    "",
                    if self.pending {
                        "继续迁移"
                    } else {
                        "迁移"
                    },
                    false,
                )
                .tooltip(hint("打开存储管理，核对安装目录和迁移位置")),
            );
            if self.note.is_none() {
                if supported.is_some_and(|p| p.manages_voice()) {
                    head = head.child(
                        button(cx, event(Event::Voices(i)), "", "语音包", false)
                            .tooltip(hint("管理此安装的语音包")),
                    );
                }
                if self.total([true; 3]).count > 0 {
                    head = head.child(button(
                        cx,
                        event(Event::Preview(Some(i))),
                        "",
                        "清理",
                        false,
                    ));
                }
                if crate::store::uninstall::supported(&self.exe) {
                    head = head.child(
                        small(cx, event(Event::Uninstall(i)), "trash").tooltip(hint("卸载游戏")),
                    );
                }
            }
        } else {
            head = head.child(subtitle("未统计"));
        }
        let mut card = panel().p(px(16.)).gap(px(11.)).child(head);
        if let Some(u) = self.usage {
            let clean = self.total([true; 3]);
            let mut detail = breakdown(u).child(space());
            if clean.count > 0 {
                detail = detail.child(strong(
                    format!("可清理 {}", size(clean.bytes)),
                    13.,
                    c.success,
                ));
            } else if self.cache.as_ref().is_some_and(|p| p.protected_preload) {
                detail = detail.child(subtitle("已保留预下载"));
            }
            card = card.child(detail);
        }
        if let Some(note) = &self.note {
            card = card.child(
                text(note, 13., c.warning)
                    .truncate()
                    .id(("space-status", i))
                    .tooltip(hint(note)),
            );
        }
        card
    }
}

impl Space {
    pub(in crate::ui::library) fn view(&self, app: &Ninix, cx: &Cx, width: f32) -> Div {
        let c = colors();
        let scope = self.summary(self.filter);
        let heading = self
            .filter
            .map_or_else(|| "全部磁盘".to_owned(), |d| format!("{d} 盘"));
        let desc = match self.progress {
            Some((n, total)) => format!("正在统计游戏目录    {n} / {total}"),
            None => format!(
                "{heading}    ·    {} 份安装    ·    游戏占用 {}    ·    可清理 {}",
                scope.count,
                size(scope.bytes),
                size(scope.cleanup.bytes)
            ),
        };
        let mut header = row()
            .gap(px(10.))
            .child(title("存储空间", desc))
            .child(space())
            .child(button(cx, event(Event::Close), "", "返回游戏库", false))
            .child(
                small(cx, event(Event::Refresh), "refresh-cw").tooltip(hint("重新统计磁盘占用")),
            );
        if self.progress.is_none() && scope.cleanup.count > 0 {
            header = header.child(button(
                cx,
                event(Event::Preview(None)),
                "",
                "批量清理",
                true,
            ));
        }
        let mut content = page().gap(px(12.)).child(header);
        let columns = if width >= 1000. { 3 } else { 2 };
        for disks in self.drives.chunks(columns) {
            let mut cards = row().gap(px(12.));
            for &disk in disks {
                cards = cards.child(drive_card(
                    cx,
                    disk,
                    &self.summary(Some(disk.drive)),
                    self.filter == Some(disk.drive),
                ));
            }
            if self.drives.len() > columns {
                for _ in disks.len()..columns {
                    cards = cards.child(space());
                }
            }
            content = content.child(cards);
        }
        if let Some((done, total)) = self.progress {
            return content.child(
                panel()
                    .child(subtitle("正在核对游戏、语音包、下载缓存和截图占用…"))
                    .child(meter("space-progress", done, total, c.primary)),
            );
        }
        let mut label = row()
            .gap(px(12.))
            .child(strong(format!("安装列表  ·  {}", scope.count), 16., c.text))
            .child(subtitle("按占用从大到小"))
            .child(space());
        if scope.scanned < scope.count {
            label = label.child(text(
                format!("{} 份未计入占用", scope.count - scope.scanned),
                13.,
                c.warning,
            ));
        }
        label = if self.filter.is_some() {
            label.child(button(cx, event(Event::Drive(None)), "", "全部磁盘", false))
        } else {
            label.child(subtitle("点击磁盘可筛选安装"))
        };
        content = content.child(label.mt(px(4.)));
        if scope.count == 0 {
            return content.child(panel().items_center().child(subtitle(
                if self.filter.is_some() {
                    "此磁盘上没有已添加的游戏"
                } else {
                    "游戏库为空，添加游戏后可在这里查看占用"
                },
            )));
        }
        for (i, entry) in self.visible(self.filter) {
            content = content.child(entry.card(i, app, cx));
        }
        content
    }
}
