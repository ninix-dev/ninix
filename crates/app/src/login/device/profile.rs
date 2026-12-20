//! Starward.Core 0.19.6 DeviceFp，Copyright (c) 2023 Scighost，MIT。
//! 只在没有有效本地资料时生成，后续注册继续使用原样保存的 ext_fields。
use anyhow::{Context, Result};
use rand::{Rng, seq::IndexedRandom};
use serde_json::{Value, json};
use windows::core::GUID;

fn guid() -> Result<String> {
    Ok(format!("{:?}", GUID::new()?).to_ascii_lowercase())
}

// 与上游 Guid(byte[]) 一致，前三个字段按小端读取。
fn app_id(id: &str) -> String {
    let mut bytes = md5::compute(id).0;
    bytes[6] = bytes[6] & 0x0f | 0x30;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    format!("{:?}", GUID::from_u128(u128::from_be_bytes(bytes))).to_ascii_lowercase()
}

fn sensor(rng: &mut impl Rng, magnitude: f64, noise: f64, digits: usize) -> String {
    let vector: [f64; 3] = std::array::from_fn(|_| rng.random_range(-1.0..1.0));
    let length = vector
        .iter()
        .map(|v| v * v)
        .sum::<f64>()
        .sqrt()
        .max(f64::EPSILON);
    vector
        .map(|v| {
            let x = v / length * magnitude + noise * rng.random_range(-1.0..1.0);
            format!("{x:.digits$}")
        })
        .join("x")
}

pub(super) fn generate() -> Result<Value> {
    let templates: Vec<Value> = serde_json::from_str(include_str!("templates.json"))?;
    let mut rng = rand::rng();
    let mut ext = templates
        .choose(&mut rng)
        .context("缺少战绩设备模板")?
        .clone();
    let now = chrono::Utc::now().timestamp_millis();
    let installed = rng.random_range(1_795_579_200..=now.max(1_795_579_200));
    let android = format!("{:016x}", rng.random::<u64>());
    let device = app_id(&android);
    let battery = rng.random_range(20..100);
    let sd = ext["sdCapacity"].as_u64().context("战绩设备容量缺失")?;
    let remain = (sd as f64 * rng.random_range(0.3..0.6)) as u64;
    let gravity = rng.random_range(9.6..9.9);
    let field = rng.random_range(40.0..60.0);
    let chinese =
        unsafe { windows_sys::Win32::Globalization::GetSystemDefaultUILanguage() == 0x0804 };
    let extra = json!({
        "androidId": android, "serialNumber":"unknown", "cpuType":"arm64-v8a",
        "devId":"REL", "buildTags":"release-keys", "buildType":"user",
        "vendor":if chinese {"中国移动"} else {"unknown"}, "isTablet":0,
        "ui_mode":"UI_MODE_TYPE_NORMAL", "hasKeyboard":0,
        "appInstallTimeDiff":installed, "appUpdateTimeDiff":installed,
        "oaid":guid()?, "vaid":format!("{:032x}",rng.random::<u128>()), "aaid":"",
        "packageName":"com.mihoyo.hyperion", "packageVersion":"2.44.0",
        "networkType":if rng.random_bool(0.15) {"MOBILE"} else {"WiFi"},
        "romRemain":rng.random_range(96..352).to_string(), "ramRemain":remain.to_string(),
        "accelerometer":sensor(&mut rng,gravity,0.01,9),
        "magnetometer":sensor(&mut rng,field,0.0,4),
        "gyroscope":sensor(&mut rng,0.0,0.02,6),
        "sdRemain":remain, "ringMode":2, "isAirMode":0, "batteryStatus":battery,
        "chargeStatus":i32::from(battery<50), "isRoot":0, "debugStatus":0,
        "proxyStatus":0, "emulatorStatus":0, "isMockLocation":0
    });
    ext.as_object_mut()
        .context("战绩设备模板无效")?
        .extend(extra.as_object().unwrap().clone());
    Ok(json!({
        "device_id":android, "seed_id":guid()?, "seed_time":now.to_string(),
        "platform":"2", "device_fp":rng.random_range(1_000_000_000u64..9_999_999_999).to_string(),
        "app_name":"bbs_cn", "bbs_device_id":device, "hoyolab_device_id":device,
        "ext_fields":ext.to_string()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_uses_the_existing_registration_format() -> Result<()> {
        let profile = generate()?;
        let ext: Value = serde_json::from_str(profile["ext_fields"].as_str().unwrap())?;
        assert_eq!(ext.as_object().unwrap().len(), 54);
        assert_eq!(ext["androidId"], profile["device_id"]);
        assert_eq!(ext["androidId"].as_str().unwrap().len(), 16);
        assert_eq!(ext["appInstallTimeDiff"], ext["appUpdateTimeDiff"]);
        assert_eq!(profile["bbs_device_id"], profile["hoyolab_device_id"]);
        assert_eq!(super::super::extract(&profile)?.model, ext["model"]);
        assert_ne!(profile["device_id"], generate()?["device_id"]);
        assert_eq!(app_id("abc"), "98500190-d23c-b03f-9696-3f7d28e17f72");
        Ok(())
    }
}
