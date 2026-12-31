//! 下载管理。拖动序号改变出队顺序，正在写入的任务不被打断。
use super::super::game_settings::size;
use super::*;

struct DragTask(u64);
struct Preview(String);

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .px(px(14.))
            .h(px(36.))
            .rounded(px(9.))
            .shadow_md()
            .bg(rgb(colors().primary))
            .child(strong(&self.0, 14., colors().on_primary()))
    }
}

fn handle(t: &Transfer, index: usize) -> Stateful<Div> {
    let title = format!("{} · {}", t.job.game.title(), t.job.op.title());
    col()
        .id(("queue-order", t.id))
        .items_center()
        .justify_center()
        .w(px(34.))
        .h(px(52.))
        .gap(px(5.))
        .rounded(px(8.))
        .cursor(gpui::CursorStyle::OpenHand)
        .hover(|s| s.bg(rgba(0xffffff15)))
        .tooltip(hint("拖动调整下载顺序"))
        .child(num(format!("{:02}", index + 1), 13., colors().muted))
        .child(col().gap(px(3.)).children((0..2).map(|_| {
            div()
                .w(px(14.))
                .h(px(2.))
                .rounded_full()
                .bg(rgb(colors().muted))
        })))
        .on_drag(DragTask(t.id), move |_, _, _, cx| {
            cx.new(|_| Preview(title.clone()))
        })
}

fn task_row(t: &Transfer, index: usize, cx: &Cx) -> Stateful<Div> {
    let c = colors();
    let id = t.id;
    let (event, glyph, label) = t.transfer_control();
    let progress = t.progress.as_ref().filter(|p| p.total > 0);
    let pct = progress.map_or(0., |p| p.percent.clamp(0., 1.));
    let phase_color = if t.error.is_some() || matches!(t.state, State::Missing | State::Space) {
        c.warning
    } else if t.busy() {
        c.primary
    } else {
        c.muted
    };
    let caption = format!(
        "{} · {} · {}",
        t.job.server_label(t.job.global),
        t.job.target_label(),
        t.job.path.display()
    );
    let amount = if let Some(p) = progress {
        if t.busy() && p.speed > 0 {
            format!("{:.1}%  ·  {}/s", pct * 100., size(p.speed as u64))
        } else {
            format!(
                "{} / {}",
                size(p.finished.max(0) as u64),
                size(p.total as u64)
            )
        }
    } else if let Some(bytes) = t.required() {
        format!("预计占用 {}", size(bytes))
    } else {
        "待校验大小".into()
    };
    row()
        .id(("download-row", id))
        .flex_none()
        .w_full()
        .h(px(86.))
        .rounded(px(12.))
        .bg(rgba(0xffffff0c))
        .border_1()
        .border_color(rgba(0xffffff10))
        .drag_over::<DragTask>(|s, _, _, _| {
            s.border_color(rgb(colors().primary))
                .bg(rgb(colors().selection))
        })
        .on_drop(cx.listener(move |app, drag: &DragTask, _, cx| {
            if app.downloads.list && app.downloads.tuning.is_none() && drag.0 != id {
                app.dispatch(action(Event::Reorder(drag.0, id)), cx);
            }
        }))
        .px(px(10.))
        .gap(px(12.))
        .child(handle(t, index))
        .child(
            press_named(cx, action(Event::Open(id)), "task-detail")
                .flex_1()
                .min_w_0()
                .justify_start()
                .gap(px(14.))
                .tooltip(hint(t.job.path.display().to_string()))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(5.))
                        .child(
                            row()
                                .gap(px(10.))
                                .child(
                                    strong(
                                        format!("{} · {}", t.job.game.title(), t.job.op.title()),
                                        15.,
                                        c.text,
                                    )
                                    .min_w_0()
                                    .truncate(),
                                )
                                .child(strong(t.phase(), 13., phase_color))
                                .child(space())
                                .child(text(amount, 13., c.muted)),
                        )
                        .child(text(caption, 12., c.muted).truncate())
                        .child(meter(
                            ("task-meter", id),
                            (pct * 10000.) as usize,
                            10000,
                            c.primary,
                        )),
                ),
        )
        .child(button(cx, action(event), glyph, label, false))
        .child(small(cx, action(Event::Open(id)), "chevron-right").tooltip(hint("任务详情")))
}

impl Downloads {
    fn disk_bar(&self, cx: &Cx) -> Div {
        let c = colors();
        let mut disks = row()
            .id("queue-disks")
            .gap(px(10.))
            .flex_1()
            .min_w_0()
            .overflow_x_scroll();
        let demands = self.demands(false);
        if demands.is_empty() {
            disks = disks.child(subtitle("暂停的任务不预留空间"));
        }
        for (drive, demand) in demands {
            let (status, warn) = match self.free(drive) {
                Some(free) if free < demand.bytes => {
                    (format!("还需释放 {}", size(demand.bytes - free)), true)
                }
                Some(free) => (format!("可用 {}", size(free)), false),
                None => ("待检查".into(), false),
            };
            let need = if demand.unknown {
                "部分需校验".into()
            } else {
                format!("预计需 {}", size(demand.bytes))
            };
            disks = disks.child(
                press_named(cx, action(Event::Storage(Some(drive))), "queue-disk")
                    .gap(px(7.))
                    .h(px(30.))
                    .px(px(9.))
                    .rounded(px(8.))
                    .bg(rgba(0xffffff0e))
                    .hover(|s| s.bg(rgba(0xffffff20)))
                    .tooltip(hint("打开此盘的存储空间，清理缓存或迁移其他游戏"))
                    .child(strong(format!("{drive} 盘"), 13., c.text))
                    .child(text(need, 13., c.muted))
                    .child(text(status, 13., if warn { c.warning } else { c.text })),
            );
        }
        row()
            .h(px(36.))
            .gap(px(8.))
            .child(disks)
            .child(
                small(cx, action(Event::Refresh), "refresh-cw").tooltip(hint("重新检查磁盘空间")),
            )
            .child(button(
                cx,
                action(Event::Storage(None)),
                "chart-column",
                "存储空间",
                false,
            ))
    }

    pub(super) fn task_list(&self, cx: &Cx, height: f32, parallel: u8) -> Div {
        let active = self.tasks.iter().filter(|t| t.busy()).count();
        let speed = self
            .tasks
            .iter()
            .filter(|t| t.busy())
            .filter_map(|t| t.progress.as_ref())
            .map(|p| p.speed.max(0) as u64)
            .sum();
        let c = colors();
        let header = row()
            .h(px(36.))
            .gap(px(12.))
            .child(heading("download", "下载管理", c.primary))
            .child(subtitle(&format!("{active} / {} 进行中", self.tasks.len())))
            .child(space())
            .when(speed > 0, |s| {
                s.child(num(format!("{}/s", size(speed)), 14., c.text))
            })
            .child(button(
                cx,
                action(Event::Center),
                "refresh-cw",
                "更新中心",
                false,
            ))
            .child(small(cx, tuning::open(), "settings").tooltip(hint("下载限速与线程设置")))
            .child(small(cx, action(Event::Close), "x").tooltip(hint("关闭")));
        let toolbar = row()
            .h(px(38.))
            .gap(px(8.))
            .child(subtitle("同时下载"))
            .child(
                small(
                    cx,
                    action(Event::Parallel(parallel.saturating_sub(1))),
                    "minus",
                )
                .when(parallel == 1, |s| s.opacity(0.35)),
            )
            .child(strong(format!("{parallel} 项"), 14., c.text))
            .child(
                small(cx, action(Event::Parallel(parallel + 1)), "plus")
                    .when(parallel == 6, |s| s.opacity(0.35)),
            )
            .child(space())
            .when(self.tasks.iter().any(|t| t.state == State::Held), |s| {
                s.child(
                    button(cx, action(Event::ResumeHeld), "play", "继续队列", true)
                        .tooltip(hint("仅继续上次进行中和排队的任务")),
                )
            })
            .when(!self.tasks.is_empty(), |s| {
                s.child(button(
                    cx,
                    action(Event::PauseAll),
                    "pause",
                    "全部暂停",
                    false,
                ))
                .child(button(
                    cx,
                    action(Event::ResumeAll),
                    "play",
                    "全部继续",
                    false,
                ))
            });
        let list = col()
            .id("task-rows")
            .h(px((height - 288.).clamp(120., 374.)))
            .gap(px(10.))
            .overflow_y_scroll()
            .when(self.tasks.is_empty(), |s| {
                s.justify_center()
                    .items_center()
                    .child(icon("download", 32., c.muted))
                    .child(strong("暂无下载任务", 16., c.text))
                    .child(subtitle(
                        "在首页选择游戏，确认安装、更新或预下载后即可在这里管理。",
                    ))
            })
            .children(
                self.tasks
                    .iter()
                    .enumerate()
                    .map(|(i, t)| task_row(t, i, cx)),
            );
        col().gap(px(12.)).child(header).child(toolbar).child(list)
            .child(self.disk_bar(cx))
            .child(subtitle("拖动序号调整顺序，进行中的任务不受影响。空间不足时自动等待，释放空间后会重新检查。"))
    }
}
