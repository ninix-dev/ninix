//! 仅在启用游戏专属选项后，更新对应区服的画面或语音字段。
//! 字段名和取值参考 Starward 的 GameSettingService，保留游戏写入的未知字段。
use super::*;
use serde_json::{Value, json};
use std::ptr::null_mut;
use windows_sys::Win32::{Foundation::ERROR_FILE_NOT_FOUND, System::Registry::*};

const WIDTH: &str = "Screenmanager Resolution Width_h182942802";
const HEIGHT: &str = "Screenmanager Resolution Height_h2627697771";
const FULL: &str = "Screenmanager Is Fullscreen mode_h3981298716";
const MODE: &str = "Screenmanager Fullscreen mode_h3630240806";
const RAIL_SCREEN: &str = "GraphicsSettings_PCResolution_h431323223";
const BH3_SCREEN: &str = "GENERAL_DATA_V2_ScreenSettingData_h1916288658";
const GENERAL: &str = "GENERAL_DATA_h2389025596";
const MODEL: &str = "GraphicsSettings_Model_h2986158309";
const QUALITY: &str = "GraphicsSettings_GraphicsQuality_h523255858";
const AUDIO: &str = "LanguageSettings_LocalAudioLanguage_h882585060";
const HDR: &str = "WINDOWS_HDR_ON_h3132281285";
const LANG: [&str; 4] = ["cn", "en", "jp", "kr"];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[derive(Clone, PartialEq)]
struct Data(u32, Vec<u8>);
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

impl Key {
    fn open(path: &str) -> Result<Self> {
        let mut key = null_mut();
        let code = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                wide(path).as_ptr(),
                0,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                &mut key,
            )
        };
        ensure!(
            code == 0,
            "无法打开游戏设置，请先运行一次游戏或恢复跟随游戏"
        );
        Ok(Self(key))
    }
    fn read(&self, name: &str) -> Result<Option<Data>> {
        let mut size = 0;
        let mut kind = 0;
        let name = wide(name);
        let code = unsafe {
            RegQueryValueExW(
                self.0,
                name.as_ptr(),
                null_mut(),
                &mut kind,
                null_mut(),
                &mut size,
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        ensure!(code == 0 && size <= 4 * 1024 * 1024, "无法读取游戏画面设置");
        let mut bytes = vec![0; size as usize];
        let code = unsafe {
            RegQueryValueExW(
                self.0,
                name.as_ptr(),
                null_mut(),
                &mut kind,
                bytes.as_mut_ptr(),
                &mut size,
            )
        };
        ensure!(
            code == 0 && size as usize == bytes.len(),
            "游戏设置已变化，请重试"
        );
        Ok(Some(Data(kind, bytes)))
    }
    fn write(&self, name: &str, value: Option<&Data>) -> Result<()> {
        let name = wide(name);
        let code = unsafe {
            match value {
                Some(Data(kind, bytes)) => RegSetValueExW(
                    self.0,
                    name.as_ptr(),
                    0,
                    *kind,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                ),
                None => RegDeleteValueW(self.0, name.as_ptr()),
            }
        };
        ensure!(code == 0, "写入游戏画面设置失败");
        Ok(())
    }
}

fn edit_json(old: Option<&Data>, edit: impl FnOnce(&mut Value)) -> Result<Data> {
    let Some(Data(REG_BINARY, bytes)) = old else {
        anyhow::bail!("请先在游戏内保存一次画面设置，再应用自定义选项")
    };
    let mut value: Value = serde_json::from_slice(bytes.strip_suffix(&[0]).unwrap_or(bytes))
        .context("无法识别游戏设置格式")?;
    ensure!(value.is_object(), "游戏画面设置格式异常");
    edit(&mut value);
    let mut data = serde_json::to_vec(&value)?;
    data.push(0);
    Ok(Data(REG_BINARY, data))
}

struct Change {
    name: &'static str,
    old: Option<Data>,
    new: Data,
}
pub(crate) struct Changes {
    key: Key,
    applied: Vec<Change>,
}

impl Changes {
    // 在创建进程前检查所有字段。部分写入或启动失败时只撤回本次尚未被游戏更改的值。
    pub fn commit(mut self) {
        self.applied.clear();
    }
}
impl Drop for Changes {
    fn drop(&mut self) {
        for c in self.applied.iter().rev() {
            if self
                .key
                .read(c.name)
                .is_ok_and(|v| v.as_ref() == Some(&c.new))
            {
                let _ = self.key.write(c.name, c.old.as_ref());
            }
        }
    }
}

fn edit_screen(old: Option<&Data>, opt: &Options) -> Result<Data> {
    edit_json(old, |v| {
        if let Some([w, h]) = opt.resolution {
            v["width"] = json!(w);
            v["height"] = json!(h);
        }
        if opt.display != Display::Game {
            v["isFullScreen"] = json!(opt.display == Display::Full);
        }
    })
}

pub(crate) fn apply(exe: &Path, opt: &Options) -> Result<Option<Changes>> {
    let screen = opt.sync_screen && (opt.resolution.is_some() || opt.display != Display::Game);
    if opt.program.is_some()
        || (!screen
            && opt.fps.is_none()
            && opt.voice.is_none()
            && opt.hdr.is_none()
            && opt.luminance.is_none())
    {
        return Ok(None);
    }
    let job = crate::download::Job::installed(exe)?;
    let game = crate::catalog::hoyo_exe(exe).context("该游戏不支持此画面设置")?;
    ensure!(
        job.game == crate::catalog::Product::Hoyo(game),
        "游戏区服与程序不匹配"
    );
    let key = Key::open(match job.biz() {
        "hk4e_cn" => r"Software\miHoYo\原神",
        "hk4e_global" => r"Software\miHoYo\Genshin Impact",
        "hkrpg_cn" => r"Software\miHoYo\崩坏：星穹铁道",
        "hkrpg_global" => r"Software\Cognosphere\Star Rail",
        "bh3_cn" => r"Software\miHoYo\崩坏3",
        "bh3_global" => r"Software\miHoYo\Honkai Impact 3rd",
        "nap_cn" => r"Software\miHoYo\绝区零",
        "nap_global" => r"Software\miHoYo\ZenlessZoneZero",
        _ => anyhow::bail!("不支持此区服的画面设置"),
    })?;
    let mut changes = Vec::new();
    let mut stage = |name, new: Data, old: Option<Data>| -> Result<()> {
        ensure!(
            old.as_ref().is_none_or(|v| v.0 == new.0),
            "游戏设置类型已变化"
        );
        if old.as_ref() != Some(&new) {
            changes.push(Change { name, old, new });
        }
        Ok(())
    };
    let dword = |n: u32| Data(REG_DWORD, n.to_le_bytes().to_vec());
    if screen {
        // 崩坏3 和星铁还有一份独立的 JSON。两个来源都准备好后再一起写入。
        let name = match game {
            LauncherGame::Honkai3 => Some(BH3_SCREEN),
            LauncherGame::StarRail => Some(RAIL_SCREEN),
            _ => None,
        };
        if let Some(name) = name {
            let old = key.read(name)?;
            stage(name, edit_screen(old.as_ref(), opt)?, old)?;
        }
        if let Some([w, h]) = opt.resolution {
            stage(WIDTH, dword(w), key.read(WIDTH)?)?;
            stage(HEIGHT, dword(h), key.read(HEIGHT)?)?;
        }
        if opt.display != Display::Game {
            let full = opt.display == Display::Full;
            let (name, value) = match game {
                LauncherGame::StarRail | LauncherGame::Zenless => (MODE, if full { 1 } else { 3 }),
                _ => (FULL, u32::from(full)),
            };
            stage(name, dword(value), key.read(name)?)?;
        }
    }
    if game == LauncherGame::StarRail {
        if let Some(fps) = opt.fps {
            let old = key.read(MODEL)?;
            stage(
                MODEL,
                edit_json(old.as_ref(), |v| v["FPS"] = json!(fps))?,
                old,
            )?;
            stage(QUALITY, dword(0), key.read(QUALITY)?)?;
        }
        if let Some(n) = opt.voice {
            stage(
                AUDIO,
                Data(REG_BINARY, format!("{}\0", LANG[n]).into_bytes()),
                key.read(AUDIO)?,
            )?;
        }
    } else if game == LauncherGame::Genshin {
        if let Some(hdr) = opt.hdr {
            stage(HDR, dword(hdr as u32), key.read(HDR)?)?;
        }
        if opt.luminance.is_some() || opt.voice.is_some() {
            let old = key.read(GENERAL)?;
            let new = edit_json(old.as_ref(), |v| {
                if let Some([max, scene, ui]) = opt.luminance {
                    v["maxLuminosity"] = json!(max);
                    v["scenePaperWhite"] = json!(scene);
                    v["uiPaperWhite"] = json!(ui);
                }
                if let Some(n) = opt.voice {
                    v["deviceVoiceLanguageType"] = json!(n);
                }
            })?;
            stage(GENERAL, new, old)?;
        }
    }
    let mut result = Changes {
        key,
        applied: Vec::new(),
    };
    for c in changes {
        ensure!(
            result.key.read(c.name)? == c.old,
            "其他程序正在修改游戏设置，请重试"
        );
        result.key.write(c.name, Some(&c.new))?;
        result.applied.push(c);
    }
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screen_changes_only_override_explicit_options() -> Result<()> {
        let original = Data(
            REG_BINARY,
            br#"{"width":800,"height":600,"isFullScreen":true,"other":7}"#.to_vec(),
        );
        let mut opt = Options {
            resolution: Some([1440, 960]),
            ..Default::default()
        };
        let updated = edit_screen(Some(&original), &opt)?;
        let decode = |d: &Data| serde_json::from_slice::<Value>(&d.1[..d.1.len() - 1]);
        assert_eq!(
            decode(&updated)?,
            json!({"width":1440,"height":960,"isFullScreen":true,"other":7})
        );
        opt.resolution = None;
        opt.display = Display::Borderless;
        let updated = edit_screen(Some(&original), &opt)?;
        assert_eq!(
            decode(&updated)?,
            json!({"width":800,"height":600,"isFullScreen":false,"other":7})
        );
        Ok(())
    }

    #[test]
    fn preserves_unknown_settings_and_rejects_malformed_data() -> Result<()> {
        let original = Data(REG_BINARY, b"{\"other\":[1],\"FPS\":30}\0".to_vec());
        let updated = edit_json(Some(&original), |v| v["FPS"] = json!(120))?;
        assert_eq!(updated.1.last(), Some(&0));
        let data: Value = serde_json::from_slice(&updated.1[..updated.1.len() - 1])?;
        assert_eq!(data, json!({"other":[1],"FPS":120}));
        assert!(edit_json(Some(&Data(REG_BINARY, vec![0])), |_| {}).is_err());
        assert!(edit_json(None, |_| {}).is_err());
        Ok(())
    }
}
