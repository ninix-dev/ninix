use super::*;
use crate::hoyo::{self, HistoryView};
use gpui::{ScrollHandle, Transformation, deferred, radians};
use ninix_core::{AccountAnalysis, PoolAnalysis};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

mod cards;
mod icons;
mod scope;
mod timeline;
pub(super) use icons::fetch_catalog;

const PAGE_SIZE: usize = 8;
const MARGIN: f32 = 24.;
const COLUMN_GAP: f32 = 12.;

#[derive(Default)]
pub(crate) struct GachaView {
    selection: scope::Selection,
    loaded: HashSet<String>,
    loading: Option<u64>,
    game: Option<GameId>,
    details: bool,
    accounts_open: bool,
    columns: ScrollHandle,
    four_star: HashSet<(usize, usize)>,
    art: icons::Artwork,
    // 合并记录会更新分析结果和记录索引，届时需一并清空时间线缓存。
    histories: RefCell<HashMap<usize, Vec<Rc<timeline::Timeline>>>>,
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
    Rank(usize, bool),
    Details(usize),
    Overview,
}

fn chevron(angle: f32) -> Svg {
    icon("chevron-right", 16., colors().subtle_text())
        .with_transformation(Transformation::rotate(radians(angle)))
}

fn compact(control: Stateful<Div>) -> Stateful<Div> {
    control.h(px(32.)).px(px(11.)).rounded(px(9.))
}

fn column_width(width: f32, pools: usize) -> f32 {
    let capacity = ((width + COLUMN_GAP) / (262. + COLUMN_GAP)).floor() as usize;
    let visible = pools.min(capacity).max(1);
    (width + COLUMN_GAP) / visible as f32 - COLUMN_GAP
}

fn average(n: Option<f64>) -> String {
    n.map(|value| format!("{value:.1}"))
        .unwrap_or_else(|| "—".into())
}

fn distribution(pool: &PoolAnalysis, high: &str) -> Div {
    let max = pool
        .buckets
        .iter()
        .map(|b| b.count)
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    let mut chart = row().gap(px(7.)).w_full().items_end();
    for bucket in &pool.buckets {
        let value = bucket.count;
        chart = chart.child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(5.))
                .items_center()
                .child(num(
                    value.to_string(),
                    13.,
                    if value > 0 {
                        colors().text
                    } else {
                        colors().muted
                    },
                ))
                .child(
                    div()
                        .w_full()
                        .h(px(3. + (value as f32 / max) * 72.))
                        .rounded(px(9.))
                        .bg(if value > 0 {
                            fade(
                                180.,
                                tint(colors().secondary, 0xff),
                                tint(colors().primary, 0xff),
                            )
                        } else {
                            fade(
                                180.,
                                tint(colors().accent, 0x40),
                                tint(colors().accent, 0x26),
                            )
                        }),
                )
                .child(text(&bucket.label, 11., colors().subtle_text()).whitespace_nowrap()),
        );
    }
    panel()
        .flex_1()
        .min_w_0()
        .justify_between()
        .child(
            row()
                .justify_between()
                .child(heading(
                    "chart-column",
                    &format!("{high}出货分布"),
                    colors().primary,
                ))
                .child(subtitle(&format!("共 {} 次", pool.five_stars))),
        )
        .child(chart)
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
                    self.act(Action::Account(index), cx)?;
                    self.gacha_view.columns.set_offset(Default::default());
                }
            }
            Event::Shift(step) => {
                let handle = &self.gacha_view.columns;
                let mut offset = handle.offset();
                offset.x = (offset.x - px(step)).clamp(-handle.max_offset().x, px(0.));
                handle.set_offset(offset);
            }
            Event::Rank(pool, four) => {
                let key = (self.account, pool);
                if four {
                    self.gacha_view.four_star.insert(key);
                } else {
                    self.gacha_view.four_star.remove(&key);
                }
            }
            Event::Details(index) => {
                self.act(Action::Pool(index), cx)?;
                self.gacha_view.details = true;
            }
            Event::Overview => {
                self.gacha_view.details = false;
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
            strong(name, 20., colors().text)
                .whitespace_nowrap()
                .flex_none(),
        );
        let step = column_width(width, pools) + COLUMN_GAP;
        if !self.gacha_view.details && step * pools as f32 > width + COLUMN_GAP + 0.5 {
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
                        .tooltip(super::home::hint(if direction < 0. {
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
                .child(compact(button(
                    cx,
                    Action::Wish(super::wish::Event::Cancel),
                    "x",
                    "取消",
                    false,
                )));
        } else {
            head = head.child(
                compact(button(
                    cx,
                    Action::Gacha(Event::Refresh),
                    "refresh-cw",
                    "更新记录",
                    false,
                ))
                .tooltip(super::home::hint(
                    if hoyo::draws(game).install(&self.lib.data).is_ok() {
                        "打开游戏里的历史记录，按游戏返回的 UID 自动同步。换号后也可以在这里更新。"
                    } else {
                        "使用当前 UID 的已保存授权更新。首次同步请添加游戏主程序。"
                    },
                )),
            );
        }
        head = head.child(compact(button(
            cx,
            Action::Pick(Pick::Import),
            "upload",
            "导入",
            false,
        )));
        if self.gacha_analysis().is_some() {
            head = head.child(compact(button(
                cx,
                Action::Export,
                "folder-open",
                "导出",
                false,
            )));
        }
        if pools > 0 {
            let (event, glyph, label) = if self.gacha_view.details {
                (Event::Overview, "layout-grid", "分池记录")
            } else {
                (
                    Event::Details(self.pool.min(pools - 1)),
                    "chart-column",
                    "分析详情",
                )
            };
            head = head.child(compact(button(
                cx,
                Action::Gacha(event),
                glyph,
                label,
                false,
            )));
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
                games = games.child(space()).child(compact(button(
                    cx,
                    Action::Pick(Pick::History(history)),
                    "folder-open",
                    "选择游戏程序",
                    false,
                )));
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
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(14.))
                    .child(stars())
                    .child(strong(
                        format!("{}暂无抽卡记录", game.title()),
                        18.,
                        colors().text,
                    ))
                    .child(subtitle(if let Some(status) = progress {
                        status
                    } else if installed {
                        "在游戏里打开抽卡历史，点「从游戏更新」。以后进入本页自动同步。"
                    } else {
                        "选择对应游戏的主程序并打开游戏内抽卡历史，即可自动同步。"
                    }))
                    .child(
                        row()
                            .gap(px(10.))
                            .child(compact(button(cx, action, glyph, label, true)))
                            .child(compact(button(
                                cx,
                                Action::Pick(Pick::Import),
                                "folder-open",
                                "导入备份",
                                false,
                            )))
                            .child(compact(button(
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
                            ))),
                    ),
            );
        };
        if self.gacha_view.details {
            return body.child(
                col()
                    .id(format!("gacha-detail-{}-{}", self.account, self.pool))
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(motion::enter(
                        self.gacha_details(cx, account, width),
                        "analysis",
                        9.,
                        180,
                    )),
            );
        }
        body.child(self.gacha_cards(cx, account, column_width(width, pools)))
    }

    fn gacha_details(&self, cx: &Cx, account: &AccountAnalysis, width: f32) -> Div {
        let (high, mid) = ranks(account.game);
        let mut body = page().child(
            panel().py(px(18.)).child(
                row()
                    .child(block(
                        "账号总抽数",
                        account.total_pulls.to_string(),
                        colors().text,
                    ))
                    .child(block(
                        high,
                        account.five_stars.to_string(),
                        colors().warning,
                    ))
                    .child(block(
                        mid,
                        account.four_stars.to_string(),
                        colors().secondary,
                    ))
                    .child(block(
                        &format!("平均每个{high}所需抽数"),
                        average(account.average_five),
                        colors().primary,
                    )),
            ),
        );
        if account.unknown_ranks > 0 {
            body = body.child(text(
                format!(
                    "有 {} 条记录缺少稀有度。稀有度统计可能偏低，相关卡池无法带入规划。",
                    account.unknown_ranks
                ),
                13.,
                colors().warning,
            ));
        }
        let Some(pool) = account.pools.get(self.pool) else {
            return body.child(panel().child(subtitle("此账号还没有抽卡记录。")));
        };
        let mut tabs = row().gap(px(8.)).flex_wrap();
        for (i, p) in account.pools.iter().enumerate() {
            tabs = tabs.child(
                chip(
                    cx,
                    Action::Pool(i),
                    format!("{}   {} 抽", p.label, p.total_pulls),
                    self.pool == i,
                )
                .max_w(px(width))
                .overflow_hidden(),
            );
        }
        let hard = pool.hard_pity as usize;
        let valid = pool.unknown_ranks == 0 && pool.current_pity < hard;
        let mut detail = panel()
            .when(width >= 900., |s| s.w(px(354.)))
            .gap(px(11.))
            .justify_between()
            .child(
                row()
                    .gap(px(10.))
                    .child(icon("sparkles", 20., colors().warning))
                    .child(
                        strong(&pool.label, 18., colors().text)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    ),
            );
        if valid {
            detail = detail
                .child(
                    row()
                        .gap(px(9.))
                        .child(num(pool.current_pity.to_string(), 30., colors().text))
                        .child(subtitle(&format!("/ {hard} 抽")))
                        .child(space())
                        .child(text(
                            format!("最多再 {} 抽", hard - pool.current_pity),
                            13.,
                            colors().primary,
                        )),
                )
                .child(meter("pity", pool.current_pity, hard, colors().primary));
        } else {
            detail = detail.child(text(
                if hard == 0 {
                    "没有适用的硬保底规则"
                } else {
                    "记录不完整，无法可靠推算保底"
                },
                13.,
                colors().warning,
            ));
        }
        let range = match (pool.best_five, pool.worst_five) {
            (Some(a), Some(b)) => format!("最早 {a}  ·  最晚 {b}"),
            _ => format!("还未抽到{high}"),
        };
        detail = detail.child(
            row()
                .justify_between()
                .child(subtitle(&range))
                .child(subtitle(&format!("平均 {} 抽", average(pool.average_five)))),
        );
        if valid && rules::rule_for(account.game, &pool.pool).is_some_and(|r| r.targetable) {
            detail = detail.child(button(
                cx,
                Action::PlanFromPool,
                "arrow-right",
                "带入保底规划",
                false,
            ));
        }
        body = body.child(tabs).child(
            div()
                .flex()
                .when(width < 900., |s| s.flex_col())
                .gap(px(18.))
                .child(detail)
                .child(distribution(pool, high).when(width < 900., |s| s.flex_none().h(px(216.)))),
        );
        let history = &pool.five_history;
        let mut header = row()
            .gap(px(12.))
            .child(heading("star", &format!("{high}记录"), colors().warning))
            .child(space());
        let pages = history.len().div_ceil(PAGE_SIZE);
        if pages > 1 {
            if self.history > 0 {
                header = header.child(button(
                    cx,
                    Action::History(self.history - 1),
                    "",
                    "上一页",
                    false,
                ));
            }
            header = header.child(subtitle(&format!("{} / {pages}", self.history + 1)));
            if self.history + 1 < pages {
                header = header.child(button(
                    cx,
                    Action::History(self.history + 1),
                    "",
                    "下一页",
                    false,
                ));
            }
        }
        let mut entries = panel().gap(px(12.)).child(header).child(text(
            "按导入记录计算。首个间隔从最早记录起算，末尾未出货部分不计入平均值。",
            12.,
            colors().subtle_text(),
        ));
        for pull in history
            .iter()
            .skip(self.history * PAGE_SIZE)
            .take(PAGE_SIZE)
        {
            entries = entries.child(divider()).child(
                row()
                    .gap(px(16.))
                    .child(icon("sparkle", 16., colors().warning))
                    .child(strong(&pull.name, 15., colors().text).flex_1().truncate())
                    .child(text(&pull.time, 13., colors().subtle_text()))
                    .child(
                        strong(format!("{} 抽", pull.pity_used), 15., colors().warning)
                            .w(px(75.))
                            .text_right(),
                    ),
            );
        }
        if history.is_empty() {
            entries = entries.child(subtitle("该卡池暂无出货记录。"));
        }
        body.child(entries)
    }
}
