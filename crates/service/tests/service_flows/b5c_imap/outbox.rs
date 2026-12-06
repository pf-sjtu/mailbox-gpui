use super::{Imaps, Step, assert_unread, configure, mapped_message, seed_mailbox_state};
use crate::{folder, isolated_profile, request};
use mailbox_service::{folder as folders, message as mail, outbox_worker, platform::AppHost};
use serde_json::json;
use uuid::Uuid;

const SELECT_INBOX: Step<'static> = (
    "SELECT \"INBOX\"",
    "* 2 EXISTS\r\n* OK [UIDVALIDITY 7] stable\r\n* OK [UIDNEXT 43] next\r\n",
    "OK [READ-WRITE] selected",
);
const COPY_TARGET_BEFORE: Step<'static> = (
    "EXAMINE \"Archive\"",
    "* 0 EXISTS\r\n* OK [UIDVALIDITY 9] stable\r\n* OK [UIDNEXT 100] next\r\n",
    "OK [READ-ONLY] examined",
);
const COPY_TARGET_AFTER: Step<'static> = (
    "EXAMINE \"Archive\"",
    "* 1 EXISTS\r\n* OK [UIDVALIDITY 9] stable\r\n* OK [UIDNEXT 101] next\r\n",
    "OK [READ-ONLY] examined",
);

#[tokio::test]
async fn imap_copy_replay_preserves_original_and_delete_targets_only_the_copied_uid() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_imap::outbox::",
        "imap_copy_replay_preserves_original_and_delete_targets_only_the_copied_uid"
    )) else {
        return;
    };
    let fixture = Imaps::start(&[
        &[
            COPY_TARGET_BEFORE,
            SELECT_INBOX,
            ("UID COPY 42 \"Archive\"", "", "OK copied"),
            COPY_TARGET_AFTER,
        ],
        &[
            (
                "SELECT \"Archive\"",
                COPY_TARGET_AFTER.1,
                "OK [READ-WRITE] selected",
            ),
            ("UID STORE 100 +FLAGS.SILENT (\\Deleted)", "", "OK marked"),
            ("UID EXPUNGE 100", "* 1 EXPUNGE\r\n", "OK expunged"),
        ],
    ]);
    let (store, owner, inbox) = configure(&paths, fixture.port);
    let source = mapped_message(&store, &inbox, 42);
    let source_id = source.message_id;
    let archive = folder(&store, &owner, "Archive", None, None);
    seed_mailbox_state(&store, &archive, 9, 100);
    let archive_id = archive.id;
    mailbox_service::start_services(AppHost::headless(), true);

    let copied = tokio::task::spawn_blocking(move || {
        mail::message_copy(request(json!({
            "message_id": source_id, "target_folder_id": archive_id
        })))
        .unwrap()
    })
    .await
    .unwrap();
    assert!(copied.queued_sync_operation_id.is_some());
    let copied_id = Uuid::parse_str(&copied.message_id).unwrap();
    assert_ne!(copied_id, source_id);
    assert!(store.imap_uid_by_message_id(copied_id).unwrap().is_none());
    outbox_worker::outbox_replay_now().await.unwrap();
    let copied_mapping = store.imap_uid_by_message_id(copied_id).unwrap().unwrap();
    assert_eq!((copied_mapping.uid, copied_mapping.uid_validity), (100, 9));
    assert_eq!(copied_mapping.folder_id, archive_id);
    assert_eq!(
        store.imap_uid_by_message_id(source_id).unwrap(),
        Some(source.clone())
    );

    let removed = tokio::task::spawn_blocking(move || {
        mail::message_batch(request(json!({
            "message_ids": [copied_id], "action": {"kind": "delete"}
        })))
        .unwrap()
    })
    .await
    .unwrap();
    assert_eq!(removed.success_count, 1);
    assert_eq!(removed.queued_sync_operation_ids.len(), 1);
    outbox_worker::outbox_replay_now().await.unwrap();
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    assert!(store.message_envelope(copied_id).is_err());
    assert_eq!(
        store.imap_uid_by_message_id(source_id).unwrap(),
        Some(source)
    );
    assert_unread(&store, source_id);
    mailbox_service::shutdown_services();
    fixture.finish();
}

#[tokio::test]
async fn imap_folder_operations_replay_in_order_with_confirmed_server_paths() {
    let Some(paths) = isolated_profile(
        "b5c_imap::outbox::imap_folder_operations_replay_in_order_with_confirmed_server_paths",
    ) else {
        return;
    };
    let fixture = Imaps::start(&[
        &[
            ("CREATE \"Stage\"", "", "OK created"),
            ("SUBSCRIBE \"Stage\"", "", "OK subscribed"),
        ],
        &[("RENAME \"Stage\" \"Review\"", "", "OK renamed")],
        &[("UNSUBSCRIBE \"Review\"", "", "OK unsubscribed")],
        &[("DELETE \"Review\"", "", "OK removed")],
    ]);
    let (store, owner, inbox) = configure(&paths, fixture.port);
    store
        .persist_imap_folder_discovery(owner.id, &[(inbox, Some('/'))])
        .unwrap();
    mailbox_service::start_services(AppHost::headless(), true);
    let created = folders::folder_create(request(json!({
        "account_id": owner.id, "name": "Stage", "separator": "/", "parent_path": "", "local_only": false
    })))
    .unwrap();
    assert!(created.queued_sync_operation_id.is_some());
    let folder_id = Uuid::parse_str(&created.folder_id).unwrap();
    outbox_worker::outbox_replay_now().await.unwrap();
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    assert_eq!(store.folder_by_id(folder_id).unwrap().path, "Stage");

    let renamed = folders::folder_rename(request(json!({
        "folder_id": folder_id, "new_name": "Review", "separator": "/"
    })))
    .unwrap();
    assert!(renamed.queued_sync_operation_id.is_some());
    outbox_worker::outbox_replay_now().await.unwrap();
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    assert_eq!(store.folder_by_id(folder_id).unwrap().path, "Review");

    folders::folder_set_subscription(request(
        json!({"folder_id": folder_id, "subscribed": false}),
    ))
    .unwrap();
    assert!(!store.folder_by_id(folder_id).unwrap().subscribed);
    outbox_worker::outbox_replay_now().await.unwrap();
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());

    let deleted = folders::folder_delete(request(json!({"folder_id": folder_id}))).unwrap();
    assert!(deleted.queued_sync_operation_id.is_some());
    outbox_worker::outbox_replay_now().await.unwrap();
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    assert!(store.folder_by_id(folder_id).is_err());
    mailbox_service::shutdown_services();
    fixture.finish();
}

#[tokio::test]
async fn imap_outbox_reconciles_uncertain_flags_read_only_and_holds_unverified_uids() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_imap::outbox::",
        "imap_outbox_reconciles_uncertain_flags_read_only_and_holds_unverified_uids"
    )) else {
        return;
    };
    let fixture = Imaps::start(&[
        &[
            SELECT_INBOX,
            ("UID STORE 42 +FLAGS.SILENT (\\Seen)", "", "OK seen"),
        ],
        &[
            SELECT_INBOX,
            ("UID STORE 42 +FLAGS.SILENT (\\Flagged)", "", "OK flagged"),
        ],
        &[
            super::OPEN_INBOX,
            (
                "UID FETCH 42 (UID FLAGS)",
                "* 2 FETCH (UID 42 FLAGS (\\Flagged))\r\n",
                "OK flags",
            ),
        ],
        &[(
            "EXAMINE \"INBOX\"",
            "* 2 EXISTS\r\n* OK [UIDVALIDITY 8] changed\r\n* OK [UIDNEXT 43] next\r\n",
            "OK [READ-ONLY] examined",
        )],
    ]);
    let (store, _, inbox) = configure(&paths, fixture.port);
    let id = mapped_message(&store, &inbox, 42).message_id;
    mailbox_service::start_services(AppHost::headless(), true);
    let set = |seen, flagged: Option<bool>| {
        mail::message_update_flags(request(json!({
            "message_id":id,"seen":seen,"flagged":flagged
        })))
    };
    assert!(
        set(true, Some(true))
            .await
            .unwrap()
            .queued_sync_operation_id
            .is_some()
    );
    outbox_worker::outbox_replay_now().await.unwrap();
    let applied = store.message_envelope(id).unwrap();
    assert!(applied.seen && applied.flagged);
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());

    let queue_unverified = |operation: String| {
        let op = Uuid::parse_str(&operation).unwrap();
        store
            .require_outbox_operation_remote_verification(
                op,
                r#"{"code":"IMAP_WRITE_OUTCOME_UNKNOWN"}"#,
            )
            .unwrap();
        op
    };
    queue_unverified(
        set(false, None)
            .await
            .unwrap()
            .queued_sync_operation_id
            .unwrap(),
    );
    outbox_worker::outbox_replay_now().await.unwrap();
    assert!(
        store
            .list_outbox_operations_requiring_verification(10)
            .unwrap()
            .is_empty()
    );
    assert!(!store.message_envelope(id).unwrap().seen);

    let held = queue_unverified(
        set(true, None)
            .await
            .unwrap()
            .queued_sync_operation_id
            .unwrap(),
    );
    outbox_worker::outbox_replay_now().await.unwrap();
    let waiting = store
        .list_outbox_operations_requiring_verification(10)
        .unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, held);
    assert_eq!(
        waiting[0].last_error_json.as_deref(),
        Some(r#"{"code":"OUTBOX_IMAP_COORDINATES_UNVERIFIED"}"#)
    );
    mailbox_service::shutdown_services();
    fixture.finish();
}
