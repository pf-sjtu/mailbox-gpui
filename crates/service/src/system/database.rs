// 数据库和 blob 加密状态与安全配置切换。
#[allow(clippy::wildcard_imports)]
use crate::*;

pub(crate) fn database_passphrase_target() -> CredentialTarget {
    CredentialTarget::new(Uuid::nil(), CredentialKind::DbPassphrase)
}

fn database_format(paths: &AppPaths) -> Result<&'static str, String> {
    use std::io::Read;
    let mut file = match std::fs::File::open(paths.database_file()) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok("absent"),
        Err(error) => return Err(error.to_string()),
    };
    let mut header = [0; 16];
    match file.read_exact(&mut header) {
        Ok(()) if header == *b"SQLite format 3\0" => Ok("plaintext"),
        Ok(()) => Ok("opaque"),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok("unknown"),
        Err(error) => Err(error.to_string()),
    }
}

pub(crate) fn database_encryption_status_from_config(
    config: &AppConfig,
    secrets: &impl SecretStore,
    paths: &AppPaths,
) -> Result<DatabaseEncryptionStatusDto, String> {
    let passphrase = secrets
        .get_secret(&database_passphrase_target())
        .map_err(|error| error.to_string())?
        .filter(|passphrase| !passphrase.trim().is_empty());
    let passphrase_configured = passphrase.is_some();
    let (plaintext_blobs, encrypted_blobs) =
        BlobStore::encryption_inventory(&paths.blob_dir()).map_err(|error| error.to_string())?;
    let sqlcipher_available = MailboxStore::sqlcipher_available();
    let mut format = database_format(paths)?;
    if format == "opaque"
        && sqlcipher_available
        && let Some(passphrase) = passphrase
        && MailboxStore::verify_encrypted_database(paths.database_file(), &passphrase).is_ok()
    {
        format = "sqlcipher";
    }
    Ok(DatabaseEncryptionStatusDto {
        enabled: config.database_encryption.enabled,
        sqlcipher_available,
        passphrase_configured,
        database_format: format,
        plaintext_blobs,
        encrypted_blobs,
        encrypt_new_blobs: config.database_encryption.enabled
            && sqlcipher_available
            && passphrase_configured,
    })
}

/// 加密切换只改新写入策略；保留能解读存量或进行中写入的密钥。
pub(crate) fn update_database_encryption_config_with_paths(
    config: &mut AppConfig,
    secrets: &impl SecretStore,
    request: DatabaseEncryptionSetRequestDto,
    paths: &AppPaths,
) -> Result<(), String> {
    let DatabaseEncryptionSetRequestDto {
        enabled,
        passphrase,
    } = request;
    let target = database_passphrase_target();
    if enabled {
        if !MailboxStore::sqlcipher_available() {
            return Err("SQLCIPHER_UNAVAILABLE: 当前应用没有数据库加密支持".to_owned());
        }
        let passphrase = passphrase
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| "EMPTY_DATABASE_PASSPHRASE: 请输入数据库口令".to_owned())?;
        let existing = secrets
            .get_secret(&target)
            .map_err(|error| error.to_string())?;
        if let Some(existing) = existing {
            if existing != passphrase {
                return Err(
                    "DATABASE_REKEY_MIGRATION_REQUIRED: 请使用原口令，改密需迁移现有数据库与 blob"
                        .to_owned(),
                );
            }
            if database_format(paths)? == "opaque" {
                MailboxStore::verify_encrypted_database(paths.database_file(), &existing)
                    .map_err(|error| error.to_string())?;
            }
        } else {
            if matches!(database_format(paths)?, "opaque" | "unknown")
                || BlobStore::encryption_inventory(&paths.blob_dir())
                    .map_err(|error| error.to_string())?
                    .1
                    > 0
            {
                return Err("DATABASE_PASSPHRASE_MISSING: 现有文件需要恢复原口令".to_owned());
            }
            secrets
                .set_secret(&target, passphrase)
                .map_err(|error| error.to_string())?;
        }
    } else if matches!(database_format(paths)?, "opaque" | "unknown") {
        return Err(
            "DATABASE_DECRYPT_MIGRATION_REQUIRED: 需先验证数据库类型并完成解密迁移".to_owned(),
        );
    }
    config.database_encryption.enabled = enabled;
    Ok(())
}
