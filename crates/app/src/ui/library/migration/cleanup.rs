//! 按当前安装预览可清理的缓存，用户确认后在后台重新核对文件。
use super::*;
use crate::store::cleanup::KINDS;
use game_settings::size;

impl Ninix {
    pub(super) fn inspect_resources(&mut self, cx: &mut Cx) -> Result<()> {
        let Some(d) = self
            .migration
            .as_ref()
            .filter(|d| d.can_choose() && !d.recovering() && d.dest.is_none())
        else {
            return Ok(());
        };
        self.ensure_idle(&d.exe)?;
        let target = self.installation(&d.exe);
        let preview = d.preview.clone().context("请先检查安装目录")?;
        let cancel = d.cancel.clone();
        let focus = d.focus.clone();
        self.migration.as_mut().unwrap().stage = Stage::ScanningCache;
        let work = cx.background_spawn(async move {
            let albums = album::protected_folders(&target.profile, &target.exe)?;
            target.preview_cleanup(&preview.plan, &albums, &cancel)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(d) = app
                    .migration
                    .as_mut()
                    .filter(|d| d.focus == focus && matches!(d.stage, Stage::ScanningCache))
                {
                    d.stage = match result {
                        Ok(plan) => Stage::Resources {
                            selected: KINDS.map(|kind| plan.group(kind).count > 0),
                            plan: Arc::new(plan),
                            review: false,
                        },
                        Err(e) => Stage::Failed(format!("{e:#}")),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
        Ok(())
    }

    pub(super) fn purge_resources(&mut self, cx: &mut Cx) -> Result<()> {
        let Some(d) = self.migration.as_ref() else {
            return Ok(());
        };
        let Stage::Resources {
            plan,
            selected,
            review: true,
        } = &d.stage
        else {
            return Ok(());
        };
        self.ensure_idle(&d.exe)?;
        let target = self.installation(&d.exe);
        let focus = d.focus.clone();
        let exe = d.exe.clone();
        let selected = *selected;
        let plan = plan.clone();
        self.migration.as_mut().unwrap().stage = Stage::Purging;
        let work = cx.background_spawn(async move {
            let albums = album::protected_folders(&target.profile, &target.exe)?;
            target.clean_cache(&plan, selected, &albums)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                if !app.migration.as_ref().is_some_and(|d| {
                    d.focus == focus && d.exe == exe && matches!(d.stage, Stage::Purging)
                }) {
                    return;
                }
                app.downloads.forget_location(&exe);
                match result {
                    Ok(total) => {
                        app.migration = None;
                        if let Some(i) = app.lib.data.games.iter().position(|g| g.path == exe) {
                            if let Err(e) = app.migration_event(MigrationEvent::Open(i), cx) {
                                app.message(format!("清理完成，无法刷新存储管理 · {e}"), true, cx);
                            } else if let Some(d) = app.migration.as_mut() {
                                d.cleaned = Some(total);
                            }
                        }
                    }
                    Err(e) => {
                        app.migration.as_mut().unwrap().stage = Stage::Failed(format!("{e:#}"))
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}

pub(super) fn choices(plan: &CachePlan, selected: [bool; 3], review: bool, cx: &Cx) -> Div {
    let c = colors();
    let mut list = col().gap(px(8.));
    for kind in KINDS {
        let group = plan.group(kind);
        let label = match kind {
            Kind::Patch => "差分补丁",
            Kind::Chunk => "下载分块",
            Kind::Partial => "续传残留",
        };
        let on = selected[kind as usize];
        if review && !on {
            continue;
        }
        let color = if on { c.primary } else { c.subtle_text() };
        let content = row()
            .flex_1()
            .gap(px(12.))
            .h(px(42.))
            .px(px(14.))
            .rounded(px(10.))
            .bg(if on {
                rgba(tint(c.primary, 0x1c))
            } else {
                rgb(c.background)
            })
            .when(!review, |s| {
                s.child(
                    row()
                        .size(px(18.))
                        .justify_center()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(if on { c.primary } else { c.border }))
                        .when(on, |b| {
                            b.bg(rgb(c.primary))
                                .child(icon("check", 14., c.on_primary()))
                        }),
                )
            })
            .child(strong(
                label,
                15.,
                if group.count > 0 {
                    c.text
                } else {
                    c.subtle_text()
                },
            ))
            .child(subtitle(&format!("{} 个文件", group.count)))
            .child(space())
            .child(num(size(group.bytes), 16., color));
        list = if review || group.count == 0 {
            list.child(row().child(content))
        } else {
            list.child(
                press(cx, Action::Migration(MigrationEvent::Toggle(kind)))
                    .child(content)
                    .hover(|s| s.opacity(0.80)),
            )
        };
    }
    let note = if review {
        "所选缓存将永久删除，之后可能需要重新下载。游戏本体、语音包和截图会保留。"
    } else if plan.protected_preload {
        "已保留预下载目录中的补丁和分块。只列出可识别的下载残留，截图和其他文件会保留。"
    } else if plan.total([true; 3]).count == 0 {
        "没有可清理的资源。无法确认用途的文件会保留。"
    } else {
        "只清理所选下载缓存。游戏本体、语音包、截图和无法识别的文件会保留。"
    };
    list.child(subtitle(note).mt(px(5.)))
}
