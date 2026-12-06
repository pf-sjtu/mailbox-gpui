use std::path::Path;

#[cfg(feature = "sqlcipher")]
pub(super) mod conversion;

/// 将离线物理副本转为新加密状态，输出已验证的备份目录。
///
/// `new_passphrase=None` 生成明文，提供新口令则加密或换密。
///
/// # Errors
///
/// 不支持加密、目录重叠、密钥错误、来源变化或一致性校验失败时返回错误。
pub fn migrate_storage_encryption_from_offline_copy(
    source: &Path,
    destination: &Path,
    active: &Path,
    old_passphrase: Option<&str>,
    new_passphrase: Option<&str>,
) -> Result<(u32, usize), String> {
    #[cfg(feature = "sqlcipher")]
    {
        conversion::migrate(source, destination, active, old_passphrase, new_passphrase)
    }
    #[cfg(not(feature = "sqlcipher"))]
    {
        let _ = (source, destination, active, old_passphrase, new_passphrase);
        Err("SQLCIPHER_UNAVAILABLE: 当前构建不支持存量加密迁移。".to_owned())
    }
}

/// 验证迁移备份并恢复到尚不存在的异目录，使用该备份的口令。
///
/// # Errors
///
/// 不支持加密、目标冲突、密钥错误或备份不完整时返回错误。
pub fn restore_storage_encryption_migration(
    archive: &Path,
    destination: &Path,
    active: &Path,
    passphrase: Option<&str>,
) -> Result<(), String> {
    #[cfg(feature = "sqlcipher")]
    {
        let manifest = super::verify_backup(archive, &conversion::OfflineKey(passphrase))?;
        conversion::verify_blob_payloads(archive, &manifest.files, passphrase)?;
        super::restore_from_manifest(archive, destination, active, &manifest.files)
    }
    #[cfg(not(feature = "sqlcipher"))]
    {
        let _ = (archive, destination, active, passphrase);
        Err("SQLCIPHER_UNAVAILABLE: 当前构建不支持存量加密迁移。".to_owned())
    }
}

#[cfg(all(test, feature = "sqlcipher"))]
mod tests;
