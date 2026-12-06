use super::journal::Intent;
use super::journal_receipt::{CompletedReceipt, LegacyReceipt, ResolvedRecord};
use super::*;
use std::{
    io::Write,
    path::PathBuf,
    sync::{Mutex, MutexGuard},
};

static GATE: Mutex<()> = Mutex::new(());

pub(super) fn guard() -> MutexGuard<'static, ()> {
    GATE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn directory(paths: &AppPaths) -> PathBuf {
    paths.config_dir().join("account_onboarding")
}

pub(super) fn path(paths: &AppPaths, account: Uuid) -> PathBuf {
    directory(paths).join(format!("{account}.json"))
}

fn oauth_refresh_block_path(paths: &AppPaths, account: Uuid) -> PathBuf {
    directory(paths)
        .join("oauth_refresh_blocked")
        .join(account.to_string())
}

pub(super) fn has_legacy_oauth_refresh_block(
    paths: &AppPaths,
    account: Uuid,
) -> Result<bool, String> {
    oauth_refresh_block_path(paths, account)
        .try_exists()
        .map_err(|_| "ACCOUNT_ONBOARDING_READ_FAILED".into())
}

pub(super) fn block_legacy_oauth_refresh(paths: &AppPaths, account: Uuid) -> Result<(), String> {
    save_path(&oauth_refresh_block_path(paths, account), &true, false)
}

pub(super) fn clear_oauth_refresh_block(paths: &AppPaths, account: Uuid) -> Result<(), String> {
    remove_record(&oauth_refresh_block_path(paths, account))
}

pub(super) fn load(paths: &AppPaths, account: Uuid) -> Result<Option<Intent>, String> {
    load_path(&path(paths, account), account)
}

fn load_path(path: &std::path::Path, account: Uuid) -> Result<Option<Intent>, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("ACCOUNT_ONBOARDING_READ_FAILED".into()),
    };
    let intent: Intent =
        serde_json::from_slice(&bytes).map_err(|_| "ACCOUNT_ONBOARDING_INVALID")?;
    let valid_kinds = match intent.kind.as_str() {
        "password" => {
            !intent.kinds.is_empty()
                && intent.kinds.iter().all(|kind| {
                    matches!(
                        kind,
                        CredentialKind::ImapPassword | CredentialKind::SmtpPassword
                    )
                })
        }
        "oauth" => intent.kinds == [CredentialKind::OAuthRefresh, CredentialKind::OAuthAccess],
        _ => false,
    };
    if intent.account.id != account
        || intent.id == account
        || intent.version != 1
        || !valid_kinds
        || !matches!(
            intent.phase.as_str(),
            "staging"
                | "oauth_network"
                | "ready"
                | "applying"
                | "aborting"
                | "committed"
                | "aborted"
                | "aborted_recoverable"
        )
    {
        return Err("ACCOUNT_ONBOARDING_INVALID".into());
    }
    Ok(Some(intent))
}

pub(super) fn save(paths: &AppPaths, intent: &Intent, create: bool) -> Result<(), String> {
    save_path(&path(paths, intent.account.id), intent, create)
}

pub(super) fn save_receipt(paths: &AppPaths, intent: &Intent) -> Result<(), String> {
    save_completed(paths, &CompletedReceipt::from_intent(intent))
}

fn receipt_path(paths: &AppPaths, account: Uuid) -> PathBuf {
    directory(paths)
        .join("last_completed")
        .join(format!("{account}.json"))
}

fn save_completed(paths: &AppPaths, receipt: &CompletedReceipt) -> Result<(), String> {
    save_path(&receipt_path(paths, receipt.account_id), receipt, false)
}

fn save_path(
    path: &std::path::Path,
    value: &impl serde::Serialize,
    create: bool,
) -> Result<(), String> {
    let dir = path.parent().ok_or("ACCOUNT_ONBOARDING_PATH_FAILED")?;
    std::fs::create_dir_all(dir).map_err(|_| "ACCOUNT_ONBOARDING_WRITE_FAILED")?;
    let mut staged =
        tempfile::NamedTempFile::new_in(dir).map_err(|_| "ACCOUNT_ONBOARDING_WRITE_FAILED")?;
    let bytes = serde_json::to_vec(value).map_err(|_| "ACCOUNT_ONBOARDING_INVALID")?;
    staged
        .write_all(&bytes)
        .map_err(|_| "ACCOUNT_ONBOARDING_WRITE_FAILED")?;
    staged
        .as_file()
        .sync_all()
        .map_err(|_| "ACCOUNT_ONBOARDING_WRITE_FAILED")?;
    if create {
        staged.persist_noclobber(path)
    } else {
        staged.persist(path)
    }
    .map_err(|_| "ACCOUNT_ONBOARDING_WRITE_FAILED")?;
    Ok(())
}

pub(super) fn require_clear(paths: &AppPaths, account: Uuid) -> Result<(), String> {
    if load(paths, account)?.is_some() {
        return Err("ACCOUNT_ONBOARDING_PENDING: 请先继续或中止未完成的账户接入".into());
    }
    Ok(())
}

pub(super) fn require_intent(paths: &AppPaths, account: Uuid, id: Uuid) -> Result<Intent, String> {
    let intent = load(paths, account)?.ok_or("ACCOUNT_ONBOARDING_NOT_FOUND")?;
    if intent.id != id {
        return Err("ACCOUNT_ONBOARDING_STALE: 恢复请求已过期".into());
    }
    Ok(intent)
}

pub(super) fn resolve(paths: &AppPaths, account: Uuid, id: Uuid) -> Result<ResolvedRecord, String> {
    if let Some(intent) = load(paths, account)? {
        if intent.id != id {
            return Err("ACCOUNT_ONBOARDING_STALE: 恢复请求已过期".into());
        }
        return Ok(ResolvedRecord::Pending(Box::new(intent)));
    }
    let bytes = std::fs::read(receipt_path(paths, account)).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "ACCOUNT_ONBOARDING_NOT_FOUND"
        } else {
            "ACCOUNT_ONBOARDING_READ_FAILED"
        }
    })?;
    let (receipt, legacy) = if let Ok(receipt) = serde_json::from_slice::<CompletedReceipt>(&bytes)
    {
        (receipt, false)
    } else {
        (
            serde_json::from_slice::<LegacyReceipt>(&bytes)
                .map(CompletedReceipt::from)
                .map_err(|_| "ACCOUNT_ONBOARDING_INVALID")?,
            true,
        )
    };
    if receipt.id != id {
        return Err("ACCOUNT_ONBOARDING_STALE: 恢复请求已过期".into());
    }
    if !receipt.valid(account, id) {
        return Err("ACCOUNT_ONBOARDING_INVALID".into());
    }
    if legacy {
        save_completed(paths, &receipt)?;
    }
    Ok(ResolvedRecord::Completed(receipt))
}

pub(super) fn remove_receipt(paths: &AppPaths, account: Uuid) -> Result<(), String> {
    remove_record(&receipt_path(paths, account))
}

fn remove_record(path: &std::path::Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("ACCOUNT_ONBOARDING_CLEANUP_FAILED".into()),
    }
}
