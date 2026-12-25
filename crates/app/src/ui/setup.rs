//! 安装程序独立运行，不打开游戏库、读取配置或发起网络请求。
use super::*;
use crate::{
    art::Assets,
    fixed_window::WELCOME,
    setup::{Outcome, Package, available},
};
use gpui::{App, FocusHandle, KeyDownEvent, PathPromptOptions};
use onboarding::{ACCENT, MUTED};
use std::{cell::Cell, process::Command, rc::Rc};

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Ready,
    Browse,
    Confirm,
    Closing,
    Installing,
    Done,
}

struct Setup {
    package: Package,
    focus: FocusHandle,
    stage: Stage,
    space: Option<u64>,
    error: Option<String>,
    installed: Rc<Cell<bool>>,
}

pub(crate) fn run(package: Package) {
    let installed = Rc::new(Cell::new(false));
    let result = installed.clone();
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            cx.set_reduce_motion(motion::reduced());
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            cx.open_window(WELCOME.options(cx), move |window, cx| {
                WELCOME.attach(window);
                let view = cx.new(|cx| {
                    let mut view = Setup {
                        package,
                        focus: cx.focus_handle(),
                        stage: Stage::Ready,
                        space: None,
                        error: None,
                        installed,
                    };
                    view.check_space(cx);
                    view
                });
                let weak = view.downgrade();
                window.on_window_should_close(cx, move |_, cx| {
                    weak.upgrade().is_none_or(|view| !view.read(cx).busy())
                });
                view
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    if !result.get() {
        std::process::exit(1);
    }
}

impl Setup {
    fn busy(&self) -> bool {
        matches!(self.stage, Stage::Closing | Stage::Installing)
    }

    fn check_space(&mut self, cx: &mut Context<Self>) {
        self.space = None;
        let dir = self.package.dir.clone();
        let query = cx.background_spawn(async move {
            let free = available(&dir);
            (dir, free)
        });
        cx.spawn(async move |this, cx| {
            let (dir, free) = query.await;
            let _ = this.update(cx, |view, cx| {
                if view.package.dir == dir {
                    view.space = free;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        if self.stage != Stage::Ready || self.package.installed.is_some() {
            return;
        }
        self.stage = Stage::Browse;
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            prompt: Some("选择安装位置".into()),
            ..storage::paths(true)
        });
        cx.spawn(async move |this, cx| {
            let response = dialog.await;
            let _ = this.update(cx, |view, cx| {
                view.stage = Stage::Ready;
                match response {
                    Ok(Ok(Some(mut paths))) => {
                        if let Some(mut dir) = paths.pop() {
                            if !dir
                                .file_name()
                                .is_some_and(|name| name.eq_ignore_ascii_case("Ninix"))
                            {
                                dir.push("Ninix");
                            }
                            view.package.dir = dir;
                            view.error = None;
                            view.check_space(cx);
                        }
                    }
                    Ok(Ok(None)) => (),
                    _ => view.error = Some("无法打开目录选择窗口，请重试。".into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn proceed(&mut self, cx: &mut Context<Self>) {
        if self.stage == Stage::Done {
            match Command::new(self.package.dir.join("Ninix.exe"))
                .current_dir(&self.package.dir)
                .spawn()
            {
                Ok(_) => cx.quit(),
                Err(_) => {
                    self.error = Some("无法启动 Ninix，请从开始菜单打开。".into());
                    cx.notify();
                }
            }
            return;
        }
        if !matches!(self.stage, Stage::Ready | Stage::Confirm) {
            return;
        }
        let approved = self.stage == Stage::Confirm;
        self.stage = if approved {
            Stage::Closing
        } else {
            Stage::Installing
        };
        self.error = None;
        cx.notify();
        let package = self.package.clone();
        let worker = cx.background_spawn(async move { package.install(approved) });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |view, cx| {
                view.stage = match result {
                    Ok(Outcome::Running) => Stage::Confirm,
                    Ok(Outcome::Installed) => {
                        view.installed.set(true);
                        Stage::Done
                    }
                    Err(error) => {
                        view.error = Some(error.to_string());
                        Stage::Ready
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Confirm => {
                self.stage = Stage::Ready;
                cx.notify();
            }
            Stage::Ready | Stage::Done => cx.quit(),
            _ => (),
        }
    }

    fn location(&self, cx: &Context<Self>) -> Div {
        let version = env!("CARGO_PKG_VERSION");
        let mut info = row().gap(px(7.));
        if let Some(old) = &self.package.installed {
            info = info
                .child(text("当前版本", 13., MUTED))
                .child(num(old, 14., 0xffffff))
                .when(old != version, |s| {
                    s.child(icon("arrow-right", 15., MUTED))
                        .child(num(version, 14., ACCENT))
                })
                .when(old == version, |s| {
                    s.child(text("·  将重新安装此版本", 13., MUTED))
                });
        } else {
            info = info
                .child(text(
                    format!("需要 {}", game_settings::size(self.package.size_kib * 1024)),
                    13.,
                    MUTED,
                ))
                .when_some(self.space, |s, n| {
                    s.child(text(
                        format!("·  可用 {}", game_settings::size(n)),
                        13.,
                        MUTED,
                    ))
                });
        }
        col()
            .gap(px(10.))
            .child(strong("安装位置", 14., 0xffffff))
            .child(
                onboarding::path(self.package.dir.display().to_string()).when(
                    self.package.installed.is_none() && self.stage == Stage::Ready,
                    |s| {
                        s.child(onboarding::change())
                            .cursor_pointer()
                            .hover(|s| s.border_color(rgb(ACCENT)))
                            .on_click(cx.listener(|view, _, _, cx| view.browse(cx)))
                    },
                ),
            )
            .child(info)
    }

    fn buttons(&self, action: &str, cancel: &str, cx: &Context<Self>) -> Div {
        let enabled = self.stage != Stage::Browse;
        row()
            .w_full()
            .gap(px(16.))
            .child(space())
            .child(
                row()
                    .id("cancel")
                    .h(px(44.))
                    .px(px(14.))
                    .rounded_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgba(0xffffff14)))
                    .child(text(cancel, 14., 0xeef2ff))
                    .on_click(cx.listener(|view, _, _, cx| view.cancel(cx))),
            )
            .child(onboarding::primary(action, enabled).when(enabled, |s| {
                s.on_click(cx.listener(|view, event: &gpui::ClickEvent, _, cx| {
                    // 防止双击「立即更新」时顺带确认关闭启动器。
                    if event.click_count() <= 1 {
                        view.proceed(cx);
                    }
                }))
            }))
    }

    fn content(&self, cx: &Context<Self>) -> Div {
        let update = self.package.installed.is_some();
        let panel = col().gap(px(24.));
        let (panel, action, cancel) = match self.stage {
            Stage::Ready | Stage::Browse => {
                let (title, note, action) = if update {
                    (
                        "更新 Ninix",
                        "在原目录更新启动器，保留游戏、配置和用户数据。",
                        "立即更新",
                    )
                } else {
                    (
                        "安装 Ninix",
                        "安装完成后，可从当前用户的开始菜单打开 Ninix。",
                        "立即安装",
                    )
                };
                (
                    panel
                        .child(onboarding::heading(title, note))
                        .child(self.location(cx)),
                    action,
                    "取消",
                )
            }
            Stage::Confirm => (
                panel
                    .child(onboarding::heading(
                        "Ninix 正在运行",
                        "是否自动关闭启动器并继续更新？",
                    ))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(icon("info", 16., ACCENT))
                            .child(text("请先结束游戏、下载和登录操作。", 14., 0xeef2ff)),
                    ),
                "关闭并更新",
                "暂不更新",
            ),
            Stage::Done => (
                panel.child(
                    row()
                        .gap(px(16.))
                        .child(
                            row()
                                .size(px(46.))
                                .rounded_full()
                                .justify_center()
                                .bg(rgb(colors().success))
                                .child(icon("check", 25., colors().background)),
                        )
                        .child(onboarding::heading(
                            if update {
                                "更新完成"
                            } else {
                                "安装完成"
                            },
                            concat!("Ninix ", env!("CARGO_PKG_VERSION"), " 已就绪"),
                        )),
                ),
                "启动 Ninix",
                "完成",
            ),
            Stage::Closing | Stage::Installing => {
                let title = if update {
                    "正在更新 Ninix"
                } else {
                    "正在安装 Ninix"
                };
                let note = if self.stage == Stage::Closing {
                    "正在等待启动器退出，随后将更新程序文件。"
                } else {
                    "正在准备程序文件，请稍候。"
                };
                return panel.child(onboarding::heading(title, note));
            }
        };
        panel
            .when_some(self.error.as_deref(), |s, e| s.child(onboarding::error(e)))
            .child(self.buttons(action, cancel, cx))
    }
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.is_focused(window) {
            self.focus.focus(window, cx);
        }
        onboarding::frame(window, &self.focus, self.content(cx)).on_key_down(cx.listener(
            |view, event: &KeyDownEvent, _, cx| match event.keystroke.key.as_str() {
                "enter" if !event.is_held => view.proceed(cx),
                "escape" => view.cancel(cx),
                "o" if event.keystroke.modifiers.control => view.browse(cx),
                _ => (),
            },
        ))
    }
}
