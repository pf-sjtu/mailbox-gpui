use super::{Imaps, Step, configure};
use crate::{isolated_profile, request};
use mailbox_service::{platform::AppHost, sync_commands};
use serde_json::json;

const DISCOVER: Step<'static> = (
    "LIST \"\" \"*\"",
    "* LIST (\\Inbox) \"/\" \"INBOX\"\r\n",
    "OK list",
);
const FIRST_SELECT: Step<'static> = (
    "EXAMINE \"INBOX\"",
    "* 1 EXISTS\r\n* OK [UIDVALIDITY 7] stable\r\n* OK [UIDNEXT 2] next\r\n",
    "OK [READ-ONLY] selected",
);
const NEXT_SELECT: Step<'static> = (
    "EXAMINE \"INBOX\"",
    "* 2 EXISTS\r\n* OK [UIDVALIDITY 7] stable\r\n* OK [UIDNEXT 3] next\r\n",
    "OK [READ-ONLY] selected",
);
const FIRST_MESSAGE: Step<'static> = (
    "UID FETCH 1:1 (UID FLAGS INTERNALDATE ENVELOPE RFC822.SIZE)",
    concat!(
        "* 1 FETCH (UID 1 FLAGS () INTERNALDATE \"05-Dec-2026 10:00:00 +0000\" ",
        "ENVELOPE (NIL \"Old in Inbox\" NIL NIL NIL NIL NIL NIL NIL \"<first@example.test>\") RFC822.SIZE 210)\r\n"
    ),
    "OK envelopes",
);
const NEW_MESSAGE: Step<'static> = (
    "UID FETCH 2:2 (UID FLAGS INTERNALDATE ENVELOPE RFC822.SIZE)",
    concat!(
        "* 2 FETCH (UID 2 FLAGS () INTERNALDATE \"05-Dec-2026 10:01:00 +0000\" ",
        "ENVELOPE (NIL \"New in Inbox\" NIL NIL NIL NIL NIL NIL NIL \"<second@example.test>\") RFC822.SIZE 230)\r\n"
    ),
    "OK envelopes",
);

#[tokio::test]
async fn imap_account_sync_reuses_discovery_session_then_advances_the_verified_cursor() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_imap::sync::",
        "imap_account_sync_reuses_discovery_session_then_advances_the_verified_cursor"
    )) else {
        return;
    };
    let fixture = Imaps::start(&[
        &[
            DISCOVER,
            FIRST_SELECT,
            FIRST_MESSAGE,
            ("UID SEARCH ALL", "* SEARCH 1\r\n", "OK matching UIDs"),
            (
                "UID FETCH 1:1 (UID FLAGS)",
                "* 1 FETCH (UID 1 FLAGS ())\r\n",
                "OK flags",
            ),
        ],
        &[
            NEXT_SELECT,
            NEW_MESSAGE,
            ("UID SEARCH ALL", "* SEARCH 1 2\r\n", "OK matching UIDs"),
            (
                "UID FETCH 1:2 (UID FLAGS)",
                "* 1 FETCH (UID 1 FLAGS (\\Seen))\r\n* 2 FETCH (UID 2 FLAGS ())\r\n",
                "OK flags",
            ),
        ],
    ]);
    let (store, owner, inbox) = configure(&paths, fixture.port);
    mailbox_service::start_services(AppHost::headless(), true);
    let initial = sync_commands::account_sync_now(request(json!({
        "account_id": owner.id, "lookback_days": 0
    })))
    .await
    .unwrap();
    assert_eq!(
        (initial.folders_synced, initial.total_inserted),
        (1, 1),
        "{:?}",
        initial.folders
    );
    assert!(initial.folders[0].error.is_none(), "{:?}", initial.folders);
    let rows = || {
        store
            .list_message_envelopes_by_folder(inbox.id, 10, 0)
            .unwrap()
    };
    let first = rows().pop().unwrap();
    assert_eq!(first.subject, "Old in Inbox");
    assert!(!first.seen);
    let state = || {
        store
            .imap_folder_state(owner.id, inbox.id)
            .unwrap()
            .unwrap()
    };
    assert_eq!((state().uid_validity, state().uid_next), (Some(7), Some(2)));

    let delta = sync_commands::account_sync_now(request(json!({
        "account_id": owner.id, "folder_id": inbox.id, "lookback_days": 0
    })))
    .await
    .unwrap();
    assert_eq!(
        (delta.folders_synced, delta.total_inserted),
        (1, 1),
        "{:?}",
        delta.folders
    );
    assert!(delta.folders[0].error.is_none(), "{:?}", delta.folders);
    let messages = rows();
    assert_eq!(messages.len(), 2);
    assert!(
        messages
            .iter()
            .any(|entry| entry.id == first.id && entry.seen)
    );
    let delivered = messages.iter().find(|entry| entry.id != first.id).unwrap();
    assert_eq!(delivered.subject, "New in Inbox");
    assert!(!delivered.seen);
    let mapping = store.imap_uid_by_message_id(delivered.id).unwrap().unwrap();
    assert_eq!((mapping.uid, mapping.uid_validity), (2, 7));
    assert_eq!(state().uid_next, Some(3));
    mailbox_service::shutdown_services();
    fixture.finish();
}
