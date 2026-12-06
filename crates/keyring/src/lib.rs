//! Windows Credential Manager 的 Mailbox 凭据存储。

#[cfg(any(windows, test))]
mod records;
#[cfg(windows)]
mod windows;

/// 每条原生凭据预留头部空间后的 UTF-16 码元上限。
pub const MAX_UTF16_UNITS: usize = 1200;

/// 原生凭据存储读写错误。
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// 当前平台不提供该凭据存储。
    #[error("原生凭据存储当前仅支持 Windows")]
    Unsupported,
    /// Windows Credential Manager 或进程间锁调用失败。
    #[error("{0}")]
    System(String),
    /// 分片数或元数据无效。
    #[error("凭据分片元数据无效或分片数超限")]
    InvalidChunks,
    /// 已提交条目引用的分片缺失。
    #[error("凭据分片 {index}/{count} 缺失")]
    MissingChunk {
        /// 缺失分片的零基索引。
        index: usize,
        /// 已承诺的分片总数。
        count: usize,
    },
}

/// 读取固定目标的当前凭据。无条目或平台无原生存储时返回 `None`。
///
/// # Errors
/// 已存在但无法安全读取的凭据返回错误。
pub fn get(canonical: &str) -> Result<Option<String>, Error> {
    #[cfg(windows)]
    return windows::with_lock(|store| records::read(store, canonical));
    #[cfg(not(windows))]
    {
        let _ = canonical;
        Ok(None)
    }
}

/// 提交固定目标的凭据，必要时先写完整的新分片。
///
/// # Errors
/// 系统存储不可用、提交失败或超出分片限制时返回错误。
pub fn set(canonical: &str, secret: &str) -> Result<(), Error> {
    #[cfg(windows)]
    return windows::with_lock(|store| records::replace(store, canonical, secret));
    #[cfg(not(windows))]
    {
        let _ = (canonical, secret);
        Err(Error::Unsupported)
    }
}

/// 删除固定目标的凭据和已知分片。
///
/// # Errors
/// 系统存储无法完成删除时返回错误，调用方可重试。
pub fn delete(canonical: &str) -> Result<bool, Error> {
    #[cfg(windows)]
    return windows::with_lock(|store| records::delete(store, canonical));
    #[cfg(not(windows))]
    {
        let _ = canonical;
        Ok(false)
    }
}

/// 让多个同步凭据操作共用一次进程间锁。回调可以再次调用本模块的读写函数。
///
/// # Errors
/// Windows 无法取得进程间锁时返回错误，回调不会执行。
pub fn with_exclusive<T>(operation: impl FnOnce() -> T) -> Result<T, Error> {
    #[cfg(windows)]
    return windows::with_lock(|_| Ok(operation()));
    #[cfg(not(windows))]
    Ok(operation())
}

/// 按 UTF-16 码元切分，始终保留字符边界。
#[must_use]
pub fn split_secret(secret: &str, max_units: usize) -> Vec<String> {
    if max_units == 0 {
        return vec![secret.to_owned()];
    }
    let mut parts = Vec::new();
    let mut start = 0;
    let mut units = 0;
    for (offset, ch) in secret.char_indices() {
        let width = ch.len_utf16();
        if units + width > max_units && offset > start {
            parts.push(secret[start..offset].to_owned());
            start = offset;
            units = 0;
        }
        units += width;
    }
    parts.push(secret[start..].to_owned());
    parts
}
