//! 桌面快捷方式只指向 Ninix 本身，按本机安装标识复用正常的启动流程。
use crate::{Action, Ninix, Page, instance::Request, launch_options::Options};
use anyhow::{Context as _, Result, bail, ensure};
use gpui::{AppContext, Context};
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        System::Com::*,
        UI::Shell::{IShellLinkW, ShellLink},
    },
    core::{HSTRING, Interface, PCWSTR},
};

fn filename(name: &str) -> String {
    let safe: String = name
        .chars()
        .take(72)
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    format!("{} - Ninix", safe.trim_matches([' ', '.']))
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn create(desktop: &Path, game: &Path, name: &str, id: &str) -> Result<String> {
    ensure!(game.is_file(), "找不到游戏主程序，请先重新定位");
    let launcher = std::env::current_exe()?;
    let work = launcher.parent().context("无法定位启动器目录")?;
    let tmp = tempfile::Builder::new()
        .prefix(".ninix-")
        .suffix(".lnk")
        .tempfile_in(desktop)?
        .into_temp_path();
    // 专用 STA 线程内创建并释放 COM 对象，避免改变 GPUI 或线程池的 COM 模型。
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let save = (|| -> Result<()> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(PCWSTR(wide(&launcher).as_ptr()))?;
            link.SetWorkingDirectory(PCWSTR(wide(work).as_ptr()))?;
            link.SetArguments(&HSTRING::from(format!("--launch {id}")))?;
            link.SetDescription(&HSTRING::from(format!("通过 Ninix 启动{name}")))?;
            link.SetIconLocation(PCWSTR(wide(game).as_ptr()), 0)?;
            link.cast::<IPersistFile>()?
                .Save(PCWSTR(wide(&tmp).as_ptr()), true)?;
            Ok(())
        })();
        CoUninitialize();
        save?;
    }
    let base = filename(name);
    let mut tmp = tmp;
    for n in 1..=999 {
        let title = if n == 1 {
            base.clone()
        } else {
            format!("{base} ({n})")
        };
        match tmp.persist_noclobber(desktop.join(format!("{title}.lnk"))) {
            Ok(()) => return Ok(title),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => tmp = e.path,
            Err(e) => return Err(e.error.into()),
        }
    }
    bail!("桌面已有过多同名快捷方式")
}

fn resolve(dir: &Path, games: Vec<PathBuf>, id: &str) -> Result<PathBuf> {
    let mut matches = games
        .into_iter()
        .filter(|exe| Options::load(dir, exe).is_ok_and(|o| o.shortcut_id.as_deref() == Some(id)));
    let exe = matches
        .next()
        .context("该安装已移除或快捷方式已失效，请在游戏设置中重新创建")?;
    ensure!(matches.next().is_none(), "存在重复的安装标识，已取消启动");
    Ok(exe)
}

impl Ninix {
    pub(crate) fn create_shortcut(
        &mut self,
        game: PathBuf,
        name: String,
        id: String,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let (tx, rx) = async_channel::bounded(1);
        let exe = game.clone();
        std::thread::Builder::new()
            .name("ninix-shortcut".into())
            .spawn(move || {
                let result = dirs::desktop_dir()
                    .context("找不到桌面目录")
                    .and_then(|dir| create(&dir, &game, &name, &id));
                let _ = tx.try_send(result);
            })?;
        cx.spawn(async move |this, cx| {
            let result = rx.recv().await;
            let _ = this.update(cx, |app, cx| {
                if !app.lib.data.games.iter().any(|g| g.path == exe) {
                    return;
                }
                match result {
                    Ok(Ok(title)) => {
                        app.message(format!("已创建桌面快捷方式「{title}」"), false, cx)
                    }
                    Ok(Err(e)) => app.message(format!("无法创建桌面快捷方式 · {e}"), true, cx),
                    Err(_) => app.message("创建快捷方式失败", true, cx),
                }
            });
        })
        .detach();
        Ok(())
    }

    pub(crate) fn listen_for_shortcuts(&mut self, cx: &mut Context<Self>) {
        let Ok(inbox) = self.tray.inbox(&self.lib.dir) else {
            self.message("无法接收其他实例的启动请求", true, cx);
            return;
        };
        cx.spawn(async move |this, cx| {
            while let Ok(request) = inbox.recv().await {
                if this
                    .update(cx, |app, cx| match request {
                        Request::Activate(id) => {
                            app.tray.show();
                            if id != 0 {
                                app.launch_shortcut(id, cx)
                            }
                        }
                        Request::GameUpdates => app.open_update_notification(cx),
                        Request::ExitForUpdate => app.exit_for_update(cx),
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn launch_shortcut(&mut self, id: u128, cx: &mut Context<Self>) {
        let id = format!("{id:032x}");
        let dir = self.lib.dir.clone();
        let games = self.lib.data.games.iter().map(|g| g.path.clone()).collect();
        let work =
            cx.background_spawn(async move { resolve(&dir, games, &id).map(|exe| (exe, id)) });
        cx.spawn(async move |this, cx| {
            let target = work.await;
            let _ = this.update(cx, |app, cx| {
                let result = (|| -> Result<()> {
                    let (exe, id) = target?;
                    let i = app
                        .lib
                        .data
                        .games
                        .iter()
                        .position(|g| g.path == exe)
                        .context("该安装已变更，请重试")?;
                    ensure!(
                        !app.changing_installation()
                            && !app.game_settings.as_ref().is_some_and(|s| s.operating()),
                        "正在管理游戏资源，请稍后再启动"
                    );
                    // 转交时不关闭已打开的编辑器，也不丢弃其他页面中尚未保存的内容。
                    if app.page == Page::Home
                        && app.removing.is_none()
                        && app.migration.is_none()
                        && app.game_settings.is_none()
                        && app.prompt.is_none()
                        && app.discovery.is_none()
                        && app.playtime.is_none()
                        && !app.downloads.dialog_open()
                    {
                        app.act(Action::Select(i), cx)?;
                        app.sync_playback(cx);
                    }
                    app.launch_game(i, Some(id), cx)
                })();
                if let Err(e) = result {
                    app.message(format!("{e:#}"), true, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcut_matches_only_one_installed_copy() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let a = root.join("甲/test.exe");
        let b = root.join("乙/test.exe");
        let id = "0123456789abcdef0123456789abcdef";
        let opt = Options {
            shortcut_id: Some(id.into()),
            ..Default::default()
        };
        opt.save(root, &a)?;
        assert_eq!(resolve(root, vec![b.clone(), a.clone()], id)?, a);
        assert!(resolve(root, vec![b.clone()], id).is_err());
        opt.save(root, &b)?;
        assert!(resolve(root, vec![b, a], id).is_err());
        Ok(())
    }

    #[test]
    fn real_link_does_not_overwrite_existing_file() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().join("演示 - Ninix.lnk");
        std::fs::write(&file, b"original")?;
        let id = "0123456789abcdef0123456789abcdef";
        let title = create(tmp.path(), &std::env::current_exe()?, "演示", id)?;
        assert_eq!(title, "演示 - Ninix (2)");
        assert_eq!(std::fs::read(file)?, b"original");
        assert!(tmp.path().join(format!("{title}.lnk")).is_file());
        assert!(!filename("../bad:name*").contains([':', '/', '*']));
        Ok(())
    }
}
