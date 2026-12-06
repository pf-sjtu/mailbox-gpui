use super::super::recovery::{offline_lock, paths_overlap};
use super::super::*;
use crate::mappers::{BLOB_MAGIC, apply_cipher_key, decrypt_blob_bytes, encrypt_blob_bytes};
use mailbox_core::{AppError, AppResult, CredentialTarget};
use rusqlite::{Connection, OpenFlags};
use std::io::Write as _;

pub(in crate::archive) struct OfflineKey<'a>(pub(in crate::archive) Option<&'a str>);

impl SecretStore for OfflineKey<'_> {
    fn set_secret(&self, _target: &CredentialTarget, _secret: &str) -> AppResult<()> {
        Err(AppError::validation(
            "OFFLINE_READ_ONLY",
            "offline conversion cannot change credentials",
        ))
    }

    fn get_secret(&self, _target: &CredentialTarget) -> AppResult<Option<String>> {
        Ok(self.0.map(str::to_owned))
    }

    fn delete_secret(&self, _target: &CredentialTarget) -> AppResult<bool> {
        Err(AppError::validation(
            "OFFLINE_READ_ONLY",
            "offline conversion cannot change credentials",
        ))
    }
}

pub(super) fn migrate(
    source: &Path,
    destination: &Path,
    active: &Path,
    old_passphrase: Option<&str>,
    new_passphrase: Option<&str>,
) -> Result<(u32, usize), String> {
    validate_key_input(old_passphrase)?;
    validate_key_input(new_passphrase)?;
    let source_metadata = fs::symlink_metadata(source).map_err(io_error)?;
    if !source_metadata.is_dir() || is_indirection(&source_metadata) {
        return Err("来源必须为离线物理目录。".to_owned());
    }
    let source = source.canonicalize().map_err(io_error)?;
    let destination = normalized_destination(destination)?;
    let active = if active.try_exists().map_err(io_error)? {
        active.canonicalize().map_err(io_error)?
    } else {
        normalized_destination(active)?
    };
    if paths_overlap(&source, &destination)
        || paths_overlap(&source, &active)
        || paths_overlap(&destination, &active)
    {
        return Err("来源、目标与活动目录必须互不重叠。".to_owned());
    }
    let _lock = offline_lock(&source)?;
    let files = inventory(&source, false)?;
    if regular_file(&source.join(MANIFEST))? || regular_file(&source.join(BACKUP_COMPLETE))? {
        verify_backup(&source, &OfflineKey(old_passphrase))?;
    }
    let database_files = files
        .iter()
        .filter(|(path, _)| matches!(path.as_str(), DATABASE | WAL))
        .map(|(path, digest)| {
            (
                path.clone(),
                FileDigest {
                    bytes: digest.bytes,
                    sha256: digest.sha256.clone(),
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    // 数据库/WAL 仅在本机临时目录暂存，避免明文副本落入目标归档目录。
    let scratch = tempfile::tempdir().map_err(io_error)?;
    copy_files(&source, scratch.path(), &database_files)?;
    if inventory(scratch.path(), false)? != database_files {
        return Err("数据库复制期间发生变化，未发布迁移结果。".to_owned());
    }
    let source_db = scratch.path().join(DATABASE);
    let conn = open_source_database(&source_db, old_passphrase)?;
    fs::create_dir(&destination).map_err(io_error)?;
    export_database(&conn, &destination.join(DATABASE), new_passphrase)?;
    drop(conn);

    migrate_blobs(
        &source,
        &destination,
        &files,
        old_passphrase,
        new_passphrase,
    )?;
    migrate_settings(&source, &destination, new_passphrase.is_some())?;
    let result_files = inventory(&destination, true)?;
    let result = inspect_backup_database(&destination, &OfflineKey(new_passphrase))?;
    validate_health(&result)?;
    if MailboxStore::looks_like_plaintext_sqlite(destination.join(DATABASE))
        == new_passphrase.is_some()
    {
        return Err("迁移数据库的加密状态与目标不一致。".to_owned());
    }
    if inventory(&source, false)? != files {
        return Err("迁移期间来源发生变化，未发布迁移结果。".to_owned());
    }
    let counts = (result.schema_version, result_files.len());
    publish_backup(
        &destination,
        result_files,
        &result,
        Some(super::super::switch::fingerprint(&files)?),
    )?;
    Ok(counts)
}

fn validate_key_input(passphrase: Option<&str>) -> Result<(), String> {
    if passphrase.is_some_and(|value| value.trim().is_empty() || value.contains('\0')) {
        return Err("口令不能为空或包含 NUL。".to_owned());
    }
    Ok(())
}

fn open_source_database(path: &Path, passphrase: Option<&str>) -> Result<Connection, String> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|_| "无法打开迁移用数据库副本。")?;
    if !MailboxStore::looks_like_plaintext_sqlite(path) {
        let passphrase = passphrase.ok_or("密文数据库需要原口令。")?;
        apply_cipher_key(&conn, passphrase).map_err(|_| "无法使用原口令读取数据库。")?;
    }
    conn.pragma_update(None, "temp_store", "MEMORY")
        .map_err(|_| "无法设置数据库迁移临时存储。")?;
    require_integrity(&conn, "PRAGMA main.integrity_check")?;
    Ok(conn)
}

fn require_integrity(conn: &Connection, pragma: &str) -> Result<(), String> {
    let state = conn
        .query_row(pragma, [], |row| row.get::<_, String>(0))
        .map_err(|_| "数据库完整性检查无法完成。")?;
    if state != "ok" {
        return Err("数据库完整性检查失败。".to_owned());
    }
    Ok(())
}

fn export_database(conn: &Connection, path: &Path, passphrase: Option<&str>) -> Result<(), String> {
    let path_str = path.to_str().ok_or("数据库目标路径不是 UTF-8。")?;
    drop(create_file(path)?);
    conn.execute(
        "ATTACH DATABASE ?1 AS converted KEY ?2",
        (path_str, passphrase.unwrap_or("")),
    )
    .map_err(|error| format!("无法附加转换数据库：{error}"))?;
    let target = Some("converted");
    for pragma in ["auto_vacuum", "encoding"] {
        let value = conn
            .pragma_query_value(None, pragma, |row| row.get::<_, rusqlite::types::Value>(0))
            .map_err(|_| "无法读取源数据库参数。")?;
        conn.pragma_update(target, pragma, value)
            .map_err(|_| "无法保留源数据库参数。")?;
    }
    conn.query_row("SELECT sqlcipher_export('converted')", [], |_| Ok(()))
        .map_err(|_| "SQLCipher 导出失败。")?;
    for pragma in ["application_id", "user_version"] {
        let value = conn
            .pragma_query_value(None, pragma, |row| row.get::<_, i64>(0))
            .map_err(|_| "无法读取源数据库版本元数据。")?;
        conn.pragma_update(target, pragma, value)
            .map_err(|_| "无法保留数据库版本元数据。")?;
    }
    // 导出直接复制虚表的 schema 和 shadow tables，重新附加后再初始化虚表连接。
    conn.execute_batch("DETACH DATABASE converted;")
        .map_err(|_| "无法关闭转换数据库。")?;
    conn.execute(
        "ATTACH DATABASE ?1 AS converted KEY ?2",
        (path_str, passphrase.unwrap_or("")),
    )
    .map_err(|_| "无法重新打开迁移数据库。")?;
    require_integrity(conn, "PRAGMA converted.integrity_check")?;
    validate_database_rows(conn)?;
    conn.execute_batch("DETACH DATABASE converted;")
        .map_err(|_| "无法关闭转换数据库。")?;
    OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.sync_all())
        .map_err(io_error)
}

fn validate_database_rows(conn: &Connection) -> Result<(), String> {
    fn schema(
        conn: &Connection,
        namespace: &str,
    ) -> rusqlite::Result<Vec<(String, String, String)>> {
        let mut statement = conn.prepare(&format!(
            "SELECT type, name, coalesce(sql, '') FROM {namespace}.sqlite_schema
             WHERE name NOT LIKE 'sqlite_stat%' ORDER BY type, name"
        ))?;
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect()
    }
    let source = schema(conn, "main").map_err(|_| "无法验证源数据库 schema。")?;
    let converted = schema(conn, "converted").map_err(|_| "无法验证迁移数据库 schema。")?;
    if source != converted {
        return Err("迁移数据库 schema 与来源不一致。".to_owned());
    }
    for (_, name, _) in source.into_iter().filter(|(kind, _, _)| kind == "table") {
        let quoted = format!("\"{}\"", name.replace('"', "\"\""));
        let sql = format!(
            "SELECT (SELECT count(*) FROM main.{quoted}) != (SELECT count(*) FROM converted.{quoted})
              OR EXISTS (SELECT * FROM main.{quoted} EXCEPT SELECT * FROM converted.{quoted})
              OR EXISTS (SELECT * FROM converted.{quoted} EXCEPT SELECT * FROM main.{quoted})"
        );
        let differs = conn
            .query_row(&sql, [], |row| row.get::<_, bool>(0))
            .map_err(|error| format!("无法校验表 {name}：{error}"))?;
        if differs {
            return Err(format!("迁移表 {name} 的行内容与来源不一致。"));
        }
    }
    Ok(())
}

fn migrate_blobs(
    source: &Path,
    destination: &Path,
    files: &BTreeMap<String, FileDigest>,
    old_passphrase: Option<&str>,
    new_passphrase: Option<&str>,
) -> Result<(), String> {
    let old_key = old_passphrase.map(crate::derive_blob_key);
    let new_key = new_passphrase.map(crate::derive_blob_key);
    for name in files.keys().filter(|name| name.starts_with("blobs/")) {
        let original = fs::read(source.join(name)).map_err(io_error)?;
        let packed = unpack_blob(original, old_key)?;
        let target = destination.join(name);
        fs::create_dir_all(target.parent().ok_or("目标 blob 路径异常。")?).map_err(io_error)?;
        let mut file = create_file(&target)?;
        if let Some(key) = new_key {
            let bytes = encrypt_blob_bytes(key, &packed).map_err(|error| error.to_string())?;
            file.write_all(&bytes).map_err(io_error)?;
        } else {
            file.write_all(&packed).map_err(io_error)?;
        }
        file.sync_all().map_err(io_error)?;
        drop(file);
        let bytes = fs::read(target).map_err(io_error)?;
        if bytes.starts_with(BLOB_MAGIC) != new_key.is_some()
            || unpack_blob(bytes, new_key)? != packed
        {
            return Err("迁移 blob 校验失败。".to_owned());
        }
        // 相同的压缩字节仍需确认能完整解压，不能把损坏的源 blob 发布为健康文件。
        crate::mappers::decompress_blob_bytes(packed).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn unpack_blob(bytes: Vec<u8>, key: Option<[u8; 32]>) -> Result<Vec<u8>, String> {
    if bytes.starts_with(BLOB_MAGIC) {
        let key = key.ok_or("加密 blob 需要原口令。")?;
        decrypt_blob_bytes(key, &bytes).map_err(|error| error.to_string())
    } else {
        Ok(bytes)
    }
}

pub(in crate::archive) fn verify_blob_payloads(
    archive: &Path,
    files: &BTreeMap<String, FileDigest>,
    passphrase: Option<&str>,
) -> Result<(), String> {
    let key = passphrase.map(crate::derive_blob_key);
    for name in files.keys().filter(|name| name.starts_with("blobs/")) {
        let packed = unpack_blob(fs::read(archive.join(name)).map_err(io_error)?, key)?;
        crate::mappers::decompress_blob_bytes(packed).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn migrate_settings(source: &Path, destination: &Path, enabled: bool) -> Result<(), String> {
    let path = source.join(SETTINGS);
    let mut settings = if regular_file(&path)? {
        serde_json::from_reader::<_, serde_json::Value>(File::open(path).map_err(io_error)?)
            .map_err(|_| "无法解析原 settings.json。")?
    } else {
        serde_json::to_value(mailbox_core::AppConfig::default())
            .map_err(|_| "无法生成默认迁移设置。")?
    };
    let encryption = settings
        .as_object_mut()
        .ok_or("原设置不是对象。")?
        .entry("database_encryption")
        .or_insert_with(|| serde_json::json!({}));
    encryption
        .as_object_mut()
        .ok_or("原数据库加密设置不是对象。")?
        .insert("enabled".into(), enabled.into());
    let mut file = create_file(&destination.join(SETTINGS))?;
    serde_json::to_writer_pretty(&mut file, &settings).map_err(|_| "无法写入迁移设置。")?;
    file.sync_all().map_err(io_error)
}
