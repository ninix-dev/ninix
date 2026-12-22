//! 抽卡页的游戏、账号与视图切换。单池分析和卡池对比共用记录筛选与时间线。
use super::*;
use crate::hoyo::{self, HistoryView};
use gpui::{ScrollHandle, Transformation, deferred, radians};
use ninix_core::{AccountAnalysis, PoolAnalysis};
use std::collections::{HashMap, HashSet};
use timeline::{Rank, Timeline};

mod cards;
mod dashboard;
mod icons;
mod scope;
mod timeline;
pub(super) use icons::fetch_catalog;

const MARGIN: f32 = 24.;
const COLUMN_GAP: f32 = 12.;

#[derive(Default)]
pub(crate) struct GachaView {
    selection: scope::Selection,
    loading: Option<u64>,
    game: Option<GameId>,
    comparing: bool,
    pools: ScrollHandle,
    accounts_open: bool,
    columns: ScrollHandle,
    ranks: HashMap<(usize, usize), Rank>,
    art: icons::Artwork,
    // 合并记录会更新分析结果和记录索引，届时需一并清空时间线缓存。
    histories: HashMap<String, Vec<Timeline>>,
}

impl GachaView {
    pub(crate) fn reset_records(&mut self) {
        // 保留图片句柄，等 `gacha_art` 拿到应用上下文后再释放纹理。
        let art = std::mem::take(&mut self.art);
        *self = Self {
            art,
            selection: std::mem::take(&mut self.selection),
            ..Default::default()
        };
        self.art.stop();
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Game(GameId),
    Accounts,
    Select(usize),
    Refresh,
    Authorize(bool),
    Revoke,
    Shift(f32),
    Rank(usize, Rank),
    Details(usize),
    Compare,
}

fn chevron(angle: f32) -> Svg {
    icon("chevron-right", 16., colors().subtle_text())
        .with_transformation(Transformation::rotate(radians(angle)))
}

fn column_width(width: f32, pools: usize) -> f32 {
    let capacity = ((width + COLUMN_GAP) / (262. + COLUMN_GAP)).floor() as usize;
    let visible = pools.min(capacity).max(1);
    (width + COLUMN_GAP) / visible as f32 - COLUMN_GAP
}

fn average(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |n| format!("{n:.2}"))
}

fn remaining(pool: &PoolAnalysis) -> Option<usize> {
    (pool.unknown_ranks == 0)
        .then_some(pool.hard_pity as usize)?
        .checked_sub(pool.current_pity)
        .filter(|&left| left > 0)
}

impl Ninix {
    pub(crate) fn gacha_event(&mut self, event: Event, cx: &mut Cx) -> anyhow::Result<()> {
        match event {
            Event::Game(game) => self.gacha_switch_game(game, cx)?,
            Event::Refresh => {
                self.gacha_view.accounts_open = false;
                self.history_refresh(hoyo::draws(self.gacha_game()), cx)?;
            }
            Event::Authorize(new_uid) => {
                self.gacha_view.accounts_open = false;
                self.gacha_prompt(new_uid, cx);
            }
            Event::Revoke => {
                self.gacha_view.accounts_open = false;
                self.gacha_revoke(cx)?;
            }
            Event::Accounts => self.gacha_view.accounts_open = true,
            Event::Select(index) => {
                self.gacha_view.accounts_open = false;
                if self.account != index && index < self.stats.len() {
                    self.gacha_select(index, cx)?;
                }
            }
            Event::Shift(step) => {
                let handle = &self.gacha_view.columns;
                let mut offset = handle.offset();
                offset.x = (offset.x - px(step)).clamp(-handle.max_offset().x, px(0.));
                handle.set_offset(offset);
            }
            Event::Rank(pool, rank) => {
                self.gacha_view.ranks.insert((self.account, pool), rank);
            }
            Event::Details(index) => {
                self.pool = index;
                self.gacha_view.comparing = false;
                self.gacha_view.pools.scroll_to_item(index);
            }
            Event::Compare => {
                if !self.gacha_analysis().is_some_and(|a| a.pools.len() > 1) {
                    return Ok(());
                }
                self.gacha_view.comparing = true;
                self.gacha_view.columns.scroll_to_item(self.pool);
            }
        }
        Ok(())
    }

    fn account_picker(&self, cx: &Cx) -> Div {
        let accounts = &self.lib.data.accounts;
        let label = self
            .gacha_account()
            .map_or_else(|| "选择账号".into(), |a| format!("UID {}", a.uid));
        let mut picker = div().relative().w(px(164.)).h(px(32.)).flex_none().child(
            press(cx, Action::Gacha(Event::Accounts))
                .size_full()
                .gap(px(6.))
                .px(px(10.))
                .rounded(px(9.))
                .bg(rgba(tint(colors().accent, 0x26)))
                .border_1()
                .border_color(rgb(colors().border))
                .hover(|s| s.bg(rgb(colors().hover)))
                .child(
                    text(label, 13., colors().text)
                        .min_w_0()
                        .flex_1()
                        .truncate(),
                )
                .child(chevron(std::f32::consts::FRAC_PI_2)),
        );
        if self.gacha_view.accounts_open {
            let mut list = col()
                .id("gacha-accounts")
                .absolute()
                .top_0()
                .left_0()
                .w(px(246.))
                .max_h(px(282.))
                .p(px(4.))
                .gap(px(2.))
                .rounded(px(8.))
                .bg(rgb(colors().elevated))
                .border_1()
                .border_color(rgb(colors().border))
                .shadow_lg()
                .occlude()
                .overflow_y_scroll()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.gacha_view.accounts_open = false;
                    cx.notify();
                }));
            for (i, account) in scope::choices(accounts, self.gacha_game()) {
                let active = i == self.account;
                list = list.child(
                    press(cx, Action::Gacha(Event::Select(i)))
                        .w_full()
                        .h(px(34.))
                        .px(px(8.))
                        .rounded(px(9.))
                        .when(active, |s| s.bg(rgb(colors().selection)))
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .child(
                            text(format!("UID {}", account.uid), 13., colors().text)
                                .min_w_0()
                                .flex_1()
                                .truncate(),
                        )
                        .when(active, |s| s.child(icon("check", 15., colors().primary))),
                );
            }
            list = list.child(divider());
            for (event, label) in [
                (Event::Refresh, "从游戏更新或换号"),
                (Event::Authorize(false), "手动授权当前 UID"),
                (Event::Authorize(true), "手动链接添加 UID"),
                (Event::Revoke, "解除当前 UID 授权"),
            ] {
                list = list.child(
                    press(cx, Action::Gacha(event))
                        .w_full()
                        .h(px(32.))
                        .px(px(8.))
                        .rounded(px(9.))
                        .justify_start()
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .child(text(label, 13., colors().text)),
                );
            }
            picker = picker.child(deferred(motion::enter(list, "account-picker", -6., 155)));
        }
        picker
    }

    fn gacha_header(&self, cx: &Cx, width: f32, game: GameId, pools: usize) -> Div {
        let name = match game {
            GameId::Genshin => "祈愿记录",
            GameId::StarRail => "跃迁记录",
            GameId::Zenless => "调频记录",
        };
        let mut head = row().h(px(44.)).w_full().flex_none().gap(px(8.)).child(
            strong(name, 23., colors().text)
                .whitespace_nowrap()
                .flex_none(),
        );
        let step = column_width(width, pools) + COLUMN_GAP;
        if self.gacha_view.comparing && step * pools as f32 > width + COLUMN_GAP + 0.5 {
            for direction in [-1., 1.] {
                let angle = if direction < 0. {
                    std::f32::consts::PI
                } else {
                    0.
                };
                head = head.child(
                    press(cx, Action::Gacha(Event::Shift(direction * step)))
                        .size(px(29.))
                        .rounded(px(9.))
                        .bg(rgba(tint(colors().accent, 0x26)))
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .tooltip(hint(if direction < 0. {
                            "上一列"
                        } else {
                            "下一列"
                        }))
                        .child(chevron(angle)),
                );
            }
        }
        head = head.child(space());
        if self.gacha_account().is_some() {
            head = head.child(self.account_picker(cx));
        }
        if let Some(progress) = self.wish.gacha_progress() {
            head = head
                .child(
                    text(progress, 13., colors().subtle_text())
                        .min_w_0()
                        .max_w(px(255.))
                        .truncate(),
                )
                .child(button(
                    cx,
                    Action::Wish(super::wish::Event::Cancel),
                    "x",
                    "取消",
                    false,
                ));
        } else {
            head = head.child(
                button(
                    cx,
                    Action::Gacha(Event::Refresh),
                    "refresh-cw",
                    "更新记录",
                    true,
                )
                .tooltip(hint(
                    if hoyo::draws(game).install(&self.lib.data).is_ok() {
                        "打开游戏里的历史记录，按游戏返回的 UID 自动同步。换号后也可以在这里更新。"
                    } else {
                        "使用当前 UID 的已保存授权更新。首次同步请添加游戏主程序。"
                    },
                )),
            );
        }
        head = head.child(button(
            cx,
            Action::Pick(Pick::Import),
            "upload",
            "导入",
            false,
        ));
        if self.gacha_analysis().is_some() {
            head = head.child(button(cx, Action::Export, "download", "导出", false));
        }
        if pools > 0 {
            let switch = if self.gacha_view.comparing {
                button(
                    cx,
                    Action::Gacha(Event::Details(self.pool)),
                    "chart-column",
                    "单池分析",
                    false,
                )
            } else {
                button(
                    cx,
                    Action::Gacha(Event::Compare),
                    "layout-grid",
                    "卡池对比",
                    false,
                )
            };
            head = head.child(switch.when(pools == 1, |s| {
                s.opacity(0.5)
                    .cursor_default()
                    .tooltip(hint("有多个卡池时可以并排对比"))
            }));
        }
        head
    }

    pub(crate) fn gacha(&self, cx: &Cx, width: f32, height: f32) -> Div {
        let width = (width - 2. * MARGIN).max(1.);
        if self.gacha_view.loading.is_some() {
            return col()
                .h(px(height))
                .items_center()
                .justify_center()
                .child(subtitle("正在读取抽卡记录…"));
        }
        let selected = self.gacha_analysis();
        let game = self.gacha_game();
        let history = hoyo::draws(game);
        let installed = history.install(&self.lib.data).is_ok();
        let pools = selected.map_or(0, |a| a.pools.len());
        let mut body = col()
            .w_full()
            .h(px(height))
            .px(px(MARGIN))
            .pb(px(20.))
            .gap(px(8.))
            .overflow_hidden()
            .child(self.gacha_header(cx, width, game, pools));
        if self.gacha_home_game().is_none() {
            let mut games = row().gap(px(8.)).flex_none();
            for option in GameId::ALL {
                games = games.child(chip(
                    cx,
                    Action::Gacha(Event::Game(option)),
                    option.title(),
                    option == game,
                ));
            }
            if !installed && selected.is_some() {
                games = games.child(space()).child(button(
                    cx,
                    Action::Pick(Pick::History(history)),
                    "folder-open",
                    "选择游戏程序",
                    false,
                ));
            }
            body = body.child(games);
        }
        let Some(account) = selected.filter(|_| pools > 0) else {
            let progress = self.wish.gacha_progress();
            let (action, glyph, label) = if progress.is_some() {
                (Action::Wish(super::wish::Event::Cancel), "x", "取消更新")
            } else if installed {
                (Action::Gacha(Event::Refresh), "refresh-cw", "从游戏更新")
            } else {
                (
                    Action::Pick(Pick::History(history)),
                    "folder-open",
                    "选择游戏程序",
                )
            };
            return body.child(
                glass()
                    .flex_1()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .gap(px(14.))
                    .child(stars())
                    .child(strong(
                        format!("{}暂无抽卡记录", game.title()),
                        22.,
                        colors().text,
                    ))
                    .child(subtitle(if let Some(status) = progress {
                        status
                    } else if installed {
                        "打开游戏内的抽卡历史，授权后即可同步。也可以直接拖入 UIGF 文件。"
                    } else {
                        "选择游戏主程序后，打开游戏内的抽卡历史。已有 UIGF 文件可直接拖入。"
                    }))
                    .child(
                        row()
                            .gap(px(10.))
                            .child(button(cx, action, glyph, label, true))
                            .child(button(
                                cx,
                                Action::Pick(Pick::Import),
                                "folder-open",
                                "导入备份",
                                false,
                            ))
                            .child(button(
                                cx,
                                if installed {
                                    Action::Standard
                                } else {
                                    Action::Gacha(Event::Authorize(false))
                                },
                                "external-link",
                                if installed {
                                    "了解 UIGF 格式"
                                } else {
                                    "使用已有链接"
                                },
                                false,
                            )),
                    ),
            );
        };
        let histories = &self.gacha_view.histories[&account.account_id];
        let content = if self.gacha_view.comparing {
            self.gacha_cards(cx, account, histories, column_width(width, pools))
        } else {
            self.gacha_dashboard(cx, account, &histories[self.pool], width, height)
        };
        body.child(content)
    }
}
