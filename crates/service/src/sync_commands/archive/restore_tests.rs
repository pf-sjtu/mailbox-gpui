use super::*;
use mailbox_backends::{AsyncImapClient, ImapConnectionConfig};
use mailbox_core::{ImapAuthKind, ImapFolderState, SocketSecurity, SpecialUse};
use std::time::Duration;

const USER: &str = "archive-restore@example.test";
const MAILBOX: &str = "RestoreSandbox";
const IDENTITY: &str = "<restore-fixture@example.test>";

fn seed_archive(store: &MailboxStore, validity: u64) -> (MessageEnvelope, ImapLocalArchive) {
    let account = crate::tests::account_for_test(USER);
    let folder = crate::tests::folder_for_test(account.id, MAILBOX, SpecialUse::Inbox);
    store.insert_account(&account).unwrap();
    store.insert_folder(&folder).unwrap();
    store
        .upsert_imap_folder_state(
            account.id,
            &ImapFolderState {
                folder_id: folder.id,
                uid_validity: Some(validity),
                uid_next: Some(2),
                highest_modseq: None,
                cursor_json: "{}".into(),
                error_json: None,
            },
        )
        .unwrap();
    let mut original = crate::tests::message_for_test(account.id, folder.id, "local archive");
    original.rfc_message_id = Some(IDENTITY.into());
    original.seen = true;
    original.flagged = true;
    original.pinned = true;
    store.insert_message_envelope(&original).unwrap();
    (
        store.message_envelope(original.id).unwrap(),
        store.imap_local_archive(original.id).unwrap().unwrap(),
    )
}

#[tokio::test]
#[ignore = "需要专项脚本启动的独立回环 GreenMail IMAPS 沙箱"]
async fn isolated_imaps_archive_restore_preserves_original_and_seen() {
    assert_eq!(std::env::var("MAILBOX_RESTORE_SANDBOX").as_deref(), Ok("1"));
    let port = std::env::var("MAILBOX_RESTORE_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let validity = std::env::var("MAILBOX_RESTORE_VALIDITY")
        .unwrap()
        .parse()
        .unwrap();
    let password = std::env::var("MAILBOX_RESTORE_PASSWORD").unwrap();
    let temporary = tempfile::tempdir().unwrap();
    let store = MailboxStore::open(temporary.path().join("fixture.sqlite")).unwrap();
    let (original, snapshot) = seed_archive(&store, validity);
    let client = AsyncImapClient::new(ImapConnectionConfig {
        account_id: snapshot.account_id,
        host: "127.0.0.1".into(),
        port,
        security: SocketSecurity::Ssl,
        timeout: Duration::from_secs(10),
    });
    let auth = ImapAuthKind::Password;
    let lookup = client
        .find_uid_by_message_id_checked(USER, &password, MAILBOX, auth, validity, IDENTITY)
        .await
        .unwrap();
    assert_eq!(
        lookup_result(&store, &snapshot, lookup, IDENTITY)
            .unwrap()
            .status,
        "server_only"
    );
    let remote = client
        .find_archive_copy_checked(USER, &password, MAILBOX, auth, validity, IDENTITY)
        .await
        .unwrap();
    let restored = restore_result(&store, &snapshot, validity, remote.clone()).unwrap();
    assert_eq!(restored.status, "found");
    let copy_id = restored.message_id.unwrap();
    assert_ne!(copy_id, original.id);
    assert_eq!(
        restore_result(&store, &snapshot, validity, remote)
            .unwrap()
            .message_id,
        Some(copy_id)
    );
    assert_eq!(
        store.imap_local_archive(original.id).unwrap(),
        Some(snapshot.clone())
    );
    assert_eq!(store.message_envelope(original.id).unwrap(), original);
    let copy = store.message_envelope(copy_id).unwrap();
    assert!(!copy.seen);
    let mapping = store.imap_uid_by_message_id(copy_id).unwrap().unwrap();
    assert_eq!(mapping.uid_validity, validity);
    assert_eq!(
        store
            .imap_verified_copy_owner(&snapshot, mapping.uid)
            .unwrap(),
        Some((copy_id, Some(IDENTITY.into())))
    );
    let bytes = client
        .fetch_message_body_checked(USER, &password, MAILBOX, mapping.uid, auth, validity)
        .await
        .unwrap();
    assert_eq!(
        single_imap_message_id_header(&bytes).as_deref(),
        Some(IDENTITY)
    );
    let parsed = mail_parser::MessageParser::default().parse(&bytes).unwrap();
    let attachments: Vec<_> = parsed.attachments().collect();
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].contents(), b"fixture attachment\n");
    assert!(
        !client
            .fetch_verified_uid_flags(USER, &password, MAILBOX, mapping.uid, validity, auth)
            .await
            .unwrap()
            .unwrap()
            .seen
    );
    assert_eq!(
        lookup_result(
            &store,
            &snapshot,
            ImapMessageIdLookup::Unique(mapping.uid),
            IDENTITY
        )
        .unwrap()
        .message_id,
        Some(copy_id)
    );
    println!(
        "archive_restore server_only=true new_copy=true original_unchanged=true repeat_stable=true body_identity=true attachment_bytes=true seen=false"
    );
}
