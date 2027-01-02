use super::*;
use crate::Connect;
use crate::hoyo::{self, HistoryView};
use anyhow::{Context as _, Result, ensure};
use gpui::{FocusHandle, KeyDownEvent};
use ninix_hoyo_sdk::gacha::History;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Event {
    Paste,
    Clear,
    Submit,
    Cancel,
    Manual,
    Import,
    ReadHistory,
}

pub(crate) struct Prompt {
    pub(super) focus: FocusHandle,
    kind: Connect,
    value: String,
    manual: bool,
    history: Option<(History, std::path::PathBuf)>,
}

fn action(event: Event) -> Action {
    Action::Prompt(event)
}

impl Prompt {
    pub(super) fn render(&self, cx: &Cx, offline: bool) -> impl IntoElement {
        let battle = self.kind == Connect::Battle;
        let history = self.history.as_ref().filter(|_| !self.manual);
        let history_title = history.map(|(kind, _)| {
            format!(
                "从{}更新{}",
                hoyo::game_id(kind.game()).title(),
                kind.label()
            )
        });
        let (title, help, note) = match self.kind {
            Connect::Ledger => (
                "输入 URL",
                "在游戏菜单打开「反馈」，进入服务中心。原神选择「货币记录」，星穹铁道和绝区零选择「自助查询」，复制该页面的完整链接。",
                "使用游戏中的语言读取记录。链接含临时授权，仅在本次运行中使用。",
            ),
            Connect::Gacha | Connect::Beyond if history.is_some() => (
                history_title.as_deref().unwrap_or("更新抽卡记录"),
                "请在游戏内打开本人的历史记录。允许后，Ninix 会读取该游戏的官方历史页缓存，按游戏返回的 UID 同步。尚未打开时会等待 60 秒。",
                if self.kind == Connect::Beyond {
                    "仅在本次运行中访问这份安装的颂愿历史。颂愿与普通祈愿分开保存。"
                } else {
                    "本次运行中，在此页面自动检查该游戏的历史。临时授权按游戏和 UID 加密保存，可在 UID 菜单中解除。"
                },
            ),
            Connect::Gacha => (
                "更新抽卡记录",
                "请在游戏里打开祈愿、跃迁或调频历史。可粘贴这款游戏的本人记录链接，或导入 UIGF 文件。",
                "链接验证后按游戏和 UID 加密保存在本机，用于自动更新。可在抽卡页解除授权。",
            ),
            Connect::Beyond => (
                "更新千星奇域颂愿",
                "打开原神千星奇域的颂愿历史，粘贴本人颂愿记录链接。也可以导入含颂愿数据的 UIGF v4.2 文件。",
                "颂愿和普通祈愿分开统计。链接含临时授权，请勿分享。",
            ),
            Connect::Battle => (
                "输入 Cookie",
                "请粘贴你本人的米游社 Cookie，用于读取绑定的游戏角色。",
                "输入内容将隐藏并由 Windows 加密保存。不要输入密码或验证码。",
            ),
        };
        let mut card = col()
            .w(px(504.))
            .rounded(px(15.))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(colors().border))
            .bg(fade(
                140.,
                tint(colors().surface, 0xff),
                tint(colors().elevated, 0xff),
            ))
            .child(
                col()
                    .p(px(26.))
                    .gap(px(13.))
                    .child(strong(title, 21., colors().text))
                    .child(text(help, 14., colors().text).line_height(px(23.)))
                    .child(text(
                        note,
                        13.,
                        if battle {
                            colors().subtle_text()
                        } else {
                            colors().warning
                        },
                    ))
                    .when(offline, |s| {
                        s.child(text(
                            "当前仅用缓存。联网查询请先在设置中开启联网更新。",
                            13.,
                            colors().warning,
                        ))
                    }),
            );
        if self.manual {
            let empty = self.value.is_empty();
            let label = if empty {
                "按 Ctrl + V 粘贴，或在此输入".into()
            } else {
                format!(
                    "••••••••••••    已输入 {} 个字符",
                    self.value.chars().count()
                )
            };
            card = card.child(
                row()
                    .px(px(26.))
                    .pb(px(19.))
                    .gap(px(8.))
                    .child(
                        press(cx, action(Event::Paste))
                            .flex_1()
                            .min_w_0()
                            .h(px(37.))
                            .px(px(12.))
                            .gap(px(8.))
                            .justify_start()
                            .rounded(px(7.))
                            .bg(rgba(tint(colors().background, 0xdc)))
                            .border_b_2()
                            .border_color(rgb(colors().secondary))
                            .child(div().w(px(1.)).h(px(16.)).bg(rgb(colors().text)))
                            .child(text(
                                label,
                                13.,
                                if empty {
                                    colors().subtle_text()
                                } else {
                                    colors().text
                                },
                            )),
                    )
                    .child(
                        button(
                            cx,
                            action(if empty { Event::Paste } else { Event::Clear }),
                            if empty { "copy" } else { "x" },
                            if empty { "粘贴" } else { "清空" },
                            false,
                        )
                        .h(px(36.)),
                    ),
            );
        }
        let mut actions = row()
            .p(px(18.))
            .gap(px(9.))
            .bg(rgba(tint(colors().background, 0xdc)));
        if history.is_some() {
            actions = actions.child(button(cx, action(Event::Manual), "", "使用已有链接", false));
        } else if !battle && self.kind != Connect::Ledger {
            actions = actions.child(button(
                cx,
                action(Event::Import),
                "upload",
                "导入文件",
                false,
            ));
        }
        actions = actions
            .child(space())
            .child(
                button(
                    cx,
                    action(if history.is_some() {
                        Event::ReadHistory
                    } else {
                        Event::Submit
                    }),
                    "",
                    if history.is_some() {
                        "允许并更新"
                    } else {
                        "确认"
                    },
                    true,
                )
                .min_w(px(102.)),
            )
            .child(button(cx, action(Event::Cancel), "", "取消", false).min_w(px(86.)));
        layer()
            .id("authorize")
            .occlude()
            .track_focus(&self.focus)
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x04081180))
            .on_key_down(cx.listener(|app, ev: &KeyDownEvent, _, cx| {
                cx.stop_propagation();
                let key = &ev.keystroke;
                let Some(prompt) = app.prompt.as_mut() else {
                    return;
                };
                match key.key.as_str() {
                    "escape" => app.dispatch(action(Event::Cancel), cx),
                    "enter" if prompt.manual => app.dispatch(action(Event::Submit), cx),
                    "v" if prompt.manual && key.modifiers.control => {
                        app.dispatch(action(Event::Paste), cx)
                    }
                    "delete" if prompt.manual => app.dispatch(action(Event::Clear), cx),
                    "backspace" if prompt.manual => {
                        prompt.value.pop();
                        cx.notify();
                    }
                    _ if prompt.manual && !key.modifiers.control && !key.modifiers.alt => {
                        if let Some(ch) = &key.key_char
                            && !ch.chars().any(char::is_control)
                            && prompt.value.len() + ch.len() <= 32768
                        {
                            prompt.value.push_str(ch);
                            cx.notify();
                        }
                    }
                    _ => (),
                }
            }))
            .child(motion::enter(card.child(actions), "prompt-card", 16., 210))
            .with_animation("prompt-dimmer", motion::ease(155), |s, t| s.opacity(t))
    }
}

impl Ninix {
    pub(crate) fn start_prompt(&mut self, kind: Connect, cx: &mut Cx) {
        self.notice = None;
        self.prompt = Some(Prompt {
            focus: cx.focus_handle(),
            kind,
            value: String::new(),
            manual: true,
            history: None,
        });
    }

    pub(in crate::ui) fn prompt_history(
        &mut self,
        history: History,
        exe: std::path::PathBuf,
        cx: &mut Cx,
    ) {
        self.start_prompt(
            if history == History::Beyond {
                Connect::Beyond
            } else {
                Connect::Gacha
            },
            cx,
        );
        if let Some(prompt) = &mut self.prompt {
            prompt.manual = false;
            prompt.history = Some((history, exe));
        }
    }

    pub(crate) fn prompt_event(&mut self, event: Event, cx: &mut Cx) -> Result<()> {
        let Some(prompt) = self.prompt.as_mut() else {
            return Ok(());
        };
        let kind = prompt.kind;
        self.notice = None;
        match event {
            Event::Cancel => self.prompt = None,
            Event::ReadHistory => {
                let (game, path) = prompt.history.take().context("请重新选择游戏")?;
                self.prompt = None;
                self.read_history(game, path, cx)?;
            }
            Event::Manual => {
                prompt.manual = !prompt.manual;
                prompt.value.clear();
            }
            Event::Clear => prompt.value.clear(),
            Event::Paste => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|s| s.text())
                    .context("剪贴板中没有文本")?;
                let input = text.trim();
                ensure!(
                    input.len() <= 32768 && !input.chars().any(char::is_control),
                    "请粘贴一行完整内容"
                );
                prompt.value = input.to_owned();
            }
            Event::Import => {
                self.prompt = None;
                self.pick(
                    if kind == Connect::Beyond {
                        Pick::Beyond
                    } else {
                        Pick::Import
                    },
                    cx,
                );
            }
            Event::Submit => {
                ensure!(!self.media.offline(), "请先在设置中开启联网更新");
                ensure!(!prompt.value.trim().is_empty(), "请先粘贴内容");
                let value = prompt.value.trim().to_owned();
                match kind {
                    Connect::Battle => self.battle_connect(
                        ninix_hoyo_sdk::records::Session::parse(&value)?,
                        false,
                        cx,
                    )?,
                    Connect::Ledger => self.ledger_connect(value, cx)?,
                    Connect::Gacha | Connect::Beyond => {
                        self.wish_connect(value, kind == Connect::Beyond, cx)?
                    }
                }
                self.prompt = None;
            }
        }
        Ok(())
    }

    pub(in crate::ui) fn web_login(&mut self, cx: &mut Cx) -> Result<()> {
        ensure!(!self.media.offline(), "请先在设置中开启联网更新");
        ensure!(!self.signing_in, "官方窗口已打开，请切换到该窗口继续");
        self.battle.close_records();
        let game = self.lib.data.selected_game().unwrap_or(self.plan.game);
        let dir = self.lib.dir.clone();
        let marker = std::sync::Arc::new(crate::login::WindowSignal::default());
        let active = std::sync::Arc::downgrade(&marker);
        let epoch = self.battle.account_epoch();
        let task = std::thread::Builder::new()
            .name("official-account".into())
            .spawn(move || crate::login::open(&dir, active))?;
        self.prompt = None;
        self.signing_in = true;
        self.message("正在加载米哈游通行证…", false, cx);
        cx.spawn(async move |this, cx| {
            while !task.is_finished() {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(180))
                    .await;
                if !this
                    .update(cx, |app, _| {
                        !app.media.offline()
                            && app.battle.account_epoch() == epoch
                            && app.lib.data.selected_game().unwrap_or(app.plan.game) == game
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
            drop(marker);
            if !task.is_finished() {
                let _ = this.update(cx, |app, cx| {
                    app.signing_in = false;
                    cx.notify();
                });
                return;
            }
            let reply = task.join();
            let _ = this.update(cx, |app, cx| {
                app.signing_in = false;
                cx.notify();
                if app.battle.account_epoch() != epoch {
                    return;
                }
                let current = app.lib.data.selected_game().unwrap_or(app.plan.game);
                match reply {
                    Ok(Ok(Some(value))) if !app.media.offline() && current == game => {
                        if let Err(e) = app.battle_connect(value, false, cx) {
                            app.message(e.to_string(), true, cx);
                        }
                    }
                    Ok(Ok(Some(_))) => app.message("联网状态或游戏已切换，请重新登录", true, cx),
                    Ok(Ok(None)) => app.notice = None,
                    Ok(Err(e)) => app.message(crate::login::records_error(&e), true, cx),
                    _ => app.message(
                        "无法打开官方窗口，请检查 Microsoft Edge WebView2 运行时。",
                        true,
                        cx,
                    ),
                }
            });
        })
        .detach();
        Ok(())
    }
}
