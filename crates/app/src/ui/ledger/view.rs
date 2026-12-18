use super::*;
use std::collections::BTreeSet;

fn account_name(account: &Account) -> String {
    format!(
        "{}  ·  •••• {:04}",
        account.session.server,
        account.uid % 10_000
    )
}

fn month_name(filter: Option<Month>) -> String {
    filter.map_or_else(
        || "全部月份".into(),
        |(year, month)| format!("{year} 年 {month} 月"),
    )
}

fn titlebar(cx: &Cx, book: &Book) -> Div {
    let mut header = row()
        .h(px(44.))
        .gap(px(12.))
        .child(strong("账号记录", 20., colors().text))
        .child(space());
    if let Some(account) = book.accounts.get(book.selected) {
        header = header.child(
            press(cx, Action::Ledger(Event::Accounts))
                .h(px(36.))
                .px(px(12.))
                .gap(px(9.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(colors().border))
                .bg(rgba(tint(colors().surface, 0xd9)))
                .hover(|s| s.bg(rgb(colors().hover)))
                .child(icon("user", 16., colors().subtle_text()))
                .child(text(account_name(account), 14., colors().text))
                .child(icon("chevron-right", 14., colors().subtle_text())),
        );
    } else {
        header = header.child(
            row()
                .w(px(140.))
                .h(px(36.))
                .px(px(12.))
                .gap(px(9.))
                .rounded(px(10.))
                .border_1()
                .border_color(rgb(colors().border))
                .child(icon("user", 16., colors().muted))
                .child(text("暂无账号", 14., colors().muted)),
        );
    }
    if book.connecting {
        header.child(strong("正在验证…", 14., colors().warning))
    } else {
        header.child(button(
            cx,
            Action::Connect(crate::Connect::Ledger),
            "",
            "输入 URL",
            true,
        ))
    }
}

fn account_picker(cx: &Cx, book: &Book) -> Div {
    let mut choices = row().flex_wrap().justify_end().gap(px(8.));
    for (i, account) in book.accounts.iter().enumerate() {
        choices = choices.child(chip(
            cx,
            Action::Ledger(Event::Select(i)),
            format!("账号 {}   {}", i + 1, account_name(account)),
            i == book.selected,
        ));
    }
    choices.child(button(
        cx,
        Action::Ledger(Event::Disconnect),
        "x",
        "结束当前会话",
        false,
    ))
}

fn category_list(cx: &Cx, game: GameId, book: &Book, width: f32, height: f32) -> Div {
    let mut list = glass()
        .w(px((width * 0.21).clamp(157., 220.)))
        .flex_none()
        .rounded(px(15.))
        .p(px(8.))
        .gap(px(4.));
    let account = book.accounts.get(book.selected);
    for (index, category) in categories(game).iter().enumerate() {
        let active = book.category == index;
        let color = if active {
            colors().primary
        } else {
            colors().subtle_text()
        };
        let mut item = press(cx, Action::Ledger(Event::Category(index)))
            .w_full()
            .h(px((height / 11.).clamp(40., 55.)))
            .rounded(px(9.))
            .px(px(10.))
            .gap(px(10.))
            .when(active, |s| s.bg(rgb(colors().selection)))
            .hover(|s| s.bg(rgb(colors().hover)))
            .child(icon(
                match category.name {
                    "原粹树脂" | "开拓力" | "电量" => "clock",
                    "圣遗物" | "遗器" | "驱动盘" => "layout-grid",
                    "武器" | "光锥" | "音擎" => "wand-sparkles",
                    "事象凝核" | "绮刻之楔" => "beyond",
                    "创世结晶" | "古老梦华" | "菲林底片" => "sparkles",
                    "礼包" => "star",
                    _ => "sparkle",
                },
                17.,
                color,
            ))
            .child(strong(category.name, 14., color))
            .child(space());
        if let Some(history) = account.and_then(|a| a.history.get(&index)) {
            if history.loading {
                item = item.child(text("…", 14., colors().primary));
            } else if history.loaded {
                item = item.child(num(history.records.len().to_string(), 12., colors().muted));
            }
        }
        list = list.child(item);
    }
    list
}

fn month_picker(cx: &Cx, history: &History) -> Div {
    let mut choices = row().flex_wrap().gap(px(7.)).child(chip(
        cx,
        Action::Ledger(Event::Month(None)),
        "全部月份",
        history.month.is_none(),
    ));
    let months: BTreeSet<_> = history.records.iter().map(month).collect();
    for m in months.into_iter().rev() {
        choices = choices.child(chip(
            cx,
            Action::Ledger(Event::Month(Some(m))),
            month_name(Some(m)),
            history.month == Some(m),
        ));
    }
    choices
}

fn introduction(cx: &Cx, game: GameId, verifying: bool) -> Div {
    let section = if game == GameId::Genshin {
        "货币记录"
    } else {
        "自助查询"
    };
    let title = if verifying {
        "正在验证官方查询链接…".into()
    } else {
        format!("查看{}的货币与道具流水", game.title())
    };
    col()
        .flex_1()
        .min_h(px(240.))
        .items_center()
        .justify_center()
        .gap(px(12.))
        .text_center()
        .child(icon("ledger", 32., colors().primary))
        .child(strong(title, 17., colors().text))
        .child(text(
            format!("游戏菜单  →  反馈  →  服务中心  →  {section}"),
            14.,
            colors().subtle_text(),
        ))
        .child(text(
            "复制完整网页链接，点击右上角「输入 URL」。",
            13.,
            colors().subtle_text(),
        ))
        .child(text(
            "链接和明细仅在本次运行中保留，请勿分享链接。",
            12.,
            colors().muted,
        ))
        .child(button(
            cx,
            Action::Go(Page::Gacha),
            "sparkles",
            "前往抽卡记录",
            false,
        ))
}

fn summary(history: &History) -> Div {
    let mut income = 0_i128;
    let mut spent = 0_i128;
    let mut count = 0;
    for item in history.filtered() {
        count += 1;
        if let Some(n) = item.amount {
            income += i128::from(n.max(0));
            spent += i128::from(n.min(0));
        }
    }
    let total = history.records.len();
    let label = if history.month.is_some() {
        format!("已加载 {total} 条  ·  当月 {count} 条")
    } else {
        format!("已加载 {total} 条")
    };
    row()
        .gap(px(18.))
        .flex_wrap()
        .child(text(label, 13., colors().subtle_text()))
        .when(income != 0, |s| {
            s.child(num(format!("+{income}"), 16., colors().success))
        })
        .when(spent != 0, |s| {
            s.child(num(spent.to_string(), 16., colors().error))
        })
}

fn table(history: &History, height: f32) -> Div {
    let mut table = col().child(
        row()
            .gap(px(16.))
            .h(px(32.))
            .child(text("时间", 12., colors().muted).w(px(145.)))
            .child(text("来源与物品", 12., colors().muted).flex_1())
            .child(text("变动", 12., colors().muted)),
    );
    for item in history
        .filtered()
        .skip(history.page * PAGE_SIZE)
        .take(PAGE_SIZE)
    {
        let (delta, color) = match item.amount {
            Some(n) if n > 0 => (format!("+{n}"), colors().success),
            Some(n) if n < 0 => (n.to_string(), colors().error),
            Some(_) => ("0".into(), colors().subtle_text()),
            None => ("—".into(), colors().muted),
        };
        let detail = if item.description.is_empty() {
            "—"
        } else {
            &item.description
        };
        table = table.child(divider()).child(
            row()
                .gap(px(16.))
                .min_h(px(((height - 260.) / PAGE_SIZE as f32).clamp(30., 47.)))
                .child(
                    text(
                        item.time.format("%Y-%m-%d %H:%M:%S").to_string(),
                        13.,
                        colors().subtle_text(),
                    )
                    .font_family("Segoe UI")
                    .w(px(145.))
                    .flex_none(),
                )
                .child(text(detail, 14., colors().text).min_w_0().flex_1())
                .child(num(delta, 14., color).flex_none()),
        );
    }
    table
}

fn pagination(cx: &Cx, history: &History, offline: bool) -> Div {
    let pages = history.pages();
    let mut bar = row().gap(px(9.)).justify_end().flex_wrap();
    if history.page > 0 {
        bar = bar.child(chip(cx, Action::Ledger(Event::Previous), "上一页", false));
    }
    bar = bar.child(text(
        format!("{} / {pages}", history.page + 1),
        13.,
        colors().subtle_text(),
    ));
    if history.page + 1 < pages {
        bar = bar.child(chip(cx, Action::Ledger(Event::Next), "下一页", false));
    } else if history.next.is_some() && !offline && !history.loading {
        bar = bar.child(chip(cx, Action::Ledger(Event::More), "加载更多", true));
    } else if history.next.is_none() {
        bar = bar.child(text("已到末页", 12., colors().muted));
    }
    bar
}

fn details(cx: &Cx, book: &Book, name: &str, height: f32, offline: bool) -> Div {
    let empty = History::default();
    let history = book.history().unwrap_or(&empty);
    let mut head = row()
        .gap(px(14.))
        .flex_wrap()
        .child(strong(name, 17., colors().text));
    if !history.records.is_empty() {
        head = head.child(button(
            cx,
            Action::Ledger(Event::Months),
            "calendar",
            &month_name(history.month),
            false,
        ));
    }
    head = head.child(space());
    if history.loading {
        head = head.child(text("正在加载…", 13., colors().primary));
    } else if !offline {
        head = head.child(button(
            cx,
            Action::Ledger(Event::Refresh),
            "refresh-cw",
            "刷新",
            false,
        ));
    }
    let mut content = col().gap(px(10.)).flex_1().child(head);
    if book.show_months {
        content = content.child(month_picker(cx, history));
    }
    if let Some(error) = &history.error {
        content = content.child(text(error, 13., colors().error));
    }
    if history.records.is_empty() {
        let message = if history.loading {
            "正在读取官方记录"
        } else if history.error.is_some() {
            "未能加载明细"
        } else if history.loaded {
            "官方查询暂未返回此类记录"
        } else if offline {
            "本次会话中还未加载这类记录"
        } else {
            "点击刷新，获取此类记录"
        };
        return content.child(
            col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .child(icon("calendar", 28., colors().muted))
                .child(text(message, 14., colors().subtle_text())),
        );
    }
    content
        .child(summary(history))
        .child(table(history, height))
        .child(space())
        .child(pagination(cx, history, offline))
}

impl Ninix {
    pub(crate) fn ledger(&self, cx: &Cx, width: f32, height: f32) -> Div {
        let game = self.ledger_game();
        let empty = Book::default();
        let book = self.ledger.games.get(&game).unwrap_or(&empty);
        let offline = self.media.offline();
        let mut body = page().gap(px(12.)).child(titlebar(cx, book));
        if book.show_accounts {
            body = body.child(account_picker(cx, book));
        }
        if offline {
            body = body.child(text(OFFLINE, 13., colors().warning));
        }
        if let Some(error) = &book.connection_error {
            body = body.child(text(error, 13., colors().error));
        }
        let content = if book.accounts.is_empty() {
            introduction(cx, game, book.connecting)
        } else {
            details(
                cx,
                book,
                categories(game)[book.category].name,
                height,
                offline,
            )
        };
        body.child(
            div()
                .flex()
                .gap(px(14.))
                .items_start()
                .child(category_list(cx, game, book, width, height))
                .child(
                    glass()
                        .rounded(px(15.))
                        .flex_1()
                        .min_w_0()
                        .min_h(px((height - 72.).clamp(345., 690.)))
                        .p(px(if width > 780. { 20. } else { 14. }))
                        .child(content),
                ),
        )
    }
}
