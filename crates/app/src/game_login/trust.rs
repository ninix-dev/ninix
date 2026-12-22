//! 仅凭选中的路径和本地渠道信息无法确认游戏来源，还须验证签名和产品信息。
use anyhow::{Context, Result, ensure};
use std::fs::File;
use std::io::Read;
use std::os::windows::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::path::{Component, Path, Prefix};
use std::ptr::null_mut;
use windows_sys::Win32::{
    Security::{
        Cryptography::{CERT_NAME_ATTR_TYPE, CertGetNameStringW, szOID_ORGANIZATION_NAME},
        WinTrust::*,
    },
    Storage::FileSystem::*,
};

pub(super) fn installation(exe: &Path, biz: &str) -> Result<Vec<File>> {
    // 调用方已解析出最终路径。排除网络和设备路径后，锁定各级父目录、主程序和配置文件，
    // 防止进程创建前目录被重命名，或文件被改写、删除。
    let drive = match exe.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
            _ => anyhow::bail!("账号登录仅支持本机磁盘上的游戏"),
        },
        _ => anyhow::bail!("无法确认游戏安装位置"),
    };
    let root = [drive as u16, b':' as u16, b'\\' as u16, 0];
    // 映射的网络驱动器也有盘符，因此只接受 DRIVE_REMOVABLE 和 DRIVE_FIXED。
    ensure!(
        matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3),
        "账号登录仅支持本机磁盘上的游戏"
    );
    let dir = exe.parent().context("无法确认游戏目录")?;
    let mut locks = Vec::new();
    for parent in dir
        .ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .skip(1)
    {
        let folder = File::options()
            .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(parent)
            .context("无法锁定游戏目录，请确认游戏安装位置")?;
        let meta = folder.metadata().context("无法确认游戏目录")?;
        ensure!(
            meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "游戏目录已变更，请重新添加游戏"
        );
        locks.push(folder);
    }
    let program = lock_file(exe).context("无法锁定游戏主程序，请等待更新完成后重试")?;
    let mut config = lock_file(&dir.join("config.ini"))
        .context("无法读取游戏配置，无法确认是官方国服，请关闭开关后普通启动")?;
    let mut text = String::new();
    let length = (&mut config)
        .take(65537)
        .read_to_string(&mut text)
        .context("无法识别游戏配置")?;
    ensure!(
        length <= 65536 && official_config(&text, biz),
        "仅支持官方国服，当前游戏为渠道服、国际服或配置不完整，请关闭开关后普通启动"
    );
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    ensure!(
        signed_by_mihoyo(&path, &program),
        "无法验证米哈游官方数字签名，请检查网络或修复游戏后重试"
    );
    ensure!(
        matches_product(&path, biz),
        "签名中的游戏产品信息与所选游戏不符，已停止账号登录"
    );
    locks.extend([program, config]);
    Ok(locks)
}

fn lock_file(path: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "游戏文件不是普通文件"
    );
    Ok(file)
}

pub(super) fn official_config(text: &str, biz: &str) -> bool {
    let mut general = false;
    let (mut channel, mut sub_channel, mut game_biz, mut cps) = (None, None, None, None);
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.is_empty() || line.starts_with([';', '#']) {
            continue;
        }
        if line.starts_with('[') {
            if general || !line.eq_ignore_ascii_case("[General]") {
                return false;
            }
            general = true;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return false;
        };
        if !general || line.contains('\0') {
            return false;
        }
        let field = match key.trim().to_ascii_lowercase().as_str() {
            "channel" => &mut channel,
            "sub_channel" => &mut sub_channel,
            "game_biz" => &mut game_biz,
            "cps" => &mut cps,
            _ => continue,
        };
        if field.replace(value.trim()).is_some() {
            return false;
        }
    }
    channel == Some("1")
        && sub_channel == Some("1")
        && game_biz == Some(biz)
        && matches!(cps, None | Some("hyp_mihoyo" | "mihoyo"))
}

fn signed_by_mihoyo(path: &[u16], file: &File) -> bool {
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        hFile: file.as_raw_handle(),
        ..Default::default()
    };
    let mut trust = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_WHOLECHAIN,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // 即使验签失败也须执行 WTD_STATEACTION_CLOSE，所有输入在清理完成前都必须有效。
    // 只检查通过验证的签名者，避免误读另一份未经验证的 PKCS#7 数据。
    unsafe {
        let status = WinVerifyTrust(null_mut(), &mut action, (&raw mut trust).cast());
        let accepted = status == 0
            && !trust.hWVTStateData.is_null()
            && signer_organization(trust.hWVTStateData).is_some_and(|org| publisher(&org));
        trust.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(null_mut(), &mut action, (&raw mut trust).cast());
        accepted
    }
}

// 所有中间指针都由 WinTrust 状态管理，仅在 WTD_STATEACTION_CLOSE 前有效。
unsafe fn signer_organization(state: windows_sys::Win32::Foundation::HANDLE) -> Option<String> {
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        provider.as_ref()?;
        let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
        signer.as_ref()?;
        let cert = WTHelperGetProvCertFromChain(signer, 0).as_ref()?;
        if cert.pCert.is_null() || cert.fSelfSigned != 0 || cert.fTestCert != 0 {
            return None;
        }
        let mut name = [0u16; 256];
        let n = CertGetNameStringW(
            cert.pCert,
            CERT_NAME_ATTR_TYPE,
            0,
            szOID_ORGANIZATION_NAME.cast(),
            name.as_mut_ptr(),
            name.len() as u32,
        ) as usize;
        if !(2..name.len()).contains(&n) {
            return None;
        }
        String::from_utf16(&name[..n - 1]).ok()
    }
}

fn publisher(org: &str) -> bool {
    // 只接受企业全称匹配，不能凭证书主体或文件元数据中的子串认定发布者。
    matches!(
        org.to_ascii_lowercase()
            .replace([' ', '.', ','], "")
            .as_str(),
        "上海米哈游网络科技股份有限公司"
            | "上海米哈游天命科技有限公司"
            | "上海米哈游影铁科技有限公司"
            | "mihoyocoltd"
            | "shanghaimihoyonetworktechnologycoltd"
            | "shanghaimihoyotianmingtechnologycoltd"
            | "shanghaimihoyoschicksaltechnologycoltd"
            | "shanghaimihoyoyingtietechnologycoltd"
    )
}

// 使用 FILE_VER_GET_NEUTRAL 读取已签名程序内的版本资源，
// 避免依赖同目录下外部 MUI 文件提供的本地化字符串。
fn matches_product(path: &[u16], biz: &str) -> bool {
    let len = unsafe { GetFileVersionInfoSizeExW(FILE_VER_GET_NEUTRAL, path.as_ptr(), null_mut()) };
    if !(1..=1024 * 1024).contains(&len) {
        return false;
    }
    let mut bytes = vec![0u8; len as usize];
    if unsafe {
        GetFileVersionInfoExW(
            FILE_VER_GET_NEUTRAL,
            path.as_ptr(),
            0,
            len,
            bytes.as_mut_ptr().cast(),
        )
    } == 0
    {
        return false;
    }
    let Some(translations) = query_version(&bytes, r"\VarFileInfo\Translation", 1) else {
        return false;
    };
    translations.as_chunks::<4>().0.iter().take(32).any(|key| {
        let lang = u16::from_le_bytes([key[0], key[1]]);
        let page = u16::from_le_bytes([key[2], key[3]]);
        ["ProductName", "FileDescription", "OriginalFilename"]
            .iter()
            .any(|field| {
                let name = format!(r"\StringFileInfo\{lang:04x}{page:04x}\{field}");
                let Some(value) = query_version(&bytes, &name, 2) else {
                    return false;
                };
                let units = value
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_le_bytes(*pair))
                    .collect::<Vec<_>>();
                String::from_utf16(&units)
                    .is_ok_and(|s| game_product(biz, s.trim_end_matches('\0')))
            })
    })
}

fn query_version<'a>(bytes: &'a [u8], name: &str, unit: usize) -> Option<&'a [u8]> {
    let query = name.encode_utf16().chain([0]).collect::<Vec<_>>();
    let mut ptr = null_mut();
    let mut len = 0;
    // VerQueryValueW 返回指向版本信息块内部的借用指针。
    // 语言和代码页表的长度以字节计，字符串长度以 UTF-16 码元计。
    if unsafe { VerQueryValueW(bytes.as_ptr().cast(), query.as_ptr(), &mut ptr, &mut len) } == 0 {
        return None;
    }
    let offset = ptr.addr().checked_sub(bytes.as_ptr().addr())?;
    bytes
        .get(offset..)?
        .get(..(len as usize).checked_mul(unit)?)
}

fn game_product(biz: &str, label: &str) -> bool {
    let label = label.to_ascii_lowercase().replace([' ', ':', '：'], "");
    let name = label.strip_suffix(".exe").unwrap_or(&label);
    matches!(
        (biz, name),
        ("hk4e_cn", "原神" | "yuanshen")
            | ("hkrpg_cn", "崩坏星穹铁道" | "starrail" | "honkaistarrail")
            | ("nap_cn", "绝区零" | "zenlesszonezero")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unambiguous_mainland_official_config_matches() {
        let text = "\u{feff}[General]\r\nchannel=1\r\nsub_channel=1\r\ncps=hyp_mihoyo\r\ngame_biz=nap_cn\r\n";
        assert!(official_config(text, "nap_cn"));
        assert!(!official_config(text, "hk4e_cn"));
        for bad in [
            text.replacen("channel=1", "channel=14", 1),
            text.replace("sub_channel=1", "sub_channel=0"),
            text.replace("hyp_mihoyo", "hyp_hoyoverse"),
            text.replace("nap_cn", "nap_global"),
            text.replace("nap_cn", "nap_bilibili"),
            text.replace("game_biz=nap_cn", ""),
            text.replace("[General]", "[other]"),
            format!("{text}CHANNEL=14"),
            format!("{text}[General]\nchannel=1"),
        ] {
            assert!(!official_config(&bad, "nap_cn"));
        }
    }

    #[test]
    fn exact_publisher_and_product_names_only() {
        assert!(publisher("Shanghai miHoYo YingTie Technology Co., Ltd."));
        assert!(publisher("上海米哈游天命科技有限公司"));
        assert!(!publisher("Not miHoYo Co., Ltd."));
        assert!(!publisher("COGNOSPHERE PTE. LTD."));
        assert!(game_product("hk4e_cn", "原神"));
        assert!(game_product("hkrpg_cn", "崩坏：星穹铁道"));
        assert!(game_product("nap_cn", "ZenlessZoneZero.exe"));
        assert!(!game_product("hk4e_cn", "StarRail.exe"));
        assert!(!game_product("hk4e_cn", "YuanShen Launcher"));
    }
}
