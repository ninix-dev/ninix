//! 只查询本机磁盘容量，不在空盘上查找游戏。
use std::path::{Component, Path, Prefix};
use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};

#[derive(Clone, Copy)]
pub(crate) struct Volume {
    pub drive: char,
    pub total: u64,
    pub free: u64,
}

pub(crate) fn drive(path: &Path) -> Option<char> {
    match path.components().next()? {
        Component::Prefix(p) if path.is_absolute() => match p.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                Some(letter.to_ascii_uppercase() as char)
            }
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn local() -> Vec<Volume> {
    let drives = unsafe { GetLogicalDrives() };
    (b'A'..=b'Z')
        .filter(|letter| drives & (1 << (letter - b'A')) != 0)
        .filter_map(|letter| {
            let root = [u16::from(letter), b':' as u16, b'\\' as u16, 0];
            // DRIVE_REMOVABLE 和 DRIVE_FIXED。跳过网络映射、光驱与未就绪的设备。
            if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3) {
                return None;
            }
            let drive = letter as char;
            let (free, total) = crate::setup::capacity(Path::new(&format!("{drive}:\\")))?;
            (total > 0 && free <= total).then_some(Volume { drive, free, total })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_keys_cover_long_paths_but_not_network_or_relative_paths() {
        assert_eq!(drive(Path::new(r"d:\游戏\StarRail.exe")), Some('D'));
        assert_eq!(drive(Path::new(r"\\?\e:\游戏\StarRail.exe")), Some('E'));
        assert_eq!(drive(Path::new(r"\\host\游戏\StarRail.exe")), None);
        assert_eq!(drive(Path::new(r"C:游戏\StarRail.exe")), None);
    }
}
