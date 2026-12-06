use super::{Imaps, Step, configure, seed_mailbox_state};
use crate::{folder, isolated_profile, request};
use mailbox_core::SpecialUse;
use mailbox_service::{account, message as mail, outbox_worker, platform::AppHost};
use mailbox_storage::BlobStore;
use serde_json::{Value, json};
use uuid::Uuid;

const BEFORE: Step<'static> = (
    "EXAMINE \"Drafts\"",
    "* 0 EXISTS\r\n* OK [UIDVALIDITY 7] stable\r\n* OK [UIDNEXT 10] next\r\n",
    "OK [READ-ONLY] selected",
);
const AFTER: Step<'static> = (
    "EXAMINE \"Drafts\"",
    "* 1 EXISTS\r\n* OK [UIDVALIDITY 7] stable\r\n* OK [UIDNEXT 11] next\r\n",
    "OK [READ-ONLY] selected",
);

#[tokio::test]
async fn imap_draft_append_records_only_proven_uids_and_does_not_duplicate_unconfirmed_appends() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_imap::draft::",
        "imap_draft_append_records_only_proven_uids_and_does_not_duplicate_unconfirmed_appends"
    )) else {
        return;
    };
    let fixture = Imaps::start(&[
        &[
            BEFORE,
            (
                "APPEND \"Drafts\" (\\Draft \\Seen)",
                "Observed draft",
                "OK appended",
            ),
            AFTER,
        ],
        &[
            AFTER,
            (
                "APPEND \"Drafts\" (\\Draft \\Seen)",
                "Unconfirmed draft",
                "OK appended",
            ),
            ("EXAMINE \"Drafts\"", "", "NO status unavailable"),
        ],
    ]);
    let (store, owner, _) = configure(&paths, fixture.port);
    let drafts = folder(&store, &owner, "Drafts", Some(SpecialUse::Drafts), None);
    seed_mailbox_state(&store, &drafts, 7, 10);
    let identity = account::identity_upsert(request(json!({
        "account_id": owner.id, "display_name": "Fixture", "email": owner.email,
        "is_default": true
    })))
    .unwrap();
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    mailbox_service::start_services(AppHost::headless(), true);
    for (subject, expected_uid) in [("Observed draft", Some(10)), ("Unconfirmed draft", None)] {
        let saved = mail::compose_save_draft(request(json!({
            "account_id": owner.id, "identity_id": identity.identity_id, "apply_signature": false,
            "to": [{"address": "receiver@example.test"}], "subject": subject,
            "text_body": "Draft content fixture", "attachments": []
        })))
        .unwrap();
        assert!(saved.queued_sync_operation_id.is_some());
        let draft = Uuid::parse_str(&saved.draft_message_id).unwrap();
        assert!(store.imap_uid_by_message_id(draft).unwrap().is_none());
        outbox_worker::outbox_replay_now().await.unwrap();
        let uid = store.imap_uid_by_message_id(draft).unwrap();
        assert_eq!(
            uid.map(|uid| (uid.uid, uid.uid_validity)),
            expected_uid.map(|uid| (uid, 7))
        );
        let reference = store.message_body_ref(draft).unwrap().unwrap();
        let snapshot: Value = serde_json::from_slice(&blobs.read(&reference).unwrap()).unwrap();
        assert_eq!(snapshot["imap_append_unconfirmed"], expected_uid.is_none());
        assert_eq!(store.message_envelope(draft).unwrap().folder_id, drafts.id);
        assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    }
    outbox_worker::outbox_replay_now().await.unwrap();
    assert_eq!(
        store
            .list_message_envelopes_by_folder(drafts.id, 10, 0)
            .unwrap()
            .len(),
        2
    );
    mailbox_service::shutdown_services();
    fixture.finish();
}
