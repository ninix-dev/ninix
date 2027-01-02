//! 只读查找本机游戏。自动查找和用户指定目录共用识别规则，入库由用户确认后单独执行。
use super::{executable, is_exe, path_key, recognized};
use crate::profile::redirected;
use anyhow::{Result, ensure};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::fixed_drive;

const MAX_DIRS: usize = 1024;
const MAX_DEPTH: usize = 3;

pub fn discover(root: &Path) -> Result<Vec<PathBuf>> {
    folder(root, &AtomicBool::new(false))
}

pub(crate) fn folder(root: &Path, cancel: &AtomicBool) -> Result<Vec<PathBuf>> {
    let found = walk([root.to_owned()], false, cancel)?;
    ensure!(
        !found.is_empty(),
        "没有识别到已支持的主程序，请直接添加游戏的 .exe 文件"
    );
    Ok(found)
}

pub(crate) fn installed(cancel: &AtomicBool) -> Result<Vec<PathBuf>> {
    let mut roots = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        roots.push(exe.with_file_name("Games"));
    }
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join("Games"));
    }
    #[cfg(windows)]
    windows::add_install_roots(&mut roots);
    walk(roots, true, cancel)
}

fn local_root(root: &Path) -> bool {
    // 不沿启动器里失效的盘符、网络路径或目录联接扩大查找范围。
    #[cfg(windows)]
    if !fixed_drive(root) {
        return false;
    }
    root.is_absolute()
        && root.parent().is_some()
        && !root
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        && root
            .ancestors()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .all(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !redirected(&m)))
}

fn walk(
    roots: impl IntoIterator<Item = PathBuf>,
    automatic: bool,
    cancel: &AtomicBool,
) -> Result<Vec<PathBuf>> {
    let mut pending: VecDeque<_> = roots.into_iter().map(|dir| (dir, 0)).collect();
    let mut visited = HashSet::new();
    let mut found = Vec::new();
    // 广度优先，让每个安装根目录都有机会被查到，再进入子目录。
    while let Some((dir, depth)) = pending.pop_front() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if !visited.insert(path_key(&dir)) {
            continue;
        }
        if visited.len() > MAX_DIRS {
            if automatic {
                break;
            }
            anyhow::bail!("目录过大，请选择更具体的游戏安装目录");
        }
        if automatic && depth == 0 && !local_root(&dir) {
            continue;
        }
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if depth == 0 && !automatic => return Err(e.into()),
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let Ok(ty) = entry.file_type() else { continue };
            let path = entry.path();
            if ty.is_file()
                && is_exe(&path)
                && recognized(&path).is_some()
                && entry.metadata().is_ok_and(|m| !redirected(&m))
                && let Ok(exe) = executable(&path)
            {
                found.push(exe);
            } else if ty.is_dir()
                && depth < MAX_DEPTH
                && !entry
                    .file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .ends_with("_data")
                && entry.metadata().is_ok_and(|m| !redirected(&m))
            {
                // 同一层目录过多时也限制候选队列，避免先积压整棵子树再检查上限。
                if pending.len() >= MAX_DIRS {
                    ensure!(automatic, "目录过大，请选择更具体的游戏安装目录");
                    continue;
                }
                pending.push_back((path, depth + 1));
            }
        }
    }
    // 同一次扫描可能同时命中启动外壳和客户端。只合并同一路径下的配对结果。
    let clients: HashSet<_> = found
        .iter()
        .filter_map(|path| crate::catalog::game_client(path))
        .map(|path| path_key(&path))
        .collect();
    found.retain(|path| !clients.contains(&path_key(path)));
    // 保留自动查找的来源顺序，优先展示程序旁的 Games 和启动器登记的路径。
    if !automatic {
        found.sort();
    }
    Ok(found)
}
