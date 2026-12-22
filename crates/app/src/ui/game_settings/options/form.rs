//! 启动与画面共用一份草稿。滚动范围只包含表单，保存和重置始终可见。
use super::*;
use std::path::Path;

fn option_card(
    cx: &Cx,
    event: Edit,
    glyph: &str,
    label: &str,
    note: &str,
    active: bool,
) -> Stateful<Div> {
    let c = colors();
    press(cx, edit(event))
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(62.))
        .rounded(px(13.))
        .px(px(12.))
        .gap(px(10.))
        .border_1()
        .border_color(rgba(if active {
            tint(c.primary, 0xff)
        } else {
            0xffffff23
        }))
        .bg(fade(
            115.,
            tint(c.surface, 0xea),
            if active {
                tint(c.selection, 0xe6)
            } else {
                tint(c.surface, 0x98)
            },
        ))
        .hover(|s| {
            s.border_color(rgb(colors().primary))
                .bg(rgb(colors().hover))
        })
        .child(
            row()
                .size(px(32.))
                .rounded(px(9.))
                .flex_none()
                .justify_center()
                .bg(rgba(tint(c.primary, if active { 0x38 } else { 0x15 })))
                .child(icon(glyph, 18., c.primary)),
        )
        .child(
            col()
                .gap(px(1.))
                .min_w_0()
                .flex_1()
                .child(strong(label, 15., if active { c.primary } else { c.text }).truncate())
                .child(text(note, 12., c.accent).truncate()),
        )
        .when(active, |s| {
            s.child(
                row()
                    .size(px(18.))
                    .rounded_full()
                    .flex_none()
                    .justify_center()
                    .bg(rgb(c.primary))
                    .child(icon("check", 13., c.on_primary())),
            )
        })
}

impl Editor {
    fn input(&self, cx: &Cx, index: usize) -> Stateful<Div> {
        let active = self.input == Some(index);
        let mut value = if index == 0 {
            self.draft.arguments.clone()
        } else {
            self.dimensions[index - 1].clone()
        };
        if active {
            if !self.selected {
                value.insert(self.cursor, '│');
            }
            if index == 0 {
                let cursor = value[..self.cursor].chars().count();
                value = value
                    .chars()
                    .skip(cursor.saturating_sub(53))
                    .take(62)
                    .collect();
            }
        } else if index == 0 {
            value = if value.is_empty() {
                "点击输入或粘贴参数".into()
            } else {
                "已填写参数，点击查看或编辑".into()
            };
        }
        press(cx, edit(Edit::Field(index)))
            .h(px(36.))
            .px(px(12.))
            .rounded(px(9.))
            .cursor_text()
            .when(index == 0, |s| s.flex_1().min_w_0().justify_start())
            .when(index != 0, |s| s.w(px(94.)))
            .bg(if active && self.selected {
                rgb(colors().selection)
            } else {
                rgba(0x00000040)
            })
            .border_1()
            .border_color(rgb(if active {
                colors().primary
            } else {
                colors().border
            }))
            .child(
                text(
                    value,
                    14.,
                    if active || index != 0 {
                        colors().text
                    } else {
                        colors().muted
                    },
                )
                .truncate(),
            )
    }

    fn login_picker(&self, supported: bool, cx: &Cx) -> Div {
        let bound = self.draft.account.as_deref();
        let selected = self.accounts.iter().find(|m| Some(m.id.as_str()) == bound);
        let warning =
            bound.is_some() && (!supported || selected.is_none_or(|m| !m.enabled || !m.available));
        let note = if warning {
            "默认账号不可用，请重新登录、开启游戏登录或重选账号。"
        } else if self.draft.program.is_some() {
            "自定义程序不使用游戏登录授权。"
        } else if self.accounts.is_empty() {
            "请先在头像菜单中登录米游社账号。"
        } else {
            "仅用于这份安装。请在头像菜单中为所选账号开启游戏登录。"
        };
        let mut choices = row().flex_wrap().gap(px(8.)).child(chip(
            cx,
            edit(Edit::Account(None)),
            "跟随当前账号",
            bound.is_none(),
        ));
        for (index, user) in self.accounts.iter().enumerate() {
            let available = supported && user.available && user.enabled;
            let suffix = if !user.available {
                " · 缺少授权"
            } else if !user.enabled {
                " · 已关闭"
            } else {
                ""
            };
            let name = format!("{} · {}{suffix}", user.name, user.id);
            choices = choices.child(
                press(cx, edit(Edit::Account(Some(index))))
                    .h(px(34.))
                    .px(px(12.))
                    .rounded(px(11.))
                    .border_1()
                    .border_color(rgb(if bound == Some(&user.id) {
                        colors().primary
                    } else {
                        colors().border
                    }))
                    .bg(rgb(if bound == Some(&user.id) {
                        colors().selection
                    } else {
                        colors().surface
                    }))
                    .hover(|s| s.border_color(rgb(colors().primary)))
                    .when(!available, |s| s.opacity(0.56))
                    .child(text(&name, 13., colors().text).max_w(px(236.)).truncate())
                    .tooltip(hint(name)),
            );
        }

        surface()
            .py(px(9.))
            .gap(px(6.))
            .flex_none()
            .child(
                heading("user", "默认米游社账号", colors().primary).child(text(
                    note,
                    13.,
                    if warning {
                        colors().warning
                    } else {
                        colors().accent
                    },
                )),
            )
            .child(choices)
    }

    fn launch(&self, exe: &Path, supported: bool, cx: &Cx) -> Div {
        let o = &self.draft;
        let program_path = o.program.as_deref();
        let behavior = row().gap(px(10.)).children(
            [
                (After::Keep, "square", "保持窗口", "让 Ninix 保持打开"),
                (After::Minimize, "minus", "最小化", "缩到任务栏"),
                (After::Tray, "moon", "收进托盘", "在后台继续计时和下载"),
            ]
            .map(|(after, glyph, title, note)| {
                option_card(cx, Edit::After(after), glyph, title, note, o.after == after)
            }),
        );
        let program = row()
            .gap(px(10.))
            .child(
                col()
                    .gap(px(6.))
                    .min_w_0()
                    .flex_1()
                    .child(heading("folder-open", "启动程序", colors().primary).child(
                        if program_path.is_some() {
                            text(
                                "自定义程序只接收下方参数，跳过米游社登录和画面选项。",
                                13.,
                                colors().warning,
                            )
                        } else {
                            subtitle("游戏主程序")
                        },
                    ))
                    .child(path_caption("selected-tool", program_path.unwrap_or(exe))),
            )
            .when(program_path.is_some(), |s| {
                s.child(button(
                    cx,
                    edit(Edit::DefaultProgram),
                    "refresh-cw",
                    "恢复默认",
                    false,
                ))
            })
            .child(
                button(cx, edit(Edit::Pick), "folder-open", "选择程序", false).tooltip(hint(
                    "选择其他 EXE 后，只启动并计时该程序，跳过账号登录和画面选项。",
                )),
            );
        let arguments = row()
            .gap(px(12.))
            .child(heading("sliders-horizontal", "启动参数", colors().primary))
            .child(self.input(cx, 0))
            .child(button(cx, edit(Edit::Clear), "x", "清空", false));
        let show_login = supported || o.account.is_some();
        col()
            .w_full()
            .flex_none()
            .gap(px(if show_login { 10. } else { 16. }))
            .child(
                col()
                    .gap(px(8.))
                    .child(heading("play", "游戏启动后", colors().primary))
                    .child(behavior),
            )
            .when(show_login, |s| s.child(self.login_picker(supported, cx)))
            .child(
                surface()
                    .gap(px(16.))
                    .when(show_login, |s| s.py(px(9.)).gap(px(8.)))
                    .child(program)
                    .child(separator())
                    .child(
                        col()
                            .gap(px(6.))
                            .child(arguments)
                            .child(subtitle("支持 Ctrl + V 粘贴。请勿输入账号凭据或授权链接。")),
                    ),
            )
    }

    fn screen(&self, game: Option<LauncherGame>, cx: &Cx) -> Div {
        let o = &self.draft;
        let presets = RESOLUTIONS
            .into_iter()
            .map(|(label, res)| {
                (
                    label,
                    Edit::Resolution(res),
                    !self.custom && o.resolution == res,
                )
            })
            .chain([("自定义", Edit::Custom, self.custom)]);
        let mut panel = surface().flex_1().gap(px(12.)).child(
            heading("square", "分辨率", colors().primary)
                .child(space())
                .when(Options::supports_screen_sync(game), |s| {
                    s.child(
                        toggle(
                            cx,
                            edit(Edit::SyncScreen),
                            "同时写入游戏设置",
                            o.sync_screen,
                        )
                        .tooltip(hint("关闭时仅用启动参数传递窗口模式和分辨率")),
                    )
                }),
        );
        let mut choices = row().gap(px(8.));
        let voice = matches!(game, Some(LauncherGame::Genshin | LauncherGame::StarRail));
        for (i, (label, event, active)) in presets.enumerate() {
            if voice && i == 3 {
                panel = panel.child(choices);
                choices = row().gap(px(8.));
            }
            choices = choices.child(chip(cx, edit(event), label, active).flex_1().px(px(6.)));
        }
        panel
            .child(choices)
            .when(self.custom, |s| {
                s.child(
                    row()
                        .gap(px(8.))
                        .child(subtitle("宽度"))
                        .child(self.input(cx, 1))
                        .child(subtitle("×"))
                        .child(subtitle("高度"))
                        .child(self.input(cx, 2)),
                )
            })
            .when(!self.custom, |s| {
                s.child(subtitle(if o.resolution.is_none() {
                    "沿用游戏内的分辨率"
                } else {
                    "选择「自定义」可输入其他宽度和高度"
                }))
            })
    }

    fn voice_and_graphics(&self, game: LauncherGame, cx: &Cx) -> Div {
        let o = &self.draft;
        let voices = segments()
            .child(segment(
                cx,
                edit(Edit::Voice(None)),
                "跟随游戏",
                o.voice.is_none(),
            ))
            .children(
                ["中文", "英语", "日语", "韩语"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, label)| {
                        segment(cx, edit(Edit::Voice(Some(i))), label, o.voice == Some(i))
                    }),
            );
        let panel = surface()
            .flex_1()
            .gap(px(if o.luminance.is_some() { 7. } else { 10. }))
            .child(heading("gamepad-2", "游戏语音", colors().primary))
            .child(voices.self_start())
            .child(separator());
        if game == LauncherGame::StarRail {
            return panel
                .child(heading("video", "帧率", colors().primary))
                .child(
                    segments()
                        .self_start()
                        .child(segment(
                            cx,
                            edit(Edit::Fps(None)),
                            "跟随游戏",
                            o.fps.is_none(),
                        ))
                        .children([30, 60, 120].map(|fps| {
                            segment(
                                cx,
                                edit(Edit::Fps(Some(fps))),
                                format!("{fps} FPS"),
                                o.fps == Some(fps),
                            )
                        })),
                )
                .child(subtitle("指定帧率后，游戏将切换至自定义画质"));
        }
        panel
            .child(
                heading("sparkles", "HDR", colors().primary)
                    .child(space())
                    .child(
                        segments().children(
                            [
                                (None, "跟随游戏"),
                                (Some(false), "关闭"),
                                (Some(true), "开启"),
                            ]
                            .map(|(value, label)| {
                                segment(cx, edit(Edit::Hdr(value)), label, o.hdr == value)
                            }),
                        ),
                    ),
            )
            .when(o.hdr == Some(true), |s| {
                s.child(
                    toggle(cx, edit(Edit::Light), "自定义亮度", o.luminance.is_some()).self_start(),
                )
            })
            .when_some(o.luminance, |s, values| {
                s.child(
                    row().gap(px(6.)).children(
                        ["最大亮度", "场景亮度", "界面亮度"]
                            .into_iter()
                            .enumerate()
                            .map(|(i, label)| {
                                col().flex_1().items_center().child(subtitle(label)).child(
                                    row()
                                        .child(small(cx, edit(Edit::Step(i, -10)), "minus"))
                                        .child(
                                            num(values[i].to_string(), 14., colors().text)
                                                .w(px(42.))
                                                .text_center(),
                                        )
                                        .child(small(cx, edit(Edit::Step(i, 10)), "plus")),
                                )
                            }),
                    ),
                )
            })
            .when(o.hdr != Some(true), |s| {
                s.child(subtitle("开启前请确认系统和显示器支持 HDR"))
            })
    }

    fn display(&self, game: Option<LauncherGame>, cx: &Cx) -> Div {
        let o = &self.draft;
        let modes = row().gap(px(10.)).children(
            [
                (Display::Game, "gamepad-2", "跟随游戏", "沿用游戏设置"),
                (Display::Full, "layout-grid", "全屏", "占满显示器"),
                (Display::Window, "square", "窗口", "保留窗口边框"),
                (Display::Borderless, "image", "无边框窗口", "隐藏窗口边框"),
            ]
            .map(|(mode, glyph, label, note)| {
                option_card(
                    cx,
                    Edit::Display(mode),
                    glyph,
                    label,
                    note,
                    o.display == mode,
                )
            }),
        );
        let mut panels = div().flex().gap(px(14.)).child(self.screen(game, cx));
        if let Some(id @ (LauncherGame::Genshin | LauncherGame::StarRail)) = game {
            panels = panels.child(self.voice_and_graphics(id, cx));
        }
        let mut body = col()
            .w_full()
            .flex_none()
            .gap(px(12.))
            .child(
                col()
                    .gap(px(8.))
                    .child(heading("sliders-horizontal", "窗口模式", colors().primary))
                    .child(modes),
            )
            .child(panels);
        if let Some((glyph, title, event, label, active)) = match game {
            Some(LauncherGame::Zenless) => {
                Some(("video", "图形接口", Edit::Dx12, "使用 DX12 启动", o.dx12))
            }
            Some(LauncherGame::PetitPlanet) => Some((
                "gamepad-2",
                "鼠标移动",
                Edit::Cursor,
                "允许跨屏",
                o.free_cursor,
            )),
            _ => None,
        } {
            body = body.child(
                surface().child(
                    heading(glyph, title, colors().primary)
                        .child(space())
                        .child(toggle(cx, edit(event), label, active)),
                ),
            );
        }
        body
    }

    pub(in crate::ui::game_settings) fn render(
        &self,
        tab: Tab,
        game: Option<LauncherGame>,
        exe: &Path,
        login_supported: bool,
        cx: &Cx,
    ) -> Div {
        let o = &self.draft;
        let body = if tab == Tab::Launch {
            self.launch(exe, login_supported, cx)
        } else {
            self.display(game, cx)
        };

        let note = if self.invalid {
            "设置无法读取，请重置后保存。"
        } else if tab == Tab::Display && o.program.is_some() {
            "当前使用自定义程序，画面与语音选项暂不生效。"
        } else if tab == Tab::Display
            && (o.sync_screen || o.voice.is_some() || o.hdr.is_some() || o.fps.is_some())
        {
            if self.dirty {
                "尚未保存。下次启动时写入游戏设置，同区服共用。"
            } else {
                "下次启动时写入游戏设置，同区服共用。"
            }
        } else if self.dirty {
            "有未保存的更改，保存后下次启动生效。"
        } else {
            "仅对本次选中的安装生效。"
        };
        col()
            .flex_1()
            .min_h_0()
            .pt(px(14.))
            .gap(px(14.))
            .child(
                col()
                    .id(format!("game-options-{tab:?}"))
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                row()
                    .gap(px(9.))
                    .flex_none()
                    .child(icon(
                        if self.dirty { "circle-dot" } else { "info" },
                        16.,
                        if self.dirty || self.invalid {
                            colors().warning
                        } else {
                            colors().accent
                        },
                    ))
                    .child(subtitle(note))
                    .child(space())
                    .child(button(
                        cx,
                        edit(Edit::Reset),
                        "refresh-cw",
                        if game.is_some() {
                            "重置两页"
                        } else {
                            "重置设置"
                        },
                        false,
                    ))
                    .child(button(cx, edit(Edit::Save), "check", "保存设置", true)),
            )
    }
}
