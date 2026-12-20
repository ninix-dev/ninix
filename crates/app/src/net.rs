//! 处理用户主动发起的只读记录查询。禁止将 URL 和请求头写入日志。
use crate::feed::http::Client;
use anyhow::{Context, Result};
use std::time::{Duration, Instant};
use url::Url;

/// SDK 沿用 Ninix 的 WinHTTP 请求限制，设置超时和响应大小上限，禁用重定向。
pub(crate) struct Official;

impl ninix_hoyo_sdk::Transport for Official {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> std::io::Result<Vec<u8>> {
        get(url, headers).map_err(|_| std::io::ErrorKind::Other.into())
    }
}

fn checked(raw: &str, headers: &[(&str, &str)]) -> Result<Url> {
    ninix_hoyo_sdk::checked_get(raw, headers).context("仅支持官方记录服务和允许的请求头")
}

pub(crate) fn get(raw: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>> {
    let url = checked(raw, headers)?;
    let host = url.host_str().context("无效的查询主机")?;
    let mut body = Vec::new();
    let client = Client::new(Instant::now() + Duration::from_secs(28))?;
    client.download(
        host,
        &url[url::Position::BeforePath..],
        headers,
        8 * 1024 * 1024,
        &mut body,
    )?;
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_cross_service_credentials_or_header_injection() {
        for host in [
            "public-operation-hkrpg.mihoyo.com",
            "public-operation-hkrpg-sg.hoyoverse.com",
        ] {
            assert!(
                checked(
                    &format!("https://{host}/common/hkrpg_gacha_record/api/getLdGachaLog"),
                    &[]
                )
                .is_ok()
            );
        }
        let record = "https://api-takumi-record.mihoyo.com/game_record/app/genshin/api/index";
        let wish = "https://public-operation-hk4e.mihoyo.com/gacha_info/api/getGachaLog";
        let auth = [("Cookie", "test=fixture")];
        assert!(checked(record, &auth).is_ok());
        assert!(checked(wish, &[]).is_ok());
        assert!(checked(wish, &auth).is_err());
        assert!(checked("https://webstatic.mihoyo.com/avatar.png", &auth).is_err());
        let catalog = "https://api-takumi.mihoyo.com/event/platsimulator/config?gids=2&game=hk4e";
        assert!(checked(catalog, &[]).is_ok());
        assert!(checked(catalog, &auth).is_err());
        assert!(checked(record, &[("Cookie", "a=b\r\nOther: x")]).is_err());
        assert!(checked(record, &[("Host", "other")]).is_err());
        for bad in [
            record.replace("https:", "http:"),
            record.replace(".com/", ".com.evil.test/"),
            record.replace(".com/", ".com:9000/"),
            record.replace("https://", "https://x@"),
            format!("{record}#invalid"),
        ] {
            assert!(checked(&bad, &auth).is_err());
        }
    }
    #[test]
    #[ignore = "需在不携带凭据的情况下联网查询官方接口"]
    fn unsigned_role_request_reaches_official_service() -> Result<()> {
        let data = get(
            "https://passport-api.mihoyo.com/binding/api/getUserGameRolesByCookieToken?game_biz=hk4e_cn",
            &[
                ("Referer", "https://act.mihoyo.com/"),
                ("Accept", "application/json"),
                ("User-Agent", ninix_hoyo_sdk::records::user_agent()),
            ],
        )?;
        let obj: serde_json::Value = serde_json::from_slice(&data)?;
        assert!(obj["retcode"].is_number());
        Ok(())
    }
}
