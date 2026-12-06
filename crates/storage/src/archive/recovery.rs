use super::*;
#[cfg(feature = "sqlcipher")]
use mailbox_core::{CredentialKind, CredentialTarget};
use rusqlite::Connection;

mod quarantine;

const EVIDENCE_MANIFEST: &str = "source-evidence.json";
const RECOVERY_COMPLETE: &str = "legacy-identity-recovery.complete";

#[derive(Serialize)]
struct RecoveryProvenance {
    version: u32,
    operation: &'static str,
    archived_identities: usize,
    source_manifest: FileDigest,
    backup_manifest: FileDigest,
    restored_database: FileDigest,
    restored_schema_version: u32,
    restored_referenced_blobs: usize,
}

/// 从明确指定的离线物理副本生成保全证据和经严格验证的孤立身份恢复备份。
/// 不修改来源，也不允许将真实活动目录作为来源或目标。
///
/// # Errors
/// 路径冲突、来源不一致、恢复范围不符或严格备份验证失败时拒绝发布。
pub fn recover_storage_backup_from_offline_copy(
    source: &Path,
    destination: &Path,
    active: &Path,
) -> Result<(), String> {
    recover_copy(source, destination, active, &AppSecretStore)
}

fn recover_copy(
    source: &Path,
    destination: &Path,
    active: &Path,
    credentials: &dyn SecretStore,
) -> Result<(), String> {
    let source_metadata = fs::symlink_metadata(source).map_err(io_error)?;
    if !source_metadata.is_dir() || is_indirection(&source_metadata) {
        return Err("来源必须是离线物理副本目录，不能是链接。".to_owned());
    }
    let source = source.canonicalize().map_err(io_error)?;
    let destination = normalized_destination(destination)?;
    let active = if active.try_exists().map_err(io_error)? {
        active.canonicalize().map_err(io_error)?
    } else {
        normalized_destination(active)?
    };
    for (left, right) in [
        (&source, &destination),
        (&source, &active),
        (&destination, &active),
    ] {
        if paths_overlap(left, right) {
            return Err("来源、case 与活动目录必须互不重叠或嵌套。".to_owned());
        }
    }
    let _source_lock = offline_lock(&source)?;
    let files = inventory(&source, false)?;
    fs::create_dir(&destination).map_err(io_error)?;
    let evidence = destination.join("evidence");
    fs::create_dir(&evidence).map_err(io_error)?;
    copy_files(&source, &evidence, &files)?;
    if inventory(&evidence, false)? != files || inventory(&source, false)? != files {
        return Err("原样证据复制期间来源发生变化，未发布恢复产物。".to_owned());
    }
    write_json(&destination.join(EVIDENCE_MANIFEST), &files)?;
    let candidate = destination.join("candidate");
    fs::create_dir(&candidate).map_err(io_error)?;
    copy_files(&evidence, &candidate, &files)?;
    let store = open_candidate(&candidate, credentials)?;
    let archived_identities = quarantine::quarantine_one_identity(&store)?;
    let (busy, _, _): (i64, i64, i64) = store
        .conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(|e| e.to_string())?;
    if busy != 0 {
        return Err("候选库仍有占用，不能发布恢复备份。".to_owned());
    }
    drop(store);
    let unchanged_files = |files: BTreeMap<String, FileDigest>| {
        files
            .into_iter()
            .filter(|(name, _)| name != DATABASE && name != WAL)
            .collect::<BTreeMap<_, _>>()
    };
    if unchanged_files(inventory(&candidate, false)?)
        != unchanged_files(inventory(&evidence, false)?)
    {
        return Err("候选改变了设置或 blob 文件，拒绝发布。".to_owned());
    }
    let backup = destination.join("backup-staging");
    capture_backup(&candidate, &backup, credentials)?;
    let manifest = verify_backup(&backup, credentials)?;
    let restored = destination.join("restored-staging");
    restore_verified_files(&backup, &restored, &manifest.files)?;
    let restored_health = inspect_backup_database(&restored, credentials)?;
    validate_health(&restored_health)?;
    if inventory(&evidence, false)? != files || inventory(&source, false)? != files {
        return Err("来源或原样证据发生变化，未发布恢复完成标记。".to_owned());
    }
    write_json(
        &destination.join("recovery.json"),
        &RecoveryProvenance {
            version: 1,
            operation: "quarantine-one-unreferenced-legacy-identity",
            archived_identities,
            source_manifest: digest(&destination.join(EVIDENCE_MANIFEST))?,
            backup_manifest: digest(&backup.join(MANIFEST))?,
            restored_database: digest(&restored.join(DATABASE))?,
            restored_schema_version: restored_health.schema_version,
            restored_referenced_blobs: restored_health.referenced_blobs,
        },
    )?;
    fs::rename(&backup, destination.join("backup")).map_err(io_error)?;
    fs::rename(&restored, destination.join("restored")).map_err(io_error)?;
    write_json(
        &destination.join(RECOVERY_COMPLETE),
        &digest(&destination.join("recovery.json"))?,
    )
}

pub(super) fn paths_overlap(left: &Path, right: &Path) -> bool {
    #[cfg(windows)]
    let (left_buffer, right_buffer) = (
        PathBuf::from(left.to_string_lossy().to_lowercase()),
        PathBuf::from(right.to_string_lossy().to_lowercase()),
    );
    #[cfg(windows)]
    let (left, right) = (left_buffer.as_path(), right_buffer.as_path());
    left.starts_with(right) || right.starts_with(left)
}

pub(super) fn offline_lock(source: &Path) -> Result<Option<File>, String> {
    let lock_path = source.join("runtime.lock");
    let lock = if regular_file(&lock_path)? {
        let lock = File::open(lock_path).map_err(io_error)?;
        lock.try_lock()
            .map_err(|_| "来源仍被运行实例占用，拒绝恢复。".to_owned())?;
        Some(lock)
    } else {
        None
    };
    if storage_encryption_switch_pending(source)? {
        return Err("来源的加密切换未完成，请先恢复或回滚。".to_owned());
    }
    require_no_unfinished_transaction(source)?;
    Ok(lock)
}

pub(super) fn require_no_unfinished_transaction(source: &Path) -> Result<(), String> {
    require_no_pending_onboarding(source)?;
    for name in ["mailbox.sqlite-journal", "pending_account_deletes"] {
        let path = source.join(name);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if is_indirection(&metadata) => {
                return Err("恢复控制路径不能是链接或重解析点。".to_owned());
            }
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(io_error(error)),
            _ => {}
        }
        if path.try_exists().map_err(io_error)?
            && (name.ends_with("-journal") && fs::metadata(&path).map_err(io_error)?.len() > 0
                || name == "pending_account_deletes"
                    && fs::read_dir(&path).map_err(io_error)?.next().is_some())
        {
            return Err("来源含未完成数据库或账户删除事务。请先完成数据恢复。".to_owned());
        }
    }
    Ok(())
}

fn open_candidate(root: &Path, credentials: &dyn SecretStore) -> Result<MailboxStore, String> {
    // 先复用现有明文/SQLCipher 校验路径；绝不执行 migrate 或明文回退。
    let paths = AppPaths::from_config_dir(root);
    drop(
        MailboxStore::open_app_database_read_only_with_credentials(&paths, credentials)
            .map_err(|e| e.to_string())?,
    );
    let conn = Connection::open_with_flags(
        root.join(DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    )
    .map_err(|e| e.to_string())?;
    let store = if MailboxStore::looks_like_plaintext_sqlite(root.join(DATABASE)) {
        MailboxStore::from_connection(conn)
    } else {
        #[cfg(not(feature = "sqlcipher"))]
        return Err("SQLCIPHER_UNAVAILABLE: 当前构建不支持加密恢复。".to_owned());
        #[cfg(feature = "sqlcipher")]
        {
            let key = credentials
                .get_secret(&CredentialTarget::new(
                    uuid::Uuid::nil(),
                    CredentialKind::DbPassphrase,
                ))
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "缺少 SQLCipher 解密凭据。".to_owned())?;
            MailboxStore::from_keyed_connection(conn, &key).map_err(|e| e.to_string())?
        }
    };
    store
        .conn
        .pragma_update(None, "foreign_keys", true)
        .map_err(|e| e.to_string())?;
    Ok(store)
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let mut file = create_file(path)?;
    serde_json::to_writer_pretty(&mut file, value).map_err(|e| e.to_string())?;
    file.sync_all().map_err(io_error)
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "sqlcipher"))]
mod encrypted_tests;
