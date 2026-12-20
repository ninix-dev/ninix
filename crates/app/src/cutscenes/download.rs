//! 只在用户确认恢复时读取 HoYoPlay 正式服的 Sophon 分块清单。
//! 对照 Starward.GameInstall/Sophon.proto，只解析所需的字段。
use super::*;
use crate::feed::http::Client;
use prost::{
    Message,
    encoding::{self, WireType},
};
use serde_json::Value;
use std::io::Write;

#[derive(Message)]
struct Entry {
    #[prost(string, tag = "1")]
    path: String,
    #[prost(message, repeated, tag = "2")]
    chunks: Vec<Chunk>,
    #[prost(uint64, tag = "4")]
    size: u64,
    #[prost(string, tag = "5")]
    md5: String,
}
#[derive(Message)]
struct Chunk {
    #[prost(string, tag = "1")]
    id: String,
    #[prost(uint64, tag = "3")]
    offset: u64,
    #[prost(uint64, tag = "4")]
    compressed: u64,
    #[prost(uint64, tag = "5")]
    size: u64,
}

// 每次只解析一个文件。完整的游戏清单包含大量与过场动画无关的分块。
fn selected_files(mut bytes: &[u8], assets: &[Asset]) -> Result<HashMap<String, Entry>> {
    let selected: HashSet<_> = assets.iter().map(|a| a.path.as_str()).collect();
    let mut files = HashMap::new();
    while !bytes.is_empty() {
        let (tag, wire) = encoding::decode_key(&mut bytes)?;
        if (tag, wire) != (1, WireType::LengthDelimited) {
            encoding::skip_field(wire, tag, &mut bytes, Default::default())?;
            continue;
        }
        let len = prost::decode_length_delimiter(&mut bytes)?;
        let (data, rest) = bytes.split_at_checked(len).context("分块清单不完整")?;
        bytes = rest;
        let file = Entry::decode(data)?;
        if selected.contains(file.path.as_str()) {
            files.insert(file.path.clone(), file);
        }
    }
    Ok(files)
}

pub(super) struct Source {
    client: Client,
    base: String,
    files: HashMap<String, Entry>,
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .with_context(|| format!("官方清单缺少 {key}"))
}

fn fetch(client: &Client, base: &str, id: &str, size: u64, plain: u64) -> Result<Vec<u8>> {
    ensure!(
        !id.is_empty()
            && id.len() <= 160
            && id.bytes().all(|x| x.is_ascii_alphanumeric() || x == b'_'),
        "无效的分块编号"
    );
    ensure!(
        (1..=32 * MIB).contains(&size) && (1..=64 * MIB).contains(&plain),
        "官方资源分块大小异常"
    );
    let url = url::Url::parse(base)?;
    let host = url.host_str().context("下载域名缺失")?;
    ensure!(
        url.scheme() == "https"
            && matches!(
                host,
                "autopatchcn.yuanshen.com" | "autopatchhk.yuanshen.com"
            )
            && url.path().starts_with("/client_app/sophon/")
            && url.port().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "未识别的资源服务器"
    );
    let mut bytes = Vec::with_capacity(size as usize);
    client.download(
        host,
        &format!("{}/{id}", url.path().trim_end_matches('/')),
        &[],
        size,
        &mut bytes,
    )?;
    ensure!(bytes.len() as u64 == size, "文件分块下载不完整");
    let mut data = Vec::with_capacity(plain as usize);
    ruzstd::decoding::StreamingDecoder::new(bytes.as_slice())?
        .take(plain + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() as u64 == plain, "分块解压大小异常");
    Ok(data)
}

impl Source {
    pub fn open(job: &Job) -> Result<Self> {
        let install = &job.install;
        let (api, launcher, biz, downloader) = if install.data == "YuanShen" {
            (
                "hyp-api.mihoyo.com",
                "jGHBHlcOq1",
                "hk4e_cn",
                "downloader-api.mihoyo.com",
            )
        } else {
            (
                "sg-hyp-api.hoyoverse.com",
                "VYTpXlbWo8",
                "hk4e_global",
                "sg-downloader-api.hoyoverse.com",
            )
        };
        let game: Value = json_get(
            api,
            &format!("/hyp/hyp-connect/api/getGameBranches?launcher_id={launcher}&language=zh-cn"),
        )?;
        let branch = &game["data"]["game_branches"]
            .as_array()
            .and_then(|v| v.iter().find(|g| g["game"]["biz"] == biz))
            .context("未获取到正式服版本")?["main"];
        ensure!(
            branch["tag"] == install.version,
            "本地游戏与最新正式服版本不一致，请先更新游戏"
        );
        let mut params = url::form_urlencoded::Serializer::new(String::new());
        for key in ["branch", "package_id", "password"] {
            params.append_pair(key, field(branch, key)?);
        }
        let response: Value = json_get(
            downloader,
            &format!("/downloader/sophon_chunk/api/getBuild?{}", params.finish()),
        )?;
        let build = &response["data"];
        ensure!(build["tag"] == install.version, "无法匹配官方安装清单");
        let package = build["manifests"]
            .as_array()
            .and_then(|v| v.iter().find(|m| m["matching_field"] == "game"))
            .context("未找到游戏资源分块清单")?;
        for name in ["manifest_download", "chunk_download"] {
            let m = &package[name];
            ensure!(
                m["compression"] == 1 && m["encryption"] == 0 && m["url_suffix"] == "",
                "暂不支持此资源格式"
            );
        }
        let file = &package["manifest"];
        // 整个批次复用同一 WinHTTP 会话，各分块仍受连接和接收超时限制。
        let client = Client::new(Instant::now() + Duration::from_secs(24 * 60 * 60))?;
        let bytes = fetch(
            &client,
            field(&package["manifest_download"], "url_prefix")?,
            field(file, "id")?,
            field(file, "compressed_size")?.parse()?,
            field(file, "uncompressed_size")?.parse()?,
        )?;
        ensure!(
            format!("{:x}", md5::compute(&bytes)).eq_ignore_ascii_case(field(file, "checksum")?),
            "官方资源清单校验失败"
        );
        let files = selected_files(&bytes, &job.files)?;
        Ok(Self {
            client,
            base: field(&package["chunk_download"], "url_prefix")?.to_owned(),
            files,
        })
    }

    pub fn restore(
        &self,
        asset: &Asset,
        path: &Path,
        cancel: &AtomicBool,
        mut update: impl FnMut(u64),
        idle: impl Fn() -> Result<()>,
    ) -> Result<()> {
        let file = self
            .files
            .get(&asset.path)
            .context("当前版本未收录此动画，请使用官方修复")?;
        ensure!(
            file.size == asset.size && file.md5.eq_ignore_ascii_case(&asset.md5),
            "官方文件与本地清单不符，请先修复游戏"
        );
        ensure!(!path.try_exists()?, "文件已存在，已停止恢复");
        let mut temp = tempfile::NamedTempFile::new_in(path.parent().context("无资源目录")?)?;
        let mut digest = md5::Context::new();
        let mut bytes = 0;
        for chunk in &file.chunks {
            check_cancel(cancel)?;
            ensure!(
                chunk.offset == bytes && chunk.size <= asset.size - bytes,
                "文件分块顺序异常"
            );
            let content = fetch(
                &self.client,
                &self.base,
                &chunk.id,
                chunk.compressed,
                chunk.size,
            )?;
            temp.write_all(&content)?;
            digest.consume(&content);
            bytes += chunk.size;
            update(bytes);
        }
        ensure!(
            bytes == asset.size && format!("{:x}", digest.finalize()) == asset.md5,
            "下载的动画校验失败"
        );
        temp.as_file().sync_all()?;
        idle()?;
        temp.persist_noclobber(path)
            .context("无法还原，原有文件保持不变")?;
        Ok(())
    }
}
