//! Ninix 产品目录。产品标识带厂商，具体安装仍由主程序完整路径区分。
//! 只有支持某项服务的产品才会得到该服务的参数，不为本地游戏构造默认区服或账号。
use ninix_core::GameId;
use ninix_hoyo_sdk::catalog::LauncherGame;
use ninix_kuro_sdk::{catalog::Game as KuroGame, install};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Product {
    Hoyo(LauncherGame),
    Kuro(KuroGame),
}

impl Product {
    pub fn all() -> impl Iterator<Item = Self> {
        LauncherGame::ALL
            .into_iter()
            .map(Self::Hoyo)
            .chain(KuroGame::ALL.into_iter().map(Self::Kuro))
    }

    pub fn from_exe(path: &Path) -> Option<Self> {
        hoyo_exe(path)
            .map(Self::Hoyo)
            .or_else(|| install::identify(path).map(|i| Self::Kuro(i.game)))
    }

    pub fn installed(path: &Path, name: &str) -> Option<Self> {
        Product::from_exe(path).or_else(|| {
            // 保留旧版按中文名识别的米哈游条目。库洛客户端必须匹配安装路径。
            if name == "崩坏因缘精灵" {
                return Some(Product::Hoyo(LauncherGame::NexusAnima));
            }
            LauncherGame::ALL
                .into_iter()
                .find(|id| id.title() == name)
                .map(Product::Hoyo)
        })
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Hoyo(id) => id.title(),
            Self::Kuro(id) => id.title(),
        }
    }

    pub fn vendor(self) -> &'static str {
        match self {
            Self::Hoyo(_) => "米哈游",
            Self::Kuro(_) => "库洛游戏",
        }
    }

    pub const WUWA: Self = Self::Kuro(KuroGame::WutheringWaves);
    pub fn key(self) -> &'static str {
        match self {
            Self::Hoyo(id) => id.key(),
            Self::WUWA => "wuwa",
        }
    }

    pub fn separate_audio(self) -> bool {
        matches!(self, Self::Hoyo(id) if id != LauncherGame::Honkai3)
    }

    pub fn manages_voice(self) -> bool {
        matches!(
            self,
            Self::Hoyo(LauncherGame::Genshin | LauncherGame::StarRail | LauncherGame::Zenless)
        )
    }

    pub fn records(self) -> Option<GameId> {
        match self {
            Self::Hoyo(id) => GameId::from_key(id.key()),
            Self::Kuro(_) => None,
        }
    }

    pub fn screenshots(self, exe: &Path) -> Option<PathBuf> {
        let root = exe.parent()?;
        match self {
            Self::Kuro(id) => install::identify(exe)
                .filter(|i| i.game == id)
                .map(|i| i.screenshots()),
            Self::Hoyo(id) => Some(match id {
                LauncherGame::Honkai3 | LauncherGame::Genshin | LauncherGame::Zenless => {
                    root.join("ScreenShot")
                }
                LauncherGame::PetitPlanet => root.join("PhotoAlbum"),
                LauncherGame::NexusAnima => root.join("NexusAnima_Data").join("Screenshots"),
                LauncherGame::StarRail => root.join("StarRail_Data").join("ScreenShots"),
            }),
        }
    }
}

/// 只跟踪同一安装下由启动外壳派生的进程。
pub(crate) fn game_client(path: &Path) -> Option<PathBuf> {
    install::identify(path)?.client_path()
}

pub(crate) fn hoyo_exe(path: &Path) -> Option<LauncherGame> {
    let stem = path.file_stem()?.to_str()?;
    let names: &[(&str, LauncherGame)] = &[
        ("YuanShen", LauncherGame::Genshin),
        ("GenshinImpact", LauncherGame::Genshin),
        ("StarRail", LauncherGame::StarRail),
        ("HonkaiStarRail", LauncherGame::StarRail),
        ("ZenlessZoneZero", LauncherGame::Zenless),
        ("BH3", LauncherGame::Honkai3),
        ("BH3Oversea", LauncherGame::Honkai3),
        ("HonkaiImpact3rd", LauncherGame::Honkai3),
        ("PetitPlanet", LauncherGame::PetitPlanet),
        ("NexusAnima", LauncherGame::NexusAnima),
    ];
    names
        .iter()
        .find_map(|(name, game)| stem.eq_ignore_ascii_case(name).then_some(*game))
}

// 序列化使用历史游戏键，兼容已有偏好、下载任务和首页缓存。
impl serde::Serialize for Product {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.key())
    }
}
impl<'de> serde::Deserialize<'de> for Product {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let key = <String as serde::Deserialize>::deserialize(d)?;
        Product::all()
            .find(|p| p.key() == key)
            .ok_or_else(|| serde::de::Error::custom("未知游戏"))
    }
}

pub fn install_root(exe: &Path) -> Option<&Path> {
    install::identify(exe)
        .map(|i| i.root)
        .or_else(|| exe.parent())
}
