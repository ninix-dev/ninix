//! 国服和海外服的资源分发接口。只读取资源版本及下载地址。
use super::*;
use prost::Message;
use rsa::{Pkcs1v15Encrypt, RsaPrivateKey, pkcs8::DecodePrivateKey, traits::PublicKeyParts};
use windows_sys::{Win32::System::Registry::*, w};

#[derive(Message)]
struct List {
    #[prost(int32, tag = "1")]
    code: i32,
    #[prost(message, repeated, tag = "2")]
    regions: Vec<Server>,
}
#[derive(Message)]
struct Server {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(string, tag = "4")]
    url: String,
}
#[derive(Message)]
struct Response {
    #[prost(int32, tag = "1")]
    code: i32,
    #[prost(message, optional, tag = "3")]
    info: Option<Region>,
}
#[derive(Message, Clone)]
pub struct Region {
    #[prost(string, tag = "8")]
    pub resources: String,
    #[prost(string, tag = "9")]
    pub data: String,
    #[prost(uint32, tag = "14")]
    pub data_version: u32,
    #[prost(uint32, tag = "18")]
    pub silence_version: u32,
    #[prost(message, optional, tag = "22")]
    pub res: Option<Version>,
    #[prost(string, tag = "26")]
    pub data_suffix: String,
    #[prost(string, tag = "27")]
    pub silence_suffix: String,
}
#[derive(Message, Clone)]
pub struct Version {
    #[prost(uint32, tag = "1")]
    pub version: u32,
    #[prost(string, tag = "5")]
    pub suffix: String,
    #[prost(string, tag = "6")]
    pub branch: String,
}
fn selected() -> Option<String> {
    let mut size = 4 << 20;
    let mut buf = vec![0u8; size as usize];
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\miHoYo\Genshin Impact"),
            w!("GENERAL_DATA_h2389025596"),
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return None;
    }
    buf.truncate(size as usize);
    while buf.last() == Some(&0) {
        buf.pop();
    }
    let value: Value = serde_json::from_slice(&buf).ok()?;
    Some(value["selectedServerName"].as_str()?.to_owned())
}
pub fn query(game: &Game, run: &Run, channel: &str) -> Result<Region> {
    #[cfg(test)]
    if let Some(files) = &run.fixtures {
        return Ok(Region::decode(
            files.get(channel).context("缺少测试区服")?.as_slice(),
        )?);
    }
    let ver = format!("{channel}{}", game.latest()?);
    let collection = run.json(
        "https://starward-static.scighost.com/game-assets/genshin/cutscene/cutscene.zh-cn.json",
        false,
    )?;
    let config = &collection["dispatch"][&ver];
    let seed = text(config, "dispatchSeed").context("暂未提供此版本的热更新配置")?;
    let (host, lang, key) = if game.global {
        ("dispatchosglobal", 1, 5)
    } else {
        ("dispatchcnglobal", 2, 4)
    };
    let args = format!("version={ver}&lang={lang}&platform=3&binary=1");
    let encoded=run.get(&format!("https://{host}.yuanshen.com/query_region_list?{args}&time=415&channel_id=1&sub_channel_id=1"),2<<20)?;
    let list = List::decode(
        STANDARD
            .decode(std::str::from_utf8(&encoded)?.trim())?
            .as_slice(),
    )?;
    ensure!(list.code == 0, "无法获取原神服务器列表");
    let choice = if game.global { selected() } else { None };
    let region = list
        .regions
        .iter()
        .find(|s| Some(&s.name) == choice.as_ref())
        .or_else(|| list.regions.first())
        .context("没有可用的游戏服务器")?;
    let mut url = url::Url::parse(&region.url)?;
    ensure!(
        url.host_str().is_some_and(|h| h.ends_with(".yuanshen.com")
            || h.ends_with(".mihoyo.com")
            || h.ends_with(".hoyoverse.com")),
        "热更新服务器无效"
    );
    url.set_query(Some(&format!(
        "{args}&time=849&channel_id=1&sub_channel_id=1&account_type=1"
    )));
    url.query_pairs_mut()
        .append_pair("dispatchSeed", seed)
        .append_pair("key_id", &key.to_string());
    let body = run.json(url.as_str(), false)?;
    let input = STANDARD.decode(text(&body, "content")?)?;
    let private = RsaPrivateKey::from_pkcs8_encrypted_pem(text(config, "dispatcherKey")?, seed)
        .context("读取热更新配置失败")?;
    ensure!(
        input.len() <= 2 << 20 && input.len().is_multiple_of(private.size()),
        "热更新响应格式异常"
    );
    let mut payload = Vec::new();
    for block in input.chunks_exact(private.size()) {
        run.check()?;
        payload.extend(
            private
                .decrypt_blinded(&mut rsa::rand_core::OsRng, Pkcs1v15Encrypt, block)
                .context("无法读取资源版本")?,
        );
    }
    let response = Response::decode(payload.as_slice())?;
    ensure!(
        matches!(response.code, 0 | 11),
        "资源查询失败 {}",
        response.code
    );
    response.info.context("缺少热更新信息")
}
