//! Keep directory I/O off the UI thread, especially for removable drives.
use super::*;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Browse {
    Open,
    Up,
    Enter(usize),
    Paste,
    Choose,
    Close,
}

pub(super) struct Picker {
    path: PathBuf,
    entries: Vec<PathBuf>,
    loading: bool,
    error: Option<String>,
}

fn directories(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut entries = Vec::new();
    #[cfg(windows)]
    if path.as_os_str().is_empty() {
        use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
        let drives = unsafe { GetLogicalDrives() };
        for i in 0..26 {
            if drives & (1 << i) == 0 {
                continue;
            }
            let name = format!("{}:\\", (b'A' + i) as char);
            let root = [u16::from(b'A' + i), 58, 92, 0];
            if matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3) {
                entries.push(PathBuf::from(name));
            }
        }
        return Ok(entries);
    }
    for item in fs::read_dir(path)?.flatten() {
        if item.file_type().is_ok_and(|kind| kind.is_dir()) {
            entries.push(item.path());
        }
    }
    entries.sort_unstable();
    Ok(entries)
}

impl Ninix {
    pub(super) fn browse_folder(&mut self, browse: Browse, cx: &mut Cx) -> Result<()> {
        let current = self.downloads.folder.as_ref();
        let next = match browse {
            Browse::Open => PathBuf::new(),
            Browse::Up => current
                .and_then(|p| p.path.parent())
                .unwrap_or(Path::new(""))
                .to_owned(),
            Browse::Enter(i) => current
                .and_then(|p| p.entries.get(i))
                .context("目录已变化")?
                .clone(),
            Browse::Paste => {
                let text = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .context("请先复制文件夹路径")?;
                let path = text.trim().trim_matches('"');
                ensure!(
                    path.as_bytes().get(1) == Some(&b':')
                        && Path::new(path).is_absolute()
                        && !path.chars().any(char::is_control),
                    "请粘贴本机文件夹的完整路径"
                );
                PathBuf::from(path)
            }
            Browse::Choose => {
                let path = current.context("请先选择位置")?.path.clone();
                return self.download_folder(&path, cx);
            }
            Browse::Close => {
                self.downloads.folder = None;
                return Ok(());
            }
        };
        self.downloads.folder = Some(Picker {
            path: next.clone(),
            entries: vec![],
            loading: true,
            error: None,
        });
        let work = cx.background_spawn(async move {
            let result = directories(&next);
            (next, result)
        });
        cx.spawn(async move |this, cx| {
            let (path, result) = work.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(p) = &mut app.downloads.folder
                    && p.path == path
                {
                    p.loading = false;
                    match result {
                        Ok(list) => p.entries = list,
                        Err(e) => p.error = Some(e.to_string()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        Ok(())
    }
}

fn browse(event: Browse) -> Action {
    action(Event::Folder(event))
}

impl Picker {
    pub(super) fn render(&self, cx: &Cx) -> Div {
        let root = self.path.as_os_str().is_empty();
        let label = if root {
            "本机磁盘".to_string()
        } else {
            self.path.display().to_string()
        };
        let mut header = row()
            .gap(px(10.))
            .when(!root, |s| {
                s.child(button(cx, browse(Browse::Up), "", "上一级", false))
            })
            .child(
                strong(&label, 16., colors().text)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .id("directory")
                    .tooltip(home::hint(label)),
            )
            .child(button(cx, browse(Browse::Paste), "copy", "粘贴路径", false));
        if !root && self.error.is_none() && !self.loading {
            header = header.child(button(
                cx,
                browse(Browse::Choose),
                "check",
                "使用此位置",
                true,
            ));
        }
        let mut card = panel().child(header).child(divider());
        if self.loading {
            card = card.child(subtitle("正在读取目录…"));
        } else if let Some(error) = &self.error {
            card = card.child(text(error, 14., colors().error));
        } else if self.entries.is_empty() {
            card = card.child(subtitle("没有子文件夹"));
        } else {
            let list = gpui::uniform_list(
                format!("folders-{}", self.path.display()),
                self.entries.len(),
                cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                    let Some(picker) = &app.downloads.folder else {
                        return Vec::new();
                    };
                    range
                        .filter_map(|i| {
                            let folder = picker.entries.get(i)?;
                            let name = folder
                                .file_name()
                                .unwrap_or(folder.as_os_str())
                                .to_string_lossy();
                            Some(
                                press(cx, browse(Browse::Enter(i)))
                                    .w_full()
                                    .h(px(38.))
                                    .px(px(12.))
                                    .gap(px(12.))
                                    .rounded(px(8.))
                                    .hover(|s| s.bg(rgb(colors().selection)))
                                    .child(icon("folder-open", 17., colors().primary))
                                    .child(
                                        text(name, 14., colors().text)
                                            .flex_1()
                                            .min_w_0()
                                            .truncate(),
                                    )
                                    .child(icon("chevron-right", 14., colors().muted)),
                            )
                        })
                        .collect()
                }),
            )
            .w_full()
            .h(px(304.));
            card = card.child(list);
        }
        page()
            .child(
                row()
                    .child(title(
                        "选择安装位置",
                        "选择存放游戏的文件夹，确认下载前可查看完整路径。",
                    ))
                    .child(space())
                    .child(button(cx, browse(Browse::Close), "x", "取消", false)),
            )
            .child(card)
    }
}
