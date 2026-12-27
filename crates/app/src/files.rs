//! 文件选择、拖放与启动参数共用同一个导入入口。扫描、解析和持久化在后台执行。
use crate::{
    Action, Ninix, Page,
    store::{self, GameExt as _},
};
use anyhow::{Context as _, Result, ensure};
use gpui::{AppContext as _, Context, PathPromptOptions};
use ninix_core::{beyond, uigf};
use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Debug)]
pub(super) enum Pick {
    Game,
    Locate(crate::catalog::Product),
    History(Option<ninix_hoyo_sdk::gacha::History>),
    Folder,
    Import,
    Beyond,
    Battle,
    Wallpaper,
}

enum Import {
    Battle(ninix_records::Backup),
    Wishes(ninix_storage::Updates),
}

impl Import {
    fn read(path: PathBuf, only_odes: bool, db: &ninix_storage::Database) -> Result<Self> {
        let text = fs::read_to_string(path).context("读取记录文件失败")?;
        let doc: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .context("文件不是有效的 JSON")?;
        if !only_odes && doc["roles"].is_array() {
            ensure!(
                text.len() as u64 <= ninix_records::BACKUP_LIMIT,
                "战绩文件不能超过 16 MiB"
            );
            return ninix_records::Backup::parse(&doc).map(Self::Battle);
        }
        // 同一份 UIGF 可能同时含有抽卡和颂愿，两部分解析成功后再交给同一个事务。
        let odes = if only_odes || beyond::has_beyond(&doc) {
            beyond::parse_document(&doc)?
        } else {
            Vec::new()
        };
        let accounts = if only_odes || beyond::only_beyond(&doc) {
            Vec::new()
        } else {
            uigf::parse_document_for_merge(&doc)?
        };
        ensure!(!accounts.is_empty() || !odes.is_empty(), "文件中没有账号");
        Ok(Self::Wishes(db.import(accounts, odes)?))
    }
}

impl Ninix {
    pub(super) fn pick(&self, kind: Pick, cx: &Context<Self>) {
        let folder = matches!(kind, Pick::Folder);
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: false,
            prompt: Some(
                match kind {
                    Pick::Game => "添加游戏",
                    Pick::History(_) | Pick::Locate(_) => "选择游戏主程序",
                    Pick::Folder => "扫描游戏目录",
                    Pick::Import => "导入抽卡记录",
                    Pick::Battle => "导入战绩备份",
                    Pick::Beyond => "导入千星奇域颂愿",
                    Pick::Wallpaper => "选用图片或视频",
                }
                .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let answer = receiver.await;
            let _ = this.update(cx, |app, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        app.load(kind, path, cx);
                    }
                }
                Ok(Ok(None)) => (),
                Ok(Err(e)) => app.message(format!("{e:#}"), true, cx),
                Err(_) => app.message("文件选择窗口意外关闭", true, cx),
            });
        })
        .detach();
    }

    pub(super) fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.prompt.is_some()
            || self.game_settings.is_some()
            || self.discovery.is_some()
            || self.removing.is_some()
            || self.migration.is_some()
            || self.space_dialog_open()
        {
            return;
        }
        let kind = if path.is_dir() {
            if self.downloads.choosing_folder() {
                if let Err(e) = self.download_folder(&path, cx) {
                    self.message(format!("{e:#}"), true, cx);
                }
                cx.notify();
                return;
            }
            Pick::Folder
        } else {
            match path
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "exe" => Pick::Game,
                "json" => Pick::Import,
                "png" | "jpg" | "jpeg" | "webp" | "mp4" | "webm" => Pick::Wallpaper,
                _ => {
                    return self.message(
                        "支持游戏目录、EXE、抽卡 JSON、图片和 MP4 / WebM 视频",
                        true,
                        cx,
                    );
                }
            }
        };
        self.load(kind, path, cx);
    }

    /// 两种扫描入口共用入库逻辑。空库优先选中正在预览的游戏，否则沿用当前选中项。
    pub(super) fn add_discovered(
        &mut self,
        paths: Vec<PathBuf>,
        page: Page,
        cx: &mut Context<Self>,
    ) -> Result<String> {
        let count = paths.len();
        let was_empty = self.lib.data.games.is_empty();
        let added = self.lib.add_folder(paths)?;
        if added > 0 && page != Page::Games {
            self.refresh_installations(cx);
        }
        let preview = self.lib.data.preview;
        if let Some(i) = self
            .lib
            .data
            .games
            .iter()
            .position(|g| preview.is_some() && g.product() == preview)
        {
            self.act(Action::ChangeGame(i), cx)?;
        } else if was_empty && added != 0 {
            self.lib.data.preview = None;
            self.follow_game(cx);
        }
        self.enter_page(page, cx);
        self.sync_playback(cx);
        Ok(format!("识别到 {count} 款游戏，新增 {added} 款"))
    }

    fn load(&mut self, kind: Pick, path: PathBuf, cx: &mut Context<Self>) {
        match kind {
            Pick::History(history) => {
                if let Err(error) = self.add_history_game(history, path, cx) {
                    self.message(error.to_string(), true, cx);
                }
                self.sync_playback(cx);
                cx.notify();
            }
            Pick::Folder => {
                let scan = cx.background_spawn(async move { store::discover(&path) });
                cx.spawn(async move |this, cx| {
                    let paths = scan.await;
                    let _ = this.update(cx, |app, cx| {
                        let result =
                            paths.and_then(|paths| app.add_discovered(paths, Page::Games, cx));
                        match result {
                            Ok(summary) => app.message(summary, false, cx),
                            Err(e) => app.message(format!("扫描失败 · {e:#}"), true, cx),
                        }
                    });
                })
                .detach();
            }
            Pick::Game | Pick::Locate(_) => {
                let result = match kind {
                    Pick::Locate(product) => self.lib.locate(product, path),
                    _ => self.lib.add(path),
                };
                match result {
                    Ok(_) => {
                        self.notice = None;
                        self.refresh_installations(cx);
                        self.enter_page(Page::Home, cx);
                        self.follow_game(cx);
                        cx.notify();
                    }
                    Err(e) => self.message(format!("{e:#}"), true, cx),
                }
            }
            Pick::Wallpaper => self.pick_wallpaper(path, cx),
            Pick::Battle => self.battle_import(path, cx),
            Pick::Import | Pick::Beyond => {
                self.imports.push_back((path, matches!(kind, Pick::Beyond)));
                if self.imports.len() == 1 {
                    self.next_import(cx);
                }
            }
        }
    }

    // 队首保留到后台工作结束，防止用户连续拖入文件时同时更新同一份账号记录。
    fn next_import(&mut self, cx: &mut Context<Self>) {
        let Some((path, only_odes)) = self.imports.front().cloned() else {
            return;
        };
        self.wish.cancel();
        let db = self.lib.db.clone();
        let work = cx.background_spawn(async move { Import::read(path, only_odes, &db) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                app.imports.pop_front();
                if let Err(e) = result.and_then(|import| app.apply_import(import, cx)) {
                    app.message(format!("导入失败 · {e:#}"), true, cx);
                }
                app.sync_playback(cx);
                app.next_import(cx);
            });
        })
        .detach();
    }

    fn apply_import(&mut self, import: Import, cx: &mut Context<Self>) -> Result<()> {
        let updates = match import {
            Import::Battle(backup) => {
                self.show_battle_backup(backup, cx);
                return Ok(());
            }
            Import::Wishes(updates) => updates,
        };
        let mut messages = Vec::new();
        let regular = updates.gacha.is_some();
        if let Some(update) = updates.gacha {
            messages.push(self.apply_gacha(update, false, cx)?);
        }
        if let Some(update) = updates.beyond {
            messages.push(self.apply_odes(update));
        }
        self.enter_page(if regular { Page::Gacha } else { Page::Beyond }, cx);
        self.message(messages.join(" · "), false, cx);
        Ok(())
    }

    pub(super) fn export(&self, cx: &Context<Self>) -> Result<()> {
        self.gacha_analysis().context("请先读取抽卡记录")?;
        let account = self.gacha_account().context("请先导入记录")?;
        let json = serde_json::to_vec_pretty(&uigf::export_v4(account)?)?;
        let dir = dirs::document_dir().unwrap_or_else(|| self.lib.dir.clone());
        let name = format!(
            "UIGF-{}-{}.json",
            account.game.key(),
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        );
        let receiver = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(path))) => {
                    cx.background_spawn(async move { store::write_export(path, &json) })
                        .await
                }
                Ok(Ok(None)) => return,
                Ok(Err(e)) => Err(e),
                Err(e) => Err(e.into()),
            };
            let _ = this.update(cx, |app, cx| match result {
                Ok(()) => app.message("已导出当前账号的 UIGF 记录", false, cx),
                Err(e) => app.message(format!("导出失败 · {e:#}"), true, cx),
            });
        })
        .detach();
        Ok(())
    }
}
