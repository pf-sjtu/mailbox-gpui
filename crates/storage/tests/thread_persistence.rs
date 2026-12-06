//! 本地副本与旧 JMAP 批入口必须保留 RFC 头和迟到父归并能力。
use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, JmapAccountState, JmapMessageMapping,
    MessageEnvelope, ProtocolKind, SpecialUse,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

fn setup() -> (tempfile::TempDir, MailboxStore, Uuid, [Uuid; 2]) {
    let dir = tempfile::tempdir().unwrap();
    let store = MailboxStore::open(dir.path().join("synthetic.sqlite")).unwrap();
    let account = Account {
        id: Uuid::new_v4(),
        email: "owner@example.test".into(),
        display_name: "Owner".into(),
        protocol: ProtocolKind::Jmap,
        auth_type: AuthType::Password,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).unwrap();
    let folders = [SpecialUse::Inbox, SpecialUse::Archive].map(|special| {
        let folder = Folder {
            id: Uuid::new_v4(),
            account_id: account.id,
            name: format!("{special:?}"),
            path: format!("{special:?}"),
            special_use: Some(special),
            subscribed: true,
            parent_id: None,
        };
        store.insert_folder(&folder).unwrap();
        folder.id
    });
    (dir, store, account.id, folders)
}

fn headers(dir: &tempfile::TempDir, id: Uuid) -> (Option<String>, Option<String>, Option<String>) {
    rusqlite::Connection::open(dir.path().join("synthetic.sqlite"))
        .unwrap()
        .query_row(
            "SELECT rfc_message_id,in_reply_to,references_ids FROM messages WHERE id=?1",
            [id.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

fn message(account: Uuid, folder: Uuid, mid: &str, reply: Option<&str>) -> MessageEnvelope {
    MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account,
        folder_id: folder,
        from: EmailAddress {
            display_name: None,
            address: "sender@example.test".into(),
        },
        subject: mid.into(),
        snippet: String::new(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: Some(123),
        thread_id: None,
        rfc_message_id: Some(mid.into()),
        in_reply_to: reply.map(str::to_owned),
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    }
}

#[test]
fn local_copy_retains_headers_and_reverse_reference_after_source_deleted() {
    let (dir, store, account, folders) = setup();
    let source = message(
        account,
        folders[0],
        "<child@example.test>",
        Some("<direct@example.test>"),
    );
    store.insert_message_envelope(&source).unwrap();
    store
        .update_message_threading_headers(
            source.id,
            None,
            None,
            Some("<late@example.test> <direct@example.test>"),
        )
        .unwrap();
    let copy = Uuid::new_v4();
    store
        .copy_message_to_folder_with_outbox(source.id, copy, folders[1], &[])
        .unwrap();
    store.delete_message(source.id).unwrap();
    let copied = headers(&dir, copy);
    assert_eq!(copied.0, source.rfc_message_id);
    assert_eq!(copied.1, source.in_reply_to);
    assert!(copied.2.unwrap().contains("<late@example.test>"));
    let mut parent = message(account, folders[0], "<LATE@example.test>", None);
    parent.thread_id = Some(Uuid::new_v4());
    store.insert_message_envelope(&parent).unwrap();
    assert_eq!(
        store
            .list_thread_summaries_by_folder(folders[1], 10, 0)
            .unwrap()[0]
            .thread_id,
        store
            .list_thread_summaries_by_folder(folders[0], 10, 0)
            .unwrap()[0]
            .thread_id,
        "copy must retain References-only reverse edge after source deletion"
    );
}

#[test]
fn legacy_jmap_batch_preserves_rfc_headers_and_merges_late_parent_idempotently() {
    let (dir, store, account, folders) = setup();
    let child = message(
        account,
        folders[0],
        "<child@example.test>",
        Some("<late@example.test>"),
    );
    let mut parent = message(account, folders[1], "<late@example.test>", None);
    parent.thread_id = Some(Uuid::new_v4());
    let state = JmapAccountState {
        account_id: account,
        mailbox_state: None,
        email_state: Some("s1".into()),
        error_json: None,
    };
    let row = |m: MessageEnvelope| {
        let mapping = JmapMessageMapping {
            account_id: account,
            folder_id: m.folder_id,
            message_id: m.id,
            email_id: m.id.to_string(),
        };
        (m, mapping)
    };
    store
        .commit_jmap_envelope_batch(&state, &[row(child.clone())])
        .unwrap();
    assert_eq!(headers(&dir, child.id).0, child.rfc_message_id);
    store
        .commit_jmap_envelope_batch(&state, &[row(parent.clone())])
        .unwrap();
    assert_eq!(
        store
            .list_thread_summaries_by_folder(folders[0], 10, 0)
            .unwrap()[0]
            .thread_id,
        store
            .list_thread_summaries_by_folder(folders[1], 10, 0)
            .unwrap()[0]
            .thread_id
    );
    store
        .commit_jmap_envelope_batch(&state, &[row(child.clone()), row(parent)])
        .unwrap();
    assert_eq!(store.message_count().unwrap(), 2);
    assert_eq!(headers(&dir, child.id).1, child.in_reply_to);
}

#[test]
fn jmap_page_rfc_merge_and_references_roll_back_with_mapping_and_state() {
    let (dir, store, account, folders) = setup();
    let child = message(account, folders[0], "<child@example.test>", None);
    let mut parent = message(account, folders[1], "<late@example.test>", None);
    parent.thread_id = Some(Uuid::new_v4());
    let state = |s: &str| JmapAccountState {
        account_id: account,
        mailbox_state: None,
        email_state: Some(s.into()),
        error_json: None,
    };
    let mapping = |m: &MessageEnvelope, folder_id| JmapMessageMapping {
        account_id: account,
        folder_id,
        message_id: m.id,
        email_id: m.id.to_string(),
    };
    store
        .commit_jmap_sync_page_with_references(
            &state("s1"),
            &[(child.clone(), mapping(&child, folders[0]))],
            &[],
            None,
            None,
            &[(child.id, "<late@example.test>".into())],
        )
        .unwrap();
    let original_thread = store
        .list_thread_summaries_by_folder(folders[0], 10, 0)
        .unwrap()[0]
        .thread_id;
    rusqlite::Connection::open(dir.path().join("synthetic.sqlite")).unwrap().execute_batch(
        "CREATE TRIGGER reject_mapping BEFORE INSERT ON jmap_message_ids WHEN NEW.email_id='reject'
         BEGIN SELECT RAISE(ABORT,'synthetic mapping failure'); END;").unwrap();
    let mut rejected = mapping(&parent, folders[1]);
    rejected.email_id = "reject".into();
    assert!(
        store
            .commit_jmap_sync_page_with_references(
                &state("s2"),
                &[(parent.clone(), rejected)],
                &[],
                None,
                None,
                &[]
            )
            .is_err()
    );
    assert!(store.message_envelope(parent.id).is_err());
    assert_eq!(
        store
            .jmap_account_state(account)
            .unwrap()
            .unwrap()
            .email_state
            .as_deref(),
        Some("s1")
    );
    assert_eq!(
        store
            .list_thread_summaries_by_folder(folders[0], 10, 0)
            .unwrap()[0]
            .thread_id,
        original_thread
    );
    assert_eq!(
        headers(&dir, child.id).2.as_deref(),
        Some("<late@example.test>")
    );
    store
        .commit_jmap_sync_page_with_references(
            &state("s2"),
            &[(parent.clone(), mapping(&parent, folders[1]))],
            &[],
            None,
            None,
            &[],
        )
        .unwrap();
    assert_eq!(
        store
            .list_thread_summaries_by_folder(folders[0], 10, 0)
            .unwrap()[0]
            .thread_id,
        store
            .list_thread_summaries_by_folder(folders[1], 10, 0)
            .unwrap()[0]
            .thread_id
    );
}

#[test]
fn jmap_page_existing_legacy_envelope_receives_headers_without_erasing_missing_values() {
    let (dir, store, account, folders) = setup();
    let mut child = message(account, folders[0], "<child@example.test>", None);
    child.rfc_message_id = None;
    let state = JmapAccountState {
        account_id: account,
        mailbox_state: None,
        email_state: Some("s".into()),
        error_json: None,
    };
    let mapping = JmapMessageMapping {
        account_id: account,
        folder_id: folders[0],
        message_id: child.id,
        email_id: "child".into(),
    };
    store
        .commit_jmap_sync_page(&state, &[(child.clone(), mapping.clone())], &[], None, None)
        .unwrap();
    child.rfc_message_id = Some("<child@example.test>".into());
    store
        .commit_jmap_sync_page_with_references(
            &state,
            &[(child.clone(), mapping.clone())],
            &[],
            None,
            None,
            &[(child.id, "<late@example.test>".into())],
        )
        .unwrap();
    assert_eq!(headers(&dir, child.id).0, child.rfc_message_id);
    child.rfc_message_id = None;
    store
        .commit_jmap_sync_page(&state, &[(child.clone(), mapping)], &[], None, None)
        .unwrap();
    assert_eq!(
        headers(&dir, child.id).0.as_deref(),
        Some("<child@example.test>")
    );
    assert_eq!(
        headers(&dir, child.id).2.as_deref(),
        Some("<late@example.test>")
    );
}
