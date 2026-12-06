use super::*;
use crate::tests::{account_for_test, folder_for_test, message_for_test};
use mailbox_core::{
    AccountServerConfig, ImapFolderState, ImapMessageUid, MailServerPreset, SocketSecurity,
    SpecialUse,
};
use std::{cell::Cell, fs};
use uuid::Uuid;

struct CacheFixture {
    store: MailboxStore,
    blobs: BlobStore,
    evictable: ImapMessageUid,
    pinned: ImapMessageUid,
    refs: [String; 2],
    _directory: tempfile::TempDir,
}

fn cache_fixture() -> CacheFixture {
    let directory = tempfile::tempdir().unwrap();
    let store = MailboxStore::open(directory.path().join("mailbox.sqlite")).unwrap();
    let blobs = BlobStore::open(directory.path().join("blobs")).unwrap();
    let account = account_for_test("cache@example.test");
    let inbox = folder_for_test(account.id, "INBOX", SpecialUse::Inbox);
    let server = MailServerPreset {
        host: "127.0.0.1".into(),
        port: 993,
        security: SocketSecurity::Ssl,
    };
    store.insert_account(&account).unwrap();
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: account.id,
            source: "manual_override".into(),
            domain: "example.test".into(),
            incoming: server.clone(),
            outgoing: server,
            auth_hint: "app_password".into(),
            incoming_username: None,
            outgoing_username: None,
        })
        .unwrap();
    store.insert_folder(&inbox).unwrap();
    store
        .upsert_imap_folder_state(
            account.id,
            &ImapFolderState {
                folder_id: inbox.id,
                uid_validity: Some(7),
                uid_next: Some(3),
                highest_modseq: None,
                cursor_json: "{}".into(),
                error_json: None,
            },
        )
        .unwrap();

    let seed = |uid, subject, pinned| {
        let mut message = message_for_test(account.id, inbox.id, subject);
        message.pinned = pinned;
        store.insert_message_envelope(&message).unwrap();
        let mapping = ImapMessageUid {
            account_id: account.id,
            folder_id: inbox.id,
            message_id: message.id,
            uid_validity: 7,
            uid,
        };
        store.upsert_imap_message_uid(&mapping).unwrap();
        let body = b"A cached message";
        let reference = blobs.put_message_body(message.id, body).unwrap();
        let file = fs::OpenOptions::new()
            .write(true)
            .open(blobs.root().join(&reference))
            .unwrap();
        file.set_times(fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(100)))
            .unwrap();
        assert!(
            store
                .publish_imap_full_message_body(&mapping, &reference, body.len() as u64, 101)
                .unwrap()
        );
        (mapping, reference)
    };
    let (evictable, first) = seed(1, "Evictable", false);
    let (pinned, second) = seed(2, "Pinned", true);
    CacheFixture {
        store,
        blobs,
        evictable,
        pinned,
        refs: [first, second],
        _directory: directory,
    }
}

#[test]
fn quota_eviction_resumes_after_interruption_and_preserves_message_identity() {
    let CacheFixture {
        store,
        blobs,
        evictable,
        pinned,
        refs,
        _directory,
    } = cache_fixture();
    let mut cursor = BodyCacheEviction::default();
    let quota = store.body_cache_bytes().unwrap();
    assert!(quota > 0);
    assert_eq!(
        cursor
            .evict_round(&store, &blobs, 200, quota, || false)
            .unwrap(),
        0
    );
    let checks = Cell::new(0_u32);
    assert_eq!(
        cursor
            .evict_round(&store, &blobs, 200, 1, || {
                let seen = checks.replace(checks.get() + 1);
                seen > 0
            })
            .unwrap(),
        0
    );
    assert!(cursor.has_more());
    for reference in &refs {
        assert!(blobs.root().join(reference).is_file());
    }
    assert_eq!(
        cursor
            .evict_round(&store, &blobs, 200, 1, || false)
            .unwrap(),
        1
    );
    assert!(!cursor.has_more());
    assert!(!blobs.root().join(&refs[0]).exists());
    assert_eq!(blobs.read(&refs[1]).unwrap(), b"A cached message");
    assert!(
        store
            .message_body_ref(evictable.message_id)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        store
            .message_envelope(evictable.message_id)
            .unwrap()
            .subject,
        "Evictable"
    );
    assert_eq!(
        store.imap_uid_by_message_id(evictable.message_id).unwrap(),
        Some(evictable)
    );
    assert!(store.message_envelope(pinned.message_id).unwrap().pinned);
    assert_eq!(
        store
            .message_body_ref(pinned.message_id)
            .unwrap()
            .as_deref(),
        Some(refs[1].as_str())
    );
}

#[test]
fn maintenance_accounts_for_existing_files_and_skips_missing_paths() {
    let Some(_profile) = crate::tests::profile::isolated_profile(
        "maintenance_cache::tests::maintenance_accounts_for_existing_files_and_skips_missing_paths",
    ) else {
        return;
    };
    let CacheFixture {
        store,
        blobs,
        refs,
        _directory,
        ..
    } = cache_fixture();
    let refs = [refs[0].clone(), format!("missing/{}", Uuid::new_v4())];
    let mut cursor = BodyCacheEviction::default();
    assert_eq!(
        maintain_body_cache(&store, &blobs, &refs, u64::MAX, &mut cursor).unwrap(),
        (0, 2)
    );
    assert!(store.body_cache_bytes().unwrap() > 0);
    assert_eq!(
        maintain_body_cache(&store, &blobs, &refs, 0, &mut cursor).unwrap(),
        (0, 2)
    );
    assert!(!cursor.has_more());
    assert!(blobs.root().join(&refs[0]).is_file());
}
