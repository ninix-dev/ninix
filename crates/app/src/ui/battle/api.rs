//! 桌面端负责后台传输、文件读取和登录恢复提示。快照生成和备份校验由 ninix-records 完成。
use super::Recovery;
use crate::{hoyo, net::Official};
use anyhow::{Result, anyhow, ensure};
use ninix_core::GameId;
use ninix_hoyo_sdk::records;
pub(super) use ninix_hoyo_sdk::records::avatar_url;
use ninix_records::{BACKUP_LIMIT, Backup, Role};
use serde_json::Value;
use std::{fs::File, io::Read, path::Path};

pub(super) fn is_expired(error: &anyhow::Error) -> bool {
    error.downcast_ref::<records::Error>() == Some(&records::Error::Expired)
}

pub(super) fn verification_hint(error: &anyhow::Error) -> Option<(String, Recovery)> {
    use records::Error::*;
    let hint = match error.downcast_ref::<records::Error>()? {
        MissingDevice => (
            "米游社限制了查询（5003）。设备信息暂不可用，请稍后刷新，或点「验证账号」。".into(),
            Recovery::Official,
        ),
        Restricted => (
            "米游社限制了查询（5003）。可点「验证账号」查看，官网可能只显示风险提示。".into(),
            Recovery::Official,
        ),
        Verification => (
            "米游社要求安全检查。请点「验证账号」，按官网提示操作后刷新。".into(),
            Recovery::Official,
        ),
        _ => return None,
    };
    Some(hint)
}

pub(super) fn public_profile(id: &str) -> Option<(String, Option<String>)> {
    let profile = records::public_profile(&Official, id).ok()?;
    Some((profile.nickname, profile.avatar_url))
}

pub(super) fn roles(cookie: &str, game: GameId) -> Result<Vec<Role>> {
    Ok(records::roles(&Official, cookie, hoyo::game(game))?
        .into_iter()
        .map(Role::from)
        .collect())
}

// 与 Starward 的 GetAllGameRolesAsync 相同，一次登录读取各游戏的绑定。
pub(super) fn all_roles(cookie: &str) -> Result<Vec<Role>> {
    std::thread::scope(|scope| {
        let requests = GameId::ALL.map(|game| scope.spawn(move || roles(cookie, game)));
        let mut list = Vec::new();
        for task in requests {
            list.extend(task.join().map_err(|_| anyhow!("读取游戏角色失败"))??);
        }
        Ok(list)
    })
}

pub(super) fn backup(path: &Path) -> Result<Backup> {
    ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json")),
        "请选择战绩 JSON 文件"
    );
    let mut bytes = vec![];
    File::open(path)
        .and_then(|f| f.take(BACKUP_LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| anyhow!("读取战绩文件失败"))?;
    ensure!(
        bytes.len() as u64 <= BACKUP_LIMIT,
        "战绩文件不能超过 16 MiB"
    );
    let doc: Value = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
        .map_err(|_| anyhow!("无法解析战绩 JSON 文件"))?;
    Backup::parse(&doc)
}
