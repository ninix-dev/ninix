//! 游戏设置草稿。保存前不改启动规则、游戏文件或注册表。
use super::*;
use crate::launch_options::{After, Display, Options};
use ninix_hoyo_sdk::catalog::LauncherGame;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Overview,
    Launch,
    Display,
    Resources,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    Account(Option<usize>),
    After(After),
    Display(Display),
    Resolution(Option<[u32; 2]>),
    Custom,
    Field(usize),
    Clear,
    Pick,
    DefaultProgram,
    Voice(Option<usize>),
    Fps(Option<u32>),
    Hdr(Option<bool>),
    Light,
    Step(usize, i32),
    SyncScreen(bool),
    Dx12,
    Cursor,
    Reset,
    Save,
}
fn edit(e: Edit) -> Action {
    action(Event::Edit(e))
}

#[derive(Default)]
pub(super) struct Editor {
    draft: Options,
    accounts: Vec<battle::Label>,
    custom: bool,
    dimensions: [String; 2],
    input: Option<usize>,
    cursor: usize,
    selected: bool,
    dirty: bool,
    invalid: bool,
}

const RESOLUTIONS: [(&str, Option<[u32; 2]>); 5] = [
    ("跟随游戏", None),
    ("1280×720", Some([1280, 720])),
    ("1920×1080", Some([1920, 1080])),
    ("2560×1440", Some([2560, 1440])),
    ("3840×2160", Some([3840, 2160])),
];

impl Editor {
    pub(super) fn load(
        dir: &std::path::Path,
        exe: &std::path::Path,
        accounts: Vec<battle::Label>,
    ) -> Self {
        match Options::load(dir, exe) {
            Ok(draft) => {
                let custom = draft
                    .resolution
                    .is_some_and(|r| !RESOLUTIONS.iter().any(|&(_, v)| v == Some(r)));
                Self {
                    accounts,
                    custom,
                    dimensions: draft
                        .resolution
                        .unwrap_or([1920, 1080])
                        .map(|n| n.to_string()),
                    draft,
                    ..Default::default()
                }
            }
            Err(_) => Self {
                accounts,
                invalid: true,
                ..Default::default()
            },
        }
    }
    pub(super) fn shortcut_id(
        &mut self,
        dir: &std::path::Path,
        exe: &std::path::Path,
    ) -> Result<String> {
        // 只提交标识，不把尚未保存的参数、账号或画面选项一起写入。
        let mut saved = Options::load(dir, exe)?;
        let id = match &saved.shortcut_id {
            Some(id) => id.clone(),
            None => {
                let id = format!("{:032x}", rand::random_range(1..=u128::MAX));
                saved.shortcut_id = Some(id.clone());
                saved.save(dir, exe)?;
                id
            }
        };
        self.draft.shortcut_id = Some(id.clone());
        Ok(id)
    }

    pub(super) fn blur(&mut self) {
        self.input = None;
        self.selected = false;
    }
    fn field(&mut self, index: usize) -> &mut String {
        if index == 0 {
            &mut self.draft.arguments
        } else {
            &mut self.dimensions[index - 1]
        }
    }
    fn focus(&mut self, index: usize) {
        self.input = Some(index);
        self.cursor = self.field(index).len();
        self.selected = index != 0;
    }
    pub(super) fn key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Cx) -> bool {
        let Some(index) = self.input else {
            return false;
        };
        let key = &event.keystroke;
        let mut position = self.cursor;
        let selection = self.selected;
        let mut changed = false;
        let value = self.field(index);
        let prev = |s: &str| {
            s[..position]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i)
        };
        let next = |s: &str| position + s[position..].chars().next().map_or(0, char::len_utf8);
        match key.key.as_str() {
            "enter" | "escape" => {
                self.blur();
                return true;
            }
            "tab" if index != 0 => {
                self.focus(3 - index);
                return true;
            }
            "a" if key.modifiers.control => {
                self.selected = true;
                return true;
            }
            "left" => position = prev(value),
            "right" => position = next(value),
            "home" => position = 0,
            "end" => position = value.len(),
            "backspace" | "delete" => {
                if selection {
                    value.clear();
                    position = 0;
                } else if key.key == "backspace" {
                    let start = prev(value);
                    value.drain(start..position);
                    position = start;
                } else {
                    value.drain(position..next(value));
                }
                changed = true;
            }
            _ => {
                let text = if key.key == "v" && key.modifiers.control {
                    cx.read_from_clipboard().and_then(|v| v.text())
                } else if !key.modifiers.control && !key.modifiers.alt {
                    key.key_char.clone()
                } else {
                    None
                };
                let Some(text) = text else {
                    return true;
                };
                let max = if index == 0 { 8192 } else { 5 };
                if text
                    .chars()
                    .any(|c| c.is_control() || index > 0 && !c.is_ascii_digit())
                    || text.len() + if selection { 0 } else { value.len() } > max
                {
                    return true;
                }
                if selection {
                    value.clear();
                    position = 0;
                }
                value.insert_str(position, &text);
                position += text.len();
                changed = true;
            }
        }
        self.dirty |= changed;
        self.cursor = position;
        self.selected = false;
        true
    }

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
        col()
            .gap(px(9.))
            .child(
                row()
                    .gap(px(12.))
                    .child(strong("默认米游社账号", 16., colors().text))
                    .child(text(
                        note,
                        13.,
                        if warning {
                            colors().warning
                        } else {
                            colors().subtle_text()
                        },
                    )),
            )
            .child(choices)
    }

    pub(super) fn render(
        &self,
        tab: Tab,
        game: Option<LauncherGame>,
        login_supported: bool,
        cx: &Cx,
    ) -> Div {
        let o = &self.draft;
        let group = |glyph: &str, label: &str| {
            row()
                .w_full()
                .gap(px(8.))
                .child(heading(glyph, label, colors().primary))
                .child(space())
        };
        let choice = |e, label, active| chip(cx, edit(e), label, active);
        let mut body = col().w_full().gap(px(15.));
        if tab == Tab::Launch {
            let path = o
                .program
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "游戏主程序".into());
            body = body
                .child(
                    group("play", "游戏启动后")
                        .child(choice(
                            Edit::After(After::Keep),
                            "保持窗口",
                            o.after == After::Keep,
                        ))
                        .child(choice(
                            Edit::After(After::Minimize),
                            "最小化",
                            o.after == After::Minimize,
                        ))
                        .child(choice(
                            Edit::After(After::Tray),
                            "收进托盘",
                            o.after == After::Tray,
                        )),
                )
                .when(login_supported || o.account.is_some(), |s| {
                    s.child(divider())
                        .child(self.login_picker(login_supported, cx))
                })
                .child(divider())
                .child(
                    group("folder-open", "启动程序")
                        .child(
                            text(path.clone(), 14., colors().text)
                                .max_w(px(340.))
                                .truncate()
                                .id("selected-tool")
                                .tooltip(hint(path)),
                        )
                        .when(o.program.is_some(), |s| {
                            s.child(button(
                                cx,
                                edit(Edit::DefaultProgram),
                                "",
                                "恢复默认",
                                false,
                            ))
                        })
                        .child(button(
                            cx,
                            edit(Edit::Pick),
                            "folder-open",
                            "选择程序",
                            false,
                        )),
                )
                .child(subtitle(
                    "选择其他 EXE 时，仅启动并计时该程序，不传递登录票据或画面选项。",
                ))
                .child(divider())
                .child(
                    row()
                        .gap(px(12.))
                        .child(heading("sliders-horizontal", "启动参数", colors().primary))
                        .child(self.input(cx, 0))
                        .child(button(cx, edit(Edit::Clear), "x", "清空", false)),
                )
                .child(subtitle("支持 Ctrl + V 粘贴。不要输入账号凭据或授权链接。"));
        } else {
            let mode = o.display;
            let mut resolution = group("square", "分辨率");
            for (label, res) in RESOLUTIONS {
                resolution = resolution.child(choice(
                    Edit::Resolution(res),
                    label,
                    !self.custom && o.resolution == res,
                ));
            }
            body = body
                .child(
                    group("sliders-horizontal", "窗口模式")
                        .child(choice(
                            Edit::Display(Display::Game),
                            "跟随游戏",
                            mode == Display::Game,
                        ))
                        .child(choice(
                            Edit::Display(Display::Full),
                            "全屏",
                            mode == Display::Full,
                        ))
                        .child(choice(
                            Edit::Display(Display::Window),
                            "窗口",
                            mode == Display::Window,
                        ))
                        .child(choice(
                            Edit::Display(Display::Borderless),
                            "无边框窗口",
                            mode == Display::Borderless,
                        )),
                )
                .child(resolution.child(choice(Edit::Custom, "自定义", self.custom)))
                .when(self.custom, |s| {
                    s.child(
                        group("square", "宽度与高度")
                            .child(self.input(cx, 1))
                            .child(subtitle("×"))
                            .child(self.input(cx, 2)),
                    )
                })
                .when(Options::supports_screen_sync(game), |s| {
                    s.child(
                        group("sliders-horizontal", "窗口与分辨率")
                            .child(choice(
                                Edit::SyncScreen(false),
                                "仅用启动参数",
                                !o.sync_screen,
                            ))
                            .child(choice(
                                Edit::SyncScreen(true),
                                "同时写入游戏设置",
                                o.sync_screen,
                            )),
                    )
                })
                .child(divider());
            if matches!(game, Some(LauncherGame::Genshin | LauncherGame::StarRail)) {
                let mut voice = group("gamepad-2", "游戏语音").child(choice(
                    Edit::Voice(None),
                    "跟随游戏",
                    o.voice.is_none(),
                ));
                for (n, name) in ["中文", "英语", "日语", "韩语"].into_iter().enumerate() {
                    voice = voice.child(choice(Edit::Voice(Some(n)), name, o.voice == Some(n)));
                }
                body = body.child(voice);
            }
            match game {
                Some(LauncherGame::Genshin) => {
                    body = body.child(
                        group("sparkles", "HDR")
                            .child(choice(Edit::Hdr(None), "跟随游戏", o.hdr.is_none()))
                            .child(choice(Edit::Hdr(Some(false)), "关闭", o.hdr == Some(false)))
                            .child(choice(Edit::Hdr(Some(true)), "开启", o.hdr == Some(true)))
                            .when(o.hdr == Some(true), |s| {
                                s.child(choice(Edit::Light, "自定义亮度", o.luminance.is_some()))
                            }),
                    );
                    if let Some(values) = o.luminance {
                        let mut line = row().gap(px(10.));
                        for (i, label) in
                            ["最大亮度", "场景亮度", "界面亮度"].into_iter().enumerate()
                        {
                            line = line.child(
                                row()
                                    .flex_1()
                                    .gap(px(7.))
                                    .child(subtitle(label))
                                    .child(space())
                                    .child(small(cx, edit(Edit::Step(i, -10)), "minus"))
                                    .child(num(values[i].to_string(), 14., colors().text))
                                    .child(small(cx, edit(Edit::Step(i, 10)), "plus")),
                            );
                        }
                        body = body.child(line);
                    }
                }
                Some(LauncherGame::StarRail) => {
                    let mut line = group("video", "帧率").child(choice(
                        Edit::Fps(None),
                        "跟随游戏",
                        o.fps.is_none(),
                    ));
                    for (n, label) in [(30, "30 FPS"), (60, "60 FPS"), (120, "120 FPS")] {
                        line = line.child(choice(Edit::Fps(Some(n)), label, o.fps == Some(n)));
                    }
                    body = body.child(line);
                }
                Some(LauncherGame::Zenless) => {
                    body = body.child(group("video", "图形接口").child(choice(
                        Edit::Dx12,
                        "使用 DX12 启动",
                        o.dx12,
                    )))
                }
                Some(LauncherGame::PetitPlanet) => {
                    body = body.child(group("gamepad-2", "鼠标移动").child(choice(
                        Edit::Cursor,
                        "允许跨屏",
                        o.free_cursor,
                    )))
                }
                _ => (),
            }
        }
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
            .pt(px(16.))
            .gap(px(14.))
            .child(
                col()
                    .id("game-options-scroll")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .child(view::tile().flex_none().child(body)),
            )
            .child(
                row()
                    .gap(px(9.))
                    .child(subtitle(note))
                    .child(space())
                    .child(button(
                        cx,
                        edit(Edit::Reset),
                        "refresh-cw",
                        "重置两页",
                        false,
                    ))
                    .child(button(cx, edit(Edit::Save), "check", "保存设置", true)),
            )
    }
}

impl Ninix {
    pub(super) fn edit_options(&mut self, event: Edit, cx: &mut Cx) -> Result<()> {
        let dialog = self.game_settings.as_mut().context("游戏设置已关闭")?;
        let editor = &mut dialog.editor;
        editor.blur();
        let o = &mut editor.draft;
        match event {
            Edit::Field(i) => {
                editor.focus(i);
                return Ok(());
            }
            Edit::Account(index) => {
                o.account = match index {
                    None => None,
                    Some(i) => {
                        ensure!(
                            self.installs.login_supported(&dialog.exe),
                            "仅支持已识别的原神、星穹铁道和绝区零官服国服"
                        );
                        let user = editor
                            .accounts
                            .get(i)
                            .context("账号已变更，请重新打开游戏设置")?;
                        ensure!(user.available, "请先重新登录该米游社账号以获取游戏授权");
                        ensure!(user.enabled, "请在头像菜单切到该账号并开启游戏登录");
                        Some(user.id.clone())
                    }
                };
            }
            Edit::After(v) => o.after = v,
            Edit::SyncScreen(v) => o.sync_screen = v,
            Edit::Dx12 => o.dx12 = !o.dx12,
            Edit::Cursor => o.free_cursor = !o.free_cursor,
            Edit::Voice(v) => o.voice = v,
            Edit::Hdr(v) => {
                o.hdr = v;
                if v != Some(true) {
                    o.luminance = None;
                }
            }
            Edit::Light => {
                o.luminance = if o.luminance.is_some() {
                    None
                } else {
                    Some([1000, 300, 350])
                }
            }
            Edit::Step(i, d) => {
                if let Some(values) = &mut o.luminance {
                    let (min, max) = [(300, 2000), (100, 500), (150, 550)][i];
                    values[i] = values[i].saturating_add_signed(d).clamp(min, max);
                }
            }
            Edit::Fps(v) => o.fps = v,
            Edit::Display(v) => o.display = v,
            Edit::Resolution(v) => {
                editor.custom = false;
                o.resolution = v;
            }
            Edit::Custom => {
                editor.dimensions = o.resolution.unwrap_or([1920, 1080]).map(|n| n.to_string());
                editor.custom = true;
                editor.focus(1);
            }
            Edit::Clear => o.arguments.clear(),
            Edit::DefaultProgram => o.program = None,
            Edit::Reset => {
                *editor = Editor {
                    draft: Options {
                        shortcut_id: o.shortcut_id.take(),
                        ..Default::default()
                    },
                    accounts: std::mem::take(&mut editor.accounts),
                    ..Default::default()
                }
            }
            Edit::Save => {
                ensure!(!editor.invalid, "先点「重置两页」清除无法读取的设置");
                if editor.custom {
                    let parse =
                        |n: usize| editor.dimensions[n].parse().context("请输入有效的分辨率");
                    o.resolution = Some([parse(0)?, parse(1)?]);
                }
                if let Some(id) = &o.account {
                    ensure!(
                        self.installs.login_supported(&dialog.exe)
                            && self
                                .battle
                                .launch_accounts()
                                .iter()
                                .any(|user| &user.id == id && user.available && user.enabled),
                        "默认账号不可用，请重新登录或重选账号"
                    );
                }
                o.save(&self.lib.dir, &dialog.exe)?;
                editor.dirty = false;
                self.message("游戏设置已保存，下次启动生效", false, cx);
                return Ok(());
            }
            Edit::Pick => {
                let focus = dialog.focus.clone();
                let pending = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("选择受信任的启动程序".into()),
                });
                cx.spawn(async move |this, cx| {
                    let answer = pending.await;
                    let _ = this.update(cx, |app, cx| {
                        let Some(d) = app.game_settings.as_mut().filter(|d| d.focus == focus)
                        else {
                            return;
                        };
                        match answer {
                            Ok(Ok(Some(paths))) => {
                                if let Some(path) = paths.into_iter().next() {
                                    if !crate::store::is_exe(&path) || path == d.exe {
                                        app.message("请选择其他受信任的 EXE 文件", true, cx);
                                    } else {
                                        d.editor.draft.program = Some(path);
                                        d.editor.dirty = true;
                                        cx.notify();
                                    }
                                }
                            }
                            Ok(Ok(None)) => (),
                            _ => app.message("无法选择启动程序", true, cx),
                        }
                    });
                })
                .detach();
                return Ok(());
            }
        }
        editor.dirty = true;
        Ok(())
    }
}
