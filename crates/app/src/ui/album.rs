//! 每个已登记的游戏安装目录都有独立的相册和外部截图来源。
use super::*;
use crate::art;
use anyhow::{Context as _, Result, ensure};
use files::{Format, Index};
use gpui::{PathPromptOptions, Pixels, Point, RenderImage, ScrollHandle, Task};
use std::{
    collections::{BTreeSet, HashMap},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

mod files;
mod view;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Refresh,
    Folders,
    Add,
    Remove(usize),
    OpenFolder(usize),
    Multi,
    All,
    Convert,
    Beside,
    Export(Format),
    ShowOutput,
    Click(usize),
    Close,
    Original,
    Reveal,
}

#[derive(Default)]
pub(crate) struct Album {
    pub(crate) scroll: ScrollHandle,
    generation: u64,
    gallery: Gallery,
    saving: bool,
    // 用户切换游戏后，已启动的导出仍会继续，因此进度和结果独立于当前相册。
    progress: Option<(usize, usize)>,
    output: Option<(PathBuf, PathBuf)>,
}

#[derive(Default)]
struct Gallery {
    index: Index,
    scanning: bool,
    folders: bool,
    multi: bool,
    convert: bool,
    beside: bool,
    selected: BTreeSet<usize>,
    visible: Range<usize>,
    decoding: bool,
    thumbs: HashMap<usize, Option<Arc<RenderImage>>>,
    preview: Option<Preview>,
}

struct Preview {
    index: usize,
    offset: Point<Pixels>,
    photo: Option<Result<Photo>>,
    _load: Task<()>,
}

struct Photo {
    image: Arc<RenderImage>,
    dimensions: (u32, u32),
}

fn photo(path: &Path, width: u32, height: u32) -> Result<Photo> {
    let source = files::decode(path)?;
    let dimensions = (source.width(), source.height());
    let image = if source.width() > width || source.height() > height {
        source.thumbnail(width, height)
    } else {
        source
    };
    Ok(Photo {
        image: art::texture(image),
        dimensions,
    })
}

impl Album {
    fn close_preview(&mut self, cx: &mut Cx) {
        if let Some(preview) = self.gallery.preview.take() {
            self.scroll.set_offset(preview.offset);
            if let Some(Ok(photo)) = preview.photo {
                cx.drop_image(photo.image, None);
            }
        }
    }

    fn show(&mut self, index: usize, cx: &mut Cx) -> Result<()> {
        let path = self
            .gallery
            .index
            .shots
            .get(index)
            .context("请刷新截图列表")?
            .path
            .clone();
        self.close_preview(cx);
        let offset = self.scroll.offset();
        self.scroll.set_offset(Default::default());
        let work = cx.background_spawn(async move { photo(&path, 2048, 1536) });
        let load = cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(preview) = &mut app.album.gallery.preview
                    && preview.index == index
                {
                    preview.photo = Some(result);
                    cx.notify();
                }
            });
        });
        self.gallery.preview = Some(Preview {
            index,
            offset,
            photo: None,
            _load: load,
        });
        Ok(())
    }

    // 即使最后一个显示图片的元素已移除，GPUI 图集仍会保留纹理。
    // 仅保留可见行和上下少量预加载行的纹理，其余主动释放。
    fn request_rows(&self, visible: Range<usize>, cx: &Cx) {
        if self.gallery.visible == visible {
            return;
        }
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |app, cx| {
                let album = &mut app.album;
                if album.generation != generation {
                    return;
                }
                album.gallery.thumbs.retain(|id, cached| {
                    if visible.contains(id) {
                        return true;
                    }
                    if let Some(image) = cached.take() {
                        cx.drop_image(image, None);
                    }
                    false
                });
                album.gallery.visible = visible;
                album.load_next(cx);
            });
        })
        .detach();
    }

    // 每次只解码一张截图，再按最新可见范围选下一张，避免快速滚动时把跳过的原图也排进队列。
    fn load_next(&mut self, cx: &mut Cx) {
        let gallery = &mut self.gallery;
        if gallery.decoding || gallery.preview.is_some() || gallery.folders {
            return;
        }
        let Some(i) = gallery
            .visible
            .clone()
            .find(|i| !gallery.thumbs.contains_key(i))
        else {
            return;
        };
        let path = gallery.index.shots[i].path.clone();
        gallery.decoding = true;
        let generation = self.generation;
        let work = cx.background_spawn(async move { photo(&path, 412, 232).ok().map(|p| p.image) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                let album = &mut app.album;
                if album.generation != generation {
                    return;
                }
                album.gallery.decoding = false;
                if album.gallery.visible.contains(&i) {
                    album.gallery.thumbs.insert(i, result);
                    cx.notify();
                }
                album.load_next(cx);
            });
        })
        .detach();
    }
}

impl Ninix {
    fn album_exe(&self) -> Option<&Path> {
        let data = &self.lib.data;
        data.games
            .get(data.selected)
            .map(|game| game.path.as_path())
    }

    pub(crate) fn album_leave(&mut self, cx: &mut Cx) {
        self.album.generation += 1;
        self.album.close_preview(cx);
        self.album.scroll.set_offset(Default::default());
        let old = std::mem::take(&mut self.album.gallery);
        for image in old.thumbs.into_values().flatten() {
            cx.drop_image(image, None);
        }
    }

    pub(crate) fn album_refresh(&mut self, cx: &mut Cx) {
        self.album_leave(cx);
        if self.page != Page::Album {
            return;
        }
        let Some(exe) = self.album_exe().map(Path::to_owned) else {
            return;
        };
        let dir = self.lib.dir.clone();
        let game = self.lib.data.selected_game();
        let generation = self.album.generation;
        self.album.gallery.scanning = true;
        let scan = cx.background_spawn(async move { files::scan(&dir, &exe, game) });
        cx.spawn(async move |this, cx| {
            let index = scan.await;
            let _ = this.update(cx, |app, cx| {
                if app.album.generation != generation || app.page != Page::Album {
                    return;
                }
                app.album.gallery.scanning = false;
                if let Some(warning) = &index.warning {
                    app.message(warning, true, cx);
                }
                app.album.gallery.index = index;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn album_event(&mut self, event: Event, cx: &mut Cx) -> Result<()> {
        let gallery = &mut self.album.gallery;
        match event {
            Event::Refresh if gallery.scanning => (),
            Event::Refresh => {
                let folders = gallery.folders;
                self.album_refresh(cx);
                self.album.gallery.folders = folders;
            }
            Event::Folders => {
                gallery.folders = !gallery.folders;
                self.album.scroll.set_offset(Default::default());
                self.album.load_next(cx);
            }
            Event::Add => self.pick_album_folder(None, cx)?,
            Event::Remove(i) => {
                let path = gallery
                    .index
                    .folders
                    .get(i)
                    .filter(|f| !f.builtin)
                    .context("只能移除自定义文件夹")?
                    .path
                    .clone();
                self.save_album_folder(path, false, cx)?;
            }
            Event::OpenFolder(i) => {
                let folder = gallery
                    .index
                    .folders
                    .get(i)
                    .filter(|f| f.available)
                    .context("文件夹不可用")?;
                cx.open_with_system(&folder.path);
            }
            Event::Multi => {
                gallery.multi = !gallery.multi;
                gallery.convert = false;
                gallery.selected.clear();
            }
            Event::All => {
                if gallery.selected.len() == gallery.index.shots.len() {
                    gallery.selected.clear();
                } else {
                    gallery.selected = (0..gallery.index.shots.len()).collect();
                }
            }
            Event::Convert => {
                gallery.multi = true;
                gallery.convert = !gallery.convert;
            }
            Event::Beside => gallery.beside = !gallery.beside,
            Event::Export(format) if gallery.beside => {
                let mut dirs = gallery
                    .selected
                    .iter()
                    .map(|&i| gallery.index.shots[i].path.parent());
                let parent = dirs.next().flatten().context("请先选择要转换的截图")?;
                ensure!(
                    dirs.all(|dir| dir == Some(parent)),
                    "所选截图来自多个目录，请取消「存到原图目录」并选择保存位置"
                );
                let output = parent.to_owned();
                self.export_album(output, format, cx)?;
            }
            Event::Export(format) => self.pick_album_folder(Some(format), cx)?,
            Event::ShowOutput => {
                if let Some((_, path)) = &self.album.output {
                    cx.open_with_system(path);
                }
            }
            Event::Click(i) if gallery.multi => {
                ensure!(i < gallery.index.shots.len(), "请刷新截图列表");
                if !gallery.selected.remove(&i) {
                    gallery.selected.insert(i);
                }
            }
            Event::Click(i) => self.album.show(i, cx)?,
            Event::Close => {
                self.album.close_preview(cx);
                self.album.load_next(cx);
            }
            Event::Original | Event::Reveal => {
                let viewer = gallery.preview.as_ref().context("请选择截图")?;
                let path = &gallery.index.shots[viewer.index].path;
                if matches!(event, Event::Original) {
                    cx.open_with_system(path);
                } else {
                    cx.reveal_path(path);
                }
            }
        }
        Ok(())
    }

    fn pick_album_folder(&self, export: Option<Format>, cx: &Cx) -> Result<()> {
        ensure!(self.album_exe().is_some(), "请先添加游戏");
        if export.is_some() {
            ensure!(
                !self.album.gallery.selected.is_empty(),
                "请先选择要转换的截图"
            );
            ensure!(self.album.progress.is_none(), "上一次转换尚未完成");
        }
        let generation = self.album.generation;
        let prompt = if export.is_some() {
            "选择保存位置，将自动新建文件夹"
        } else {
            "添加截图文件夹"
        };
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            directories: true,
            files: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            let result = dialog.await;
            let _ = this.update(cx, |app, cx| {
                if app.album.generation != generation || app.page != Page::Album {
                    return;
                }
                let result = match result {
                    Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                        Some(path) => match export {
                            Some(format) => app.export_album(path, format, cx),
                            None => app.save_album_folder(path, true, cx),
                        },
                        None => return,
                    },
                    Ok(Ok(None)) => return,
                    Ok(Err(e)) => Err(e),
                    Err(e) => Err(e.into()),
                };
                if let Err(e) = result {
                    app.message(format!("{e:#}"), true, cx);
                }
            });
        })
        .detach();
        Ok(())
    }

    fn save_album_folder(&mut self, path: PathBuf, add: bool, cx: &mut Cx) -> Result<()> {
        ensure!(!self.album.saving, "正在保存截图文件夹");
        let exe = self.album_exe().context("请先添加游戏")?.to_owned();
        let game = self.lib.data.selected_game();
        let dir = self.lib.dir.clone();
        self.album.saving = true;
        let work = cx.background_spawn(async move {
            let result = files::update_folder(&dir, &exe, game, &path, add);
            (exe, result)
        });
        cx.spawn(async move |this, cx| {
            let (exe, result) = work.await;
            let _ = this.update(cx, |app, cx| {
                app.album.saving = false;
                if let Err(e) = result {
                    app.message(format!("{e:#}"), true, cx);
                } else if app.page == Page::Album && app.album_exe() == Some(&exe) {
                    let folders = app.album.gallery.folders;
                    app.album_refresh(cx);
                    app.album.gallery.folders = folders;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        Ok(())
    }

    fn export_album(&mut self, parent: PathBuf, format: Format, cx: &mut Cx) -> Result<()> {
        let exe = self.album_exe().context("请先添加游戏")?.to_owned();
        let gallery = &self.album.gallery;
        let sources: Vec<_> = gallery
            .selected
            .iter()
            .map(|&i| gallery.index.shots[i].path.clone())
            .collect();
        let total = sources.len();
        ensure!(
            total > 0 && self.album.progress.is_none(),
            "请选择截图或等待上一次转换完成"
        );
        self.album.progress = Some((0, total));
        let work = cx.background_spawn(async move { format.new_folder(&parent) });
        cx.spawn(async move |this, cx| {
            let output = match work.await {
                Ok(path) => path,
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        app.album.progress = None;
                        app.message(format!("{e:#}"), true, cx);
                    });
                    return;
                }
            };
            let mut success = 0;
            let mut error = None;
            for (n, path) in sources.into_iter().enumerate() {
                let dir = output.clone();
                let result = cx
                    .background_spawn(async move {
                        format
                            .convert(&path, &dir)
                            .with_context(|| path.display().to_string())
                    })
                    .await;
                match result {
                    Ok(_) => success += 1,
                    Err(e) => {
                        error.get_or_insert(e);
                    }
                }
                if this
                    .update(cx, |app, cx| {
                        app.album.progress = Some((n + 1, total));
                        if app.page == Page::Album {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = this.update(cx, |app, cx| {
                app.album.progress = None;
                app.album.output = Some((exe, output));
                if let Some(error) = error {
                    app.message(
                        format!("已转换 {success}/{total} 张，首个错误 · {error:#}"),
                        true,
                        cx,
                    );
                } else {
                    app.message(format!("已另存 {success} 张截图，原图已保留"), false, cx);
                }
            });
        })
        .detach();
        cx.notify();
        Ok(())
    }
}
