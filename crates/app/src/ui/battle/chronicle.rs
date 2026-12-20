//! 竖版战绩使用独立的原生窗口，与主窗口共享角色缓存。
use super::super::*;
use super::{api, model::*};
use gpui::{Bounds, WeakEntity, WindowBounds, WindowOptions, size};
use std::{collections::HashMap, sync::Arc};

struct Chronicle {
    parent: WeakEntity<Ninix>,
    index: usize,
    generation: u64,
    hero: usize,
    icons: HashMap<String, Arc<gpui::RenderImage>>,
    fetching_icons: bool,
    error: Option<String>,
}

pub(super) fn open(index: usize, generation: u64, cx: &mut Cx) {
    let parent = cx.entity();
    cx.defer(move |cx| {
        for handle in cx.windows() {
            if let Some(window) = handle.downcast::<Chronicle>() {
                let _ = window.update(cx, |_, window, _| window.activate_window());
                return;
            }
        }
        let mut dimensions = size(px(580.), px(919.));
        if let Some(monitor) = cx.primary_display() {
            dimensions.height = dimensions
                .height
                .min(monitor.visible_bounds().size.height - px(86.));
        }
        let bounds = Bounds::centered(None, dimensions, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(460.), px(460.))),
            ..Default::default()
        };
        let owner = parent.clone();
        let opened = cx.open_window(options, move |window, cx| {
            window.set_window_title("战绩 · Ninix");
            cx.new(|cx: &mut Context<Chronicle>| {
                cx.observe_release_in(&owner, window, |_, _, window, _| window.remove_window())
                    .detach();
                cx.observe_in(&owner, window, |view, app, window, cx| {
                    let app = app.read(cx);
                    if app.battle.generation != view.generation
                        || app.battle.selected != Some(view.index)
                        || app.page != Page::Battle
                    {
                        window.remove_window();
                    } else {
                        view.load_icons(app, cx);
                        cx.notify();
                    }
                })
                .detach();
                cx.on_release(|view, cx| {
                    for (_, image) in view.icons.drain() {
                        cx.drop_image(image, None);
                    }
                })
                .detach();
                let mut view = Chronicle {
                    parent: owner.downgrade(),
                    index,
                    generation,
                    hero: 0,
                    icons: Default::default(),
                    fetching_icons: false,
                    error: None,
                };
                view.fill_cache(cx);
                let parent = owner.read(cx);
                view.load_icons(parent, cx);
                view
            })
        });
        cx.spawn(async move |cx| {
            if opened.await.is_err() {
                parent.update(cx, |app, cx| app.message("无法打开竖版战绩", true, cx));
            }
        })
        .detach();
    });
}

impl Chronicle {
    fn load_icons(&mut self, app: &Ninix, cx: &Context<Self>) {
        if self.fetching_icons || app.media.offline() || app.battle.is_backup() {
            return;
        }
        let Some(role) = app.battle.role() else {
            return;
        };
        let Some(group) = role
            .records
            .get(&Query::default())
            .and_then(|s| s.reports.first())
            .and_then(|r| r.detail.first())
        else {
            return;
        };
        let names: Vec<_> = group
            .rows
            .iter()
            .take(32)
            .map(|r| r.label.clone())
            .collect();
        let game = role.id.game;
        let dir = app.lib.dir.clone();
        self.fetching_icons = true;
        cx.spawn(async move |this, cx| {
            let Some(catalog) = cx
                .background_spawn(async move { gacha::fetch_catalog(game) })
                .await
            else {
                return;
            };
            for name in names {
                let Some(url) = catalog.get(&name).cloned() else {
                    continue;
                };
                if !matches!(
                    this.update(cx, |view, cx| view
                        .parent
                        .upgrade()
                        .is_some_and(|owner| !owner.read(cx).media.offline())),
                    Ok(true)
                ) {
                    break;
                }
                let root = dir.clone();
                let Some(icon) = cx
                    .background_spawn(async move { super::portraits::load(&root, &url) })
                    .await
                else {
                    continue;
                };
                let _ = this.update(cx, |view, cx| {
                    if let Some(old) = view.icons.insert(name, icon) {
                        cx.drop_image(old, None);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // 只请求缓存缺失或已过期的面板数据，保持主窗口选中的标签页不变。
    fn fill_cache(&self, cx: &mut Context<Self>) {
        let Some(owner) = self.parent.upgrade() else {
            return;
        };
        let app = owner.read(cx);
        let battle = &app.battle;
        let (Some(role), Some(session)) = (battle.role(), battle.session.as_ref()) else {
            return;
        };
        if app.media.offline() || battle.official.is_some() {
            return;
        }
        for (tab, ttl) in [(Tab::Overview, 900), (Tab::Notes, super::NOTE_TTL_SECONDS)] {
            let key = Query::new(tab);
            if (battle.loading && battle.query == key)
                || role
                    .records
                    .get(&key)
                    .and_then(|s| s.fetched)
                    .is_some_and(|t| (chrono::Local::now() - t).num_seconds() < ttl)
            {
                continue;
            }
            let id = role.id.clone();
            let names = role.names.clone();
            let weak = Arc::downgrade(session);
            let dir = app.lib.dir.join("OfficialRecords");
            let task = cx.background_spawn(async move {
                let device = crate::login::record_device(&dir).ok();
                weak.upgrade().map(|s| {
                    api::record(&crate::net::Official, device.as_ref(), &s, &id, key, &names)
                })
            });
            cx.spawn(async move |this, cx| {
                let Some(result) = task.await else { return };
                let _ = this.update(cx, |view, cx| match result {
                    Ok(record) => {
                        let _ = view.parent.update(cx, |app, cx| {
                            let b = &mut app.battle;
                            if b.generation != view.generation || b.selected != Some(view.index) {
                                return;
                            }
                            let role = &mut b.roles[view.index];
                            if tab == Tab::Overview {
                                role.names = record.names;
                            }
                            role.records.insert(key, record.snapshot);
                            cx.notify();
                        });
                    }
                    Err(e) => {
                        if api::is_expired(&e) {
                            let _ = view.parent.update(cx, |app, cx| {
                                if app.battle.generation == view.generation {
                                    app.expire_account(cx);
                                }
                            });
                        }
                        view.error = Some(e.to_string());
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }
}

fn section(title: &str) -> Div {
    row()
        .gap(px(8.))
        .child(icon("sparkles", 19., colors().primary))
        .child(strong(title, 20., colors().text))
}
fn panel_light() -> Div {
    col()
        .rounded(px(13.))
        .bg(rgba(tint(colors().surface, 0xb8)))
        .border_1()
        .border_color(rgba(0xffffff19))
        .p(px(16.))
        .gap(px(10.))
        .flex_none()
}

impl Render for Chronicle {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family("Microsoft YaHei UI");
        let Some(owner) = self.parent.upgrade() else {
            return root;
        };
        let app = owner.read(cx);
        let battle = &app.battle;
        let Some(role) = battle.role().filter(|_| {
            battle.generation == self.generation && battle.selected == Some(self.index)
        }) else {
            return root;
        };
        // 每次渲染时从主窗口获取当前背景纹理。竖版窗口不缓存也不释放它，只有文字层随页面滚动。
        let size = window.viewport_size();
        let root = root.child(blurred_background(
            app.artwork(cx),
            size.width.into(),
            size.height.into(),
        ));
        let scroll = col()
            .id("chronicle")
            .relative()
            .size_full()
            .overflow_y_scroll();
        let report = |tab| {
            role.records
                .get(&Query::new(tab))
                .and_then(|s| s.reports.first())
        };
        let overview = report(Tab::Overview);
        let notes = report(Tab::Notes);
        let mut avatar = row()
            .size(px(62.))
            .justify_center()
            .rounded_full()
            .border_2()
            .border_color(rgb(colors().primary))
            .bg(rgb(colors().sidebar))
            .overflow_hidden();
        avatar = if let Some(image) = battle.portraits.get(&self.index) {
            avatar.child(img(image.clone()).size_full().object_fit(ObjectFit::Cover))
        } else {
            avatar.child(strong(
                role.name.chars().take(1).collect::<String>(),
                25.,
                colors().warning,
            ))
        };
        let mut stats = row()
            .w_full()
            .rounded(px(14.))
            .py(px(14.))
            .px(px(4.))
            .bg(rgba(tint(colors().surface, 0xb8)));
        if let Some(report) = overview {
            for m in &report.metrics {
                stats = stats.child(
                    col()
                        .flex_1()
                        .items_center()
                        .gap(px(3.))
                        .child(strong(&m.value, 22., colors().text))
                        .child(text(m.label, 13., colors().subtle_text())),
                );
            }
        }
        let head = col()
            .flex_none()
            .bg(fade(180., 0x00000038, 0x00000000))
            .p(px(22.))
            .gap(px(17.))
            .child(
                row()
                    .child(strong(role.id.game.title(), 21., colors().text))
                    .child(space())
                    .child(text(
                        if battle.session.is_some() {
                            "米游社"
                        } else {
                            "本地备份"
                        },
                        13.,
                        colors().text,
                    )),
            )
            .child(
                row().gap(px(13.)).child(avatar).child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.))
                        .child(
                            strong(
                                format!("{}   Lv.{}", role.name, role.level),
                                20.,
                                colors().text,
                            )
                            .truncate(),
                        )
                        .child(text(
                            format!("{}     UID {}", role.server, role.id.uid),
                            14.,
                            colors().text,
                        )),
                ),
            )
            .child(stats);
        let mut content = col()
            .p(px(22.))
            .gap(px(14.))
            .flex_none()
            .child(section("我的角色"));
        if let Some(group) = overview
            .and_then(|r| r.detail.first())
            .filter(|group| !group.rows.is_empty())
        {
            let active = self.hero.min(group.rows.len() - 1);
            let mut heroes = row()
                .id("heroes")
                .w_full()
                .overflow_x_scroll()
                .gap(px(9.))
                .flex_none();
            for (i, item) in group.rows.iter().enumerate() {
                heroes = heroes.child(
                    col()
                        .id(i)
                        .cursor_pointer()
                        .rounded(px(12.))
                        .items_center()
                        .w(px(77.))
                        .p(px(7.))
                        .flex_none()
                        .gap(px(5.))
                        .bg(rgba(if active == i {
                            tint(colors().selection, 0xed)
                        } else {
                            tint(colors().surface, 0xb8)
                        }))
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .child(
                            row()
                                .size(px(40.))
                                .rounded_full()
                                .justify_center()
                                .bg(fade(
                                    135.,
                                    tint(colors().primary, 0xff),
                                    tint(colors().secondary, 0xff),
                                ))
                                .overflow_hidden()
                                .map(|badge| {
                                    if let Some(icon) = self.icons.get(&item.label) {
                                        badge.child(
                                            img(icon.clone())
                                                .size_full()
                                                .object_fit(ObjectFit::Cover),
                                        )
                                    } else {
                                        badge.child(strong(
                                            item.label.chars().take(1).collect::<String>(),
                                            18.,
                                            colors().on_primary(),
                                        ))
                                    }
                                }),
                        )
                        .child(
                            text(&item.label, 12., colors().text)
                                .truncate()
                                .w_full()
                                .text_center(),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.hero = i;
                            cx.notify();
                        })),
                );
            }
            let hero = &group.rows[active];
            content = content.child(heroes).child(
                panel_light()
                    .child(
                        row()
                            .gap(px(12.))
                            .child(strong(&hero.label, 18., colors().text))
                            .child(strong(&hero.value, 15., colors().subtle_text())),
                    )
                    .child(text(&hero.note, 14., colors().subtle_text())),
            );
        } else {
            content = content.child(panel_light().child(text(
                "暂无可展示的角色",
                14.,
                colors().subtle_text(),
            )));
        }
        content = content.child(section("实时便笺").mt(px(4.)));
        if let Some(notes) = notes {
            let mut resources = panel_light();
            for (i, metric) in notes.metrics.iter().enumerate() {
                resources = resources.child(
                    row()
                        .child(strong(metric.label, 14., colors().text))
                        .child(space())
                        .child(strong(&metric.value, 16., colors().subtle_text())),
                );
                if let Some((n, total)) = metric.progress {
                    resources = resources.child(
                        div().bg(rgb(colors().border)).rounded_full().child(meter(
                            ("resource", i),
                            n,
                            total,
                            colors().primary,
                        )),
                    );
                }
            }
            content = content.child(resources);
            for group in &notes.groups {
                let mut section = panel_light().child(strong(&group.title, 15., colors().text));
                for item in &group.rows {
                    section = section.child(
                        row()
                            .gap(px(9.))
                            .child(text(&item.label, 13., colors().text))
                            .child(
                                text(&item.note, 12., colors().subtle_text())
                                    .min_w_0()
                                    .flex_1(),
                            )
                            .child(strong(&item.value, 13., colors().subtle_text())),
                    );
                }
                content = content.child(section);
            }
        } else {
            content = content.child(panel_light().child(text(
                "暂无便笺数据",
                14.,
                colors().subtle_text(),
            )));
        }
        if let Some(error) = &self.error {
            content = content.child(panel_light().child(text(error, 14., colors().error)));
        }
        root.child(scroll.child(head).child(content))
    }
}
