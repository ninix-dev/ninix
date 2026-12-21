//! 未配置数据位置时显示的单页引导。只有用户确认后才打开数据库、保存配置并交接主窗口。
use super::*;
use crate::{
    StartupLibrary, download, login,
    profile::{self, Locations},
};
use gpui::{App, Bounds, FocusHandle, TitlebarOptions, WindowBounds, WindowOptions, size};
use std::path::PathBuf;

mod view;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Location {
    Local,
    Documents,
    Portable,
    Custom,
}

impl Location {
    // 默认推荐、选项顺序与滑块位置共用同一份定义。
    const ALL: [Self; 4] = [Self::Local, Self::Documents, Self::Portable, Self::Custom];
}

struct Folders {
    local: Option<PathBuf>,
    documents: Option<PathBuf>,
    portable: Option<PathBuf>,
    custom: Option<PathBuf>,
    selected: Location,
}

impl Folders {
    fn new(local: Option<PathBuf>, documents: Option<PathBuf>, program: Option<PathBuf>) -> Self {
        let mut folders = Self {
            local: local.filter(|p| profile::can_store(p)),
            documents: documents.filter(|p| profile::can_store(p)),
            portable: program.filter(|p| profile::can_store(p)),
            custom: None,
            selected: Location::Custom,
        };
        folders.selected = Location::ALL
            .into_iter()
            .find(|&location| folders.available(location))
            .unwrap_or(Location::Custom);
        folders
    }

    fn path(&self, location: Location) -> Option<&PathBuf> {
        match location {
            Location::Local => self.local.as_ref(),
            Location::Documents => self.documents.as_ref(),
            Location::Portable => self.portable.as_ref(),
            Location::Custom => self.custom.as_ref(),
        }
    }

    fn available(&self, location: Location) -> bool {
        location == Location::Custom || self.path(location).is_some()
    }
}

struct Components {
    installer: bool,
    webview: Option<String>,
}

pub(crate) struct Welcome {
    locations: Locations,
    folders: Option<Folders>,
    components: Option<Components>,
    focus: FocusHandle,
    busy: bool,
    browsing: bool,
    error: Option<String>,
}

impl Welcome {
    pub(crate) fn open(locations: Locations, cx: &mut App) {
        let mut initial = size(px(1000.), px(600.));
        if let Some(display) = cx.primary_display() {
            let screen = display.visible_bounds().size;
            initial.width = initial.width.min(screen.width - px(24.));
            initial.height = initial.height.min(screen.height - px(24.));
        }
        let bounds = Bounds::centered(None, initial, cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(740.), px(460.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Ninix".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                app_owns_titlebar_drag: true,
                ..Default::default()
            },
            move |_, cx| {
                cx.new(|cx| {
                    let mut view = Self {
                        locations,
                        folders: None,
                        components: None,
                        focus: cx.focus_handle(),
                        busy: false,
                        browsing: false,
                        error: None,
                    };
                    view.check_folders(cx);
                    view.check_components(cx);
                    view
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    }

    // 安装和网页登录都是可选能力。只探测，不启动安装器，也不阻塞用户进入。
    fn check_components(&mut self, cx: &mut Context<Self>) {
        let installer = self.locations.program.join(download::INSTALLER);
        self.components = None;
        let check = cx.background_spawn(async move {
            Components {
                installer: installer.is_file(),
                webview: login::webview_version(),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = check.await;
            let _ = this.update(cx, |view, cx| {
                view.components = Some(result);
                cx.notify();
            });
        })
        .detach();
    }

    fn check_folders(&self, cx: &mut Context<Self>) {
        let local = self.locations.local();
        let program = self
            .locations
            .portable
            .then(|| self.locations.program.clone());
        // “文档”可能已重定向到其他磁盘。按 Windows 实际位置检测，避免阻塞窗口绘制。
        let work = cx.background_spawn(async move {
            let documents = dirs::document_dir().map(|dir| dir.join("Ninix"));
            Folders::new(local, documents, program)
        });
        cx.spawn(async move |this, cx| {
            let folders = work.await;
            let _ = this.update(cx, |view, cx| {
                view.folders = Some(folders);
                cx.notify();
            });
        })
        .detach();
    }

    fn root(&self) -> Option<&PathBuf> {
        let folders = self.folders.as_ref()?;
        folders.path(folders.selected)
    }

    fn choose(&mut self, location: Location, cx: &mut Context<Self>) {
        let Some(folders) = &mut self.folders else {
            return;
        };
        if self.busy || self.browsing || !folders.available(location) {
            return;
        }
        self.error = None;
        if location != Location::Custom {
            folders.selected = location;
            cx.notify();
            return;
        }
        self.browsing = true;
        let selected = cx.prompt_for_paths(storage::paths(true));
        cx.spawn(async move |this, cx| {
            let response = selected.await;
            let _ = this.update(cx, |view, cx| {
                view.browsing = false;
                match response {
                    Ok(Ok(Some(mut paths))) => {
                        if let Some(root) = paths.pop()
                            && let Some(folders) = &mut view.folders
                        {
                            folders.custom = Some(root);
                            folders.selected = Location::Custom;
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

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.browsing {
            return;
        }
        let Some(root) = self.root().cloned() else {
            if self.folders.is_some() {
                self.choose(Location::Custom, cx);
            }
            return;
        };
        self.busy = true;
        self.error = None;
        cx.notify();
        let dir = root.join("data");
        let load = cx.background_spawn(async move { StartupLibrary::load(dir) });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let loaded = load.await;
            let Ok(open) = this.update(cx, |view, cx| {
                let app = Ninix::from_library(loaded?)?;
                view.locations.select(&root)?;
                anyhow::Ok(crate::open_main(app, true, cx))
            }) else {
                return;
            };
            let result = match open {
                Ok(task) => task.await.map(|_| ()),
                Err(e) => Err(e),
            };
            match result {
                Ok(()) => {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
                Err(e) => {
                    let _ = this.update(cx, |view, cx| {
                        view.busy = false;
                        view.error = Some(format!("打开失败 · {e:#}"));
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_skips_unwritable_locations_without_creating_folders() -> std::io::Result<()> {
        let temp = tempfile::tempdir()?;
        let local = temp.path().join("local");
        let docs = temp.path().join("文档");
        let program = temp.path().to_owned();
        let detect = |portable| Folders::new(Some(local.clone()), Some(docs.clone()), portable);
        assert_eq!(detect(Some(program.clone())).selected, Location::Local);
        assert!(!local.exists() && !docs.exists());

        // 用同名文件模拟不可用的目录，不依赖当前用户的管理员权限。
        std::fs::write(&local, [])?;
        assert_eq!(detect(Some(program.clone())).selected, Location::Documents);
        std::fs::write(&docs, [])?;
        assert_eq!(detect(Some(program)).selected, Location::Portable);
        assert_eq!(detect(None).selected, Location::Custom);
        Ok(())
    }
}
