use super::{account, folder as seed_folder, isolated_profile, request};
use mailbox_core::{
    AccountServerConfig, AppConfig, MailServerPreset, OutboxOperationStatus, ProtocolKind,
    SocketSecurity,
};
use mailbox_service::message::ComposeVerificationDecision::{WritebackApplied, WritebackStop};
use mailbox_service::{folder, message as mail, outbox_worker, system};
use mailbox_storage::MailboxStore;
use serde_json::json;
use std::net::TcpListener;
use uuid::Uuid;

fn record_root_list(store: &MailboxStore, owner: &mailbox_core::Account) {
    let inbox = seed_folder(
        store,
        owner,
        "INBOX",
        Some(mailbox_core::SpecialUse::Inbox),
        None,
    );
    store
        .persist_imap_folder_discovery(owner.id, &[(inbox, Some('/'))])
        .unwrap();
}

#[tokio::test]
async fn manual_writeback_review_is_scoped_to_the_account_and_terminal() {
    let Some(paths) =
        isolated_profile("outbox::manual_writeback_review_is_scoped_to_the_account_and_terminal")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "outbox-review@example.test", ProtocolKind::ImapSmtp);
    record_root_list(&store, &owner);
    let other = account(&store, "other-review@example.test", ProtocolKind::ImapSmtp);
    let queue = |name| {
        let folder = folder::folder_create(request(json!({
            "account_id": owner.id, "parent_path": "", "name": name,
            "separator": "/", "local_only": false
        })))
        .unwrap();
        let id = Uuid::parse_str(&folder.queued_sync_operation_id.unwrap()).unwrap();
        store
            .require_outbox_operation_remote_verification(id, r#"{"code":"UNKNOWN"}"#)
            .unwrap();
        id
    };
    let applied = queue("Applied");
    let stopped = queue("Stopped");
    assert!(
        mail::compose_outbox_resolve(other.id, applied, WritebackApplied)
            .await
            .is_err()
    );
    assert_eq!(
        store
            .list_outbox_operations_requiring_attention(10)
            .unwrap()
            .len(),
        2
    );
    mail::compose_outbox_resolve(owner.id, applied, WritebackApplied)
        .await
        .unwrap();
    mail::compose_outbox_resolve(owner.id, stopped, WritebackStop)
        .await
        .unwrap();
    assert!(
        mail::compose_outbox_resolve(owner.id, stopped, WritebackApplied)
            .await
            .is_err()
    );
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    let attention = store
        .list_outbox_operations_requiring_attention(10)
        .unwrap();
    assert_eq!(attention.len(), 1);
    assert_eq!(attention[0].id, stopped);
    assert_eq!(attention[0].status, OutboxOperationStatus::Failed);
    assert_eq!(
        attention[0].last_error_json.as_deref(),
        Some(r#"{"code":"OUTBOX_MANUALLY_ABANDONED"}"#)
    );
}

#[tokio::test]
async fn replay_preserves_pending_folder_intent_when_locked_then_applies_read_only_policy() {
    let Some(paths) = isolated_profile(
        "outbox::replay_preserves_pending_folder_intent_when_locked_then_applies_read_only_policy",
    ) else {
        return;
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "outbox@example.test", ProtocolKind::ImapSmtp);
    record_root_list(&store, &owner);
    let server = MailServerPreset {
        host: "127.0.0.1".to_owned(),
        port: listener.local_addr().unwrap().port(),
        security: SocketSecurity::Ssl,
    };
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: owner.id,
            source: "manual_override".to_owned(),
            domain: "example.test".to_owned(),
            incoming: server.clone(),
            outgoing: server,
            auth_hint: "app_password".to_owned(),
            incoming_username: None,
            outgoing_username: None,
        })
        .unwrap();
    let created = folder::folder_create(request(json!({
        "account_id": owner.id, "parent_path": "", "name": "Queued",
        "separator": "/", "local_only": false
    })))
    .unwrap();
    let operation_id = created.queued_sync_operation_id.unwrap();
    let passphrase = "fixture-lock-passphrase";
    system::app_lock_set(request(json!({"enabled": true, "passphrase": passphrase}))).unwrap();
    outbox_worker::outbox_replay_now().await.unwrap();
    let pending = store.list_pending_outbox_operations(10).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id.to_string(), operation_id);
    assert_eq!(pending[0].status, OutboxOperationStatus::Pending);
    assert_eq!(pending[0].retry_count, 0);

    AppConfig::update_at_paths(&paths, |config| {
        config
            .account_policies
            .insert(owner.email.clone(), request(json!({"read_only": true})));
    })
    .unwrap();
    system::app_lock_set(request(json!({"enabled": false, "passphrase": passphrase}))).unwrap();
    outbox_worker::outbox_replay_now().await.unwrap();
    let attention = store
        .list_outbox_operations_requiring_attention(10)
        .unwrap();
    assert_eq!(attention.len(), 1);
    assert_eq!(attention[0].id.to_string(), operation_id);
    assert_eq!(attention[0].status, OutboxOperationStatus::Failed);
    assert!(
        attention[0]
            .last_error_json
            .as_deref()
            .unwrap_or_default()
            .contains("OUTBOX_READ_ONLY")
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(
        store
            .list_folders(owner.id)
            .unwrap()
            .iter()
            .any(|folder| folder.name == "Queued")
    );
}
