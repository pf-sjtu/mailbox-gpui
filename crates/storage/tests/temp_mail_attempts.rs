//! 临时邮箱持久发送意图：不依赖正式账户，并发和重启后仍防止重复外发。
#[path = "support/legacy_search.rs"]
mod legacy_search;

use mailbox_storage::{MailboxStore, TempMailSendClaim};

#[test]
fn unpinned_address_attempt_survives_reopen_and_cannot_be_sent_twice() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mail.db");
    let store = MailboxStore::open(&path).unwrap();
    assert_eq!(
        store
            .claim_temp_mail_send("scope", "intent", "body")
            .unwrap(),
        TempMailSendClaim::Send
    );
    store
        .finish_temp_mail_send("scope", "intent", "needs_verification", None)
        .unwrap();
    drop(store);
    let store = MailboxStore::open(&path).unwrap();
    assert_eq!(
        store
            .claim_temp_mail_send("scope", "intent", "body")
            .unwrap(),
        TempMailSendClaim::VerificationRequired
    );
    assert!(
        store
            .claim_temp_mail_send("scope", "intent", "changed")
            .is_err()
    );
    assert_eq!(
        store
            .claim_temp_mail_send("scope", "new-intent", "body")
            .unwrap(),
        TempMailSendClaim::VerificationRequired
    );
}

#[test]
fn explicit_recovery_is_scoped_and_never_overrides_active_sending() {
    let store = MailboxStore::open(":memory:").unwrap();
    store.claim_temp_mail_send("scope", "old", "body").unwrap();
    assert_eq!(
        store
            .claim_temp_mail_send_with_confirmation("scope", "new", "body", true)
            .unwrap(),
        TempMailSendClaim::Blocked
    );
    store
        .finish_temp_mail_send("scope", "old", "needs_verification", None)
        .unwrap();
    store
        .claim_temp_mail_send("scope", "other", "other-body")
        .unwrap();
    store
        .finish_temp_mail_send("scope", "other", "needs_verification", None)
        .unwrap();
    assert_eq!(
        store
            .claim_temp_mail_send_with_confirmation("scope", "new", "body", true)
            .unwrap(),
        TempMailSendClaim::Send
    );
    assert_eq!(
        store
            .temp_mail_send_state("scope", "other", "other-body")
            .unwrap(),
        TempMailSendClaim::VerificationRequired
    );
    assert_eq!(
        store
            .claim_temp_mail_send_with_confirmation("scope", "third", "body", true)
            .unwrap(),
        TempMailSendClaim::Blocked
    );
    store
        .finish_temp_mail_send("scope", "new", "accepted", Some(true))
        .unwrap();
    assert!(
        store
            .claim_temp_mail_send_with_confirmation("scope", "third", "body", true)
            .unwrap_err()
            .to_string()
            .contains("TEMPMAIL_VERIFICATION_NOT_REQUIRED")
    );
    assert_eq!(
        store
            .claim_temp_mail_send("scope", "fourth", "body")
            .unwrap(),
        TempMailSendClaim::Send
    );
}

#[test]
fn check_only_does_not_claim_and_expired_sending_requires_explicit_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mail.db");
    let store = MailboxStore::open(&path).unwrap();
    assert_eq!(
        store
            .temp_mail_send_state("scope", "missing", "body")
            .unwrap(),
        TempMailSendClaim::NotFound
    );
    assert_eq!(
        store.claim_temp_mail_send("scope", "old", "body").unwrap(),
        TempMailSendClaim::Send
    );
    assert_eq!(
        store.temp_mail_send_state("scope", "new", "body").unwrap(),
        TempMailSendClaim::Blocked
    );
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute(
        "UPDATE temp_mail_send_attempts SET updated_at='2000-01-01 00:00:00'",
        [],
    )
    .unwrap();
    assert_eq!(
        store.temp_mail_send_state("scope", "new", "body").unwrap(),
        TempMailSendClaim::VerificationRequired
    );
    let status: String = conn
        .query_row(
            "SELECT status FROM temp_mail_send_attempts WHERE intent='old'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        status, "sending",
        "pure checks must not mutate expired records"
    );
    assert_eq!(
        store
            .claim_temp_mail_send_with_confirmation("scope", "new", "body", true)
            .unwrap(),
        TempMailSendClaim::Send
    );
    let status: String = conn
        .query_row(
            "SELECT status FROM temp_mail_send_attempts WHERE intent='old'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "confirmed_not_sent");
}

#[test]
fn accepted_receipt_is_replayed_and_only_explicit_rejection_can_retry() {
    let store = MailboxStore::open(":memory:").unwrap();
    assert_eq!(
        store
            .claim_temp_mail_send("scope", "accepted", "body")
            .unwrap(),
        TempMailSendClaim::Send
    );
    store
        .finish_temp_mail_send("scope", "accepted", "accepted", Some(true))
        .unwrap();
    assert_eq!(
        store
            .claim_temp_mail_send("scope", "accepted", "body")
            .unwrap(),
        TempMailSendClaim::Accepted(Some(true))
    );
    assert_eq!(
        store
            .claim_temp_mail_send("scope", "rejected", "body")
            .unwrap(),
        TempMailSendClaim::Send
    );
    store
        .finish_temp_mail_send("scope", "rejected", "rejected", None)
        .unwrap();
    assert_eq!(
        store
            .claim_temp_mail_send("scope", "rejected", "body")
            .unwrap(),
        TempMailSendClaim::Send
    );
    assert_eq!(
        store
            .claim_temp_mail_send("scope", "rejected", "body")
            .unwrap(),
        TempMailSendClaim::Blocked
    );
}

#[test]
fn concurrent_connections_only_grant_one_send_and_v45_upgrades() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mail.db");
    let store = MailboxStore::open(&path).unwrap();
    drop(store);
    legacy_search::rewrite(&path, 45);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "DROP TABLE temp_mail_send_attempts; DELETE FROM schema_migrations WHERE version>=46;",
    )
    .unwrap();
    drop(conn);
    let store = MailboxStore::open(&path).unwrap();
    assert!(store.is_schema_current().unwrap());
    drop(store);
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let mut workers = Vec::new();
    for _ in 0..2 {
        let path = path.clone();
        let barrier = barrier.clone();
        workers.push(std::thread::spawn(move || {
            let store = MailboxStore::open(path).unwrap();
            barrier.wait();
            store
                .claim_temp_mail_send("scope", &uuid::Uuid::new_v4().to_string(), "body")
                .unwrap()
        }));
    }
    let results: Vec<_> = workers.into_iter().map(|w| w.join().unwrap()).collect();
    assert_eq!(
        results
            .iter()
            .filter(|r| **r == TempMailSendClaim::Send)
            .count(),
        1
    );
    assert_eq!(
        results
            .iter()
            .filter(|r| **r == TempMailSendClaim::Blocked)
            .count(),
        1
    );
}
