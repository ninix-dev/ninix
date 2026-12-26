//! Windows 本机安装线索。只读已知启动器的路径字段，不遍历用户注册表。
use ninix_hoyo_sdk::catalog::LauncherGame;
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Component, Path, PathBuf, Prefix},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
    System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
};

fn install_dir(hive: HKEY, key: &str, field: &str) -> Option<PathBuf> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let mut buf = vec![0_u16; 32768];
    let mut bytes = (buf.len() * 2) as u32;
    // RegGetValueW 的缓冲区长度以字节计，读取时限制为普通字符串。
    let result = unsafe {
        RegGetValueW(
            hive,
            wide(key).as_ptr(),
            wide(field).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if result != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0)?;
    (len != 0).then(|| PathBuf::from(OsString::from_wide(&buf[..len])))
}

fn drive_type(letter: u8) -> u32 {
    let drive = [u16::from(letter), 58, 92, 0];
    // 只传入以 NUL 结尾的盘符根路径。
    unsafe { GetDriveTypeW(drive.as_ptr()) }
}

pub(super) fn fixed_drive(root: &Path) -> bool {
    matches!(root.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) if drive_type(letter) == 3))
}

pub(super) fn add_install_roots(roots: &mut Vec<PathBuf>) {
    // 米哈游启动器与 HoYoPlay 使用不同厂商键。升级后可能同时保留两代记录。
    for (vendor, global) in [("miHoYo", false), ("Cognosphere", true)] {
        for version in ["1_1", "1_0"] {
            for game in LauncherGame::ALL {
                let biz = game.biz(global);
                let key = format!(r"Software\{vendor}\HYP\{version}\{biz}");
                roots.extend(install_dir(HKEY_CURRENT_USER, &key, "GameInstallPath"));
                if !global {
                    roots.extend(install_dir(
                        HKEY_CURRENT_USER,
                        &key.replace("_cn", "_bilibili"),
                        "GameInstallPath",
                    ));
                }
            }
        }
    }
    for &(key, field) in ninix_kuro_sdk::install::REGISTRY_HINTS {
        roots.extend(install_dir(HKEY_CURRENT_USER, key, field));
    }
    for title in [
        "原神",
        "Genshin Impact",
        "崩坏：星穹铁道",
        "Star Rail",
        "崩坏3",
        "Honkai Impact 3rd",
        "HYP_1_1_cn",
        "HYP_1_0_global",
    ] {
        let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{title}");
        for field in ["InstallPath", "InstallLocation"] {
            roots.extend(install_dir(HKEY_LOCAL_MACHINE, &key, field));
        }
    }
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26 {
        let letter = b'A' + i;
        if mask & (1 << i) == 0 || drive_type(letter) != 3 {
            continue;
        }
        let drive = PathBuf::from(format!("{}:\\", char::from(letter)));
        for folder in [
            "Games",
            "Game",
            "HoYoGame",
            "HoYoPlay",
            "miHoYo",
            "米哈游启动器",
            "WeGameApps",
            "KuroGame",
            r"Program Files\HoYoPlay",
            r"Program Files\miHoYo",
            r"Program Files\Genshin Impact",
            r"Program Files\Star Rail",
            r"Program Files\Epic Games",
            r"SteamLibrary\steamapps\common",
            r"Program Files (x86)\Steam\steamapps\common",
        ] {
            roots.push(drive.join(folder));
        }
    }
}
