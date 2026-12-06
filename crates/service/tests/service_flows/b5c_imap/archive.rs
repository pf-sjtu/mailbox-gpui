use super::{Imaps, OPEN_INBOX, Step, configure};
use crate::{isolated_profile, request};
use mailbox_core::ImapFolderState;
use mailbox_service::{platform::AppHost, sync_commands as sync};
use serde_json::json;
use uuid::Uuid;

const IDENTITY: &str = "<archived-fixture@example.test>";
const SEARCH: Step<'static> = (
    "UID SEARCH HEADER Message-ID \"<archived-fixture@example.test>\"",
    "* SEARCH 42\r\n",
    "OK match",
);
const HEADER: &str = "Message-ID: <archived-fixture@example.test>\r\n\r\n";
const ENVELOPE: Step<'static> = (
    "UID FETCH 42 (UID FLAGS INTERNALDATE ENVELOPE RFC822.SIZE)",
    concat!(
        "* 2 FETCH (UID 42 FLAGS () INTERNALDATE \"05-Dec-2026 10:00:00 +0000\" ",
        "ENVELOPE (NIL \"Remote archive fixture\" NIL NIL NIL NIL NIL NIL NIL ",
        "\"<archived-fixture@example.test>\") RFC822.SIZE 256)\r\n"
    ),
    "OK envelope",
);

#[tokio::test]
async fn imap_archive_restore_reuses_a_verified_copy_without_mutating_the_original() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_imap::archive::",
        "imap_archive_restore_reuses_a_verified_copy_without_mutating_the_original"
    )) else {
        return;
    };
    let response = format!(
        "* 2 FETCH (UID 42 BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n{HEADER})\r\n",
        HEADER.len()
    );
    let verify = (
        "UID FETCH 42 (UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])",
        response.as_str(),
        "OK identity",
    );
    let lookup = &[OPEN_INBOX, SEARCH, verify];
    let restore = &[OPEN_INBOX, SEARCH, verify, ENVELOPE];
    let fixture = Imaps::start(&[lookup, restore, restore, lookup]);
    let (store, owner, inbox) = configure(&paths, fixture.port);
    store
        .upsert_imap_folder_state(
            owner.id,
            &ImapFolderState {
                folder_id: inbox.id,
                uid_validity: Some(7),
                uid_next: Some(43),
                highest_modseq: None,
                cursor_json: "{}".to_owned(),
                error_json: None,
            },
        )
        .unwrap();
    let seed = crate::message(&store, &inbox, "Local archived copy", 100);
    let mut original = store.message_envelope(seed).unwrap();
    store.delete_message(seed).unwrap();
    original.id = Uuid::new_v4();
    original.rfc_message_id = Some(IDENTITY.to_owned());
    original.seen = true;
    original.pinned = true;
    store.insert_message_envelope(&original).unwrap();
    let original = store.message_envelope(original.id).unwrap();
    let original_archive = store.imap_local_archive(original.id).unwrap().unwrap();
    assert_eq!(original_archive.rfc_message_id.as_deref(), Some(IDENTITY));
    mailbox_service::start_services(AppHost::headless(), true);

    let args = || request(json!({"message_id": original.id}));
    let remote = sync::archive::message_find_remote_copy(args())
        .await
        .unwrap();
    assert_eq!(remote.status, "server_only");
    assert!(remote.message_id.is_none());
    let restored = sync::archive::message_restore_remote_copy(args())
        .await
        .unwrap();
    assert_eq!(restored.status, "found");
    let copy = restored.message_id.unwrap();
    assert_ne!(copy, original.id);
    let copy_envelope = store.message_envelope(copy).unwrap();
    assert!(!copy_envelope.seen);
    let mapping = store.imap_uid_by_message_id(copy).unwrap().unwrap();
    assert_eq!((mapping.uid, mapping.uid_validity), (42, 7));
    assert_eq!(
        store
            .imap_verified_copy_owner(&original_archive, 42)
            .unwrap(),
        Some((copy, Some(IDENTITY.to_owned())))
    );
    let repeated = sync::archive::message_restore_remote_copy(args())
        .await
        .unwrap();
    assert_eq!(repeated.message_id, Some(copy));
    let found = sync::archive::message_find_remote_copy(args())
        .await
        .unwrap();
    assert_eq!(found.message_id, Some(copy));
    assert_eq!(store.message_envelope(original.id).unwrap(), original);
    assert_eq!(
        store.imap_local_archive(original.id).unwrap(),
        Some(original_archive)
    );
    assert!(store.imap_uid_by_message_id(original.id).unwrap().is_none());
    mailbox_service::shutdown_services();
    fixture.finish();
}
