use super::{Imaps, PASSWORD, USER};
use crate::{isolated_profile, request};
use mailbox_core::{AccountStatus, CredentialKind, CredentialTarget, SecretStore};
use mailbox_service::{account as commands, platform::AppHost};
use mailbox_storage::{AppSecretStore, MailboxStore};
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn imap_account_onboarding_persists_credentials_only_after_successful_login() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_imap::onboard::",
        "imap_account_onboarding_persists_credentials_only_after_successful_login"
    )) else {
        return;
    };
    let fixture = Imaps::start(&[
        &[(
            "LOGIN \"loopback@example.test\" \"fixture-only\"",
            "",
            "NO [AUTHENTICATIONFAILED] rejected",
        )],
        &[],
    ]);
    let store = MailboxStore::open_app_database(&paths).unwrap();
    mailbox_service::start_services(AppHost::headless(), true);
    let prepared = commands::account_prepare_add(request(json!({
        "email": format!(" {} ", USER.to_ascii_uppercase()), "display_name":"Loopback test",
        "incoming_host":"127.0.0.1", "incoming_port":fixture.port, "incoming_security":"ssl",
        "outgoing_host":"127.0.0.1", "outgoing_port":fixture.port, "outgoing_security":"ssl"
    })))
    .await
    .unwrap();
    assert!(prepared.created);
    let id = Uuid::parse_str(&prepared.account_id).unwrap();
    let account = || store.account_by_id(id).unwrap().unwrap();
    assert_eq!(account().email, USER);
    assert_eq!(account().status, AccountStatus::NeedsAuth);
    let imap = CredentialTarget::new(id, CredentialKind::ImapPassword);
    let smtp = CredentialTarget::new(id, CredentialKind::SmtpPassword);
    assert!(AppSecretStore.get_secret(&imap).unwrap().is_none());
    let validate = || {
        commands::account_validate_prepared(request(json!({
            "account_id":id, "username":"  ", "imap_secret":PASSWORD, "validate_smtp":false
        })))
    };
    let error = validate().await.unwrap_err();
    assert!(error.contains("IMAP_LOGIN_FAILED"), "{error}");
    assert_eq!(account().status, AccountStatus::NeedsAuth);
    assert!(AppSecretStore.get_secret(&imap).unwrap().is_none());
    assert!(AppSecretStore.get_secret(&smtp).unwrap().is_none());

    let activated = validate().await.unwrap();
    assert_eq!(activated.status, "active");
    assert!(activated.imap_ok);
    assert!(activated.smtp_ok.is_none());
    assert_eq!(account().status, AccountStatus::Active);
    assert!(store.is_account_receive_only(id).unwrap());
    assert_eq!(
        AppSecretStore.get_secret(&imap).unwrap().as_deref(),
        Some(PASSWORD)
    );
    assert!(AppSecretStore.get_secret(&smtp).unwrap().is_none());
    let config = store.account_server_config(id).unwrap().unwrap();
    assert_eq!(config.incoming_username.as_deref(), Some(USER));
    mailbox_service::shutdown_services();
    fixture.finish();
}
