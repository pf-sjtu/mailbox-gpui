use super::*;
use std::io::Write;

pub(crate) fn remove_account_with_store(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    account_id: Uuid,
) -> Result<AccountRemoveDto, String> {
    let _onboarding = super::journal_io::guard();
    super::journal_io::require_clear(paths, account_id)?;
    super::journal_io::remove_receipt(paths, account_id)?;
    let account_exists = store
        .list_accounts()
        .map_err(|error| error.to_string())?
        .iter()
        .any(|account| account.id == account_id);
    let journal = read_pending_account_delete(paths, account_id)?;
    if !account_exists && journal.is_none() {
        return Err(format!("account not found: {account_id}"));
    }
    let mut blob_refs = store
        .account_blob_refs(account_id)
        .map_err(|error| error.to_string())?;
    if let Some(existing) = journal {
        blob_refs.extend(existing.blob_refs);
        blob_refs.sort_unstable();
        blob_refs.dedup();
    }
    write_pending_account_delete(
        paths,
        &PendingAccountDeleteJournal {
            account_id: account_id.to_string(),
            blob_refs: blob_refs.clone(),
        },
    )?;
    finish_pending_account_delete(store, paths, secrets, account_id, &blob_refs)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct PendingAccountDeleteJournal {
    pub(crate) account_id: String,
    pub(crate) blob_refs: Vec<String>,
}

pub(crate) fn pending_account_delete_dir(paths: &AppPaths) -> std::path::PathBuf {
    paths.config_dir().join("pending_account_deletes")
}

pub(crate) fn pending_account_delete_path(
    paths: &AppPaths,
    account_id: Uuid,
) -> std::path::PathBuf {
    pending_account_delete_dir(paths).join(format!("{account_id}.json"))
}

pub(crate) fn write_pending_account_delete(
    paths: &AppPaths,
    journal: &PendingAccountDeleteJournal,
) -> Result<(), String> {
    let dir = pending_account_delete_dir(paths);
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let account_id = Uuid::parse_str(&journal.account_id).map_err(|error| error.to_string())?;
    let path = pending_account_delete_path(paths, account_id);
    let body = serde_json::to_vec_pretty(journal).map_err(|error| error.to_string())?;
    let mut staged = tempfile::NamedTempFile::new_in(&dir).map_err(|error| error.to_string())?;
    staged.write_all(&body).map_err(|error| error.to_string())?;
    staged
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    staged.persist(&path).map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn read_pending_account_delete(
    paths: &AppPaths,
    account_id: Uuid,
) -> Result<Option<PendingAccountDeleteJournal>, String> {
    let path = pending_account_delete_path(paths, account_id);
    if !path.exists() {
        return Ok(None);
    }
    let body = std::fs::read(&path).map_err(|error| error.to_string())?;
    let journal: PendingAccountDeleteJournal =
        serde_json::from_slice(&body).map_err(|error| error.to_string())?;
    if Uuid::parse_str(&journal.account_id).ok() != Some(account_id) {
        return Err("账户删除记录与文件名不一致".to_owned());
    }
    Ok(Some(journal))
}

pub(crate) fn clear_pending_account_delete(
    paths: &AppPaths,
    account_id: Uuid,
) -> Result<(), String> {
    let path = pending_account_delete_path(paths, account_id);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.to_string()),
    }
}

pub(crate) fn finish_pending_account_delete(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    account_id: Uuid,
    blob_refs: &[String],
) -> Result<AccountRemoveDto, String> {
    if store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .is_some()
    {
        store
            .update_account_status(account_id, AccountStatus::PendingCleanup)
            .map_err(|error| error.to_string())?;
    }
    let removed_credentials = delete_account_credentials_with_store(secrets, account_id)?;
    store
        .delete_account_if_present(account_id)
        .map_err(|error| format!("凭据已清除，但账户记录删除失败：{error}"))?;

    let mut removed_blob_refs = 0;
    for batch in blob_refs.chunks(500) {
        let orphaned = store
            .filter_orphaned_blob_refs(batch)
            .map_err(|error| error.to_string())?;
        if !orphaned.is_empty() {
            BlobStore::open_app_blobs(paths)
                .and_then(|blobs| blobs.delete_refs(&orphaned))
                .map_err(|error| {
                    format!("账户 {account_id} 已删除，但 blob 清理未完成：{error}")
                })?;
            removed_blob_refs += orphaned.len();
        }
    }
    super::journal_io::clear_oauth_refresh_block(paths, account_id)?;
    clear_pending_account_delete(paths, account_id)?;
    Ok(AccountRemoveDto {
        account_id: account_id.to_string(),
        removed_credentials,
        removed_blob_refs,
    })
}

/// 重放中断的账户删除（keyring/SQLite/blob 任一步失败后可恢复）。
pub(crate) fn replay_pending_account_deletes_with_store(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
) -> Result<u32, String> {
    let dir = pending_account_delete_dir(paths);
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut completed = 0u32;
    for entry in std::fs::read_dir(&dir).map_err(|error| error.to_string())? {
        if crate::app_lock_blocks_background_work() {
            break;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                eprintln!("[account-delete] 无法读取删除记录目录项：{error}");
                continue;
            }
        };
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let Some(account_id) = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| Uuid::parse_str(stem).ok())
        else {
            eprintln!("[account-delete] 删除记录文件名无效");
            continue;
        };
        match remove_account_with_store(store, paths, secrets, account_id) {
            Ok(_) => completed = completed.saturating_add(1),
            Err(error) => eprintln!("[account-delete] 账户 {account_id}：{error}"),
        }
    }
    Ok(completed)
}

pub(crate) fn replay_pending_account_deletes() -> Result<u32, String> {
    if crate::app_lock_blocks_background_work() {
        return Ok(0);
    }
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = MailboxStore::open_app_database(&paths).map_err(|error| error.to_string())?;
    replay_pending_account_deletes_with_store(&store, &paths, &AppSecretStore)
}
