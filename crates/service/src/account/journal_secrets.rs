use super::journal::Intent;
use super::*;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

// 只允许序列化到 SecretStore；不派生 Debug，错误信息不包含实际值。
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Saved {
    pub(super) previous: Option<String>,
    pub(super) next: Option<String>,
}

fn target(intent: &Intent, kind: CredentialKind) -> CredentialTarget {
    CredentialTarget::new(intent.id, kind)
}

pub(super) fn write(
    secrets: &impl SecretStore,
    intent: &Intent,
    kind: CredentialKind,
    saved: &Saved,
) -> Result<(), String> {
    let json = serde_json::to_string(saved).map_err(|_| "ACCOUNT_ONBOARDING_SECRET_INVALID")?;
    secrets
        .set_secret(&target(intent, kind), &json)
        .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_WRITE_FAILED".into())
}

pub(super) fn read(
    secrets: &impl SecretStore,
    intent: &Intent,
    kind: CredentialKind,
) -> Result<Saved, String> {
    let json = secrets
        .get_secret(&target(intent, kind))
        .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_READ_FAILED")?
        .ok_or("ACCOUNT_ONBOARDING_SECRET_MISSING: 暂存未完成，请中止后重新输入或授权")?;
    let mut saved: Saved =
        serde_json::from_str(&json).map_err(|_| "ACCOUNT_ONBOARDING_SECRET_INVALID")?;
    if kind == CredentialKind::OAuthRefresh {
        // 旧版可能已经暂存空白的可选令牌，不能用于判断或恢复轮换。
        saved.next = saved.next.filter(|value| !value.trim().is_empty());
    }
    Ok(saved)
}

pub(super) fn stage(
    secrets: &impl SecretStore,
    intent: &Intent,
    values: &[(CredentialKind, &str)],
    previous_refresh: Option<&str>,
) -> Result<(), String> {
    for &kind in &intent.kinds {
        let previous = match (kind, previous_refresh) {
            (CredentialKind::OAuthRefresh, Some(refresh)) => Some(refresh.to_owned()),
            _ => secrets
                .get_secret(&CredentialTarget::new(intent.account.id, kind))
                .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_READ_FAILED")?,
        };
        let next = values
            .iter()
            .find(|(key, _)| *key == kind)
            .map(|(_, value)| (*value).to_owned());
        write(secrets, intent, kind, &Saved { previous, next })?;
    }
    Ok(())
}

fn refresh_block_target(account: Uuid) -> CredentialTarget {
    CredentialTarget::new(account, CredentialKind::OAuthRefreshBlock)
}

fn refresh_fingerprint(refresh: &str) -> String {
    let mut fingerprint = String::with_capacity(64);
    for byte in Sha256::digest(refresh.as_bytes()) {
        let _ = write!(fingerprint, "{byte:02x}");
    }
    fingerprint
}

pub(super) fn is_oauth_refresh_blocked(
    secrets: &impl SecretStore,
    account: Uuid,
    refresh: &str,
) -> Result<bool, String> {
    let Some(saved) = read_refresh_fingerprints(secrets, account)? else {
        return Ok(false);
    };
    let fingerprint = refresh_fingerprint(refresh);
    Ok(saved
        .split('\n')
        .any(|record| !valid_fingerprint(record) || record == fingerprint))
}

fn read_refresh_fingerprints(
    secrets: &impl SecretStore,
    account: Uuid,
) -> Result<Option<String>, String> {
    secrets
        .get_secret(&refresh_block_target(account))
        .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_READ_FAILED".into())
}

fn valid_fingerprint(record: &str) -> bool {
    record.len() == 64
        && record
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) fn block_current_oauth_refresh(
    secrets: &impl SecretStore,
    account: Uuid,
    refresh: &str,
) -> Result<(), String> {
    let fingerprint = refresh_fingerprint(refresh);
    let fingerprints = if let Some(mut saved) = read_refresh_fingerprints(secrets, account)? {
        if saved.split('\n').any(|record| !valid_fingerprint(record)) {
            return Err("ACCOUNT_ONBOARDING_SECRET_INVALID".into());
        }
        if saved.split('\n').any(|record| record == fingerprint) {
            return Ok(());
        }
        saved.push('\n');
        saved.push_str(&fingerprint);
        saved
    } else {
        fingerprint
    };
    secrets
        .set_secret(&refresh_block_target(account), &fingerprints)
        .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_WRITE_FAILED".into())
}

pub(super) fn apply(
    secrets: &impl SecretStore,
    intent: &Intent,
    reverse: bool,
    allow_missing: bool,
) -> Result<bool, String> {
    // 外部维护脚本也使用此锁。整个核对和写入区间内不得被该脚本插入更新。
    secrets
        .with_exclusive(|| apply_locked(secrets, intent, reverse, allow_missing))
        .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_LOCK_FAILED")?
}

fn apply_locked(
    secrets: &impl SecretStore,
    intent: &Intent,
    reverse: bool,
    allow_missing: bool,
) -> Result<bool, String> {
    // 先读取并检查全部目标，再开始写，避免已发现冲突仍部分覆盖。
    let mut writes = Vec::new();
    for &kind in &intent.kinds {
        let saved = match read(secrets, intent, kind) {
            Ok(saved) => saved,
            Err(error)
                if allow_missing && error.starts_with("ACCOUNT_ONBOARDING_SECRET_MISSING") =>
            {
                continue;
            }
            Err(error) => return Err(error),
        };
        if allow_missing && !reverse && saved.next.is_none() {
            // 中止时只保全收到的新值。其他槽位可能已被外部更新。
            continue;
        }
        let live = CredentialTarget::new(intent.account.id, kind);
        let current = secrets
            .get_secret(&live)
            .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_READ_FAILED")?;
        if current != saved.previous && (saved.next.is_none() || current != saved.next) {
            return Err("ACCOUNT_ONBOARDING_CONFLICT: 当前凭据已变化，已保留暂存，禁止覆盖".into());
        }
        writes.push((live, saved));
    }
    if reverse {
        writes.reverse();
    }
    let mut wrote_oauth_refresh = false;
    for (live, saved) in writes {
        let value = if reverse {
            saved.previous.as_deref()
        } else {
            saved.next.as_deref()
        };
        if let Some(value) = value {
            secrets
                .set_secret(&live, value)
                .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_WRITE_FAILED")?;
            wrote_oauth_refresh |= !reverse
                && live.kind() == CredentialKind::OAuthRefresh
                && saved.next != saved.previous;
        } else if reverse {
            secrets
                .delete_secret(&live)
                .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_DELETE_FAILED")?;
        }
    }
    Ok(wrote_oauth_refresh)
}

pub(super) fn complete(secrets: &impl SecretStore, intent: &Intent) -> Result<bool, String> {
    for &kind in &intent.kinds {
        let saved = read(secrets, intent, kind)?;
        let current = secrets
            .get_secret(&CredentialTarget::new(intent.account.id, kind))
            .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_READ_FAILED")?;
        if current != saved.next.or(saved.previous) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn clean(secrets: &impl SecretStore, intent: &Intent) -> Result<(), String> {
    for &kind in &intent.kinds {
        secrets
            .delete_secret(&target(intent, kind))
            .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_DELETE_FAILED")?;
    }
    Ok(())
}
