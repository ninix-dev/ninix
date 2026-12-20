//! 授权数据只以密文写入磁盘，原子替换时的临时文件也不例外。
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{ErrorKind, Read},
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

const LIMIT: usize = 4 * 1024 * 1024;

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    }
}

fn transform(path: &Path, input: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    ensure!(
        !input.is_empty() && input.len() <= LIMIT,
        "本地授权数据大小异常"
    );
    let purpose = format!(
        "Ninix/private/v1/{}",
        path.file_name()
            .and_then(|s| s.to_str())
            .context("授权文件名无效")?
    );
    let entropy = blob(purpose.as_bytes());
    let mut output = CRYPT_INTEGER_BLOB::default();
    // 加解密函数返回后都不会保留输入指针。DPAPI 默认将数据绑定到当前 Windows 用户。
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &blob(input),
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &blob(input),
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    ensure!(
        ok != 0 && !output.pbData.is_null(),
        "Windows 无法保护或还原授权，请用原 Windows 账户重新连接"
    );
    // 输出缓冲区由 Windows 分配，使用完毕后须调用 LocalFree 释放。
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = bytes.to_vec();
        if !encrypt {
            bytes.fill(0);
        }
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}

pub(crate) fn load(path: &Path) -> Result<Option<Vec<u8>>> {
    let file = match fs::File::open(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        result => result.context("无法读取本地授权")?,
    };
    let mut bytes = Vec::new();
    file.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
    transform(path, &bytes, false).map(Some)
}

pub(crate) fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let protected = transform(path, bytes, true)?;
    ensure!(protected.len() <= LIMIT, "授权文件过大");
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    crate::store::replace_file(path, &protected).context("无法保存本地授权")
}

pub(crate) fn clear(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        result => result.context("无法删除本地授权，请检查目录权限"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ciphertext_is_bound_to_purpose_and_rejects_tampering() -> Result<()> {
        let secret = b"fictional account with non-secret sample";
        let path = Path::new("session.bin");
        let mut sealed = transform(path, secret, true)?;
        assert!(!sealed.windows(secret.len()).any(|w| w == secret));
        assert!(transform(path, &sealed, false)? == secret);
        assert!(transform(Path::new("other.bin"), &sealed, false).is_err());
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        assert!(transform(path, &sealed, false).is_err());
        Ok(())
    }
}
