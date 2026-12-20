//! 与 Starward 0.19.6 Sophon.proto 对应的下载和增量更新清单。
use super::*;
use api::{number, text};
use prost::Message;
use std::{io::Read, sync::Mutex};

#[derive(Message)]
pub struct Manifest {
    #[prost(message, repeated, tag = "1")]
    pub files: Vec<Entry>,
}
#[derive(Message)]
pub struct Entry {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(message, repeated, tag = "2")]
    pub chunks: Vec<Chunk>,
    #[prost(uint32, tag = "3")]
    pub kind: u32,
    #[prost(uint64, tag = "4")]
    pub size: u64,
    #[prost(string, tag = "5")]
    pub md5: String,
}
#[derive(Message)]
pub struct Chunk {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub md5: String,
    #[prost(uint64, tag = "3")]
    pub offset: u64,
    #[prost(uint64, tag = "4")]
    pub compressed: u64,
    #[prost(uint64, tag = "5")]
    pub size: u64,
    #[prost(string, tag = "7")]
    pub packed_md5: String,
}
#[derive(Message)]
pub struct Patches {
    #[prost(message, repeated, tag = "1")]
    pub files: Vec<Patch>,
    #[prost(message, repeated, tag = "2")]
    pub deletes: Vec<Delete>,
    #[prost(uint32, tag = "3")]
    pub mode: u32,
}
#[derive(Message)]
pub struct Patch {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint64, tag = "2")]
    pub size: u64,
    #[prost(string, tag = "3")]
    pub md5: String,
    #[prost(message, repeated, tag = "4")]
    pub diffs: Vec<Delta>,
}
#[derive(Message)]
pub struct Delta {
    #[prost(string, tag = "1")]
    pub tag: String,
    #[prost(message, optional, tag = "2")]
    pub data: Option<Diff>,
}
#[derive(Message)]
pub struct Diff {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(uint64, tag = "4")]
    pub size: u64,
    #[prost(string, tag = "5")]
    pub md5: String,
    #[prost(uint64, tag = "6")]
    pub offset: u64,
    #[prost(uint64, tag = "7")]
    pub len: u64,
    #[prost(string, tag = "8")]
    pub old: String,
    #[prost(uint64, tag = "9")]
    pub old_size: u64,
    #[prost(string, tag = "10")]
    pub old_md5: String,
}
#[derive(Message)]
pub struct Delete {
    #[prost(string, tag = "1")]
    pub tag: String,
    #[prost(message, optional, tag = "2")]
    pub collection: Option<DeletedFiles>,
}
#[derive(Message)]
pub struct DeletedFiles {
    #[prost(message, repeated, tag = "1")]
    pub files: Vec<Deleted>,
}
#[derive(Message)]
pub struct Deleted {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(uint64, tag = "2")]
    pub size: u64,
    #[prost(string, tag = "3")]
    pub md5: String,
}

pub fn valid_hash(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
pub fn check(bytes: &[u8], hash: &str) -> bool {
    format!("{:x}", md5::compute(bytes)).eq_ignore_ascii_case(hash)
}
pub fn id(s: &str) -> Result<&str> {
    ensure!(
        (1..=200).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)),
        "分块编号无效"
    );
    Ok(s)
}
impl Entry {
    pub fn validate(&self) -> Result<()> {
        if self.kind == 64 {
            return Ok(());
        }
        ensure!(
            self.kind == 0 && valid_hash(&self.md5),
            "游戏文件清单无效 {}",
            self.name
        );
        let mut offset = 0;
        for c in &self.chunks {
            id(&c.id)?;
            ensure!(
                offset == c.offset
                    && valid_hash(&c.md5)
                    && c.size <= 128 << 20
                    && c.compressed <= 128 << 20,
                "分块位置或长度异常 {}",
                self.name
            );
            offset += c.size;
        }
        ensure!(offset == self.size, "游戏文件不完整 {}", self.name);
        Ok(())
    }
}

#[derive(Clone)]
pub struct Server {
    pub prefix: String,
    pub suffix: String,
    compressed: bool,
}
impl Server {
    fn parse(v: &Value) -> Result<Self> {
        ensure!(
            v["encryption"] == 0 && (v["compression"] == 0 || v["compression"] == 1),
            "暂不支持此资源格式"
        );
        let prefix = text(v, "url_prefix")?.trim_end_matches('/').to_owned();
        let suffix = v["url_suffix"].as_str().unwrap_or_default().to_owned();
        ensure!(
            suffix.is_empty() || suffix.starts_with('?'),
            "资源地址格式不支持"
        );
        Ok(Self {
            prefix,
            suffix,
            compressed: v["compression"] == 1,
        })
    }
    pub fn url(&self, key: &str) -> Result<String> {
        Ok(format!("{}/{}{}", self.prefix, id(key)?, self.suffix))
    }
    pub fn unpack(&self, data: &[u8], size: u64, hash: &str) -> Result<Vec<u8>> {
        ensure!(size <= 512 << 20, "分块解压大小异常");
        let plain = if self.compressed {
            let mut reader = zstd::Decoder::new(data)?;
            reader.window_log_max(28)?;
            let mut buf = Vec::with_capacity(size.min(32 << 20) as usize);
            reader.take(size + 1).read_to_end(&mut buf)?;
            buf
        } else {
            data.to_vec()
        };
        ensure!(
            plain.len() as u64 == size && check(&plain, hash),
            "分块内容校验失败"
        );
        Ok(plain)
    }
    pub fn read(&self, run: &Run, key: &str, len: u64, size: u64, hash: &str) -> Result<Vec<u8>> {
        let url = self.url(key)?;
        ensure!(len <= 256 << 20, "分块大小异常");
        run.retry(|| {
            let data = run.get(&url, len)?;
            ensure!(data.len() as u64 == len, "下载不完整");
            self.unpack(&data, size, hash)
        })
    }
}

pub fn load<T: Message + Default + Send>(
    run: &Run,
    manifests: &[&Value],
    field: &str,
) -> Result<Vec<(Server, T)>> {
    let out = Mutex::new(Vec::new());
    run.parallel(manifests, |m| {
        let meta = &m["manifest"];
        let host = Server::parse(&m["manifest_download"])?;
        let server = Server::parse(&m[field])?;
        let bytes = host.read(
            run,
            text(meta, "id")?,
            number(meta, "compressed_size")?,
            number(meta, "uncompressed_size")?,
            text(meta, "checksum")?,
        )?;
        let manifest = T::decode(bytes.as_slice())?;
        out.lock().unwrap().push((server, manifest));
        Ok(())
    })?;
    Ok(out.into_inner().unwrap())
}
