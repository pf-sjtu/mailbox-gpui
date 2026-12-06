use super::{AppBackendResolver, AppOutboxExecutor, BackendOutboxExecutor};
use crate::tests::{
    account_for_test, custom_folder_for_test, message_for_test, profile::isolated_profile,
};
use mailbox_core::{
    AccountServerConfig, AppConfig, CredentialKind, CredentialTarget, ImapAuthKind, ImapMessageUid,
    MailServerPreset, OutboxOperation, OutboxOperationKind, OutboxOperationStatus, SecretStore,
    SocketSecurity,
};
use mailbox_storage::{AppSecretStore, MailboxStore};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[test]
fn b5b_copy_replay_requires_an_original_uid_and_skips_a_completed_copy() {
    let Some(paths) = isolated_profile(concat!(
        "outbox_worker::b5b_prepare::",
        "b5b_copy_replay_requires_an_original_uid_and_skips_a_completed_copy"
    )) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account_for_test("writeback@example.test");
    store.insert_account(&owner).unwrap();
    let from = custom_folder_for_test(owner.id, "Original");
    let to = custom_folder_for_test(owner.id, "Destination");
    store.insert_folder(&from).unwrap();
    store.insert_folder(&to).unwrap();
    let original = message_for_test(owner.id, from.id, "Queued copy");
    let copy = message_for_test(owner.id, to.id, "Queued copy");
    store.insert_message_envelope(&original).unwrap();
    store.insert_message_envelope(&copy).unwrap();
    let incoming = MailServerPreset {
        host: "127.0.0.1".to_owned(),
        port: 9,
        security: SocketSecurity::Ssl,
    };
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: owner.id,
            source: "manual".to_owned(),
            domain: "example.test".to_owned(),
            incoming: incoming.clone(),
            outgoing: incoming,
            auth_hint: "app_password".to_owned(),
            incoming_username: Some("fixture-login".to_owned()),
            outgoing_username: None,
        })
        .unwrap();
    let operation = OutboxOperation {
        id: Uuid::new_v4(),
        account_id: owner.id,
        kind: OutboxOperationKind::Copy,
        payload_json: serde_json::json!({ "source_message_id": original.id,
            "target_folder_id": to.id, "new_message_id": copy.id })
        .to_string(),
        status: OutboxOperationStatus::Pending,
        retry_count: 0,
        last_error_json: None,
    };
    let store = Arc::new(Mutex::new(store));
    let config = AppConfig::default();
    let executor = AppOutboxExecutor {
        message: BackendOutboxExecutor::new(AppBackendResolver::new(store.clone(), config.clone())),
        store: store.clone(),
        config,
    };
    let prepare = || executor.prepare_imap_copy_job(&operation, original.id, to.id, Some(copy.id));
    let Err(error) = prepare() else {
        panic!("unmapped source has no remote copy identity");
    };
    assert!(
        error.to_string().contains("OUTBOX_IMAP_UID_MISSING"),
        "{error}"
    );
    store
        .lock()
        .unwrap()
        .upsert_imap_message_uid(&ImapMessageUid {
            account_id: owner.id,
            folder_id: from.id,
            message_id: original.id,
            uid_validity: 17,
            uid: 42,
        })
        .unwrap();
    let Err(error) = prepare() else {
        panic!("credentials are required for remote copy");
    };
    assert!(error.to_string().contains("OUTBOX_CREDENTIALS"), "{error}");

    AppSecretStore
        .set_secret(
            &CredentialTarget::new(owner.id, CredentialKind::ImapPassword),
            "copy-fixture-password",
        )
        .unwrap();
    let job = prepare().unwrap().unwrap();
    assert_eq!(job.username, "fixture-login");
    assert_eq!(job.kind, ImapAuthKind::Password);
    assert_eq!(job.source_path, from.path);
    assert_eq!(job.target_path, to.path);
    assert_eq!(job.uid, 42);

    store
        .lock()
        .unwrap()
        .upsert_imap_message_uid(&ImapMessageUid {
            account_id: owner.id,
            folder_id: to.id,
            message_id: copy.id,
            uid_validity: 28,
            uid: 8,
        })
        .unwrap();
    assert!(prepare().unwrap().is_none());
}
