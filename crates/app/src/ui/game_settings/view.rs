use super::*;
use crate::media::Mode;
use gpui::{KeyDownEvent, Transformation, radians};

pub(in crate::ui) fn size(n: u64) -> String {
    let mib = n as f64 / 1048576.;
    if n < 1024 {
        format!("{n} B")
    } else if mib >= 1024. {
        format!("{:.2} GiB", mib / 1024.)
    } else if mib < 1. {
        format!("{:.0} KiB", mib * 1024.)
    } else {
        format!("{mib:.1} MiB")
    }
}

fn tab(cx: &Cx, event: Event, label: impl Into<String>, active: bool) -> Stateful<Div> {
    segment(cx, action(event), label, active)
        .px(px(18.))
        .h(px(34.))
}

impl Dialog {
    pub(in crate::ui) fn render(
        &self,
        app: &Ninix,
        window: &mut Window,
        cx: &mut Cx,
    ) -> impl IntoElement {
        if !self.focus.is_focused(window) {
            self.focus.focus(window, cx);
        }
        let game = crate::catalog::hoyo_exe(&self.exe);
        let supported = cutscenes::supported(&self.exe);
        let name = &app.lib.data.games[app.lib.data.selected].name;
        let header = preferences::dialog_header("gamepad-2", "游戏设置")
            .child(
                text(name, 13., colors().accent)
                    .px(px(9.))
                    .py(px(4.))
                    .rounded(px(7.))
                    .bg(rgba(0xffffff12))
                    .truncate()
                    .min_w_0()
                    .max_w(px(218.))
                    .id("game-settings-name")
                    .tooltip(hint(name)),
            )
            .child(space())
            .when(!self.review && self.progress.is_none(), |s| {
                s.child(
                    segments()
                        .child(tab(
                            cx,
                            Event::Tab(Tab::Overview),
                            "基本信息",
                            self.tab == Tab::Overview,
                        ))
                        .child(tab(
                            cx,
                            Event::Tab(Tab::Launch),
                            "启动设置",
                            self.tab == Tab::Launch,
                        ))
                        .when(game.is_some(), |s| {
                            s.child(tab(
                                cx,
                                Event::Tab(Tab::Display),
                                "画面与语音",
                                self.tab == Tab::Display,
                            ))
                        })
                        .when(supported, |s| {
                            s.child(tab(
                                cx,
                                Event::Resources,
                                "资源管理",
                                self.tab == Tab::Resources,
                            ))
                        }),
                )
            })
            .when(self.progress.is_none(), |s| {
                s.child(small(cx, action(Event::Close), "x"))
            });
        let body = if matches!(self.tab, Tab::Launch | Tab::Display) {
            self.editor.render(
                self.tab,
                game,
                &self.exe,
                app.installs.login_supported(&self.exe),
                cx,
            )
        } else if self.tab == Tab::Overview {
            self.overview(app, cx)
        } else if let Some(lib) = &self.library {
            self.resources(app, lib, cx)
        } else {
            col()
                .flex_1()
                .gap(px(16.))
                .items_center()
                .justify_center()
                .child(icon("video", 36., colors().primary))
                .child(strong("过往游戏资源", 18., colors().text))
                .child(
                    text(
                        self.error
                            .as_deref()
                            .unwrap_or("正在核对本机清单和任务名称…"),
                        14.,
                        colors().subtle_text(),
                    )
                    .max_w(px(670.)),
                )
                .when(self.error.is_some(), |s| {
                    s.child(button(
                        cx,
                        action(Event::Refresh),
                        "refresh-cw",
                        "重新扫描",
                        false,
                    ))
                })
        };
        let bounds = window.viewport_size();
        let dialog = preferences::dialog(app.artwork(cx), bounds)
            .id("game-settings")
            .occlude()
            .w(px(888.))
            .h(px(if game.is_some() || supported {
                513.
            } else {
                451.
            }))
            .child(header)
            .child(separator())
            .child(body)
            .when_some(self.menu, |s, i| s.child(self.dropdown(cx, i)));
        layer()
            .id("game-settings-mask")
            .flex()
            .items_center()
            .justify_center()
            .track_focus(&self.focus)
            .occlude()
            .on_key_down(cx.listener(|app, ev: &KeyDownEvent, _, cx| {
                cx.stop_propagation();
                if let Some(d) = &mut app.game_settings
                    && d.editor.key(ev, cx)
                {
                    cx.notify();
                } else if ev.keystroke.key == "escape" {
                    app.dispatch(action(Event::Close), cx);
                }
            }))
            .child(
                layer()
                    .overflow_hidden()
                    .opacity(0.32)
                    .child(blurred_background(
                        app.artwork(cx),
                        bounds.width.into(),
                        bounds.height.into(),
                    )),
            )
            .child(
                layer()
                    .id("dismiss-game-settings")
                    .bg(rgba(0x05071858))
                    .occlude()
                    .on_click(cx.listener(|app, _, _, cx| app.dispatch(action(Event::Close), cx))),
            )
            .child(motion::enter(dialog, "game-settings-in", 8., 160))
    }

    fn overview(&self, app: &Ninix, cx: &Cx) -> Div {
        let sections = div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap(px(14.))
            .child(self.background_panel(app, cx))
            .child(self.install_panel(app, cx));
        col()
            .flex_1()
            .min_h_0()
            .gap(px(14.))
            .pt(px(14.))
            .child(sections)
            .when(cutscenes::supported(&self.exe), |s| {
                s.child(
                    surface().flex_none().child(
                        row()
                            .h(px(52.))
                            .gap(px(14.))
                            .child(
                                col()
                                    .gap(px(4.))
                                    .child(heading("video", "过往游戏资源", colors().primary))
                                    .child(subtitle(
                                        "按版本、任务或主角管理过场动画，移除后可重新下载。",
                                    )),
                            )
                            .child(space())
                            .child(
                                toggle(
                                    cx,
                                    action(Event::ToggleHotCheck),
                                    "自动检查热更新",
                                    app.media.checks_hot_updates(&self.exe),
                                )
                                .tooltip(hint("联网时在首页检查游戏内资源，确认后才下载")),
                            )
                            .child(button(
                                cx,
                                action(Event::Resources),
                                "arrow-right",
                                "管理资源",
                                false,
                            )),
                    ),
                )
            })
    }

    fn background_panel(&self, app: &Ninix, cx: &Cx) -> Div {
        let data = &app.lib.data;
        let official = data.product().is_some();
        let mut header = heading("image", "游戏背景", colors().primary).child(space());
        if official {
            let selected = app.mode();
            let mut modes = segments();
            for (mode, label) in [(Mode::Video, "官方视频"), (Mode::Picture, "官方图片")] {
                modes = modes.child(segment(cx, Action::Mode(mode), label, selected == mode));
            }
            if data.cover().is_some() {
                modes = modes.child(segment(
                    cx,
                    Action::Mode(Mode::Local),
                    "自定义",
                    selected == Mode::Local,
                ));
            }
            header = header.child(modes);
        }
        surface()
            .flex_1()
            .gap(px(12.))
            .child(header.h(px(34.)).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .rounded(px(11.))
                    .overflow_hidden()
                    .child(backdrop(app.artwork(cx).poster.clone()).rounded(px(11.))),
            )
            .child(
                row()
                    .gap(px(10.))
                    .when(official, |s| {
                        s.child(
                            button(
                                cx,
                                Action::Go(Page::Background),
                                "layout-grid",
                                "官方背景",
                                false,
                            )
                            .flex_1(),
                        )
                    })
                    .child(
                        button(
                            cx,
                            Action::Pick(Pick::Wallpaper),
                            "image",
                            "选择图片或视频",
                            false,
                        )
                        .flex_1(),
                    ),
            )
    }

    fn install_panel(&self, app: &Ninix, cx: &Cx) -> Div {
        let i = app.lib.data.selected;
        let game = &app.lib.data.games[i];
        let recent = game.last_played.as_deref().unwrap_or("尚未启动");
        let path = crate::catalog::install_root(&game.path).unwrap_or(&game.path);
        let kuro = matches!(game.product(), Some(crate::catalog::Product::Kuro(_)));
        let maintenance = game.product().is_some_and(|id| app.downloads.released(id));
        let stats = row()
            .relative()
            .rounded(px(11.))
            .overflow_hidden()
            .px(px(14.))
            .py(px(13.))
            .gap(px(14.))
            .bg(fade(
                110.,
                tint(colors().primary, 0x28),
                tint(colors().secondary, 0x0e),
            ))
            .child(
                stars()
                    .absolute()
                    .right(px(-44.))
                    .bottom(px(-6.))
                    .opacity(0.16),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(subtitle("累计游玩"))
                    .child(strong(duration(app.lib.seconds(i)), 16., colors().primary).truncate()),
            )
            .child(div().w(px(1.)).h(px(32.)).bg(rgba(0xffffff22)))
            .child(
                col()
                    .gap(px(4.))
                    .child(subtitle("最近启动"))
                    .child(strong(recent, 15., colors().text).truncate().w(px(163.))),
            );
        surface()
            .flex_1()
            .pb(px(14.))
            .justify_between()
            .child(
                col()
                    .gap(px(8.))
                    .child(
                        heading("folder-open", "安装目录", colors().primary)
                            .child(space())
                            .when(crate::store::uninstall::supported(&game.path), |s| {
                                s.child(button(
                                    cx,
                                    Action::Removal(library::RemovalEvent::Uninstall(i)),
                                    "trash",
                                    "卸载游戏",
                                    false,
                                ))
                            })
                            .child(button(
                                cx,
                                Action::Reveal(i),
                                "external-link",
                                "打开目录",
                                false,
                            )),
                    )
                    .child(path_caption("install-path", path)),
            )
            .child(stats)
            .child(
                row()
                    .when(
                        crate::catalog::Product::from_exe(&game.path).is_some(),
                        |s| {
                            s.child(
                                button(
                                    cx,
                                    Action::Migration(library::MigrationEvent::Open(i)),
                                    "chart-column",
                                    "存储管理",
                                    false,
                                )
                                .tooltip(hint("查看磁盘占用或迁移游戏")),
                            )
                        },
                    )
                    .child(space())
                    .child(
                        button(
                            cx,
                            action(Event::DesktopLink),
                            "plus",
                            "创建桌面快捷方式",
                            false,
                        )
                        .tooltip(hint("通过 Ninix 启动这份安装，沿用账号和启动设置")),
                    ),
            )
            .when(maintenance && kuro, |s| {
                s.child(separator()).child(button(
                    cx,
                    Action::Download(downloads::Event::Manage(i)),
                    "download",
                    "检查更新",
                    true,
                ))
            })
            .when(maintenance && !kuro, |s| {
                s.child(separator()).child(
                    row()
                        .gap(px(8.))
                        .child(
                            button(
                                cx,
                                Action::Download(downloads::Event::Plugins(i)),
                                "wrench",
                                "检查插件",
                                false,
                            )
                            .flex_1(),
                        )
                        .child(
                            button(
                                cx,
                                Action::Download(downloads::Event::Repair(i)),
                                "refresh-cw",
                                "修复游戏",
                                false,
                            )
                            .flex_1(),
                        )
                        .child(button(
                            cx,
                            Action::Download(downloads::Event::Manage(i)),
                            "download",
                            "更新与预下载",
                            true,
                        )),
                )
            })
    }

    fn resources(&self, app: &Ninix, lib: &Library, cx: &Cx) -> Div {
        let mut installed = 0;
        let mut total = 0;
        let mut known = 0;
        let mut missing = 0;
        for m in &lib.movies {
            total += m.asset.size;
            if m.status == Status::Installed {
                installed += m.asset.size;
            }
            if m.status == Status::Missing {
                missing += 1;
            }
            if !m.label.version.is_empty() {
                known += 1;
            }
        }
        let remove = self.op == Operation::Remove;
        let verb = if remove { "移除" } else { "恢复" };
        let chosen = self.total(lib);
        let count = self.selected.len();
        if let Some(p) = &self.progress {
            let cancelled = p.cancelled.load(Ordering::Relaxed);
            return col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(20.))
                .child(icon("video", 36., colors().primary))
                .child(strong(
                    if cancelled {
                        "正在停止…"
                    } else if remove {
                        "正在校验并移除过场动画"
                    } else {
                        "正在从官方服务器恢复过场动画"
                    },
                    19.,
                    colors().text,
                ))
                .child(
                    col()
                        .w(px(460.))
                        .gap(px(12.))
                        .child(meter(
                            "resource-progress",
                            p.bytes as usize,
                            p.total as usize,
                            colors().primary,
                        ))
                        .child(
                            row()
                                .child(subtitle(&format!("{count} 个文件")))
                                .child(space())
                                .child(subtitle(&format!("{} / {}", size(p.bytes), size(p.total)))),
                        ),
                )
                .when(!cancelled, |s| {
                    s.child(button(cx, action(Event::Cancel), "x", "停止", false))
                });
        }
        if self.review {
            let note = if remove {
                "文件将直接从磁盘删除。未完成的剧情或其他账号可能需要这些动画，游戏更新或修复时也可能重新下载。"
            } else {
                "将从米哈游官方服务器下载当前版本的动画，按流量计费的网络可能产生费用。"
            };
            let list = col()
                .id("selected-resources")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap(px(2.))
                .children(self.selected.iter().map(|&i| {
                    let m = &lib.movies[i];
                    row()
                        .flex_none()
                        .h(px(30.))
                        .gap(px(10.))
                        .child(text(m.asset.name(), 13., colors().text).flex_1().truncate())
                        .child(text(size(m.asset.size), 13., colors().subtle_text()))
                }));
            return col()
                .flex_1()
                .min_h_0()
                .pt(px(24.))
                .gap(px(16.))
                .child(
                    row()
                        .gap(px(10.))
                        .child(icon(
                            if remove { "trash" } else { "refresh-cw" },
                            21.,
                            if remove {
                                colors().error
                            } else {
                                colors().primary
                            },
                        ))
                        .child(strong(
                            format!("确认{verb} {count} 个过场动画？"),
                            21.,
                            colors().text,
                        )),
                )
                .child(text(note, 14., colors().subtle_text()))
                .child(surface().flex_1().min_h_0().child(list))
                .child(
                    row()
                        .w_full()
                        .gap(px(10.))
                        .child(strong(
                            format!(
                                "{} {}",
                                if remove {
                                    "预计释放"
                                } else {
                                    "需要空间"
                                },
                                size(chosen)
                            ),
                            16.,
                            colors().text,
                        ))
                        .child(space())
                        .child(
                            button(
                                cx,
                                action(Event::Apply),
                                if remove { "trash" } else { "refresh-cw" },
                                &format!("确认{verb}"),
                                true,
                            )
                            .when(remove, |s| {
                                s.bg(rgb(colors().error)).border_color(rgb(colors().error))
                            }),
                        )
                        .child(button(cx, action(Event::Cancel), "", "返回", false).w(px(112.))),
                );
        }
        let mut filters = row()
            .h(px(34.))
            .w_full()
            .gap(px(8.))
            .flex_none()
            .child(
                segments()
                    .child(segment(
                        cx,
                        action(Event::Show(Operation::Remove)),
                        format!("本地  {}", lib.movies.len() - missing),
                        remove,
                    ))
                    .child(segment(
                        cx,
                        action(Event::Show(Operation::Restore)),
                        format!("待恢复  {missing}"),
                        !remove,
                    )),
            )
            .child(space());
        if known > 0 {
            for i in 0..3 {
                filters = filters.child(
                    press(cx, action(Event::Filter(i)))
                        .w(px(124.))
                        .h(px(32.))
                        .px(px(10.))
                        .gap(px(5.))
                        .bg(rgba(0xffffff14))
                        .rounded(px(9.))
                        .hover(|s| s.bg(rgba(0xffffff24)))
                        .child(
                            text(&self.options[i][self.filters[i]], 13., colors().text)
                                .flex_1()
                                .truncate(),
                        )
                        .child(
                            icon("chevron-right", 14., colors().subtle_text()).with_transformation(
                                Transformation::rotate(radians(std::f32::consts::FRAC_PI_2)),
                            ),
                        ),
                );
            }
        }
        let list = gpui::uniform_list(
            format!("cutscenes-{:?}-{:?}", self.op, self.filters),
            self.visible.len(),
            cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                let Some(d) = app.game_settings.as_ref() else {
                    return Vec::new();
                };
                let Some(lib) = &d.library else {
                    return Vec::new();
                };
                range
                    .filter_map(|r| {
                        let i = *d.visible.get(r)?;
                        Some(movie_row(cx, &lib.movies[i], i, d.selected.contains(&i)))
                    })
                    .collect()
            }),
        )
        .size_full();
        let empty = if remove {
            "没有符合条件的本地动画"
        } else if missing == 0 && installed != total {
            "本地文件大小异常，请使用官方启动器修复"
        } else if missing == 0 {
            "当前版本的过场动画已全部安装"
        } else {
            "没有符合条件的待恢复动画"
        };
        let rows = surface()
            .p(px(0.))
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .when(!self.visible.is_empty(), |s| s.child(list))
            .when(self.visible.is_empty(), |s| {
                s.flex()
                    .items_center()
                    .justify_center()
                    .child(subtitle(empty))
            });
        let allowed = self.available(app, lib);
        let desc = if !allowed && !remove && app.media.offline() {
            "恢复需在左侧设置中启用联网"
        } else if !allowed {
            "请退出游戏后刷新清单"
        } else if known == 0 {
            "暂无任务名称，按本地文件名显示"
        } else if known < lib.movies.len() {
            "部分动画仅显示文件名"
        } else {
            "过场动画"
        };
        let footer = row()
            .h(px(38.))
            .flex_none()
            .gap(px(12.))
            .w_full()
            .child(button(
                cx,
                action(Event::ToggleVisible),
                "",
                if count == 0 {
                    "全选当前列表"
                } else {
                    "清空选择"
                },
                false,
            ))
            .child(subtitle(&format!(
                "已选 {count} / {} 项",
                self.visible.len()
            )))
            .child(space())
            .child(strong(
                format!(
                    "{} {}",
                    if remove {
                        "预计释放"
                    } else {
                        "需要空间"
                    },
                    size(chosen)
                ),
                14.,
                colors().text,
            ))
            .when(count > 0 && allowed, |s| {
                s.child(
                    button(
                        cx,
                        action(Event::Review),
                        if remove { "trash" } else { "refresh-cw" },
                        &format!("{verb}所选"),
                        true,
                    )
                    .w(px(112.))
                    .h(px(36.)),
                )
            })
            .when(count == 0 || !allowed, |s| {
                s.child(
                    row()
                        .w(px(112.))
                        .h(px(36.))
                        .rounded(px(9.))
                        .bg(rgba(0xffffff12))
                        .justify_center()
                        .child(text(format!("{verb}所选"), 14., colors().muted)),
                )
            });
        col()
            .flex_1()
            .min_h_0()
            .pt(px(14.))
            .gap(px(12.))
            .child(
                row()
                    .w_full()
                    .gap(px(12.))
                    .h(px(44.))
                    .flex_none()
                    .child(
                        col()
                            .gap(px(2.))
                            .child(heading("video", "过往游戏资源", colors().primary))
                            .child(text(
                                format!("{}    ·    {desc}", lib.install.version),
                                12.,
                                if !allowed {
                                    colors().warning
                                } else {
                                    colors().subtle_text()
                                },
                            )),
                    )
                    .child(space())
                    .child(
                        col()
                            .gap(px(8.))
                            .w(px(238.))
                            .child(
                                row()
                                    .w_full()
                                    .child(subtitle("已安装"))
                                    .child(space())
                                    .child(num(
                                        format!("{}  /  {}", size(installed), size(total)),
                                        14.,
                                        colors().text,
                                    )),
                            )
                            .child(meter(
                                "movie-size",
                                installed as usize,
                                total as usize,
                                colors().primary,
                            )),
                    )
                    .child(
                        small(cx, action(Event::Refresh), "refresh-cw").tooltip(hint("重新扫描")),
                    ),
            )
            .child(filters)
            .child(rows)
            .child(footer)
    }

    fn dropdown(&self, cx: &Cx, i: usize) -> Div {
        let menu = col()
            .id(("resource-filter", i))
            .absolute()
            .right(px(24. + (2 - i) as f32 * 132.))
            .top(px(184.))
            .max_h(px(274.))
            .w(px(143.))
            .overflow_y_scroll()
            .occlude()
            .rounded(px(12.))
            .shadow_lg()
            .bg(rgb(colors().elevated))
            .p(px(5.))
            .gap(px(2.))
            .border_1()
            .border_color(rgba(0xffffff20))
            .children(self.options[i].iter().enumerate().map(|(n, name)| {
                press(cx, action(Event::Choose(n)))
                    .w_full()
                    .h(px(31.))
                    .rounded(px(7.))
                    .px(px(10.))
                    .when(n == self.filters[i], |s| s.bg(rgb(colors().selection)))
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .child(text(name, 13., colors().text).flex_1().truncate())
                    .when(n == self.filters[i], |s| {
                        s.child(icon("check", 15., colors().primary))
                    })
            }));
        layer()
            .child(
                layer().id("close-resource-filter").occlude().on_click(
                    cx.listener(|app, _, _, cx| app.dispatch(action(Event::HideMenu), cx)),
                ),
            )
            .child(menu)
    }
}

fn movie_row(cx: &Cx, m: &Movie, i: usize, checked: bool) -> Stateful<Div> {
    let label = &m.label;
    let changed = m.status == Status::Changed;
    let title = if label.quest.is_empty() {
        m.asset.name()
    } else {
        &label.quest
    };
    let detail = [&label.category, &label.chapter, &label.act]
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("  ·  ");
    let line = if changed {
        "文件异常，已跳过"
    } else if detail.is_empty() {
        "本地安装清单"
    } else {
        &detail
    };
    let check = row()
        .size(px(17.))
        .justify_center()
        .rounded(px(5.))
        .flex_none()
        .border_1()
        .border_color(rgba(0xffffff58))
        .when(checked, |s| {
            s.bg(rgb(colors().primary))
                .border_color(rgb(colors().primary))
                .child(icon("check", 13., colors().on_primary()))
        });
    row()
        .id(("movie-row", i))
        .w_full()
        .h(px(50.))
        .gap(px(15.))
        .px(px(14.))
        .border_b_1()
        .border_color(rgba(0xffffff0e))
        .tooltip(hint(format!("{}\n{}", m.asset.name(), line)))
        .when(!changed, |s| {
            s.cursor_pointer()
                .hover(|s| s.bg(rgba(0xffffff10)))
                .on_click(
                    cx.listener(move |app, _, _, cx| app.dispatch(action(Event::Toggle(i)), cx)),
                )
        })
        .when(checked, |s| s.bg(rgba(tint(colors().primary, 0x24))))
        .child(check)
        .child(
            num(
                if label.version.is_empty() {
                    "—"
                } else {
                    &label.version
                },
                14.,
                colors().secondary,
            )
            .w(px(38.)),
        )
        .child(
            col()
                .min_w_0()
                .flex_1()
                .gap(px(2.))
                .child(strong(title, 14., colors().text).truncate())
                .child(
                    text(
                        line,
                        12.,
                        if changed {
                            colors().warning
                        } else {
                            colors().subtle_text()
                        },
                    )
                    .truncate(),
                ),
        )
        .child(
            text(
                label.character.as_deref().unwrap_or(""),
                13.,
                colors().subtle_text(),
            )
            .w(px(52.))
            .text_center()
            .truncate(),
        )
        .child(
            num(size(m.asset.size), 14., colors().text)
                .w(px(93.))
                .text_right(),
        )
}
