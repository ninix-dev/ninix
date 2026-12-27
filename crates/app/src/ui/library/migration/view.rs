use super::*;
use crate::{catalog::install_root, store::migration::Usage};
use game_settings::size;
use std::path::Path;

fn event(e: MigrationEvent) -> Action {
    Action::Migration(e)
}

fn usage_panel(usage: Usage) -> Div {
    let c = colors();
    let mut bar = row()
        .h(px(9.))
        .rounded_full()
        .overflow_hidden()
        .bg(rgb(c.border));
    let mut legend = row();
    for (label, bytes, color) in [
        ("游戏及其他", usage.game, c.primary),
        ("语音包", usage.voice, c.secondary),
        ("下载缓存", usage.cache, c.warning),
        ("截图相册", usage.photos, c.success),
    ] {
        if bytes > 0 {
            bar = bar.child(
                div()
                    .h_full()
                    .w(relative(bytes as f32 / usage.total() as f32))
                    .bg(rgb(color)),
            );
        }
        legend = legend.child(
            col()
                .gap(px(4.))
                .flex_1()
                .child(
                    row()
                        .gap(px(6.))
                        .child(div().size(px(8.)).rounded_full().bg(rgb(color)))
                        .child(text(label, 13., c.subtle_text())),
                )
                .child(num(size(bytes), 17., c.text)),
        );
    }
    col()
        .gap(px(13.))
        .p(px(16.))
        .rounded(px(12.))
        .bg(rgb(c.background))
        .child(bar)
        .child(legend)
}

fn folder(id: &'static str, path: &Path, free: Option<u64>) -> Div {
    let full = path.display().to_string();
    col()
        .gap(px(4.))
        .child(
            row()
                .child(strong(id, 14., colors().text))
                .child(space())
                .when_some(free, |s, n| {
                    s.child(text(
                        format!("磁盘可用 {}", size(n)),
                        13.,
                        colors().subtle_text(),
                    ))
                }),
        )
        .child(
            text(full.clone(), 14., colors().text)
                .whitespace_normal()
                .max_h(px(62.))
                .id(id)
                .overflow_y_scroll()
                .tooltip(hint(full)),
        )
}

impl Migration {
    pub(in crate::ui) fn render(
        &self,
        app: &Ninix,
        window: &mut Window,
        cx: &mut Cx,
    ) -> impl IntoElement {
        use MigrationEvent::*;
        if !self.focus.is_focused(window) {
            self.focus.focus(window, cx);
        }
        let c = colors();
        let resources = matches!(
            self.stage,
            Stage::ScanningCache | Stage::Resources { .. } | Stage::Purging
        );
        let usage = self
            .preview
            .as_ref()
            .filter(|_| !resources)
            .map(|p| p.plan.usage);
        let title = match self.stage {
            Stage::Resources { review: true, .. } => "确认清理游戏资源",
            _ if resources => "游戏资源清理",
            _ => "存储管理",
        };
        let mut card = col()
            .w(px(632.))
            .p(px(24.))
            .gap(px(16.))
            .rounded(px(18.))
            .shadow_lg()
            .bg(rgb(c.surface))
            .border_1()
            .border_color(rgb(c.border))
            .child(
                row()
                    .gap(px(12.))
                    .child(app.game_icon(&self.name, 44.))
                    .child(
                        col()
                            .gap(px(2.))
                            .min_w_0()
                            .flex_1()
                            .child(strong(title, 20., c.text))
                            .child(subtitle(&self.name).truncate()),
                    )
                    .when_some(usage, |s, u| s.child(num(size(u.total()), 25., c.primary))),
            );
        if let Some(u) = usage {
            card = card.child(usage_panel(u));
        }
        card = card.child(folder(
            if matches!(self.stage, Stage::Done(_)) {
                "原安装目录"
            } else {
                "安装目录"
            },
            install_root(&self.exe).unwrap_or(&self.exe),
            self.preview
                .as_ref()
                .filter(|_| matches!(self.stage, Stage::Ready | Stage::Checking))
                .and_then(|p| p.available),
        ));
        if let Some(dest) = &self.dest {
            card = card.child(folder(
                "迁移到",
                &dest.root,
                matches!(self.stage, Stage::Ready).then_some(dest.free),
            ));
        }
        let mut footer = row().gap(px(10.)).justify_end();
        let mut close = Some("关闭");
        let mut error = None;
        match &self.stage {
            Stage::Scanning => card = card.child(subtitle("正在统计安装目录中的文件…")),
            Stage::Checking => card = card.child(subtitle("正在核对目标目录和磁盘空间…")),
            Stage::ScanningCache => card = card.child(subtitle("正在检查补丁、分块和续传残留…")),
            Stage::Resources {
                plan,
                selected,
                review,
            } => {
                let total = plan.total(*selected);
                card = card.child(cleanup::choices(plan, *selected, *review, cx));
                footer = footer
                    .child(subtitle("预计可释放"))
                    .child(num(size(total.bytes), 19., c.primary))
                    .child(space())
                    .child(button(cx, event(Cancel), "", "返回", false));
                if *review {
                    footer = footer.child(
                        button(cx, event(Purge), "trash", "确认清理", false)
                            .bg(rgba(tint(c.error, 0x36))),
                    );
                } else if total.count > 0 {
                    footer = footer.child(button(cx, event(Review), "", "清理所选", true));
                }
                close = None;
            }
            Stage::Purging => {
                card = card.child(subtitle(
                    "正在核对并清理所选文件，请勿启动游戏或关闭 Ninix…",
                ));
                close = None;
            }
            Stage::Ready if self.recovering() => {
                let preview = self.preview.as_ref().unwrap();
                footer = footer
                    .child(button(cx, event(Forget), "", "忽略记录", false))
                    .child(space());
                if let Some(reason) = &preview.blocked {
                    error = Some(reason.clone());
                } else if let Err(e) = &preview.pending {
                    error = Some(format!("上次迁移未完成，无法核对副本。{e:#}"));
                } else if let Some(dest) = &self.dest {
                    card = card.child(subtitle(&format!("上次迁移未完成。目标已有 {}，继续时会重新核对这些文件，保留已通过校验的部分。",size(dest.reusable))));
                    footer = footer.child(button(cx, event(Discard), "", "清理副本", false));
                    if dest.free >= preview.plan.usage.total().saturating_sub(dest.reusable) {
                        footer = footer.child(button(cx, event(Start), "", "继续迁移", true));
                    } else {
                        error = Some("目标磁盘空间不足".to_owned());
                    }
                }
            }
            Stage::Cleanup(forget) => {
                card = card.child(subtitle(if *forget {
                    "仅删除恢复记录，两处文件都会保留。之后需要手动整理目标目录。"
                } else {
                    "仅删除本次迁移创建且与原件核对一致的副本。原安装会保留。"
                }));
                footer = footer.child(button(
                    cx,
                    event(ConfirmCleanup),
                    "",
                    if *forget {
                        "确认忽略"
                    } else {
                        "确认清理"
                    },
                    true,
                ));
                close = Some("取消");
            }
            Stage::Cleaning => {
                card = card.child(subtitle("正在核对迁移记录并清理，请勿关闭 Ninix…"));
                close = None;
            }
            Stage::Ready => {
                let preview = self.preview.as_ref().unwrap();
                if let Some(reason) = &preview.blocked {
                    error = Some(reason.clone());
                } else {
                    let pick = button(
                        cx,
                        event(Pick),
                        "folder-open",
                        if self.dest.is_some() {
                            "更改位置"
                        } else {
                            "选择迁移位置"
                        },
                        self.dest.is_none(),
                    );
                    footer = footer.child(pick).child(space());
                    if let Some(dest) = &self.dest {
                        close = None;
                        footer = footer.child(button(cx, event(Cancel), "", "取消", false));
                        if dest.free < preview.plan.usage.total() {
                            error = Some(format!(
                                "目标磁盘空间不足，还需 {}。",
                                size(preview.plan.usage.total() - dest.free)
                            ));
                        } else {
                            card = card.child(subtitle("将迁移整个安装目录，包括其中的截图和个人文件。校验通过并保存新路径后，才会清理原目录。"));
                            footer = footer.child(button(cx, event(Start), "", "确认迁移", true));
                        }
                    } else if let Some(e) = &self.error {
                        error = Some(e.clone());
                    } else if let Some(total) = self.cleaned {
                        card = card.child(text(
                            format!(
                                "已清理 {} 个缓存文件，共 {}。",
                                total.count,
                                size(total.bytes)
                            ),
                            14.,
                            c.success,
                        ));
                    } else {
                        card = card.child(subtitle("选择、拖入或粘贴目标父目录，Ninix 会在其中新建同名文件夹。语音按可识别的语言目录估算，外部相册不计入。"));
                    }
                    if self.dest.is_none() {
                        footer =
                            footer.child(button(cx, event(Resources), "", "游戏资源清理", false));
                    }
                    if self.dest.is_none()
                        && crate::catalog::Product::from_exe(&self.exe)
                            .is_some_and(|p| p.manages_voice())
                    {
                        footer = footer.child(button(cx, event(Voices), "", "语音包管理", false));
                    }
                }
            }
            Stage::Copying(p) => {
                let total = usage.unwrap().total();
                let cancel = self.cancel.load(Ordering::Relaxed);
                let done = p.copied.saturating_add(p.verified);
                let work = total.saturating_mul(2).max(1);
                card = card.child(
                    col()
                        .gap(px(9.))
                        .child(
                            row()
                                .child(strong(
                                    if cancel {
                                        "正在取消，保留原安装…"
                                    } else {
                                        "正在复制并校验文件"
                                    },
                                    15.,
                                    c.primary,
                                ))
                                .child(space())
                                .child(num(
                                    format!("{:.1}%", done as f64 * 100. / work as f64),
                                    16.,
                                    c.text,
                                )),
                        )
                        .child(meter(
                            "migration-progress",
                            done as usize,
                            work as usize,
                            c.primary,
                        ))
                        .child(subtitle(&format!(
                            "已复制 {}    已校验 {}    请勿启动游戏或关闭 Ninix",
                            size(p.copied),
                            size(p.verified)
                        ))),
                );
                close = (!cancel).then_some("取消迁移");
            }
            Stage::Finishing => {
                close = None;
                card = card.child(subtitle("正在处理游戏库和本地文件，请勿关闭 Ninix…"));
            }
            Stage::Failed(msg) => error = Some(msg.clone()),
            Stage::Done(msg) => {
                card = card.child(text(msg, 14., c.success));
                close = Some("完成");
            }
        }
        if let Some(msg) = error {
            card = card.child(
                text(msg, 14., c.error)
                    .max_h(px(78.))
                    .id("migration-error")
                    .overflow_y_scroll(),
            );
        }
        if let Some(label) = close {
            footer = footer.child(button(cx, event(Cancel), "", label, false));
        }
        layer()
            .id("migration")
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, _, cx| {
                cx.stop_propagation();
                match e.keystroke.key.as_str() {
                    "escape" => app.dispatch(event(Cancel), cx),
                    "v" if e.keystroke.modifiers.control => {
                        if let Some(path) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            app.choose_migration(PathBuf::from(path.trim().trim_matches('"')), cx);
                        }
                    }
                    _ => (),
                }
            }))
            .child(layer().bg(rgba(0x0507159c)))
            .child(motion::enter(card.child(footer), "migration-in", 10., 160))
    }
}
