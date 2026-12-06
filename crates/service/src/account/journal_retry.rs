use super::{Intent, check_account, clean, creds, io};
use mailbox_core::{AppPaths, CredentialKind, CredentialTarget, SecretStore};
use mailbox_storage::MailboxStore;
use std::time::Duration;
use uuid::Uuid;

// 单次 OAuth 请求最多 30 秒。不给新建的网络意图自动安排第二次请求。
const RECOVERY_DELAY: Duration = Duration::from_mins(2);

pub(in crate::account) fn recover_interrupted_microsoft_refresh(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    account: Uuid,
) -> Result<(), String> {
    let Some(mut intent) = io::load(paths, account)? else {
        return Ok(());
    };
    if intent.kind != "oauth" {
        return Ok(());
    }
    if matches!(
        intent.phase.as_str(),
        "committed" | "aborted" | "aborted_recoverable"
    ) {
        return clean(paths, secrets, &intent);
    }
    if intent.phase != "oauth_network"
        || intent.oauth_code_exchange
        || !is_microsoft_mailbox(&intent)
    {
        return Ok(());
    }
    let age = std::fs::metadata(io::path(paths, account))
        .and_then(|meta| meta.modified())
        .map_err(|_| "ACCOUNT_ONBOARDING_READ_FAILED")?
        .elapsed()
        .unwrap_or_default();
    if age < RECOVERY_DELAY {
        return Ok(());
    }

    check_account(store, &intent)?;
    let has_live_refresh = secrets
        .get_secret(&CredentialTarget::new(
            account,
            CredentialKind::OAuthRefresh,
        ))
        .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_READ_FAILED")?
        .is_some_and(|value| !value.trim().is_empty());
    // 两个槽至少有一个与现用凭据相符。旧记录可能只写完一个暂存槽。
    let mut same_credentials = false;
    let mut has_staged_refresh = false;
    for &kind in &intent.kinds {
        let saved = match creds::read(secrets, &intent, kind) {
            Ok(saved) => saved,
            Err(error) if error.starts_with("ACCOUNT_ONBOARDING_SECRET_MISSING") => continue,
            Err(error) => return Err(error),
        };
        if saved.previous.is_none() && saved.next.is_none() {
            continue;
        }
        let current = secrets
            .get_secret(&CredentialTarget::new(account, kind))
            .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_READ_FAILED")?;
        if current != saved.previous && current != saved.next {
            return Err("ACCOUNT_ONBOARDING_CONFLICT: 当前凭据已变化，已保留未决记录".into());
        }
        same_credentials |= current.is_some();
        has_staged_refresh |= kind == CredentialKind::OAuthRefresh && saved.next.is_some();
    }
    if !same_credentials || (!has_live_refresh && !has_staged_refresh) {
        return Ok(());
    }

    // 先保全已经收到的值。Microsoft 换取 access 不吊销旧 refresh，
    // 因此也可结束无响应的历史刷新，再用现用凭据建立一个新意图。
    if creds::apply(secrets, &intent, false, true)? {
        io::clear_oauth_refresh_block(paths, account)?;
    }
    intent.phase = "aborted_recoverable".into();
    io::save(paths, &intent, false)?;
    clean(paths, secrets, &intent)
}

fn is_microsoft_mailbox(intent: &Intent) -> bool {
    intent.original_config.as_ref().is_some_and(|config| {
        matches!(
            config.incoming.host.to_ascii_lowercase().as_str(),
            "outlook.office365.com"
                | "outlook.office.com"
                | "imap-mail.outlook.com"
                | "imap.outlook.com"
        )
    })
}
