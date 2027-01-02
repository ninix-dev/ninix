//! 只加载 Starward.Assets 0.7.2 中的国服 HYP 网页。缓存与下载内容都按内置摘要逐个校验。
use super::*;
use sha2::{Digest, Sha256};
use std::io::{Cursor, Read};
use std::time::Instant;

const PACKAGE: &str = "/v3-flatcontainer/starward.assets/0.7.2/starward.assets.0.7.2.nupkg";
const FILES: [(&str, &str); 5] = [
    (
        "index.html",
        "e2417896d93e94e4f8f9b72eb919f8526191f8fc6dac401639b169c8b92d6228",
    ),
    (
        "main_1_20_2_450a8906311291c14ce4.css",
        "5a34ee31c4f3a315867a20bcabf4019e169165e75fca724244a23f5faf6761d2",
    ),
    (
        "main_1_20_2_cn_3b641d7878b76fa6b486.js",
        "1b34f5e5a84e4dc294a1aa98aff6f44a29303c4acd5fdd3809ffe5b54bd30b90",
    ),
    (
        "vendors_1_20_2_8bcdfb414d99cd972e6d.css",
        "959038a856671a8853a9e7c40cf1b28387f857b5e894b1ae80a074b351e285cf",
    ),
    (
        "vendors_1_20_2_cn_fa80f72a1b42cb4a140d.js",
        "1fd8b38d33801dfabbb5cf55dcc6bd6cff39792bc6bd480970b1764f70eb0229",
    ),
];

pub(super) type Assets = std::collections::HashMap<&'static str, Vec<u8>>;

fn verified(reader: impl Read, hash: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(4 * 1024 * 1024).read_to_end(&mut bytes)?;
    ensure!(
        Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            == hash,
        "通行证资源校验失败"
    );
    Ok(bytes)
}

pub(super) fn load(cache: &Path) -> Result<Assets> {
    let folder = cache.join("passport/0.7.2");
    let cached: Result<Assets> = FILES
        .iter()
        .map(|&(name, hash)| Ok((name, verified(File::open(folder.join(name))?, hash)?)))
        .collect();
    if let Ok(files) = cached {
        return Ok(files);
    }
    let client = crate::feed::http::Client::new(Instant::now() + Duration::from_secs(60))?;
    let mut bytes = Vec::new();
    client.download("api.nuget.org", PACKAGE, &[], 24 * 1024 * 1024, &mut bytes)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut files = Assets::new();
    for (name, hash) in FILES {
        let file = archive.by_name(&format!("contentFiles/any/any/Assets/Web/hyp_cn/{name}"))?;
        files.insert(name, verified(file, hash)?);
    }
    if std::fs::create_dir_all(&folder).is_ok() {
        for (name, bytes) in &files {
            let _ = crate::store::replace_file(&folder.join(name), bytes);
        }
    }
    Ok(files)
}

#[cfg(test)]
#[test]
fn modified_cache_cannot_provide_the_login_page() {
    assert!(verified(&b"<html>untrusted</html>"[..], FILES[0].1).is_err());
}
