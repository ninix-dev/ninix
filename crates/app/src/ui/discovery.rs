//! 首次进入主页与游戏库手动查找共用一个会话。扫描只更新候选项，确认才写入游戏库。
use super::*;
use crate::store::{self, discovery};
use anyhow::Result;
use gpui::{FocusHandle, PathPromptOptions, Task};
use ninix_storage::path_key;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

mod view;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Event {
    Open,
    Folder,
    Toggle(usize),
    All,
    Confirm,
    Skip,
}

struct Candidate {
    path: PathBuf,
    name: String,
    selected: bool,
}

pub(crate) struct Dialog {
    focus: FocusHandle,
    candidates: Vec<Candidate>,
    error: Option<String>,
    task: Option<Task<()>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Dialog {
    fn drop(&mut self) {
        // 释放 task 可取消界面回调，已经进入同步目录遍历的工作线程还需主动检查退出标记。
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Dialog {
    fn selected(&self) -> usize {
        self.candidates.iter().filter(|c| c.selected).count()
    }

    fn scan(&mut self, browse: bool, cx: &mut Cx) {
        if self.task.is_some() {
            return;
        }
        self.error = None;
        let cancel = self.cancel.clone();
        let session = cancel.clone();
        let picker = browse.then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("扫描游戏目录".into()),
            })
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = match picker {
                None => {
                    cx.background_spawn(async move { discovery::installed(&cancel) })
                        .await
                }
                Some(picker) => match picker.await {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        cx.background_spawn(async move { discovery::folder(&paths[0], &cancel) })
                            .await
                    }
                    Ok(Ok(_)) => Ok(Vec::new()),
                    _ => Err(anyhow::anyhow!("无法打开目录选择窗口，请重试")),
                },
            };
            let _ = this.update(cx, |app, cx| {
                let Some(dialog) = &mut app.discovery else {
                    return;
                };
                if !Arc::ptr_eq(&session, &dialog.cancel) {
                    return;
                }
                dialog.task = None;
                dialog.merge(result, &app.lib.data.games);
                cx.notify();
            });
        }));
    }

    fn merge(&mut self, result: Result<Vec<PathBuf>>, games: &[store::Game]) {
        let paths = match result {
            Ok(paths) => paths,
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                return;
            }
        };
        // 同名游戏的国服和国际服可以同时存在。按路径排除已入库和重复命中的安装。
        let mut seen: HashSet<_> = games
            .iter()
            .map(|g| path_key(&g.path))
            .chain(self.candidates.iter().map(|g| path_key(&g.path)))
            .collect();
        let before = self.candidates.len();
        let found = !paths.is_empty();
        for path in paths {
            if seen.insert(path_key(&path)) {
                self.candidates.push(Candidate {
                    name: store::game_name(&path),
                    path,
                    selected: false,
                });
            }
        }
        if found && self.candidates.len() == before {
            self.error = Some("识别到的游戏已在游戏库或当前列表中".into());
        }
    }
}

impl Ninix {
    pub(crate) fn find_installed_games(&mut self, cx: &mut Cx) {
        let mut dialog = Dialog {
            focus: cx.focus_handle(),
            candidates: Vec::new(),
            error: None,
            task: None,
            cancel: Arc::new(AtomicBool::new(false)),
        };
        dialog.scan(false, cx);
        self.discovery = Some(dialog);
    }

    pub(crate) fn discovery_event(&mut self, event: Event, cx: &mut Cx) {
        match (event, &mut self.discovery) {
            (Event::Open, _) => self.find_installed_games(cx),
            (Event::Skip, _) => self.discovery = None,
            (_, None) => (),
            (Event::Folder, Some(dialog)) => dialog.scan(true, cx),
            (Event::Toggle(index), Some(dialog)) => {
                if let Some(item) = dialog.candidates.get_mut(index) {
                    item.selected = !item.selected;
                    dialog.error = None;
                }
            }
            (Event::All, Some(dialog)) => {
                let select = dialog.selected() != dialog.candidates.len();
                for item in &mut dialog.candidates {
                    item.selected = select;
                }
                dialog.error = None;
            }
            (Event::Confirm, Some(dialog)) => {
                if dialog.task.is_some() || dialog.selected() == 0 {
                    return;
                }
                let paths = dialog
                    .candidates
                    .iter()
                    .filter(|g| g.selected)
                    .map(|g| g.path.clone())
                    .collect();
                match self.add_discovered(paths, self.page, cx) {
                    Ok(summary) => {
                        self.discovery = None;
                        self.message(summary, false, cx);
                    }
                    Err(e) => {
                        if let Some(dialog) = &mut self.discovery {
                            dialog.error = Some(format!("未能添加 · {e:#}"));
                        }
                    }
                }
            }
        }
    }
}
