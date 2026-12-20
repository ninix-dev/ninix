//! 三款游戏共用一份战绩客户端注册信息，和账号的登录、启动授权分开保存。
use super::*;
use ninix_hoyo_sdk::records::Device;
use serde_json::Value;
use std::{path::PathBuf, process::Stdio, time::Instant};

struct Cached {
    path: PathBuf,
    device: Option<Device>,
    retry_at: Option<Instant>,
}

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

fn new_profile() -> Result<Value> {
    let output = winui::command()?
        .arg("--device-profile")
        .stdin(Stdio::null())
        .output()?;
    ensure!(output.status.success(), "无法初始化战绩设备");
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn register(body: &[u8]) -> Result<Vec<u8>> {
    let client = crate::feed::http::Client::new(Instant::now() + Duration::from_secs(8))?;
    client.post_json(
        "public-data-api.mihoyo.com",
        "/device-fp/api/getFp",
        &[],
        body,
    )
}

fn extract(profile: &Value) -> Result<Device> {
    ensure!(
        profile["app_name"] == "bbs_cn" && profile["platform"] == "2",
        "设备类型无效"
    );
    let text = |v: &Value| {
        v.as_str()
            .filter(|s| !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
            .map(str::to_owned)
            .context("战绩设备信息不完整")
    };
    let ext: Value = serde_json::from_str(profile["ext_fields"].as_str().context("缺少设备描述")?)?;
    let build = text(&ext["deviceInfo"])?
        .split('/')
        .nth(3)
        .context("设备版本无效")?
        .to_owned();
    let device = Device {
        id: text(&profile["bbs_device_id"])?,
        fp: text(&profile["device_fp"])?,
        name: text(&ext["deviceName"])?,
        manufacturer: text(&ext["manufacturer"])?,
        model: text(&ext["model"])?,
        os: text(&ext["osVersion"])?,
        build,
    };
    ensure!(
        [
            &device.id,
            &device.fp,
            &device.model,
            &device.os,
            &device.build
        ]
        .iter()
        .all(|v| v.bytes().all(|b| b.is_ascii_graphic())),
        "战绩设备字段无效"
    );
    Ok(device)
}

fn refresh(
    path: &Path,
    create: impl FnOnce() -> Result<Value>,
    post: impl FnOnce(&[u8]) -> Result<Vec<u8>>,
) -> Result<(Device, bool)> {
    // 缺失或损坏的本地配置自动重建，只有官网返回有效指纹后才替换文件。
    let saved = crate::vault::load(path)
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|profile| Some((extract(&profile).ok()?, profile)));
    let (mut profile, previous) = match saved {
        Some((device, profile)) => (profile, Some(device)),
        None => {
            let profile = create()?;
            extract(&profile)?;
            (profile, None)
        }
    };
    let response = post(&serde_json::to_vec(&profile)?).and_then(|bytes| {
        let mut reply: Value = serde_json::from_slice(&bytes)?;
        ensure!(
            reply["retcode"] == 0 && reply["data"]["code"] == 200,
            "官网未返回战绩设备指纹"
        );
        profile["device_fp"] = reply["data"]["device_fp"].take();
        extract(&profile)
    });
    let device = match response {
        Ok(value) => value,
        Err(e) => return previous.map(|device| (device, false)).ok_or(e),
    };
    crate::vault::save(path, &serde_json::to_vec(&profile)?)?;
    Ok((device, true))
}

// 首次查询串行更新，成功后本次运行复用。失败时保留可用设备，下次查询按退避时间重试。
pub(crate) fn get(dir: &Path) -> Result<Device> {
    get_or_create(dir, new_profile)
}

pub(super) fn get_or_create(dir: &Path, create: impl FnOnce() -> Result<Value>) -> Result<Device> {
    let path = dir.join("record-device.bin");
    let mut cache = CACHE.lock().unwrap_or_else(|err| err.into_inner());
    if let Some(entry) = &*cache
        && entry.path == path
        && entry.retry_at.is_none_or(|time| time > Instant::now())
    {
        return entry.device.clone().context("战绩设备注册暂不可用");
    }
    std::fs::create_dir_all(dir)?;
    let result = refresh(&path, create, register);
    *cache = Some(Cached {
        path,
        device: result.as_ref().ok().map(|(device, _)| device.clone()),
        retry_at: (!matches!(result, Ok((_, true))))
            .then(|| Instant::now() + Duration::from_secs(30)),
    });
    result.map(|(device, _)| device)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    #[ignore = "需要已发布的 Release 战绩组件。仅向官网注册一份临时战绩设备，不使用登录会话"]
    fn component_profile_registers_with_official_service() -> Result<()> {
        let helper = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release/records/Ninix.Records.exe");
        let output = std::process::Command::new(helper)
            .arg("--device-profile")
            .stdin(Stdio::null())
            .output()?;
        ensure!(output.status.success());
        let profile: Value = serde_json::from_slice(&output.stdout)?;
        let original = extract(&profile)?;
        let file =
            std::env::temp_dir().join(format!("record-test-{:?}.bin", windows::core::GUID::new()?));
        let (device, fresh) = refresh(&file, || Ok(profile), register)?;
        assert!(fresh);
        crate::vault::clear(&file)?;
        ensure!(device.id == original.id && device.fp != original.fp);
        Ok(())
    }

    #[test]
    fn get_fp_uses_the_inner_http_status_and_reuses_one_registration() -> Result<()> {
        let path =
            std::env::temp_dir().join(format!("record-test-{:?}.bin", windows::core::GUID::new()?));
        let create = || {
            Ok(json!({
                "app_name":"bbs_cn", "platform":"2", "bbs_device_id":"registered-id",
                "device_fp":"seed", "ext_fields":json!({
                    "deviceInfo":"brand/product/phone:17/BUILD/1", "manufacturer":"brand",
                    "model":"phone", "osVersion":"17", "deviceName":"Display name"
                }).to_string()
            }))
        };
        let success = |body: &[u8]| {
            let payload: Value = serde_json::from_slice(body)?;
            assert_eq!(payload["device_fp"], "seed");
            Ok(serde_json::to_vec(
                &json!({"retcode":0,"data":{"code":200,"device_fp":"registered-fp"}}),
            )?)
        };
        let (device, fresh) = refresh(&path, create, success)?;
        assert!(fresh);
        assert_eq!(device.fp, "registered-fp");
        assert_eq!(device.build, "BUILD");
        let saved = std::fs::read(&path)?;
        assert!(!String::from_utf8_lossy(&saved).contains("registered-fp"));
        let fail = |body: &[u8]| {
            assert_eq!(
                serde_json::from_slice::<Value>(body)?["device_fp"],
                "registered-fp"
            );
            Ok(br#"{"retcode":0,"data":{"code":403,"device_fp":"rejected"}}"#.to_vec())
        };
        let (last_good, fresh) = refresh(&path, || unreachable!(), fail)?;
        assert!(!fresh);
        assert_eq!(last_good.fp, "registered-fp");
        assert_eq!(std::fs::read(&path)?, saved);
        std::fs::write(&path, b"invalid")?;
        assert!(refresh(&path, create, |_| anyhow::bail!("offline")).is_err());
        assert_eq!(std::fs::read(&path)?, b"invalid");
        let (repaired, fresh) = refresh(&path, create, success)?;
        assert!(fresh);
        assert_eq!(repaired.fp, "registered-fp");
        crate::vault::clear(&path)
    }
}
