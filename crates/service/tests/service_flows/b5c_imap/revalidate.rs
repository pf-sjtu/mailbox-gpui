use super::{Imaps, PASSWORD, configure};
use crate::{isolated_profile, request};
use mailbox_core::{AccountStatus, CredentialKind, CredentialTarget, SecretStore};
use mailbox_service::{platform::AppHost, sync_commands};
use mailbox_storage::AppSecretStore;
use serde_json::json;

#[tokio::test]
async fn imap_revalidation_changes_status_only_on_credential_loss_or_proven_server_auth_result() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_imap::revalidate::",
        "imap_revalidation_changes_status_only_on_credential_loss_or_proven_server_auth_result"
    )) else {
        return;
    };
    let fixture = Imaps::start(&[
        &[(
            "LOGIN \"loopback@example.test\" \"fixture-only\"",
            "",
            "NO [AUTHENTICATIONFAILED] invalid credentials",
        )],
        &[],
    ]);
    let (store, owner, _) = configure(&paths, fixture.port);
    let target = CredentialTarget::new(owner.id, CredentialKind::ImapPassword);
    let state = || store.account_by_id(owner.id).unwrap().unwrap().status;
    mailbox_service::start_services(AppHost::headless(), true);
    let check = || sync_commands::account_revalidate(request(json!({"account_id": owner.id})));

    AppSecretStore.delete_secret(&target).unwrap();
    let missing = check().await.unwrap();
    assert_eq!(missing.status, "needs_auth");
    assert!(!missing.imap_ok && missing.error.is_some());
    assert_eq!(state(), AccountStatus::NeedsAuth);

    AppSecretStore.set_secret(&target, PASSWORD).unwrap();
    store
        .update_account_status(owner.id, AccountStatus::Active)
        .unwrap();
    let rejected = check().await.unwrap();
    assert_eq!(rejected.status, "needs_auth");
    assert!(!rejected.imap_ok);
    assert!(rejected.error.unwrap().contains("IMAP_LOGIN_FAILED"));
    assert_eq!(state(), AccountStatus::NeedsAuth);

    let restored = check().await.unwrap();
    assert_eq!(restored.status, "active");
    assert!(restored.imap_ok && restored.error.is_none());
    assert_eq!(state(), AccountStatus::Active);
    fixture.finish();

    let connection_refused = check().await.unwrap();
    assert_eq!(connection_refused.status, "active");
    assert!(!connection_refused.imap_ok);
    assert!(
        connection_refused
            .error
            .unwrap()
            .contains("CONNECTION_FAILED")
    );
    assert_eq!(state(), AccountStatus::Active);
    mailbox_service::shutdown_services();
}
