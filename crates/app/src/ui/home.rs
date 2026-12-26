//! 首页负责组合资讯、快捷入口和启动区，游戏栏与便笺由独立模块绘制。
use super::*;
use crate::media::Mode;
use gpui::{Bounds, Pixels};
use motion::Hot;

use super::navigation::TOP;
mod news;
pub(super) use news::EXPANDED_NEWS;

pub(super) const EDGE: f32 = 28.;
const SHORTCUT_TOP: f32 = 20.;
const PANEL_GAP: f32 = 10.;
const SHORTCUT_SIZE: f32 = 40.;
pub(super) const SHORTCUT_HEIGHT: f32 = 2. * SHORTCUT_SIZE + 2. + 8.;
pub(super) const GAME_RAIL_WIDTH: f32 = 56.;
pub(super) const FLYOUT_TOP: f32 = TOP + SHORTCUT_TOP + SHORTCUT_HEIGHT + PANEL_GAP;
pub(super) const FLYOUT_RIGHT: f32 = EDGE + GAME_RAIL_WIDTH + PANEL_GAP;
pub(super) const GLASS_OPACITY: f32 = 0.88;
pub(super) const LAUNCH_HEIGHT: f32 = 44.;
pub(super) const LAUNCH_WIDTH: f32 = 188.;
const LAUNCH_GAP: f32 = 12.;
const PROCESS_HINT_HEIGHT: f32 = 43.;
// 上下留出相同空间，游戏栏始终以窗口为中心，避开快捷入口和启动区的进程提示。
pub(super) const GAME_RAIL_INSET: f32 = {
    let bottom = EDGE + LAUNCH_GAP + LAUNCH_HEIGHT + LAUNCH_GAP + PROCESS_HINT_HEIGHT + PANEL_GAP;
    if FLYOUT_TOP > bottom {
        FLYOUT_TOP
    } else {
        bottom
    }
};
fn session_clock(seconds: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn process_hint(session: &crate::store::Session) -> Div {
    let info = row()
        .min_w(px(200.))
        .max_w(px(260.))
        .h(px(PROCESS_HINT_HEIGHT))
        .px(px(16.))
        .rounded(px(10.))
        .bg(rgba(0x141821f2))
        .font_family("Segoe UI")
        .whitespace_nowrap()
        .child(
            text(&session.executable, 14., 0xe3e5eb)
                .min_w_0()
                .truncate(),
        )
        .when_some(session.pid, |s, pid| {
            s.child(text(format!(" ({pid})"), 14., 0xe3e5eb).flex_none())
        });
    row()
        .absolute()
        .bottom(px(LAUNCH_HEIGHT + LAUNCH_GAP))
        .right_0()
        .w(px(260.))
        .justify_center()
        .child(motion::enter(info, "process-info", 6., 130))
}

impl Ninix {
    fn launch_area(&self, cx: &Cx, poster: Bounds<Pixels>) -> Div {
        // 每个状态都保留同一个主操作位置。只有辅助操作使用毛玻璃。
        let glass = || {
            frosted(self.artwork(cx), poster, GLASS_OPACITY, LAUNCH_HEIGHT / 2.)
                .h(px(LAUNCH_HEIGHT))
        };
        let data = &self.lib.data;
        let mut controls = row().gap(px(10.));
        if self.downloads.has_other_tasks(data)
            || (self.downloads.preloading(data).is_some()
                && (self.lib.running(data.selected) || self.lib.starting(data.selected)))
        {
            controls = controls.child(self.downloads.task_shortcut(cx, glass()));
        }
        if let Some(task) = self.downloads.inline_task(data) {
            return controls.child(task.home_progress(cx, glass()));
        }
        if let Some(product) = data.preview {
            if let Some(game) = product.installer() {
                return controls.child(self.downloads.install_button(cx, game, glass()));
            }
            return controls.child(
                press_named(cx, Action::Pick(Pick::Locate(product)), "locate-local")
                    .w(px(LAUNCH_WIDTH))
                    .h(px(LAUNCH_HEIGHT))
                    .gap(px(8.))
                    .rounded_full()
                    .shadow_md()
                    .bg(rgb(colors().primary))
                    .hover(|s| s.bg(rgb(crate::theme::blend(colors().primary, 0xffffff, 0.15))))
                    .tooltip(hint(format!("选择已安装的《{}》主程序", product.title())))
                    .child(icon("folder-open", 17., colors().on_primary()))
                    .child(strong("定位游戏", 15., colors().on_primary())),
            );
        }

        let i = data.selected;
        let name = data.current_name().unwrap_or("游戏");
        let session = self.lib.session(i);
        let hover = self.hovered == Some(Hot::Launch);
        let fg = colors().on_primary();
        let mut launch = if session.is_some() {
            glass()
        } else {
            row()
                .rounded_full()
                .shadow_md()
                .h(px(LAUNCH_HEIGHT))
                .bg(rgb(colors().primary))
        }
        .relative()
        .w(px(LAUNCH_WIDTH));

        if let Some(session) = session {
            launch = launch
                .child(
                    row()
                        .id("running-timer")
                        .on_hover(Hot::Launch.watch(cx))
                        .flex_1()
                        .h_full()
                        .pl(px(10.))
                        .gap(px(8.))
                        .justify_center()
                        // Segoe UI 数字的可见中心偏下，微调两侧使圆点与数字对齐。
                        .child(
                            div()
                                .relative()
                                .top(px(1.))
                                .rounded_full()
                                .size(px(7.))
                                .bg(rgb(colors().success)),
                        )
                        .child(
                            num(session_clock(session.seconds()), 16., 0xffffff)
                                .relative()
                                .bottom(px(1.))
                                .whitespace_nowrap(),
                        ),
                )
                .when(hover, |s| s.child(process_hint(session)));
        } else if self
            .downloads
            .preloading(data)
            .is_some_and(|task| task.busy())
        {
            // 保留启动按钮的位置。暂停预下载释放安装锁之后，才可启动当前游戏。
            launch = launch.child(
                row()
                    .id("preload-locked")
                    .flex_1()
                    .h_full()
                    .pl(px(10.))
                    .justify_center()
                    .tooltip(hint("请先暂停预下载，再启动游戏"))
                    .child(strong("开始游戏", 15., fg).opacity(0.58)),
            );
        } else if self.lib.starting(i) {
            launch = launch.child(row().flex_1().pl(px(10.)).justify_center().child(strong(
                "正在启动…",
                15.,
                fg,
            )));
        } else {
            let (event, label, tip) = match self.home_update() {
                Some(downloads::HomeUpdate::Game(version)) => (
                    Action::Download(downloads::Event::Manage(i)),
                    "更新游戏",
                    format!("查看 {name} {version} 更新"),
                ),
                Some(downloads::HomeUpdate::Plugin) => (
                    Action::Download(downloads::Event::Plugins(i)),
                    "更新插件",
                    format!("查看{name}的插件更新"),
                ),
                Some(downloads::HomeUpdate::Hot) => (
                    Action::Download(downloads::Event::Manage(i)),
                    "热更新",
                    format!("查看{name}的游戏内资源更新"),
                ),
                None => (Action::Launch(i), "开始游戏", format!("启动{name}")),
            };
            launch = launch.child(
                press(cx, event)
                    .relative()
                    .on_hover(Hot::Launch.watch(cx))
                    .flex_1()
                    .h_full()
                    .pl(px(10.))
                    .rounded_full()
                    .tooltip(hint(tip))
                    .child(
                        row()
                            .relative()
                            .w_full()
                            .h_full()
                            .justify_center()
                            .child(strong(label, 15., fg))
                            .with_spring(
                                "launch-label",
                                motion::spring(f32::from(hover)),
                                move |s, t| {
                                    s.left(px((-6. * t).round())).child(
                                        icon("chevron-right", 16., fg)
                                            .absolute()
                                            .opacity(t.clamp(0., 1.))
                                            .right(px(8. + 8. * (1. - t))),
                                    )
                                },
                            ),
                    ),
            );
        }
        launch = launch.child(
            press(cx, Action::GameSettings(game_settings::Event::Open))
                .on_hover(Hot::Gear.watch(cx))
                .tooltip(hint(format!("{name} · 游戏设置")))
                .size(px(LAUNCH_HEIGHT))
                .rounded_full()
                .hover(|s| s.bg(rgba(0xffffff38)))
                .child(motion::rotate(
                    icon(
                        "settings",
                        18.,
                        if session.is_some() { 0xffffff } else { fg },
                    ),
                    self.hovered == Some(Hot::Gear),
                    0.,
                    std::f32::consts::FRAC_PI_4,
                )),
        );

        let seconds = self.lib.seconds(i);
        let minutes = seconds.saturating_add(30) / 60;
        let elapsed = format!("{}h {}m", minutes / 60, minutes % 60);
        controls
            .child(
                glass().child(
                    press_named(cx, Action::Playtime(playtime::Event::Open), "time")
                        .h_full()
                        .px(px(16.))
                        .gap(px(8.))
                        .rounded_full()
                        .tooltip(hint(format!(
                            "{name} · 累计游玩 {} · 查看游玩统计",
                            duration(seconds)
                        )))
                        .hover(|s| s.bg(rgba(0xffffff20)))
                        .child(icon("clock", 16., 0xeeeeff))
                        .child(num(elapsed, 14., 0xffffff).max_w(px(90.)).truncate()),
                ),
            )
            .child(launch)
    }

    fn shortcut_bar(&self, cx: &Cx, panel: impl Fn() -> Div) -> Div {
        let mut bar = row()
            .absolute()
            .right(px(EDGE))
            .top(px(SHORTCUT_TOP))
            .items_start()
            .gap(px(PANEL_GAP));
        if let Some(game) = self.lib.data.selected_game() {
            bar = bar.child(panel().child(self.daily_summary(cx, game)));
        }
        let mut shortcuts = self.shortcuts().take(2).enumerate().peekable();
        if shortcuts.peek().is_some() {
            let mut links = panel()
                .flex_col()
                .w(px(GAME_RAIL_WIDTH))
                .p(px(4.))
                .gap(px(2.));
            for (i, link) in shortcuts {
                links = links.child(
                    press(cx, Action::Shortcut(i))
                        .w_full()
                        .h(px(SHORTCUT_SIZE))
                        .rounded(px(11.))
                        .tooltip(hint(&link.title))
                        .hover(|s| s.bg(rgba(0xffffff20)))
                        .child(if link.title == "版本亮点" {
                            icon("moon", 23., 0xe1edff).into_any_element()
                        } else {
                            img(link.image.clone())
                                .size(px(26.))
                                .object_fit(ObjectFit::Contain)
                                .into_any_element()
                        }),
                );
            }
            bar = bar.child(links);
        }
        bar
    }

    pub(super) fn home(&self, cx: &Cx, width: f32, height: f32, poster: Bounds<Pixels>) -> Div {
        let data = &self.lib.data;
        let game = data.feed_game();
        let panel = || frosted_panel(self.artwork(cx), poster, 0.80);
        let mut scene = col()
            .relative()
            .size_full()
            .justify_end()
            .items_center()
            .px(px(EDGE))
            .pb(px(EDGE))
            .child(self.shortcut_bar(cx, panel));
        if game.is_some()
            && self.mode() == Mode::Video
            && self.media.frame.is_some()
            && let Some(logo) = self
                .current_feed()
                .filter(|_| {
                    self.official_background()
                        .is_none_or(|bg| bg.theme.is_none())
                })
                .and_then(|f| f.logo.as_ref())
        {
            scene = scene.child(
                img(logo.clone())
                    .absolute()
                    .left(px(width * 0.10))
                    .top(px(10.))
                    .w(px(width * 0.077))
                    .h(px(height * 0.075))
                    .object_fit(ObjectFit::Contain),
            );
        }
        let mut launch = col().flex_none().items_end().gap(px(LAUNCH_GAP));
        if let Some(card) = self.preload_card(cx, poster) {
            launch = launch.child(card);
        } else if let Some(game) = game
            && self.mode() == Mode::Video
            && !(self.hovered == Some(Hot::Launch) && self.lib.running(data.selected))
        {
            let status = if self.media.movie_error.is_some() {
                Some("视频不可用 · 已回退至图片")
            } else if self.media.downloading.contains(&game) {
                Some("正在缓存背景视频…")
            } else {
                None
            };
            if let Some(label) = status {
                launch = launch.child(
                    press_named(cx, Action::Go(Page::Background), "status")
                        .rounded(px(10.))
                        .bg(rgba(tint(colors().surface, 0x98)))
                        .px(px(12.))
                        .py(px(6.))
                        .child(text(label, 12., colors().text)),
                );
            }
        }
        let left = if game.is_some() {
            self.news(cx, panel())
        } else if let Some(product) = data.preview {
            panel()
                .gap(px(12.))
                .p(px(12.))
                .child(self.game_icon(product.title(), 40.))
                .child(
                    col()
                        .gap(px(3.))
                        .child(strong(
                            format!("{} · {}", product.title(), product.vendor()),
                            15.,
                            0xffffff,
                        ))
                        .child(text(
                            format!(
                                "选择游戏目录中的 {}",
                                product.local_executable().unwrap_or("主程序")
                            ),
                            13.,
                            0xe3e5eb,
                        )),
                )
        } else {
            panel()
                .p(px(8.))
                .gap(px(8.))
                .child(button(
                    cx,
                    Action::Pick(Pick::Wallpaper),
                    "image",
                    "更换背景",
                    false,
                ))
                .child(button(
                    cx,
                    Action::Reveal(data.selected),
                    "folder-open",
                    "安装目录",
                    false,
                ))
        };
        let launch = launch
            .pr(px(8.))
            .pb(px(LAUNCH_GAP))
            .child(self.launch_area(cx, poster).mr(px(4.)));
        scene.child(
            row()
                .w_full()
                .items_end()
                .justify_between()
                .gap(px(28.))
                .child(left)
                .child(launch),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::session_clock;

    #[test]
    fn session_clock_preserves_elapsed_hours_and_zero_padding() {
        for (seconds, label) in [
            (0, "00:00:00"),
            (5, "00:00:05"),
            (59, "00:00:59"),
            (60, "00:01:00"),
            (3599, "00:59:59"),
            (3600, "01:00:00"),
            (86400, "24:00:00"),
            (360125, "100:02:05"),
        ] {
            assert_eq!(session_clock(seconds), label);
        }
    }
}
