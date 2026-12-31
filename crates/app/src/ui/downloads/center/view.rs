use super::*;
use crate::ui::game_settings::size;

impl Report {
    fn description(&self, preload: bool) -> (String, String, u32) {
        let c = colors();
        let i = &self.info;
        let version = format!("当前 {}", i.local);
        match self.operation(preload) {
            Some(Op::Update) => (
                if i.resume {
                    "继续更新"
                } else {
                    "可更新"
                }
                .into(),
                format!("{} → {}", i.local, i.latest),
                c.primary,
            ),
            Some(Op::Plugin) => {
                let plugin = self.plugin.as_ref().unwrap();
                (
                    "插件更新".into(),
                    format!("{} 个插件 · {}", plugin.plugins.len(), size(plugin.bytes)),
                    c.primary,
                )
            }
            Some(Op::Hot) => ("热更新".into(), version, c.primary),
            Some(Op::Pre) => (
                "可预下载".into(),
                format!("{} → {} · {}", i.local, i.pre, size(i.bytes)),
                c.primary,
            ),
            _ if preload => (
                "已预下载".into(),
                format!("{} → {}", i.local, i.pre),
                c.success,
            ),
            _ if self.warning.is_some() => (
                "检查不完整".into(),
                self.warning.clone().unwrap(),
                c.warning,
            ),
            _ => {
                let extra = if i.pre.is_empty() {
                    String::new()
                } else if i.cached {
                    " · 已预下载".to_owned()
                } else {
                    " · 可预下载".to_owned()
                };
                ("已是最新".into(), format!("{version}{extra}"), c.success)
            }
        }
    }
}

impl Entry {
    fn show(&self, preload: bool) -> bool {
        !preload
            || matches!(&self.status, Status::Checked(r) if r.info.local == r.info.latest && !r.info.pre.is_empty())
    }

    fn render(&self, app: &Ninix, cx: &Cx, index: usize, preload: bool) -> Stateful<Div> {
        let c = colors();
        let available = self.available(preload);
        let checked = self.chosen(preload);
        let path = install_root(&self.exe)
            .unwrap_or(&self.exe)
            .display()
            .to_string();
        let (label, detail, color) = match &self.status {
            Status::Enqueued => ("已加入队列".into(), String::new(), c.success),
            Status::Waiting => ("待检查".into(), String::new(), c.muted),
            Status::Checking(_) => ("正在检查…".into(), String::new(), c.primary),
            Status::Skipped(reason) => ("已跳过".into(), reason.clone(), c.muted),
            Status::Rejected(reason) => ("未加入队列".into(), reason.clone(), c.warning),
            Status::Failed(reason) => ("检查失败".into(), reason.clone(), c.warning),
            Status::Checked(report) => report.description(preload),
        };
        let server = match &self.status {
            Status::Checked(report) => Some(report.job.server_label(report.job.global)),
            _ => app.installs.label(&self.exe),
        };
        let mark = row()
            .flex_none()
            .w(px(22.))
            .justify_center()
            .when(available, |s| {
                s.child(
                    row()
                        .justify_center()
                        .size(px(18.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(if checked { c.primary } else { c.muted }))
                        .when(checked, |s| {
                            s.bg(rgb(c.primary))
                                .child(icon("check", 14., c.on_primary()))
                        }),
                )
            });
        row()
            .id(("update-entry", index))
            .w_full()
            .flex_none()
            .h(px(76.))
            .gap(px(12.))
            .px(px(14.))
            .rounded(px(12.))
            .border_1()
            .border_color(rgba(if checked {
                tint(c.primary, 0x60)
            } else {
                0xffffff10
            }))
            .bg(rgba(if checked {
                tint(c.primary, 0x16)
            } else {
                0xffffff0a
            }))
            .when(available, |s| {
                s.cursor_pointer()
                    .hover(|s| s.bg(rgba(tint(c.primary, 0x25))))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.dispatch(action(Event::ToggleUpdate(index)), cx)
                    }))
            })
            .child(mark)
            .child(app.game_icon(&self.name, 40.))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(5.))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(strong(&self.name, 15., c.text).min_w_0().truncate())
                            .when_some(server, |s, label| {
                                s.child(
                                    text(label, 12., c.muted)
                                        .rounded(px(5.))
                                        .px(px(6.))
                                        .bg(rgba(0xffffff12)),
                                )
                            }),
                    )
                    .child(
                        text(&path, 12., c.muted)
                            .truncate()
                            .id(("update-path", index))
                            .tooltip(hint(path)),
                    ),
            )
            .child(
                col()
                    .items_end()
                    .gap(px(5.))
                    .max_w(px(312.))
                    .child(strong(label, 14., color))
                    .when(!detail.is_empty(), |s| {
                        s.child(
                            text(&detail, 13., c.muted)
                                .truncate()
                                .id(("update-note", index))
                                .tooltip(hint(detail)),
                        )
                    }),
            )
    }
}

impl Center {
    pub(in crate::ui::downloads) fn view(&self, app: &Ninix, cx: &Cx, height: f32) -> Div {
        let c = colors();
        let pending = self.pending();
        let total = self.rows.len();
        let available = self.available(self.preload);
        let selected = self.selected();
        let offline = app.media.offline();
        let enabled = !offline && pending == 0 && selected > 0;
        let skipped = self
            .rows
            .iter()
            .filter(|e| matches!(e.status, Status::Skipped(_)))
            .count();
        let failed = self
            .rows
            .iter()
            .filter(|e| matches!(e.status, Status::Failed(_) | Status::Rejected(_)))
            .count();
        let mut summary = if pending > 0 {
            format!("正在检查  {} / {total}", total - pending)
        } else {
            format!("{total} 份安装")
        };
        if skipped > 0 && !offline {
            summary.push_str(&format!(" · 跳过 {skipped}"));
        }
        if failed > 0 {
            summary.push_str(&format!(" · 失败 {failed}"));
        }
        let header = row()
            .h(px(36.))
            .gap(px(12.))
            .child(heading("refresh-cw", "游戏更新中心", c.primary))
            .child(subtitle(&summary))
            .child(space())
            .child(button(
                cx,
                action(Event::List),
                "download",
                "下载管理",
                false,
            ))
            .child(small(cx, action(Event::Close), "x").tooltip(hint("关闭")));
        let tabs = row()
            .h(px(36.))
            .gap(px(8.))
            .child(chip(
                cx,
                action(Event::UpdateTab(false)),
                format!("游戏更新  {}", self.available(false)),
                !self.preload,
            ))
            .child(chip(
                cx,
                action(Event::UpdateTab(true)),
                format!("预下载  {}", self.available(true)),
                self.preload,
            ))
            .child(space())
            .when(!offline && total > 0, |s| {
                s.child(if pending > 0 {
                    button(cx, action(Event::StopCheck), "pause", "停止检查", false)
                } else {
                    button(cx, action(Event::Center), "refresh-cw", "重新检查", false)
                })
            });
        let mut rows = col()
            .id(("game-update-rows", self.preload as usize))
            .h(px((height - 290.).clamp(100., 354.)))
            .gap(px(10.))
            .overflow_y_scroll();
        if !self.rows.iter().any(|r| r.show(self.preload)) || offline {
            let note = if offline {
                "当前仅用缓存，请先在设置中恢复联网。"
            } else if total == 0 {
                "游戏库中还没有游戏，请先添加本机安装。"
            } else if pending > 0 {
                "正在检查预下载资源…"
            } else {
                "暂无可预下载的版本"
            };
            rows = rows
                .justify_center()
                .items_center()
                .child(icon("download", 32., c.muted))
                .child(subtitle(note));
        } else {
            let mut visible = self
                .rows
                .iter()
                .enumerate()
                .filter(|(_, row)| row.show(self.preload))
                .collect::<Vec<_>>();
            if pending == 0 {
                visible.sort_by_key(|(_, row)| !row.available(self.preload));
            }
            rows = rows.children(
                visible
                    .into_iter()
                    .map(|(i, row)| row.render(app, cx, i, self.preload)),
            );
        }
        let note = if self.preload {
            let bytes = self
                .rows
                .iter()
                .filter(|e| e.chosen(true))
                .fold(0u64, |n, e| match &e.status {
                    Status::Checked(r) => n.saturating_add(r.info.bytes),
                    _ => n,
                });
            format!("已选 {selected} 项 · 预计下载 {}", size(bytes))
        } else {
            format!("已选 {selected} 项 · 实际下载量以校验结果为准")
        };
        let footer = row()
            .gap(px(12.))
            .h(px(36.))
            .when(available > 0, |s| {
                s.child(button(
                    cx,
                    action(Event::SelectUpdates),
                    "",
                    if selected == available {
                        "取消全选"
                    } else {
                        "全选"
                    },
                    false,
                ))
            })
            .child(subtitle(&note))
            .child(space())
            .child(
                button(
                    cx,
                    action(Event::ApplyUpdates),
                    "download",
                    if self.preload {
                        "预下载所选"
                    } else {
                        "更新所选"
                    },
                    enabled,
                )
                .when(!enabled, |s| s.cursor_default().opacity(0.45)),
            );
        col()
            .gap(px(14.))
            .child(header)
            .child(tabs)
            .child(meter(
                "update-scan-progress",
                total - pending,
                total,
                c.primary,
            ))
            .child(rows)
            .child(footer)
    }
}
