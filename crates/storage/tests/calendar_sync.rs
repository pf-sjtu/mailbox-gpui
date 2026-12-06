//! 服务端日历同步状态、操作队列与冲突日志测试。

use mailbox_core::{
    Account, AccountStatus, AuthType, CalendarSyncConflict, CalendarSyncOperation,
    CalendarSyncOperationKind, CalendarSyncOperationStatus, CalendarSyncProviderKind,
    CalendarSyncState, ProtocolKind,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

#[test]
fn persists_calendar_sync_state_cursors() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let state = CalendarSyncState {
        account_id: account.id,
        provider: CalendarSyncProviderKind::CalDav,
        calendar_id: "primary".to_owned(),
        cursor: Some("sync-token-1".to_owned()),
        ctag: Some("ctag-1".to_owned()),
        delta_token: None,
        last_synced_at_epoch_secs: Some(1_800_000_000),
        last_error_json: None,
    };

    store
        .upsert_calendar_sync_state(&state)
        .expect("state upserts");

    let loaded = store
        .calendar_sync_state(account.id, CalendarSyncProviderKind::CalDav, "primary")
        .expect("state loads");
    assert_eq!(loaded, state);
}

#[test]
fn queues_and_completes_calendar_sync_operations() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let operation = CalendarSyncOperation {
        id: Uuid::new_v4(),
        account_id: account.id,
        provider: CalendarSyncProviderKind::MicrosoftGraph,
        calendar_id: "calendar-a".to_owned(),
        event_id: Some(Uuid::new_v4()),
        kind: CalendarSyncOperationKind::UploadUpdate,
        status: CalendarSyncOperationStatus::Pending,
        payload_json: Some(r#"{"title":"Planning"}"#.to_owned()),
        remote_etag: Some("etag-before".to_owned()),
        created_at_epoch_secs: 1_800_000_001,
        completed_at_epoch_secs: None,
        error_json: None,
    };

    store
        .enqueue_calendar_sync_operation(&operation)
        .expect("operation enqueues");

    let pending = store
        .list_calendar_sync_operations(account.id, Some(CalendarSyncOperationStatus::Pending))
        .expect("pending operations list");
    assert_eq!(pending, vec![operation.clone()]);

    store
        .mark_calendar_sync_operation_done(operation.id, 1_800_000_010)
        .expect("operation marks done");
    let done = store
        .list_calendar_sync_operations(account.id, Some(CalendarSyncOperationStatus::Done))
        .expect("done operations list");
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].id, operation.id);
    assert_eq!(done[0].completed_at_epoch_secs, Some(1_800_000_010));
}

#[test]
fn records_and_resolves_calendar_sync_conflicts() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let conflict = CalendarSyncConflict {
        id: Uuid::new_v4(),
        account_id: account.id,
        provider: CalendarSyncProviderKind::CalDav,
        calendar_id: "primary".to_owned(),
        event_id: Uuid::new_v4(),
        local_rev: 3,
        remote_etag: Some("etag-remote".to_owned()),
        remote_payload_json: r#"{"summary":"Remote"}"#.to_owned(),
        detected_at_epoch_secs: 1_800_000_100,
        resolved_at_epoch_secs: None,
        resolution: None,
    };

    store
        .record_calendar_sync_conflict(&conflict)
        .expect("conflict records");
    let unresolved = store
        .list_calendar_sync_conflicts(account.id, false)
        .expect("conflicts list");
    assert_eq!(unresolved, vec![conflict.clone()]);

    store
        .resolve_calendar_sync_conflict(conflict.id, "remote_wins", 1_800_000_120)
        .expect("conflict resolves");
    assert!(
        store
            .list_calendar_sync_conflicts(account.id, false)
            .expect("unresolved conflicts list")
            .is_empty()
    );
    let resolved = store
        .list_calendar_sync_conflicts(account.id, true)
        .expect("all conflicts list");
    assert_eq!(resolved[0].resolution.as_deref(), Some("remote_wins"));
    assert_eq!(resolved[0].resolved_at_epoch_secs, Some(1_800_000_120));
}

fn seed_account(store: &MailboxStore) -> Account {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account inserts");
    account
}
