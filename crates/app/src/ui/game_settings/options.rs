//! 游戏设置草稿。保存前不改启动规则、游戏文件或注册表。
use super::*;
use crate::launch_options::{After, Display, Options};
use ninix_hoyo_sdk::catalog::LauncherGame;

mod form;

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
    SyncScreen,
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
            Edit::SyncScreen => o.sync_screen = !o.sync_screen,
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
                ensure!(!editor.invalid, "请先重置无法读取的设置");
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
