use super::*;

#[tokio::test]
async fn unmapped_imap_flag_verification_waits_for_local_identity() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = crate::tests::account_for_test("missing-uid@example.invalid");
    store.insert_account(&account).unwrap();
    let folder = crate::tests::custom_folder_for_test(account.id, "Inbox");
    store.insert_folder(&folder).unwrap();
    let envelope = crate::tests::message_for_test(account.id, folder.id, "Missing UID");
    store.insert_message_envelope(&envelope).unwrap();
    let operation = OutboxOperation {
        id: Uuid::new_v4(),
        account_id: account.id,
        kind: OutboxOperationKind::SetFlags,
        payload_json: serde_json::json!({"message_id": envelope.id, "seen": true}).to_string(),
        status: OutboxOperationStatus::Pending,
        retry_count: 0,
        last_error_json: None,
    };
    let store = Arc::new(Mutex::new(store));
    let config = AppConfig::default();
    let executor = AppOutboxExecutor {
        message: BackendOutboxExecutor::new(AppBackendResolver::new(store.clone(), config.clone())),
        store,
        config,
    };
    assert_eq!(
        executor.reconcile_remote_operation(&operation).await,
        OutboxReconciliationResult::Unknown {
            reason_code: "OUTBOX_IMAP_UID_UNAVAILABLE".to_owned(),
        }
    );
}
