//! Starward 0.19.6 DownloadPref 文件格式，保留游戏写入的其他偏好。
use super::*;
const INNER: &[u8] = &[0xea, 0xab, 0x1c, 0x32, 0x12, 0x88, 0x77, 0x61, 0x58, 0x38];
const OUTER: &[u8] = &[
    0xac, 0xaa, 0x13, 0x08, 0x28, 0x12, 0x69, 0xf2, 0xc6, 0x26, 0x99, 0x87, 0x82,
];

fn transform(bytes: &[u8], key: &[u8]) -> Vec<u8> {
    bytes
        .iter()
        .zip(key.iter().cycle())
        .map(|(a, b)| a ^ b)
        .collect()
}
fn checksum(data: &[u8]) -> [u8; 2] {
    data.iter()
        .zip([0xea, 0x32, 0x51, 0x69, 0xc8].into_iter().cycle())
        .fold(0u16, |s, (v, k)| s.wrapping_add(v.wrapping_mul(k) as u16))
        .to_le_bytes()
}
pub fn encode(pref: &Value) -> Result<Vec<u8>> {
    let bytes = STANDARD.encode(transform(&serde_json::to_vec(pref)?, INNER));
    let data = transform(bytes.as_bytes(), OUTER);
    Ok([checksum(&data).as_slice(), data.as_slice()].concat())
}
pub fn read(path: &Path) -> Result<Value> {
    ensure!(path.metadata()?.len() <= 4 << 20, "热更新配置过大");
    let raw = fs::read(path)?;
    ensure!(
        raw.len() >= 2 && raw[..2] == checksum(&raw[2..]),
        "热更新配置校验失败"
    );
    let b = STANDARD.decode(transform(&raw[2..], OUTER))?;
    let val: Value = serde_json::from_slice(&transform(&b, INNER))?;
    ensure!(val["resCategoryStatusDict"].is_object(), "资源类别无效");
    Ok(val)
}
