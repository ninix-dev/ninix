//! 每个安装独立保存启动偏好。自定义程序只接收用户填写的参数。
pub(crate) mod graphics;

use crate::{store, vault};
use anyhow::{Context, Result, ensure};
use ninix_hoyo_sdk::catalog::LauncherGame;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum After {
    #[default]
    Keep,
    Minimize,
    Tray,
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Display {
    #[default]
    Game,
    Full,
    Window,
    Borderless,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// 不随启动偏好重置。由本机为桌面快捷方式分配，重新定位时随设置迁移。
    pub shortcut_id: Option<String>,
    /// 只保存账号标识，授权始终从米游社账号簿中读取。空值跟随当前账号。
    pub account: Option<String>,
    pub arguments: String,
    pub program: Option<PathBuf>,
    pub after: After,
    pub display: Display,
    pub resolution: Option<[u32; 2]>,
    pub sync_screen: bool,
    pub dx12: bool,
    pub fps: Option<u32>,
    pub hdr: Option<bool>,
    pub luminance: Option<[u32; 3]>,
    pub voice: Option<usize>,
    pub free_cursor: bool,
}

impl Options {
    pub(crate) fn file(dir: &Path, exe: &Path) -> PathBuf {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(ninix_storage::path_key(exe).as_os_str().as_encoded_bytes());
        let id: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        dir.join("credentials").join(format!("launch-{id}.bin"))
    }

    pub fn load(dir: &Path, exe: &Path) -> Result<Self> {
        let Some(bytes) = vault::load(&Self::file(dir, exe))? else {
            return Ok(Self::default());
        };
        let options: Self = serde_json::from_slice(&bytes).context("无法读取游戏设置")?;
        options.validate(exe)?;
        Ok(options)
    }

    pub fn save(&self, dir: &Path, exe: &Path) -> Result<()> {
        self.validate(exe)?;
        let file = Self::file(dir, exe);
        if self == &Self::default() {
            return vault::clear(&file);
        }
        vault::save(&file, &serde_json::to_vec(self)?)
    }

    pub fn supports_screen_sync(game: Option<LauncherGame>) -> bool {
        matches!(
            game,
            Some(
                LauncherGame::Genshin
                    | LauncherGame::StarRail
                    | LauncherGame::Honkai3
                    | LauncherGame::Zenless
            )
        )
    }

    fn validate(&self, exe: &Path) -> Result<()> {
        let product = crate::catalog::hoyo_exe(exe);
        ensure!(
            self.arguments.len() <= 8192 && !self.arguments.chars().any(char::is_control),
            "请使用单行启动参数，最多 8192 字节"
        );
        let compact: String = self.arguments.chars().filter(|c| *c != '"').collect();
        ensure!(
            !compact.to_ascii_lowercase().contains("login_auth_ticket"),
            "启动参数不能包含登录票据"
        );
        if let Some(program) = &self.program {
            ensure!(
                program.is_absolute()
                    && store::is_exe(program)
                    && ninix_storage::path_key(program) != ninix_storage::path_key(exe),
                "请选择其他受信任的 EXE 文件"
            );
        }
        if let Some([x, y]) = self.resolution {
            ensure!(
                (640..=16384).contains(&x) && (360..=16384).contains(&y),
                "分辨率范围为 640 × 360 至 16384 × 16384"
            );
        }
        ensure!(
            !self.sync_screen || Self::supports_screen_sync(product),
            "此游戏不支持写入窗口设置"
        );
        ensure!(
            !self.dx12 || product == Some(LauncherGame::Zenless),
            "此游戏不支持 DX12 开关"
        );
        ensure!(
            !self.free_cursor || product == Some(LauncherGame::PetitPlanet),
            "此游戏不支持鼠标跨屏"
        );
        ensure!(
            self.fps.is_none()
                || (product == Some(LauncherGame::StarRail)
                    && matches!(self.fps, Some(30 | 60 | 120))),
            "帧率设置无效"
        );
        ensure!(
            self.voice.is_none_or(|n| n < 4
                && matches!(
                    product,
                    Some(LauncherGame::Genshin | LauncherGame::StarRail)
                )),
            "语音设置无效"
        );
        ensure!(
            self.hdr.is_none() && self.luminance.is_none()
                || product == Some(LauncherGame::Genshin),
            "此游戏不支持 HDR 设置"
        );
        if let Some([max, scene, ui]) = self.luminance {
            ensure!(
                (300..=2000).contains(&max)
                    && (100..=500).contains(&scene)
                    && (150..=550).contains(&ui),
                "HDR 亮度超出范围"
            );
        }
        Ok(())
    }

    pub fn prepare(&self, exe: &Path) -> Result<String> {
        self.validate(exe)?;
        if self.program.is_some() {
            return Ok(self.arguments.clone());
        }
        let mut args = String::new();
        match self.display {
            Display::Game => (),
            Display::Full => args.push_str("-screen-fullscreen 1 "),
            Display::Window => args.push_str("-screen-fullscreen 0 "),
            Display::Borderless => args.push_str("-screen-fullscreen 0 -popupwindow "),
        }
        if let Some([x, y]) = self.resolution {
            args.push_str(&format!("-screen-width {x} -screen-height {y} "));
        }
        if self.dx12 {
            args.push_str("-use-d3d12 ");
        }
        args.push_str(&self.arguments);
        Ok(args.trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preferences_belong_to_the_install_and_can_be_reset() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path();
        let a = dir.join("A/ZenlessZoneZero.exe");
        let b = dir.join("B/ZenlessZoneZero.exe");
        let mut opt = Options {
            arguments: "--fixture \"mock value\"".into(),
            after: After::Tray,
            display: Display::Borderless,
            dx12: true,
            resolution: Some([1920, 1080]),
            ..Default::default()
        };
        opt.save(dir, &a)?;
        assert!(opt == Options::load(dir, &a)?);
        assert!(Options::load(dir, &b)? == Options::default());
        let args = opt.prepare(&a)?;
        assert!(
            args.contains("-popupwindow")
                && args.contains("-use-d3d12")
                && args.ends_with(&opt.arguments)
        );
        opt.program = Some(dir.join("mock.exe"));
        assert!(opt.prepare(&a)? == opt.arguments);
        opt.arguments = "login_auth_ticket=fixture".into();
        assert!(opt.save(dir, &a).is_err());
        Options::default().save(dir, &a)?;
        assert!(Options::load(dir, &a)? == Options::default());
        Ok(())
    }
}
