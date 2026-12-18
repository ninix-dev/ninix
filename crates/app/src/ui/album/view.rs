use super::*;
use crate::ui::home::hint;

const GAP: f32 = 12.;
const BAR: f32 = 32.;
const FIRST_ROW: f32 = BAR + 10.;
const OPTIONS: f32 = BAR + GAP;
const DAY: f32 = 48.;
const RADIUS: f32 = 4.;
const PHOTO_W: f32 = 206.;
const PHOTO_H: f32 = 116.;

fn caption(value: impl Into<String>) -> Div {
    text(value, 14., colors().text)
        .font_family("Segoe UI")
        .opacity(0.9)
}

fn tool(cx: &Cx, event: Option<Event>, label: &'static str) -> Stateful<Div> {
    let control = if let Some(event) = event {
        press(cx, Action::Album(event)).hover(|s| s.bg(rgba(0xffffff20)))
    } else {
        row().id(label).flex_none().justify_center().opacity(0.45)
    };
    control
        .w(px(24. + 14. * label.chars().count() as f32))
        .h(px(BAR))
        .rounded(px(5.))
        .bg(rgba(0xffffff0e))
        .border_1()
        .border_color(rgba(0xffffff07))
        .child(text(label, 14., 0xffffff))
}

fn control(cx: &Cx, event: Event, icon: &str, label: &str) -> Stateful<Div> {
    button(cx, Action::Album(event), icon, label, false)
        .h(px(BAR))
        .px(px(12.))
        .rounded(px(8.))
        .gap(px(6.))
}

fn inactive(label: &str) -> Div {
    row()
        .h(px(BAR))
        .px(px(12.))
        .rounded(px(8.))
        .gap(px(6.))
        .border_1()
        .border_color(rgb(colors().border))
        .bg(rgb(colors().hover))
        .opacity(0.45)
        .child(strong(label, 14., colors().text))
}

// 按固定行高和间距预留完整的滚动区域，只为可见行及上下各两行创建 GPUI 元素。
struct Grid {
    tile: [f32; 2],
    height: f32,
    offset: f32,
    current_day: usize,
    headings: Vec<(f32, usize)>,
    rows: Vec<(f32, Range<usize>)>,
}

impl Grid {
    fn layout(days: &[Range<usize>], width: f32, viewport: f32, offset: f32, multi: bool) -> Self {
        let columns = ((width + GAP) / (PHOTO_W + GAP)).floor().max(1.) as usize;
        let stride = PHOTO_H + GAP;
        // 首组日期显示在工具栏内，后续分组才单独预留标题高度。
        let first_row = FIRST_ROW + if multi { OPTIONS } else { 0. };
        let height = first_row
            + days.len().saturating_sub(1) as f32 * DAY
            + days
                .iter()
                .map(|d| d.len().div_ceil(columns) as f32 * stride)
                .sum::<f32>();
        let offset = offset.clamp(0., (height + 16. - viewport).max(0.));
        let top = offset - 2. * stride;
        let bottom = offset + viewport + 2. * stride;
        let mut grid = Self {
            tile: [PHOTO_W, PHOTO_H],
            height,
            offset,
            current_day: 0,
            headings: Vec::new(),
            rows: Vec::new(),
        };
        let mut y = first_row;
        for day in days {
            if y - FIRST_ROW > bottom {
                break;
            }
            if y - first_row <= offset {
                grid.current_day = day.start;
            } else {
                grid.headings.push((y - FIRST_ROW, day.start));
            }
            let count = day.len().div_ceil(columns);
            let first = ((top - y) / stride).floor().max(0.) as usize;
            let end = ((bottom - y) / stride).ceil().max(0.) as usize;
            for r in first..end.min(count) {
                let start = day.start + r * columns;
                grid.rows
                    .push((y + r as f32 * stride, start..(start + columns).min(day.end)));
            }
            y += count as f32 * stride + DAY;
        }
        grid
    }

    fn range(&self) -> Range<usize> {
        match (self.rows.first(), self.rows.last()) {
            (Some((_, a)), Some((_, b))) => a.start..b.end,
            _ => 0..0,
        }
    }
}

impl Ninix {
    pub(crate) fn album(&self, cx: &Cx, width: f32) -> Div {
        let album = &self.album;
        let gallery = &album.gallery;
        let mut height = f32::from(album.scroll.bounds().size.height);
        if height <= 0. {
            height = 558.;
        }
        if let Some(preview) = &gallery.preview {
            return gallery.viewer(cx, preview, height);
        }
        if gallery.folders {
            return album.folders(cx);
        }
        if gallery.index.shots.is_empty() {
            return page()
                .child(self.album_bar(cx, 0))
                .child(self.album_empty(cx, height));
        }
        let grid = Grid::layout(
            &gallery.index.days,
            (width - 80. - 24.).max(1.),
            height,
            -f32::from(album.scroll.offset().y),
            gallery.multi,
        );
        album.request_rows(grid.range(), cx);
        let mut body = col().relative().w_full().flex_none().h(px(grid.height));
        for (y, i) in grid.headings {
            body = body.child(
                row()
                    .absolute()
                    .left_0()
                    .top(px(y))
                    .h(px(BAR))
                    .child(gallery.date(i)),
            );
        }
        for (y, items) in grid.rows {
            body = body.child(
                row()
                    .absolute()
                    .left_0()
                    .top(px(y))
                    .gap(px(GAP))
                    .w_full()
                    .children(items.map(|i| gallery.tile(cx, i, grid.tile))),
            );
        }
        // 将工具栏固定在可见区域顶部，滚动到底部时也能选择和转换截图。
        body.child(
            self.album_bar(cx, grid.current_day)
                .id("album-toolbar")
                .occlude()
                .absolute()
                .left_0()
                .top(px(grid.offset))
                .when(grid.offset > 0., |s| {
                    s.bg(rgb(colors().surface)).rounded(px(8.))
                }),
        )
    }

    fn album_bar(&self, cx: &Cx, day: usize) -> Div {
        let album = &self.album;
        let gallery = &album.gallery;
        let total = gallery.index.shots.len();
        let mut line = row()
            .h(px(BAR))
            .w_full()
            .pr(px(4.))
            .gap(px(GAP))
            .child(if total > 0 {
                gallery.date(day)
            } else {
                text("游戏截图", 14., colors().text)
            });
        if let Some((done, count)) = album.progress {
            line = line.child(text(
                format!("转换中  {done} / {count}"),
                13.,
                colors().primary,
            ));
        } else if let Some((exe, _)) = &album.output
            && self.album_exe() == Some(exe)
        {
            line = line.child(control(cx, Event::ShowOutput, "folder-open", "导出目录"));
        }
        line = line.child(space());
        if self.album_exe().is_some() {
            line = line
                .child(caption(total.to_string()))
                .child(tool(
                    cx,
                    (total > 0).then_some(Event::Multi),
                    if gallery.multi {
                        "取消多选"
                    } else {
                        "多选"
                    },
                ))
                .child(
                    tool(cx, (total > 0).then_some(Event::Convert), "批量转换")
                        .when(gallery.convert, |s| s.border_color(rgb(colors().primary))),
                )
                .child(tool(cx, Some(Event::Folders), "管理截图文件夹"));
        }
        let mut bar = col().w_full().flex_none().child(line);
        if gallery.multi {
            let count = gallery.selected.len();
            let mut options = row()
                .mt(px(GAP))
                .pr(px(4.))
                .h(px(BAR))
                .gap(px(12.))
                .child(control(
                    cx,
                    Event::All,
                    "",
                    if count == total {
                        "取消全选"
                    } else {
                        "全选"
                    },
                ))
                .child(text(format!("已选 {count} 张"), 14., colors().primary))
                .child(space());
            if gallery.convert {
                options = options
                    .child(subtitle(if count == 0 {
                        "选择截图后再选择格式"
                    } else if gallery.beside {
                        "在原图目录新建文件夹，保留原图"
                    } else {
                        "选择保存位置后新建文件夹，保留原图"
                    }))
                    .child(
                        control(
                            cx,
                            Event::Beside,
                            if gallery.beside { "check" } else { "" },
                            "存到原图目录",
                        )
                        .when(gallery.beside, |s| s.border_color(rgb(colors().primary))),
                    );
                for (format, label) in [(Format::Jpg, "转为 JPG"), (Format::Png, "转为 PNG")] {
                    options = if count == 0 || album.progress.is_some() {
                        options.child(inactive(label))
                    } else {
                        options.child(control(cx, Event::Export(format), "", label))
                    };
                }
            } else {
                options = options.child(subtitle("点击截图选择，再用「批量转换」另存副本"));
            }
            bar = bar.child(options);
        }
        bar
    }

    fn album_empty(&self, cx: &Cx, height: f32) -> Div {
        let gallery = &self.album.gallery;
        let mut body = col()
            .w_full()
            .flex_none()
            .h(px((height - 138.).max(240.)))
            .items_center()
            .justify_center()
            .gap(px(14.))
            .child(
                row()
                    .size(px(74.))
                    .rounded(px(20.))
                    .justify_center()
                    .bg(rgba(tint(colors().accent, 0x26)))
                    .child(icon("image", 34., colors().subtle_text())),
            );
        if gallery.scanning {
            return body.child(subtitle("正在读取截图…"));
        }
        if self.album_exe().is_none() {
            return body
                .child(strong("先添加游戏", 18., colors().text))
                .child(subtitle("选择主程序后，这里会显示该游戏的截图。"))
                .child(button(
                    cx,
                    Action::Pick(Pick::Game),
                    "plus",
                    "添加游戏",
                    false,
                ));
        }
        body = body.child(strong("还没有截图", 18., colors().text));
        if let Some(folder) = gallery.index.folders.iter().find(|f| f.builtin) {
            body = body.child(
                text(
                    format!("游戏截图目录  {}", folder.path.display()),
                    13.,
                    colors().subtle_text(),
                )
                .max_w_full()
                .truncate(),
            );
        }
        body.child(subtitle(
            "在游戏中截图后点击刷新，或添加存放 JPG、PNG、WebP 图片的文件夹。",
        ))
        .child(
            row()
                .gap(px(GAP))
                .child(control(cx, Event::Refresh, "refresh-cw", "刷新截图"))
                .child(control(cx, Event::Add, "plus", "添加截图文件夹")),
        )
    }
}

impl Album {
    fn folders(&self, cx: &Cx) -> Div {
        let body = page().child(
            row()
                .h(px(BAR))
                .gap(px(10.))
                .child(strong("管理截图文件夹", 20., colors().text))
                .child(space())
                .when(self.saving, |s| s.child(subtitle("正在保存…")))
                .child(control(cx, Event::Refresh, "refresh-cw", "刷新截图"))
                .child(control(cx, Event::Add, "plus", "添加文件夹"))
                .child(control(cx, Event::Folders, "x", "返回截图")),
        );
        let mut list = glass()
            .rounded(px(12.))
            .flex_none()
            .p(px(18.))
            .gap(px(12.))
            .child(subtitle(
                "仅显示当前游戏的文件夹。只读取文件夹第一层，移除文件夹会保留全部原图。",
            ));
        for (i, folder) in self.gallery.index.folders.iter().enumerate() {
            let path = folder.path.display().to_string();
            let mut line = row()
                .gap(px(12.))
                .h(px(44.))
                .child(icon(
                    "folder-open",
                    18.,
                    if folder.available {
                        colors().primary
                    } else {
                        colors().muted
                    },
                ))
                .child(
                    text(
                        if folder.builtin {
                            "游戏默认"
                        } else {
                            "自定义"
                        },
                        13.,
                        colors().subtle_text(),
                    )
                    .w(px(60.)),
                )
                .child(
                    text(&path, 14., colors().text)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .id(("album-source", i))
                        .tooltip(hint(path)),
                );
            if folder.available {
                line = line.child(control(cx, Event::OpenFolder(i), "external-link", "打开"));
            } else {
                line = line.child(text("暂不可用", 13., colors().warning));
            }
            if !folder.builtin {
                line = line.child(control(cx, Event::Remove(i), "minus", "移除"));
            }
            list = list.child(divider()).child(line);
        }
        if self.gallery.index.folders.is_empty() {
            list = list.child(subtitle(if self.gallery.scanning {
                "正在读取…"
            } else {
                "请添加截图所在的文件夹。"
            }));
        }
        body.child(list)
    }
}

impl Gallery {
    fn date(&self, index: usize) -> Div {
        caption(self.index.shots[index].time.format("%Y-%m-%d").to_string())
    }

    fn tile(&self, cx: &Cx, i: usize, [w, h]: [f32; 2]) -> Stateful<Div> {
        let shot = &self.index.shots[i];
        let selected = self.selected.contains(&i);
        let mut tile = press(cx, Action::Album(Event::Click(i)))
            .relative()
            .group("album-shot")
            .w(px(w))
            .h(px(h))
            .rounded(px(RADIUS))
            .overflow_hidden()
            .bg(rgba(tint(colors().accent, 0x26)))
            .tooltip(hint(
                shot.path.file_name().unwrap_or_default().to_string_lossy(),
            ));
        tile = match self.thumbs.get(&i) {
            Some(Some(image)) => tile.child(
                img(image.clone())
                    .size_full()
                    .rounded(px(RADIUS))
                    .object_fit(ObjectFit::Cover),
            ),
            Some(None) => tile.child(text("无法预览", 13., colors().subtle_text())),
            None => tile.child(icon("image", 22., colors().muted)),
        };
        tile = tile.child(
            layer()
                .flex()
                .items_end()
                .justify_center()
                .pb(px(5.))
                .rounded(px(RADIUS))
                .bg(fade(180., 0x040c2000, 0x040c20ba))
                .opacity(0.)
                .group_hover("album-shot", |s| s.opacity(1.))
                .child(text(
                    shot.time.format("%H:%M:%S").to_string(),
                    12.,
                    0xffffff,
                )),
        );
        if self.multi {
            tile = tile
                .when(selected, |s| {
                    s.child(
                        layer()
                            .rounded(px(RADIUS))
                            .border_2()
                            .border_color(rgb(colors().primary))
                            .bg(rgba(tint(colors().primary, 0x20))),
                    )
                })
                .child(
                    row()
                        .absolute()
                        .top(px(8.))
                        .right(px(8.))
                        .size(px(20.))
                        .justify_center()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(if selected {
                            colors().primary
                        } else {
                            colors().text
                        }))
                        .bg(rgba(if selected {
                            tint(colors().primary, 0xff)
                        } else {
                            tint(colors().surface, 0xd9)
                        }))
                        .when(selected, |s| {
                            s.child(icon("check", 15., colors().background))
                        }),
                );
        }
        tile
    }

    fn viewer(&self, cx: &Cx, preview: &Preview, height: f32) -> Div {
        let i = preview.index;
        let shot = &self.index.shots[i];
        let count = self.index.shots.len();
        let mut bar = row()
            .h(px(BAR))
            .gap(px(10.))
            .child(control(cx, Event::Close, "layout-grid", "返回截图"))
            .child(text(
                format!("{} / {count}", i + 1),
                14.,
                colors().subtle_text(),
            ))
            .child(space());
        if i > 0 {
            bar = bar.child(control(cx, Event::Click(i - 1), "", "上一张"));
        }
        if i + 1 < count {
            bar = bar.child(control(cx, Event::Click(i + 1), "", "下一张"));
        }
        bar = bar
            .child(control(cx, Event::Original, "external-link", "打开原图"))
            .child(control(cx, Event::Reveal, "folder-open", "在文件夹中显示"));
        let mut frame = row()
            .w_full()
            .flex_none()
            .h(px((height - 148.).max(260.)))
            .rounded(px(10.))
            .overflow_hidden()
            .bg(rgba(0x00000033))
            .justify_center();
        let mut footer = row().gap(px(12.)).child(
            text(shot.path.display().to_string(), 13., colors().subtle_text())
                .flex_1()
                .min_w_0()
                .truncate(),
        );
        frame = match &preview.photo {
            Some(Ok(photo)) => {
                let (w, h) = photo.dimensions;
                footer = footer.child(text(format!("{w} × {h}"), 13., colors().text));
                frame.child(
                    img(photo.image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .with_animation(("album-photo", i), motion::ease(190), |s, t| s.opacity(t)),
                )
            }
            Some(Err(_)) => frame.child(subtitle(
                "无法预览这张截图，请检查图片大小和格式，或点击「打开原图」。",
            )),
            None => frame.child(subtitle("正在加载大图…")),
        };
        page()
            .gap(px(12.))
            .child(bar)
            .child(frame)
            .child(footer.child(text(shot.time.to_string(), 13., colors().subtle_text())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_respects_date_boundaries_and_limits_visible_rows() {
        let days = [0..2, 2..13, 13..10_013];
        let top = Grid::layout(&days, 1080., 618., 0., false);
        assert_eq!(top.tile, [206., 116.]);
        assert_eq!(top.current_day, 0);
        assert_eq!(top.headings[0], (176., 2));
        assert_eq!(top.rows[0].0, 42.);
        assert_eq!(top.rows[1].0, 218.);
        assert_eq!(top.rows[0].1, 0..2);
        assert_eq!(top.rows[1].1, 2..7);
        assert_eq!(top.rows[3].1, 12..13);
        assert!(top.range().len() < 50);
        let bottom = Grid::layout(&days, 1080., 618., top.height, false);
        assert_eq!(bottom.current_day, 13);
        assert_eq!(bottom.range().end, 10_013);
        assert!(bottom.range().len() < 50);
        assert_eq!(bottom.height, top.height);
    }

    #[test]
    fn selection_moves_rows_below_toolbar_at_all_window_widths() {
        let days = [0..1, 1..11, 11..32];
        for (width, cols) in [(856., 3), (860., 4), (1080., 5), (1176., 5), (1296., 6)] {
            let grid = Grid::layout(&days, width, 560., 0., true);
            assert_eq!(grid.tile, [206., 116.]);
            assert_eq!(grid.rows[0].0, 86.);
            assert_eq!(grid.rows[1].1.len(), cols);
            let scroll = grid.headings[0].0 - OPTIONS;
            let next = Grid::layout(&days, width, 560., scroll, true);
            assert_eq!(next.current_day, 1);
            assert_eq!(next.rows[1].0 - scroll, 86.);
        }
    }
}
